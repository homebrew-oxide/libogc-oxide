// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::{field, set};
use crate::context::dirty;
use crate::enums::*;
use crate::{FifoSink, Gx, Misc};

/// Replaces the blending fields of a color mode register.
pub(crate) fn set_blend(
    reg: &mut u32,
    mode: BlendMode,
    src: SrcFactor,
    dst: DstFactor,
    op: LogicOp,
) {
    let blend = matches!(mode, BlendMode::Blend | BlendMode::Subtract);
    set(reg, blend.into(), 0, 1);
    set(reg, (mode == BlendMode::Logic).into(), 1, 1);
    set(reg, dst.bits(), 5, 3);
    set(reg, src.bits(), 8, 3);
    set(reg, (mode == BlendMode::Subtract).into(), 11, 1);
    set(reg, op.bits(), 12, 4);
}

impl<F: FifoSink> Gx<F> {
    #[doc(alias = "GX_SetBlendMode")]
    pub fn set_blend_mode(&mut self, mode: BlendMode, src: SrcFactor, dst: DstFactor, op: LogicOp) {
        set_blend(&mut self.st.pe_c_mode0, mode, src, dst, op);
        self.bp(self.st.pe_c_mode0);
    }

    #[doc(alias = "GX_SetColorUpdate")]
    pub fn set_color_update(&mut self, enable: bool) {
        set(&mut self.st.pe_c_mode0, enable.into(), 3, 1);
        self.bp(self.st.pe_c_mode0);
    }

    #[doc(alias = "GX_SetAlphaUpdate")]
    pub fn set_alpha_update(&mut self, enable: bool) {
        set(&mut self.st.pe_c_mode0, enable.into(), 4, 1);
        self.bp(self.st.pe_c_mode0);
    }

    #[doc(alias = "GX_SetDither")]
    pub fn set_dither(&mut self, enable: bool) {
        set(&mut self.st.pe_c_mode0, enable.into(), 2, 1);
        self.bp(self.st.pe_c_mode0);
    }

    /// Writes a constant alpha to the framebuffer, or the blended alpha for `None`.
    #[doc(alias = "GX_SetDstAlpha")]
    pub fn set_dst_alpha(&mut self, alpha: Option<u8>) {
        set(&mut self.st.pe_c_mode1, alpha.unwrap_or(0).into(), 0, 8);
        set(&mut self.st.pe_c_mode1, alpha.is_some().into(), 8, 1);
        self.bp(self.st.pe_c_mode1);
    }

    #[doc(alias = "GX_SetZMode")]
    pub fn set_z_mode(&mut self, enable: bool, func: Compare, update: bool) {
        set(&mut self.st.pe_z_mode, enable.into(), 0, 1);
        set(&mut self.st.pe_z_mode, func.bits(), 1, 3);
        set(&mut self.st.pe_z_mode, update.into(), 4, 1);
        self.bp(self.st.pe_z_mode);
    }

    /// Chooses whether the depth test runs before texturing or after it.
    ///
    /// Testing late is needed when alpha compare or a Z texture can reject pixels.
    #[doc(alias = "GX_SetZCompLoc")]
    pub fn set_z_comp_loc(&mut self, before_tex: bool) {
        set(&mut self.st.pe_ctrl, before_tex.into(), 6, 1);
        self.bp(self.st.pe_ctrl);
    }

    /// Sets the format of the embedded framebuffer. [`PixelFmt::Rgb565Z16`] turns on antialiasing.
    #[doc(alias = "GX_SetPixelFmt")]
    pub fn set_pixel_fmt(&mut self, pixel: PixelFmt, z: ZFmt) {
        let format = match pixel {
            PixelFmt::Yuv420 => 5,
            PixelFmt::U8 | PixelFmt::V8 => PixelFmt::Y8.bits(),
            other => other.bits(),
        };
        set(&mut self.st.pe_ctrl, format, 0, 3);
        set(&mut self.st.pe_ctrl, z.bits(), 3, 3);
        self.bp(self.st.pe_ctrl);

        set(
            &mut self.st.gen_mode,
            (pixel == PixelFmt::Rgb565Z16).into(),
            9,
            1,
        );
        self.st.dirty |= dirty::GEN_MODE;

        if format == PixelFmt::Y8.bits() {
            set(
                &mut self.st.pe_c_mode1,
                pixel.bits() - PixelFmt::Y8.bits(),
                10,
                2,
            );
            self.bp(self.st.pe_c_mode1);
        }
    }

    /// Chooses which lines of the framebuffer get written.
    #[doc(alias = "GX_SetFieldMask")]
    pub fn set_field_mask(&mut self, even: bool, odd: bool) {
        self.bp(0x4400_0000 | field(even.into(), 1, 1) | u32::from(odd));
    }

    #[doc(alias = "GX_SetFieldMode")]
    pub fn set_field_mode(&mut self, field_mode: bool, half_aspect_ratio: bool) {
        set(&mut self.st.lp_width, half_aspect_ratio.into(), 22, 1);
        self.bp(self.st.lp_width);
        self.flush_texture_state();
        self.bp(0x6800_0000 | u32::from(field_mode));
        self.flush_texture_state();
    }

    #[doc(alias = "GX_SetCullMode")]
    pub fn set_cull_mode(&mut self, mode: CullMode) {
        let value = match mode {
            CullMode::None => 0,
            CullMode::Front => 2,
            CullMode::Back => 1,
            CullMode::All => 3,
        };
        set(&mut self.st.gen_mode, value, 14, 2);
        self.st.dirty |= dirty::GEN_MODE;
    }

    /// Uses the depth values of the previous triangle for the following ones, for decals.
    #[doc(alias = "GX_SetCoPlanar")]
    pub fn set_co_planar(&mut self, enable: bool) {
        set(&mut self.st.gen_mode, enable.into(), 19, 1);
        // Restricts the next register write to this bit.
        self.bp(0xfe08_0000);
        self.bp(self.st.gen_mode);
    }

    /// Sets the width of lines in sixths of a pixel.
    #[doc(alias = "GX_SetLineWidth")]
    pub fn set_line_width(&mut self, width: u8, offset: TexOffset) {
        set(&mut self.st.lp_width, width.into(), 0, 8);
        set(&mut self.st.lp_width, offset.bits(), 16, 3);
        self.bp(self.st.lp_width);
    }

    /// Sets the size of points in sixths of a pixel.
    #[doc(alias = "GX_SetPointSize")]
    pub fn set_point_size(&mut self, size: u8, offset: TexOffset) {
        set(&mut self.st.lp_width, size.into(), 8, 8);
        set(&mut self.st.lp_width, offset.bits(), 19, 3);
        self.bp(self.st.lp_width);
    }

    /// Chooses whether lines and points add their texture offset to a coordinate.
    #[doc(alias = "GX_EnableTexOffsets")]
    pub fn enable_tex_offsets(&mut self, coord: TexCoordId, lines: bool, points: bool) {
        let reg = &mut self.st.su_s_size[coord as usize];
        set(reg, lines.into(), 18, 1);
        set(reg, points.into(), 19, 1);
        let value = *reg;
        self.bp(value);
    }

    /// Replaces or offsets the depth with the texture of the last TEV stage.
    #[doc(alias = "GX_SetZTexture")]
    pub fn set_z_texture(&mut self, op: ZTexOp, format: TexFormat, bias: u32) {
        let format = match format {
            TexFormat::Z8 => 0,
            TexFormat::Z16 => 1,
            _ => 2,
        };
        self.bp(0xf400_0000 | bias & 0x00ff_ffff);
        self.bp(0xf500_0000 | op.bits() << 2 | format);
    }

    /// Makes the pixel engine wait before a change of the framebuffer format takes effect.
    #[doc(alias = "GX_PixModeSync")]
    pub fn pix_mode_sync(&mut self) {
        self.bp(self.st.pe_ctrl);
    }

    /// Makes the texture unit wait until texture copies are done.
    #[doc(alias = "GX_TexModeSync")]
    pub fn tex_mode_sync(&mut self) {
        self.bp(0x6300_0000);
    }

    #[doc(alias = "GX_SetMisc")]
    pub fn set_misc(&mut self, setting: Misc) {
        match setting {
            Misc::None | Misc::XfFlush(false) => {}
            Misc::XfFlush(true) => self.st.dirty |= dirty::VCD,
            Misc::DisplayListSaveContext(save) => self.st.save_dl_context = save,
        }
    }
}
