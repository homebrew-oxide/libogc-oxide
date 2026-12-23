// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::{field, set};
use crate::context::dirty;
use crate::enums::*;
use crate::{Color, ColorS10, FifoSink, Gx};

/// Texture map of a TEV stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TevTexMap {
    Map(TexMapId),
    /// Scales the texture coordinate for the map without looking it up.
    #[doc(alias = "GX_TEXMAP_DISABLE")]
    Disabled(TexMapId),
    #[doc(alias = "GX_TEXMAP_NULL", alias = "GX_TEXMAPNULL")]
    Null,
}

impl From<TexMapId> for TevTexMap {
    fn from(map: TexMapId) -> Self {
        Self::Map(map)
    }
}

/// Bit offset of a stage's half in a register that two stages share.
const fn half(stage: TevStage, even: u32, odd: u32) -> u32 {
    if stage.bits() & 1 == 0 { even } else { odd }
}

fn set_env_op(reg: &mut u32, op: TevOp, bias: TevBias, scale: TevScale, clamp: bool, dest: TevReg) {
    let (bias, scale) = match op {
        TevOp::Add | TevOp::Sub => (bias.bits(), scale.bits()),
        // Comparisons are encoded as a bias of 3, the scale selects the channels.
        _ => (3, op.bits() >> 1),
    };
    set(reg, bias, 16, 2);
    set(reg, op.bits(), 18, 1);
    set(reg, clamp.into(), 19, 1);
    set(reg, scale, 20, 2);
    set(reg, dest.bits(), 22, 2);
}

impl<F: FifoSink> Gx<F> {
    #[doc(alias = "GX_SetTevColor")]
    pub fn set_tev_color(&mut self, reg: TevReg, color: Color) {
        self.tev_color_regs(reg.bits(), 0, color.into());
    }

    #[doc(alias = "GX_SetTevColorS10")]
    pub fn set_tev_color_s10(&mut self, reg: TevReg, color: ColorS10) {
        self.tev_color_regs(reg.bits(), 0, color);
    }

    #[doc(alias = "GX_SetTevKColor")]
    pub fn set_tev_k_color(&mut self, reg: KColor, color: Color) {
        self.tev_color_regs(reg.bits(), 1 << 23, color.into());
    }

    #[doc(alias = "GX_SetTevKColorS10")]
    pub fn set_tev_k_color_s10(&mut self, reg: KColor, color: ColorS10) {
        self.tev_color_regs(reg.bits(), 1 << 23, color);
    }

    fn tev_color_regs(&mut self, reg: u32, konst: u32, color: ColorS10) {
        let pair = |id: u32, high: i16, low: i16| {
            (id + reg * 2) << 24 | konst | field(high as u32, 12, 11) | field(low as u32, 0, 11)
        };
        self.bp(pair(0xe0, color.a, color.r));
        // Repeats the last write so that the change gets through the pipe.
        for _ in 0..3 {
            self.bp(pair(0xe1, color.g, color.b));
        }
    }

    /// Sets up a stage for one of the common ways to combine texture and vertex color.
    #[doc(alias = "GX_SetTevOp")]
    pub fn set_tev_op(&mut self, stage: TevStage, mode: TevMode) {
        use TevAlphaArg as A;
        use TevColorArg as C;
        let (color, alpha) = match stage {
            TevStage::Stage0 => (C::RasColor, A::RasAlpha),
            _ => (C::PrevColor, A::PrevAlpha),
        };
        let ([a, b, c, d], [e, f, g, h]) = match mode {
            TevMode::Modulate => (
                [C::Zero, C::TexColor, color, C::Zero],
                [A::Zero, A::TexAlpha, alpha, A::Zero],
            ),
            TevMode::Decal => (
                [color, C::TexColor, C::TexAlpha, C::Zero],
                [A::Zero, A::Zero, A::Zero, alpha],
            ),
            TevMode::Blend => (
                [color, C::One, C::TexColor, C::Zero],
                [A::Zero, A::TexAlpha, alpha, A::RasAlpha],
            ),
            TevMode::Replace => (
                [C::Zero, C::Zero, C::Zero, C::TexColor],
                [A::Zero, A::Zero, A::Zero, A::TexAlpha],
            ),
            TevMode::PassColor => (
                [C::Zero, C::Zero, C::Zero, color],
                [A::Zero, A::Zero, A::Zero, alpha],
            ),
        };
        self.set_tev_color_in(stage, a, b, c, d);
        self.set_tev_alpha_in(stage, e, f, g, h);
        let (op, bias, scale) = (TevOp::Add, TevBias::Zero, TevScale::Scale1);
        self.set_tev_color_op(stage, op, bias, scale, true, TevReg::Prev);
        self.set_tev_alpha_op(stage, op, bias, scale, true, TevReg::Prev);
    }

    /// Sets the inputs of the color combiner, `d + (a * (1 - c) + b * c)`.
    #[doc(alias = "GX_SetTevColorIn")]
    pub fn set_tev_color_in(
        &mut self,
        stage: TevStage,
        a: TevColorArg,
        b: TevColorArg,
        c: TevColorArg,
        d: TevColorArg,
    ) {
        let args = a.bits() << 12 | b.bits() << 8 | c.bits() << 4 | d.bits();
        let reg = &mut self.st.tev_color_env[stage as usize];
        set(reg, args, 0, 16);
        let value = *reg;
        self.bp(value);
    }

    /// Sets the inputs of the alpha combiner, `d + (a * (1 - c) + b * c)`.
    #[doc(alias = "GX_SetTevAlphaIn")]
    pub fn set_tev_alpha_in(
        &mut self,
        stage: TevStage,
        a: TevAlphaArg,
        b: TevAlphaArg,
        c: TevAlphaArg,
        d: TevAlphaArg,
    ) {
        let args = a.bits() << 9 | b.bits() << 6 | c.bits() << 3 | d.bits();
        let reg = &mut self.st.tev_alpha_env[stage as usize];
        set(reg, args, 4, 12);
        let value = *reg;
        self.bp(value);
    }

    /// Sets the operation of the color combiner. Comparisons ignore `bias` and `scale`.
    #[doc(alias = "GX_SetTevColorOp")]
    pub fn set_tev_color_op(
        &mut self,
        stage: TevStage,
        op: TevOp,
        bias: TevBias,
        scale: TevScale,
        clamp: bool,
        dest: TevReg,
    ) {
        let reg = &mut self.st.tev_color_env[stage as usize];
        set_env_op(reg, op, bias, scale, clamp, dest);
        let value = *reg;
        self.bp(value);
    }

    /// Sets the operation of the alpha combiner. Comparisons ignore `bias` and `scale`.
    #[doc(alias = "GX_SetTevAlphaOp")]
    pub fn set_tev_alpha_op(
        &mut self,
        stage: TevStage,
        op: TevOp,
        bias: TevBias,
        scale: TevScale,
        clamp: bool,
        dest: TevReg,
    ) {
        let reg = &mut self.st.tev_alpha_env[stage as usize];
        set_env_op(reg, op, bias, scale, clamp, dest);
        let value = *reg;
        self.bp(value);
    }

    /// Sets the texture coordinate, texture map and rasterized color of a stage.
    #[doc(alias = "GX_SetTevOrder")]
    pub fn set_tev_order(
        &mut self,
        stage: TevStage,
        coord: Option<TexCoordId>,
        map: TevTexMap,
        color: RasColor,
    ) {
        let (tracked, map_bits, enable) = match map {
            TevTexMap::Map(map) => (map.bits(), map.bits(), 1),
            TevTexMap::Disabled(map) => (map.bits(), map.bits(), 0),
            TevTexMap::Null => (0xff, 0, 0),
        };
        let color = match color {
            RasColor::Color0 | RasColor::Alpha0 | RasColor::Color0A0 => 0,
            RasColor::Color1 | RasColor::Alpha1 | RasColor::Color1A1 => 1,
            RasColor::Zero | RasColor::Null => 7,
            RasColor::AlphaBump => 5,
            RasColor::AlphaBumpN => 6,
        };
        let i = stage as usize;
        self.st.tev_tex_map[i] = tracked;
        set(
            &mut self.st.tev_tex_coord_enable,
            coord.is_some().into(),
            i as u32,
            1,
        );

        let coord = coord.map_or(0, TexCoordId::bits);
        let reg = &mut self.st.tev_ras_order[3 + i / 2];
        set(
            reg,
            color << 7 | enable << 6 | coord << 3 | map_bits,
            half(stage, 0, 12),
            10,
        );
        let value = *reg;
        self.bp(value);
        self.st.dirty |= dirty::SU_TEX;
    }

    /// Sets how many TEV stages run, from 1 to 16.
    #[doc(alias = "GX_SetNumTevStages")]
    pub fn set_num_tev_stages(&mut self, count: u8) {
        debug_assert!((1..=16).contains(&count));
        set(
            &mut self.st.gen_mode,
            u32::from(count).wrapping_sub(1),
            10,
            4,
        );
        self.st.dirty |= dirty::GEN_MODE;
    }

    /// Discards pixels unless `(alpha comp0 ref0) op (alpha comp1 ref1)` holds.
    #[doc(alias = "GX_SetAlphaCompare")]
    pub fn set_alpha_compare(
        &mut self,
        comp0: Compare,
        ref0: u8,
        op: AlphaOp,
        comp1: Compare,
        ref1: u8,
    ) {
        self.bp(0xf300_0000
            | op.bits() << 22
            | comp1.bits() << 19
            | comp0.bits() << 16
            | u32::from(ref1) << 8
            | u32::from(ref0));
    }

    /// Selects what [`TevColorArg::Konst`] stands for in a stage.
    #[doc(alias = "GX_SetTevKColorSel")]
    pub fn set_tev_k_color_sel(&mut self, stage: TevStage, sel: KColorSel) {
        self.set_ksel(stage, sel.bits(), half(stage, 4, 14));
    }

    /// Selects what [`TevAlphaArg::Konst`] stands for in a stage.
    #[doc(alias = "GX_SetTevKAlphaSel")]
    pub fn set_tev_k_alpha_sel(&mut self, stage: TevStage, sel: KAlphaSel) {
        self.set_ksel(stage, sel.bits(), half(stage, 9, 19));
    }

    fn set_ksel(&mut self, stage: TevStage, sel: u32, shift: u32) {
        let reg = &mut self.st.tev_swap_table[stage as usize / 2];
        set(reg, sel, shift, 5);
        let value = *reg;
        self.bp(value);
    }

    /// Selects the swap tables for the rasterized color and the texture color of a stage.
    #[doc(alias = "GX_SetTevSwapMode")]
    pub fn set_tev_swap_mode(&mut self, stage: TevStage, ras: TevSwap, tex: TevSwap) {
        let reg = &mut self.st.tev_alpha_env[stage as usize];
        set(reg, tex.bits() << 2 | ras.bits(), 0, 4);
        let value = *reg;
        self.bp(value);
    }

    /// Sets which input channel each output channel of a swap table reads.
    #[doc(alias = "GX_SetTevSwapModeTable")]
    pub fn set_tev_swap_mode_table(
        &mut self,
        swap: TevSwap,
        r: Channel,
        g: Channel,
        b: Channel,
        a: Channel,
    ) {
        for (i, (low, high)) in [(r, g), (b, a)].into_iter().enumerate() {
            let reg = &mut self.st.tev_swap_table[swap as usize * 2 + i];
            set(reg, high.bits() << 2 | low.bits(), 0, 4);
            let value = *reg;
            self.bp(value);
        }
    }
}
