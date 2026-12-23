// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::{field, get, set, wrap};
use crate::context::{State, dirty};
use crate::enums::*;
use crate::{FifoSink, Gx};

impl State {
    /// Returns the texture map and the coordinate of an indirect stage.
    pub fn ind_order(&self, stage: u32) -> (usize, usize) {
        let order = get(self.tev_ras_order[2], stage * 6, 6);
        (get(order, 0, 3) as usize, get(order, 3, 3) as usize)
    }
}

const fn wrap_for(size: u16) -> IndTexWrap {
    match size {
        16 => IndTexWrap::Wrap16,
        32 => IndTexWrap::Wrap32,
        64 => IndTexWrap::Wrap64,
        128 => IndTexWrap::Wrap128,
        256 => IndTexWrap::Wrap256,
        _ => IndTexWrap::Off,
    }
}

impl<F: FifoSink> Gx<F> {
    /// Sets how the result of an indirect lookup changes the texture coordinate of a stage.
    #[doc(alias = "GX_SetTevIndirect")]
    #[allow(clippy::too_many_arguments)]
    pub fn set_tev_indirect(
        &mut self,
        stage: TevStage,
        ind_stage: IndTexStage,
        format: IndTexFormat,
        bias: IndTexBias,
        mtx: IndTexMtx,
        wrap_s: IndTexWrap,
        wrap_t: IndTexWrap,
        add_prev: bool,
        lod_unmodified: bool,
        alpha: IndTexAlphaSel,
    ) {
        self.bp((0x10 + stage.bits()) << 24
            | u32::from(add_prev) << 20
            | u32::from(lod_unmodified) << 19
            | wrap_t.bits() << 16
            | wrap_s.bits() << 13
            | mtx.bits() << 9
            | alpha.bits() << 7
            | bias.bits() << 4
            | format.bits() << 2
            | ind_stage.bits());
    }

    /// Turns indirect texturing off for a stage.
    #[doc(alias = "GX_SetTevDirect")]
    pub fn set_tev_direct(&mut self, stage: TevStage) {
        self.set_tev_indirect(
            stage,
            IndTexStage::Stage0,
            IndTexFormat::Bits8,
            IndTexBias::None,
            IndTexMtx::Off,
            IndTexWrap::Off,
            IndTexWrap::Off,
            false,
            false,
            IndTexAlphaSel::Off,
        );
    }

    /// Sets how many indirect lookups run, from 0 to 4.
    #[doc(alias = "GX_SetNumIndStages")]
    pub fn set_num_ind_stages(&mut self, count: u8) {
        debug_assert!(count <= 4);
        set(&mut self.st.gen_mode, count.into(), 16, 3);
        self.st.dirty |= dirty::BP_MASK | dirty::GEN_MODE;
    }

    /// Sets the texture coordinate and the map of an indirect lookup.
    #[doc(alias = "GX_SetIndTexOrder")]
    pub fn set_ind_tex_order(&mut self, stage: IndTexStage, coord: TexCoordId, map: TexMapId) {
        let order = coord.bits() << 3 | map.bits();
        set(&mut self.st.tev_ras_order[2], order, stage.bits() * 6, 6);
        self.bp(self.st.tev_ras_order[2]);
        self.st.dirty |= dirty::SU_TEX | dirty::BP_MASK;
    }

    /// Divides the texture coordinate of an indirect lookup.
    #[doc(alias = "GX_SetIndTexCoordScale")]
    pub fn set_ind_tex_coord_scale(&mut self, stage: IndTexStage, s: IndTexScale, t: IndTexScale) {
        let reg = &mut self.st.tev_ras_order[stage as usize / 2];
        set(reg, t.bits() << 4 | s.bits(), (stage.bits() & 1) * 8, 8);
        let value = *reg;
        self.bp(value);
    }

    /// Loads an indirect matrix. Elements range from -1 to 1 and get multiplied by
    /// `2^scale_exp`, which goes from -17 to 46.
    #[doc(alias = "GX_SetIndTexMatrix")]
    pub fn set_ind_tex_matrix(&mut self, mtx: IndTexMtx, offset: &[[f32; 3]; 2], scale_exp: i8) {
        // The S and T variants name the same three matrices.
        let index = (mtx.bits() & 3).saturating_sub(1);
        let scale = (i32::from(scale_exp) + 17) as u32;
        for col in 0..3 {
            let [ma, mb] = offset.map(|row| wrap(row[col] * 1024.0));
            let col = col as u32;
            self.bp((6 + index * 3 + col) << 24
                | field(scale >> (col * 2), 22, 2)
                | field(mb, 11, 11)
                | field(ma, 0, 11));
        }
    }

    /// Sets up three stages from `stage` on for bump mapping with S and T offsets.
    #[doc(alias = "GX_SetTevIndBumpST")]
    pub fn set_tev_ind_bump_st(&mut self, stage: TevStage, ind_stage: IndTexStage, mtx: IndTexMtx) {
        let (mtx_s, mtx_t) = match mtx {
            IndTexMtx::Mtx0 => (IndTexMtx::S0, IndTexMtx::T0),
            IndTexMtx::Mtx1 => (IndTexMtx::S1, IndTexMtx::T1),
            IndTexMtx::Mtx2 => (IndTexMtx::S2, IndTexMtx::T2),
            _ => (IndTexMtx::Off, IndTexMtx::Off),
        };
        let steps = [
            (IndTexBias::St, mtx_s, IndTexWrap::Wrap0, false),
            (IndTexBias::St, mtx_t, IndTexWrap::Wrap0, true),
            (IndTexBias::None, IndTexMtx::Off, IndTexWrap::Off, true),
        ];
        for (i, (bias, mtx, wrap, add_prev)) in steps.into_iter().enumerate() {
            self.set_tev_indirect(
                TevStage::ALL[(stage as usize + i) % TevStage::ALL.len()],
                ind_stage,
                IndTexFormat::Bits8,
                bias,
                mtx,
                wrap,
                wrap,
                add_prev,
                false,
                IndTexAlphaSel::Off,
            );
        }
    }

    /// Sets up a stage for bump mapping with offsets in object space.
    #[doc(alias = "GX_SetTevIndBumpXYZ")]
    pub fn set_tev_ind_bump_xyz(
        &mut self,
        stage: TevStage,
        ind_stage: IndTexStage,
        mtx: IndTexMtx,
    ) {
        self.set_tev_ind_warp(stage, ind_stage, true, false, mtx);
    }

    /// Reuses the texture coordinate of the previous stage.
    #[doc(alias = "GX_SetTevIndRepeat")]
    pub fn set_tev_ind_repeat(&mut self, stage: TevStage) {
        self.set_tev_indirect(
            stage,
            IndTexStage::Stage0,
            IndTexFormat::Bits8,
            IndTexBias::None,
            IndTexMtx::Off,
            IndTexWrap::Wrap0,
            IndTexWrap::Wrap0,
            true,
            false,
            IndTexAlphaSel::Off,
        );
    }

    /// Warps a texture with the offsets of an indirect map.
    ///
    /// `signed` treats the offsets as signed values. `replace` uses them instead of the regular
    /// texture coordinate.
    #[doc(alias = "GX_SetTevIndWarp")]
    pub fn set_tev_ind_warp(
        &mut self,
        stage: TevStage,
        ind_stage: IndTexStage,
        signed: bool,
        replace: bool,
        mtx: IndTexMtx,
    ) {
        let wrap = if replace {
            IndTexWrap::Wrap0
        } else {
            IndTexWrap::Off
        };
        let bias = if signed {
            IndTexBias::Stu
        } else {
            IndTexBias::None
        };
        self.set_tev_indirect(
            stage,
            ind_stage,
            IndTexFormat::Bits8,
            bias,
            mtx,
            wrap,
            wrap,
            false,
            false,
            IndTexAlphaSel::Off,
        );
    }

    /// Draws a tile map. The indirect map holds the tile numbers.
    ///
    /// Tile sizes are 16, 32, 64, 128 or 256 texels. Other sizes turn wrapping off.
    #[doc(alias = "GX_SetTevIndTile")]
    #[allow(clippy::too_many_arguments)]
    pub fn set_tev_ind_tile(
        &mut self,
        stage: TevStage,
        ind_stage: IndTexStage,
        tile_size: [u16; 2],
        tile_spacing: [u16; 2],
        format: IndTexFormat,
        mtx: IndTexMtx,
        bias: IndTexBias,
        alpha: IndTexAlphaSel,
    ) {
        // Dividing by 2^10 keeps the elements in range. The exponent makes up for it.
        let [x, y] = tile_spacing.map(|v| f32::from(v) / 1024.0);
        self.set_ind_tex_matrix(mtx, &[[x, 0.0, 0.0], [0.0, y, 0.0]], 10);
        let [wrap_s, wrap_t] = tile_size.map(wrap_for);
        self.set_tev_indirect(
            stage, ind_stage, format, bias, mtx, wrap_s, wrap_t, false, true, alpha,
        );
    }
}
