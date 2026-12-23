// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::fmt;

use crate::bits::{field, get, set};
use crate::enums::*;
use crate::mode::{xfb_lines, y_scale_bits};
use crate::{Color, FifoSink, Gx, PhysAddr};

/// Main memory that the graphics processor may write to.
#[derive(Debug, PartialEq, Eq)]
pub struct CopyTarget {
    addr: PhysAddr,
    len: u32,
}

impl CopyTarget {
    /// Sets `len` bytes at `addr` aside for copies.
    ///
    /// # Safety
    ///
    /// Copies run some time after the command is sent. Until the last one is done, the memory has
    /// to stay allocated and nothing may hold a reference to it.
    #[allow(unsafe_code)]
    pub const unsafe fn new(addr: PhysAddr, len: u32) -> Self {
        Self { addr, len }
    }

    pub const fn addr(&self) -> PhysAddr {
        self.addr
    }

    pub const fn len(&self) -> u32 {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn check(&self, needed: u32) -> Result<(), CopyError> {
        if !self.addr.is_aligned() {
            Err(CopyError::Unaligned)
        } else if self.len < needed {
            Err(CopyError::TooSmall { needed })
        } else {
            Ok(())
        }
    }
}

/// Reasons why a copy wasn't started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyError {
    /// The target doesn't start at a multiple of 32 bytes.
    Unaligned,
    /// The copy would write past the end of the target.
    TooSmall { needed: u32 },
}

impl fmt::Display for CopyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unaligned => f.write_str("copy targets have to be aligned to 32 bytes"),
            Self::TooSmall { needed } => write!(f, "the copy needs a target of {needed} bytes"),
        }
    }
}

impl core::error::Error for CopyError {}

/// Bytes from the first to the last row, whose length may differ from the stride. Both are in
/// units of 32 bytes.
const fn span(rows: u32, stride: u32, row: u32) -> u32 {
    (rows.saturating_sub(1) * stride + row) * 32
}

const fn corner(x: u16, y: u16) -> u32 {
    field(y as u32, 10, 10) | field(x as u32, 0, 10)
}

const fn extent(width: u16, height: u16) -> u32 {
    corner(width.wrapping_sub(1), height.wrapping_sub(1))
}

/// Returns width and height of a source rectangle register.
const fn size(extent: u32) -> (u32, u32) {
    (get(extent, 0, 10) + 1, get(extent, 10, 10) + 1)
}

impl<F: FifoSink> Gx<F> {
    /// Sets the color and depth that copies with `clear` leave behind.
    #[doc(alias = "GX_SetCopyClear")]
    pub fn set_copy_clear(&mut self, color: Color, z: u32) {
        let Color { r, g, b, a } = color;
        self.bp(0x4f00_0000 | u32::from(a) << 8 | u32::from(r));
        self.bp(0x5000_0000 | u32::from(g) << 8 | u32::from(b));
        self.bp(0x5100_0000 | z & crate::MAX_Z24);
    }

    /// Repeats the first or the last line of the source for the vertical filter.
    #[doc(alias = "GX_SetCopyClamp")]
    pub fn set_copy_clamp(&mut self, clamp: CopyClamp) {
        set(&mut self.st.disp_copy_ctrl, clamp.bits(), 0, 2);
    }

    #[doc(alias = "GX_SetDispCopyGamma")]
    pub fn set_disp_copy_gamma(&mut self, gamma: Gamma) {
        set(&mut self.st.disp_copy_ctrl, gamma.bits(), 7, 2);
    }

    /// Sets the sample positions for antialiasing and the weights of the vertical filter.
    ///
    /// `None` samples pixel centers and turns the filter off.
    #[doc(alias = "GX_SetCopyFilter")]
    pub fn set_copy_filter(
        &mut self,
        sample_pattern: Option<&[[u8; 2]; 12]>,
        vfilter: Option<&[u8; 7]>,
    ) {
        let pattern = sample_pattern.unwrap_or(&[[6; 2]; 12]);
        for (reg, samples) in (1..).zip(pattern.as_chunks::<3>().0) {
            let nibbles = samples.as_flattened().iter().enumerate();
            self.bp(nibbles.fold(reg << 24, |bits, (i, &v)| {
                bits | field(v.into(), i as u32 * 4, 4)
            }));
        }
        let weights = vfilter.unwrap_or(&[0, 0, 21, 22, 21, 0, 0]);
        for (reg, weights) in (0x53..).zip(weights.chunks(4)) {
            let weights = weights.iter().enumerate();
            self.bp(weights.fold(reg << 24, |bits, (i, &v)| {
                bits | field(v.into(), i as u32 * 6, 6)
            }));
        }
    }

    /// Chooses the lines that display copies read.
    #[doc(alias = "GX_SetDispCopyFrame2Field")]
    pub fn set_disp_copy_frame2field(&mut self, mode: CopyMode) {
        set(&mut self.st.disp_copy_ctrl, mode.bits(), 12, 2);
    }

    /// Sets the vertical scale of display copies and returns how many lines they write.
    ///
    /// Set the source first. [`y_scale_factor`](crate::y_scale_factor) finds the scale for a
    /// number of lines.
    #[doc(alias = "GX_SetDispCopyYScale")]
    pub fn set_disp_copy_y_scale(&mut self, scale: f32) -> u32 {
        let y_scale = y_scale_bits(scale);
        self.bp(0x4e00_0000 | y_scale);
        self.st.disp_copy_y_scale = y_scale;
        set(&mut self.st.disp_copy_ctrl, (y_scale != 256).into(), 10, 1);
        xfb_lines(size(self.st.disp_copy_wh).1, y_scale)
    }

    /// Sets the width of the external framebuffer in pixels, a multiple of 16.
    ///
    /// The height follows from the source and the vertical scale.
    #[doc(alias = "GX_SetDispCopyDst")]
    pub fn set_disp_copy_dst(&mut self, width: u16) {
        self.st.disp_copy_dst = 0x4d00_0000 | field(u32::from(width) >> 4, 0, 10);
    }

    #[doc(alias = "GX_SetDispCopySrc")]
    pub fn set_disp_copy_src(&mut self, left: u16, top: u16, width: u16, height: u16) {
        self.st.disp_copy_tl = 0x4900_0000 | corner(left, top);
        self.st.disp_copy_wh = 0x4a00_0000 | extent(width, height);
    }

    /// Returns how many bytes a display copy writes.
    fn disp_copy_size(&self) -> u32 {
        let (width, mut height) = size(self.st.disp_copy_wh);
        if get(self.st.disp_copy_ctrl, 13, 1) != 0 {
            height = height.div_ceil(2);
        }
        let lines = xfb_lines(height, self.st.disp_copy_y_scale);
        span(lines, get(self.st.disp_copy_dst, 0, 10), width.div_ceil(16))
    }

    /// Copies the embedded framebuffer to an external framebuffer, and clears it if asked to.
    #[doc(alias = "GX_CopyDisp")]
    pub fn copy_disp(&mut self, dest: &CopyTarget, clear: bool) -> Result<(), CopyError> {
        dest.check(self.disp_copy_size())?;
        if clear {
            self.prepare_clear();
        }
        // Testing depth early would skip pixels, but a clear or a depth format needs them all.
        let late = clear || get(self.st.pe_ctrl, 0, 3) == PixelFmt::Z24.bits();
        let restore = late && get(self.st.pe_ctrl, 6, 1) != 0;
        if restore {
            self.bp(self.st.pe_ctrl & !0x40);
        }
        self.bp(self.st.disp_copy_tl);
        self.bp(self.st.disp_copy_wh);
        self.bp(self.st.disp_copy_dst);
        self.bp(0x4b00_0000 | dest.addr.block());
        let ctrl = &mut self.st.disp_copy_ctrl;
        set(ctrl, 0x52, 24, 8);
        set(ctrl, clear.into(), 11, 1);
        set(ctrl, 1, 14, 1);
        self.bp(self.st.disp_copy_ctrl);
        self.finish_copy(clear, restore);
        Ok(())
    }

    #[doc(alias = "GX_SetTexCopySrc")]
    pub fn set_tex_copy_src(&mut self, left: u16, top: u16, width: u16, height: u16) {
        self.st.tex_copy_tl = 0x4900_0000 | corner(left, top);
        self.st.tex_copy_wh = 0x4a00_0000 | extent(width, height);
    }

    /// Sets the width and the format of the texture that copies create.
    ///
    /// `mipmap` halves the size of the source with a box filter. The height follows from the
    /// source.
    #[doc(alias = "GX_SetTexCopyDst")]
    pub fn set_tex_copy_dst(&mut self, width: u16, format: CopyFormat, mipmap: bool) {
        use CopyFormat::*;
        let stride = format.tile().stride(u32::from(width).max(1));
        self.st.tex_copy_dst = 0x4d00_0000 | field(stride, 0, 10);
        self.st.tex_copy_format = format;

        let bits = if format == Z16 {
            11
        } else {
            format.bits() & 0xf
        };
        let luma = matches!(format, I4 | I8 | Ia4 | Ia8 | Yuva8);
        let ctrl = &mut self.st.tex_copy_ctrl;
        set(ctrl, bits >> 3, 3, 1);
        set(ctrl, bits, 4, 3);
        set(ctrl, mipmap.into(), 9, 1);
        set(ctrl, if luma { 3 } else { 2 }, 15, 2);
    }

    /// Returns how many bytes a texture copy writes.
    fn tex_copy_size(&self) -> u32 {
        let (width, height) = size(self.st.tex_copy_wh);
        let halve = get(self.st.tex_copy_ctrl, 9, 1);
        let tile = self.st.tex_copy_format.tile();
        span(
            tile.rows(height.div_ceil(1 << halve)),
            get(self.st.tex_copy_dst, 0, 10),
            tile.stride(width.div_ceil(1 << halve)),
        )
    }

    /// Copies the embedded framebuffer to a texture, and clears it if asked to.
    #[doc(alias = "GX_CopyTex")]
    pub fn copy_tex(&mut self, dest: &CopyTarget, clear: bool) -> Result<(), CopyError> {
        dest.check(self.tex_copy_size())?;
        if clear {
            self.prepare_clear();
        }
        let mut pe_ctrl = self.st.pe_ctrl;
        if self.st.tex_copy_format.bits() & 0x10 != 0 {
            set(&mut pe_ctrl, PixelFmt::Z24.bits(), 0, 3);
        }
        if clear || get(pe_ctrl, 0, 3) == PixelFmt::Z24.bits() {
            set(&mut pe_ctrl, 0, 6, 1);
        }
        let restore = pe_ctrl != self.st.pe_ctrl;
        if restore {
            self.bp(pe_ctrl);
        }
        self.bp(self.st.tex_copy_tl);
        self.bp(self.st.tex_copy_wh);
        self.bp(self.st.tex_copy_dst);
        self.bp(0x4b00_0000 | dest.addr.block());
        let ctrl = &mut self.st.tex_copy_ctrl;
        set(ctrl, 0x52, 24, 8);
        set(ctrl, clear.into(), 11, 1);
        set(ctrl, 0, 14, 1);
        self.bp(self.st.tex_copy_ctrl);
        self.finish_copy(clear, restore);
        Ok(())
    }

    /// Opens all pixels for writing, without blending.
    fn prepare_clear(&mut self) {
        self.bp(self.st.pe_z_mode | 0xf);
        self.bp(self.st.pe_c_mode0 & !0x3);
    }

    fn finish_copy(&mut self, clear: bool, restore_pe_ctrl: bool) {
        if clear {
            self.bp(self.st.pe_z_mode);
            self.bp(self.st.pe_c_mode0);
        }
        if restore_pe_ctrl {
            self.bp(self.st.pe_ctrl);
        }
    }

    /// Starts a new bounding box, see [`GpRegs::bounding_box`](crate::GpRegs::bounding_box).
    #[doc(alias = "GX_ClearBoundingBox")]
    pub fn clear_bounding_box(&mut self) {
        self.bp(0x5500_03ff);
        self.bp(0x5600_03ff);
    }
}
