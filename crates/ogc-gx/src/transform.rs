// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::{field, set};
use crate::context::dirty;
use crate::enums::*;
use crate::{FifoSink, Gx};

/// A slot that [`Gx::load_tex_mtx_imm`] can fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexMtxSlot {
    Tex(TexMtx),
    Post(PostMtx),
}

impl TexMtxSlot {
    const fn addr(self) -> u16 {
        (match self {
            Self::Tex(m) => m.bits() << 2,
            Self::Post(m) => 0x500 + ((m.bits() - PostMtx::Mtx0.bits()) << 2),
        }) as u16
    }
}

impl From<TexMtx> for TexMtxSlot {
    fn from(m: TexMtx) -> Self {
        Self::Tex(m)
    }
}

impl From<PostMtx> for TexMtxSlot {
    fn from(m: PostMtx) -> Self {
        Self::Post(m)
    }
}

/// A matrix that texture coordinate generation can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexGenMtx {
    Tex(TexMtx),
    Pos(PosMtx),
}

impl TexGenMtx {
    pub(crate) const fn bits(self) -> u32 {
        match self {
            Self::Tex(m) => m.bits(),
            Self::Pos(m) => m.bits(),
        }
    }
}

impl From<TexMtx> for TexGenMtx {
    fn from(m: TexMtx) -> Self {
        Self::Tex(m)
    }
}

impl From<PosMtx> for TexGenMtx {
    fn from(m: PosMtx) -> Self {
        Self::Pos(m)
    }
}

const fn nrm_addr(slot: PosMtx) -> u16 {
    (0x400 | (slot.bits() * 3)) as u16
}

impl<F: FifoSink> Gx<F> {
    #[doc(alias = "GX_LoadProjectionMtx")]
    pub fn load_projection_mtx(&mut self, m: &[[f32; 4]; 4], kind: Projection) {
        let col = match kind {
            Projection::Perspective => 2,
            Projection::Orthographic => 3,
        };
        self.xf_block(0x1020, 7);
        for v in [m[0][0], m[0][col], m[1][1], m[1][col], m[2][2], m[2][3]] {
            self.fifo.f32(v);
        }
        self.fifo.u32(kind.bits());
    }

    /// Sets the viewport in pixels. Depths range from 0 to 1.
    #[doc(alias = "GX_SetViewport")]
    pub fn set_viewport(&mut self, x: f32, y: f32, width: f32, height: f32, near: f32, far: f32) {
        self.set_viewport_jitter(x, y, width, height, near, far, true);
    }

    /// Sets the viewport for field rendering.
    ///
    /// Moves the picture up by half a line unless `field_above` is set, so that both fields line
    /// up.
    #[doc(alias = "GX_SetViewportJitter")]
    #[allow(clippy::too_many_arguments)]
    pub fn set_viewport_jitter(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        near: f32,
        far: f32,
        field_above: bool,
    ) {
        const DEPTH: f32 = 16_777_215.0;
        // The rasterizer places the framebuffer origin at (342, 342).
        const ORIGIN: f32 = 342.0;
        let y = if field_above { y } else { y - 0.5 };
        let far = DEPTH * far;
        self.xf_floats(
            0x101a,
            &[
                width * 0.5,
                -height * 0.5,
                far - DEPTH * near,
                x + width * 0.5 + ORIGIN,
                y + height * 0.5 + ORIGIN,
                far,
            ],
        );
    }

    #[doc(alias = "GX_LoadPosMtxImm")]
    pub fn load_pos_mtx_imm(&mut self, m: &[[f32; 4]; 3], slot: PosMtx) {
        self.xf_floats((slot.bits() << 2) as u16, m.as_flattened());
    }

    /// Loads a position matrix from the array [`VtxArray::PosMtx`].
    #[doc(alias = "GX_LoadPosMtxIdx")]
    pub fn load_pos_mtx_idx(&mut self, index: u16, slot: PosMtx) {
        self.load_indexed(0x20, index, 12, (slot.bits() << 2) as u16);
    }

    /// Loads the 3x3 part of a matrix as a normal matrix.
    #[doc(alias = "GX_LoadNrmMtxImm")]
    pub fn load_nrm_mtx_imm(&mut self, m: &[[f32; 4]; 3], slot: PosMtx) {
        self.load_nrm_mtx_imm_3x3(&m.map(|[a, b, c, _]| [a, b, c]), slot);
    }

    #[doc(alias = "GX_LoadNrmMtxImm3x3")]
    pub fn load_nrm_mtx_imm_3x3(&mut self, m: &[[f32; 3]; 3], slot: PosMtx) {
        self.xf_floats(nrm_addr(slot), m.as_flattened());
    }

    /// Loads a 3x3 normal matrix from the array [`VtxArray::NrmMtx`].
    #[doc(alias = "GX_LoadNrmMtxIdx3x3")]
    pub fn load_nrm_mtx_idx_3x3(&mut self, index: u16, slot: PosMtx) {
        self.load_indexed(0x28, index, 9, nrm_addr(slot));
    }

    /// Loads a texture matrix. [`MtxType::Mtx2x4`] sends the first two rows only.
    ///
    /// Post-transform matrices always need three rows.
    #[doc(alias = "GX_LoadTexMtxImm")]
    pub fn load_tex_mtx_imm(
        &mut self,
        m: &[[f32; 4]; 3],
        slot: impl Into<TexMtxSlot>,
        kind: MtxType,
    ) {
        let rows = match kind {
            MtxType::Mtx2x4 => 2,
            MtxType::Mtx3x4 => 3,
        };
        self.xf_floats(slot.into().addr(), m[..rows].as_flattened());
    }

    /// Loads a texture matrix from the array [`VtxArray::TexMtx`].
    #[doc(alias = "GX_LoadTexMtxIdx")]
    pub fn load_tex_mtx_idx(&mut self, index: u16, slot: impl Into<TexMtxSlot>, kind: MtxType) {
        let words = match kind {
            MtxType::Mtx2x4 => 8,
            MtxType::Mtx3x4 => 12,
        };
        self.load_indexed(0x30, index, words, slot.into().addr());
    }

    /// Loads `words` words from an array in main memory to transform memory.
    pub(crate) fn load_indexed(&mut self, command: u8, index: u16, words: u32, addr: u16) {
        self.command(command);
        self.fifo
            .u32(u32::from(index) << 16 | (words - 1) << 12 | u32::from(addr));
    }

    /// Selects the matrix for vertices without a matrix index.
    #[doc(alias = "GX_SetCurrentMtx")]
    pub fn set_current_mtx(&mut self, slot: PosMtx) {
        set(&mut self.st.mtx_idx_lo, slot.bits(), 0, 6);
        self.st.dirty |= dirty::MTX_INDEX;
    }

    /// Sets how many texture coordinates are generated, from 0 to 8.
    #[doc(alias = "GX_SetNumTexGens")]
    pub fn set_num_tex_gens(&mut self, count: u8) {
        debug_assert!(count <= 8);
        set(&mut self.st.gen_mode, count.into(), 0, 4);
        self.st.dirty |= dirty::NUM_TEX_GENS | dirty::GEN_MODE;
    }

    #[doc(alias = "GX_SetTexCoordGen")]
    pub fn set_tex_coord_gen(
        &mut self,
        coord: TexCoordId,
        kind: TexGenType,
        src: TexGenSrc,
        mtx: impl Into<TexGenMtx>,
    ) {
        self.set_tex_coord_gen2(coord, kind, src, mtx, false, PostMtx::Identity);
    }

    /// Like [`set_tex_coord_gen`](Self::set_tex_coord_gen), with a second transform.
    ///
    /// `normalize` and `post` only work with [`TexGenType::Mtx3x4`] and [`TexGenType::Mtx2x4`].
    #[doc(alias = "GX_SetTexCoordGen2")]
    pub fn set_tex_coord_gen2(
        &mut self,
        coord: TexCoordId,
        kind: TexGenType,
        src: TexGenSrc,
        mtx: impl Into<TexGenMtx>,
        normalize: bool,
        post: PostMtx,
    ) {
        use TexGenSrc as Src;
        // Row of the vertex in transform memory, and whether it has three components.
        let (row, stq) = match src {
            Src::Position => (0, 1),
            Src::Normal => (1, 1),
            Src::Binormal => (3, 1),
            Src::Tangent => (4, 1),
            Src::Color0 | Src::Color1 => (2, 0),
            Src::Tex0
            | Src::Tex1
            | Src::Tex2
            | Src::Tex3
            | Src::Tex4
            | Src::Tex5
            | Src::Tex6
            | Src::Tex7 => (5 + src.bits() - Src::Tex0.bits(), 0),
            _ => (5, 0),
        };
        let stq = field(stq, 2, 1);
        let value = match kind {
            TexGenType::Mtx3x4 => 0x02 | stq | field(row, 7, 5),
            TexGenType::Mtx2x4 => stq | field(row, 7, 5),
            TexGenType::Srtg => {
                let color = match src {
                    Src::Color0 => 0x20,
                    Src::Color1 => 0x30,
                    _ => 0,
                };
                color | stq | field(2, 7, 5)
            }
            bump => {
                let coord = src.bits().wrapping_sub(Src::TexCoord0.bits());
                let light = bump.bits() - TexGenType::Bump0.bits();
                0x10 | stq | field(row, 7, 5) | field(coord, 12, 3) | field(light, 15, 3)
            }
        };
        let i = coord as usize;
        self.st.tex_gen[i] = value;
        self.st.tex_gen2[i] =
            field(normalize.into(), 8, 1) | (post.bits() - PostMtx::Mtx0.bits()) & 0x3f;

        let row = mtx.into().bits();
        match i {
            0..4 => set(&mut self.st.mtx_idx_lo, row, 6 + 6 * i as u32, 6),
            _ => set(&mut self.st.mtx_idx_hi, row, 6 * (i as u32 - 4), 6),
        }
        self.st.dirty |= dirty::MTX_INDEX | dirty::TEX_GEN0 << i;
    }

    #[doc(alias = "GX_SetClipMode")]
    pub fn set_clip_mode(&mut self, mode: ClipMode) {
        self.xf(0x1005, mode.bits());
    }

    #[doc(alias = "GX_SetScissor")]
    pub fn set_scissor(&mut self, x: u32, y: u32, width: u32, height: u32) {
        let (left, top) = (x.wrapping_add(342), y.wrapping_add(342));
        let right = left.wrapping_add(width).wrapping_sub(1);
        let bottom = top.wrapping_add(height).wrapping_sub(1);
        set(&mut self.st.scissor_tl, top, 0, 11);
        set(&mut self.st.scissor_tl, left, 12, 11);
        set(&mut self.st.scissor_br, bottom, 0, 11);
        set(&mut self.st.scissor_br, right, 12, 11);
        self.bp(self.st.scissor_tl);
        self.bp(self.st.scissor_br);
    }

    /// Moves the framebuffer inside the rasterizer's coordinate space. Offsets have to be even.
    #[doc(alias = "GX_SetScissorBoxOffset")]
    pub fn set_scissor_box_offset(&mut self, x: i32, y: i32) {
        let offset = |v: i32| (v + 342) as u32 >> 1;
        self.bp(0x5900_0000 | field(offset(y), 10, 10) | field(offset(x), 0, 10));
    }
}
