// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use alloc::vec::Vec;

use crate::bits::{get, set};
use crate::enums::*;
use crate::sink::FifoSink;
use crate::texture::Placement;
use crate::vertex::{Layout, OpenPrimitive};
use crate::{Color, DrawDoneSignal, RenderMode, TevTexMap};

/// The console a context encodes for. They differ in bus clock and texture memory layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Console {
    GameCube,
    Wii,
}

/// Settings that belong to no other function, for [`Gx::set_misc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misc {
    #[doc(alias = "GX_MT_NULL")]
    None,
    /// Sends the vertex descriptor again before the next primitive.
    #[doc(
        alias = "GX_MT_XF_FLUSH",
        alias = "GX_XF_FLUSH_NONE",
        alias = "GX_XF_FLUSH_SAFE"
    )]
    XfFlush(bool),
    /// Whether [`Gx::record`] restores the state from before the display list. On by default.
    #[doc(alias = "GX_MT_DL_SAVE_CTX")]
    DisplayListSaveContext(bool),
}

/// Registers that are sent before the next primitive.
pub(crate) mod dirty {
    pub const SU_TEX: u32 = 1 << 0;
    pub const BP_MASK: u32 = 1 << 1;
    pub const GEN_MODE: u32 = 1 << 2;
    pub const VCD: u32 = 1 << 3;
    pub const VAT: u32 = 1 << 4;
    pub const AMB_COLOR0: u32 = 1 << 8;
    pub const MAT_COLOR0: u32 = 1 << 10;
    pub const CHAN_CTRL0: u32 = 1 << 12;
    pub const TEX_GEN0: u32 = 1 << 16;
    pub const NUM_CHANS: u32 = 1 << 24;
    pub const NUM_TEX_GENS: u32 = 1 << 25;
    pub const MTX_INDEX: u32 = 1 << 26;
}

/// Shadow of the write-only registers.
#[derive(Clone)]
pub(crate) struct State {
    pub console: Console,
    pub dirty: u32,
    pub save_dl_context: bool,

    pub vat_dirty: u8,
    pub mtx_idx_lo: u32,
    pub mtx_idx_hi: u32,
    pub vcd_lo: u32,
    pub vcd_hi: u32,
    pub vcd_nrms: u32,
    pub vat: [[u32; 3]; 8],
    pub layouts: [Layout; 8],
    pub layouts_valid: u8,

    pub tex_map_size: [u32; 8],
    pub tex_map_wrap: [u32; 8],
    pub tex_coord_manual: u32,
    pub su_s_size: [u32; 8],
    pub su_t_size: [u32; 8],

    pub scissor_tl: u32,
    pub scissor_br: u32,
    pub lp_width: u32,
    pub gen_mode: u32,

    pub tev_tex_map: [u32; 16],
    pub tev_color_env: [u32; 16],
    pub tev_alpha_env: [u32; 16],
    pub tev_swap_table: [u32; 8],
    pub tev_ras_order: [u32; 11],
    pub tev_tex_coord_enable: u32,
    pub ind_mask: u32,

    pub tex_gen: [u32; 8],
    pub tex_gen2: [u32; 8],

    pub disp_copy_ctrl: u32,
    pub disp_copy_dst: u32,
    pub disp_copy_tl: u32,
    pub disp_copy_wh: u32,
    pub disp_copy_y_scale: u32,
    pub tex_copy_ctrl: u32,
    pub tex_copy_dst: u32,
    pub tex_copy_tl: u32,
    pub tex_copy_wh: u32,
    pub tex_copy_format: CopyFormat,

    pub pe_z_mode: u32,
    pub pe_c_mode0: u32,
    pub pe_c_mode1: u32,
    pub pe_ctrl: u32,

    pub amb_color: [u32; 2],
    pub mat_color: [u32; 2],
    pub chan_ctrl: [u32; 4],

    pub perf0: Perf0,
    pub perf1: Perf1,
    pub cp_perf_mode: u32,

    pub placement: Placement,
    pub tlut_loaded: [u32; 20],
}

impl State {
    fn new(console: Console) -> Self {
        let ids = |first: u32, step: u32| move |i: usize| (first + step * i as u32) << 24;
        Self {
            console,
            dirty: 0,
            save_dl_context: true,
            vat_dirty: 0,
            mtx_idx_lo: 0,
            mtx_idx_hi: 0,
            vcd_lo: 0,
            vcd_hi: 0,
            vcd_nrms: 0,
            vat: [[0x4000_0000, 0x8000_0000, 0]; 8],
            layouts: [Layout::EMPTY; 8],
            layouts_valid: 0,
            tex_map_size: [0; 8],
            tex_map_wrap: [0; 8],
            tex_coord_manual: 0,
            su_s_size: core::array::from_fn(ids(0x30, 2)),
            su_t_size: core::array::from_fn(ids(0x31, 2)),
            scissor_tl: 0x20 << 24,
            scissor_br: 0x21 << 24,
            lp_width: 0x22 << 24,
            gen_mode: 0,
            tev_tex_map: [0xff; 16],
            tev_color_env: core::array::from_fn(ids(0xc0, 2)),
            tev_alpha_env: core::array::from_fn(ids(0xc1, 2)),
            tev_swap_table: core::array::from_fn(ids(0xf6, 1)),
            tev_ras_order: core::array::from_fn(ids(0x25, 1)),
            tev_tex_coord_enable: 0,
            ind_mask: 0x0f00_00ff,
            tex_gen: [0; 8],
            tex_gen2: [0; 8],
            disp_copy_ctrl: 0,
            disp_copy_dst: 0,
            disp_copy_tl: 0,
            disp_copy_wh: 0,
            disp_copy_y_scale: 256,
            tex_copy_ctrl: 0,
            tex_copy_dst: 0,
            tex_copy_tl: 0,
            tex_copy_wh: 0,
            tex_copy_format: CopyFormat::I4,
            pe_z_mode: 0x40 << 24,
            pe_c_mode0: 0x41 << 24,
            pe_c_mode1: 0x42 << 24,
            pe_ctrl: 0x43 << 24,
            amb_color: [0; 2],
            mat_color: [0; 2],
            chan_ctrl: [0; 4],
            perf0: Perf0::None,
            perf1: Perf1::None,
            cp_perf_mode: 0,
            placement: Placement::default(),
            tlut_loaded: [0; 20],
        }
    }
}

/// The graphics context.
///
/// Setters keep a shadow of the hardware registers and write commands to the sink `F`. Some
/// registers are only sent when the next primitive starts, or on [`flush`](Self::flush).
pub struct Gx<F> {
    pub(crate) fifo: F,
    pub(crate) st: State,
    pub(crate) prim: OpenPrimitive,
}

impl<F: FifoSink> Gx<F> {
    /// Creates the context and sends the default state.
    ///
    /// The FIFO has to be set up first, see [`GpFifo::new`](crate::GpFifo::new).
    #[doc(alias = "GX_Init")]
    pub fn new(fifo: F, console: Console, mode: &RenderMode) -> Self {
        let mut gx = Self {
            fifo,
            st: State::new(console),
            prim: OpenPrimitive::default(),
        };
        gx.init_registers();
        gx.init_defaults(mode);
        gx
    }

    /// Returns the sink. The context is gone after that.
    pub fn into_fifo(mut self) -> F {
        self.finish_primitive();
        self.fifo
    }

    /// Starts a command.
    pub(crate) fn command(&mut self, opcode: u8) {
        self.finish_primitive();
        self.fifo.u8(opcode);
    }

    pub(crate) fn bp(&mut self, value: u32) {
        self.command(0x61);
        self.fifo.u32(value);
    }

    pub(crate) fn cp(&mut self, reg: u8, value: u32) {
        self.command(0x08);
        self.fifo.u8(reg);
        self.fifo.u32(value);
    }

    pub(crate) fn xf(&mut self, reg: u16, value: u32) {
        self.xf_block(reg, 1);
        self.fifo.u32(value);
    }

    /// Starts a transfer of `count` words to transform memory.
    pub(crate) fn xf_block(&mut self, addr: u16, count: u32) {
        self.command(0x10);
        self.fifo.u32((count - 1) << 16 | u32::from(addr));
    }

    pub(crate) fn xf_floats(&mut self, addr: u16, values: &[f32]) {
        self.xf_block(addr, values.len() as u32);
        for &v in values {
            self.fifo.f32(v);
        }
    }

    pub(crate) fn flush_texture_state(&mut self) {
        self.bp(self.st.ind_mask);
    }

    /// Sends registers that wait for the next primitive.
    pub(crate) fn send_dirty(&mut self) {
        let dirty = core::mem::take(&mut self.st.dirty);
        if dirty == 0 {
            return;
        }
        if dirty & dirty::SU_TEX != 0 {
            self.send_su_tex_regs();
        }
        if dirty & dirty::BP_MASK != 0 {
            self.update_bp_mask();
        }
        if dirty & dirty::GEN_MODE != 0 {
            self.bp(self.st.gen_mode);
        }
        if dirty & dirty::VCD != 0 {
            self.send_vcd();
        }
        if dirty & dirty::VAT != 0 {
            self.send_vat();
        }
        for i in 0..2 {
            if dirty & dirty::AMB_COLOR0 << i != 0 {
                self.xf(0x100a + i, self.st.amb_color[usize::from(i)]);
            }
        }
        for i in 0..2 {
            if dirty & dirty::MAT_COLOR0 << i != 0 {
                self.xf(0x100c + i, self.st.mat_color[usize::from(i)]);
            }
        }
        if dirty & dirty::NUM_CHANS != 0 {
            self.xf(0x1009, get(self.st.gen_mode, 4, 3));
        }
        for i in 0..4 {
            if dirty & dirty::CHAN_CTRL0 << i != 0 {
                self.xf(0x100e + i, self.st.chan_ctrl[usize::from(i)]);
            }
        }
        if dirty & dirty::NUM_TEX_GENS != 0 {
            self.xf(0x103f, get(self.st.gen_mode, 0, 4));
        }
        for i in 0..8 {
            if dirty & dirty::TEX_GEN0 << i != 0 {
                self.xf(0x1040 + i, self.st.tex_gen[usize::from(i)]);
                self.xf(0x1050 + i, self.st.tex_gen2[usize::from(i)]);
            }
        }
        if dirty & dirty::MTX_INDEX != 0 {
            self.cp(0x30, self.st.mtx_idx_lo);
            self.xf(0x1018, self.st.mtx_idx_lo);
            self.cp(0x40, self.st.mtx_idx_hi);
            self.xf(0x1019, self.st.mtx_idx_hi);
        }
    }

    fn send_su_regs(&mut self, map: usize, coord: usize) {
        let size = self.st.tex_map_size[map];
        let wrap = self.st.tex_map_wrap[map];
        let (s, t) = (&mut self.st.su_s_size[coord], &mut self.st.su_t_size[coord]);
        set(s, get(size, 0, 10), 0, 16);
        set(t, get(size, 10, 10), 0, 16);
        // The range bias helps with repeating textures only.
        set(s, wrap, 16, 1);
        set(t, wrap >> 2, 16, 1);
        let (s, t) = (*s, *t);
        self.bp(s);
        self.bp(t);
    }

    /// Scales each texture coordinate by the size of the map it is used with.
    fn send_su_tex_regs(&mut self) {
        let automatic = |st: &State, coord: usize| st.tex_coord_manual & 1 << coord == 0;
        for i in 0..get(self.st.gen_mode, 16, 3).min(4) {
            let (map, coord) = self.st.ind_order(i);
            if automatic(&self.st, coord) {
                self.send_su_regs(map, coord);
            }
        }
        for i in 0..get(self.st.gen_mode, 10, 4) as usize + 1 {
            let map = self.st.tev_tex_map[i] & 0xff;
            let shift = if i & 1 != 0 { 15 } else { 3 };
            let coord = get(self.st.tev_ras_order[3 + i / 2], shift, 3) as usize;
            let enabled = self.st.tev_tex_coord_enable & 1 << i != 0;
            if map != 0xff && enabled && automatic(&self.st, coord) {
                self.send_su_regs(map as usize, coord);
            }
        }
    }

    /// Tells the GameCube which maps are used for indirect lookups. The Wii doesn't need it.
    fn update_bp_mask(&mut self) {
        if self.st.console == Console::Wii {
            return;
        }
        let stages = get(self.st.gen_mode, 16, 3).min(4);
        let mask = (0..stages).fold(0, |mask, i| mask | 1 << self.st.ind_order(i).0);
        if get(self.st.ind_mask, 0, 8) != mask {
            set(&mut self.st.ind_mask, mask, 0, 8);
            self.bp(self.st.ind_mask);
        }
    }

    /// Sends pending state and fills the write gather pipe so that everything reaches the FIFO.
    #[doc(alias = "GX_Flush")]
    pub fn flush(&mut self) {
        self.send_dirty();
        self.finish_primitive();
        self.nops();
        self.fifo.sync();
    }

    pub(crate) fn nops(&mut self) {
        for _ in 0..8 {
            self.fifo.u32(0);
        }
    }

    /// Writes a token that the graphics processor reports when it gets there.
    ///
    /// The token raises an interrupt, see [`GpEvents::draw_sync`](crate::GpEvents::draw_sync), and
    /// shows up in [`GpRegs::draw_sync`](crate::GpRegs::draw_sync).
    #[doc(alias = "GX_SetDrawSync")]
    pub fn set_draw_sync(&mut self, token: u16) {
        self.bp(0x4800_0000 | u32::from(token));
        self.bp(0x4700_0000 | u32::from(token));
        self.flush();
    }

    /// Asks for an interrupt once everything up to here is drawn.
    #[doc(alias = "GX_SetDrawDone")]
    pub fn set_draw_done(&mut self, signal: &mut impl DrawDoneSignal) {
        signal.arm();
        self.bp(0x4500_0002);
        self.flush();
    }

    /// Waits until everything sent so far is drawn.
    #[doc(alias = "GX_DrawDone")]
    pub fn draw_done(&mut self, signal: &mut impl DrawDoneSignal) {
        self.set_draw_done(signal);
        signal.wait();
    }

    pub(crate) fn init_rev_bits(&mut self) {
        for vat in &mut self.st.vat {
            vat[0] = 0x4000_0000;
            vat[1] = 0x8000_0000;
        }
        for i in 0..8 {
            self.cp(0x80 | i, 0x8000_0000);
        }
        self.st.layouts_valid = 0;
        self.xf(0x1000, 0x3f);
        self.xf(0x1012, 0x01);
        self.bp(0x5800_000f);
    }

    fn init_registers(&mut self) {
        let bus_clock = match self.st.console {
            Console::GameCube => 162_000_000,
            Console::Wii => 243_000_000,
        };
        // Refresh interval of texture memory, then the cycles between display copies.
        let refresh = bus_clock / 500;
        self.flush_texture_state();
        self.bp(0x6900_0000 | get(refresh, 11, 24) | 0x0400);
        self.flush_texture_state();
        self.bp(0x4600_0000 | (refresh / 4224) | 0x0200);

        self.init_rev_bits();

        self.cp(0x20, 0);
        self.xf(0x1006, 0);
        self.bp(0x2300_0000);
        self.bp(0x2400_0000);
        self.bp(0x6700_0000);

        set(&mut self.st.ind_mask, 0, 0, 8);
        self.flush_texture_state();
        self.init_tmem_config();
    }

    /// Splits texture memory into one cache per map.
    fn init_tmem_config(&mut self) {
        // Cache size fields for 32 KB by 32 KB.
        const SIZE: u32 = 0x000d_8000;
        let step = match self.st.console {
            Console::GameCube => 0x400,
            Console::Wii => 0x800,
        };
        for map in 0..8 {
            let even = step * map;
            let odd = match self.st.console {
                Console::GameCube => 0x4000 + even,
                Console::Wii if map < 4 => 0x4000 + even,
                Console::Wii => 0x4400 + step * (map - 4),
            };
            let id = map & 3 | (map & 4) << 3;
            self.bp((0x8c + id) << 24 | (SIZE + even));
            self.bp((0x90 + id) << 24 | (SIZE + odd));
        }
    }

    fn init_defaults(&mut self, mode: &RenderMode) {
        use TexCoordId::*;
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];

        self.set_copy_clear(Color::BLACK, 0x00ff_ffff);
        for (i, &coord) in TexCoordId::ALL.iter().enumerate() {
            let src = TexGenSrc::ALL[TexGenSrc::Tex0 as usize + i];
            self.set_tex_coord_gen(coord, TexGenType::Mtx2x4, src, TexMtx::Identity);
        }
        self.set_num_tex_gens(1);
        self.clear_vtx_desc();
        self.inv_vtx_cache();

        self.set_line_width(6, TexOffset::Zero);
        self.set_point_size(6, TexOffset::Zero);
        for &coord in TexCoordId::ALL {
            self.enable_tex_offsets(coord, false, false);
        }

        self.load_pos_mtx_imm(&identity, PosMtx::Mtx0);
        self.load_nrm_mtx_imm(&identity, PosMtx::Mtx0);
        self.set_current_mtx(PosMtx::Mtx0);
        self.load_tex_mtx_imm(&identity, TexMtx::Identity, MtxType::Mtx3x4);
        self.load_tex_mtx_imm(&identity, PostMtx::Identity, MtxType::Mtx3x4);

        let (width, height) = (mode.fb_width, mode.efb_height);
        self.set_viewport(0.0, 0.0, width.into(), height.into(), 0.0, 1.0);
        self.set_co_planar(false);
        self.set_cull_mode(CullMode::Back);
        self.set_clip_mode(ClipMode::Enable);
        self.set_scissor(0, 0, width.into(), height.into());
        self.set_scissor_box_offset(0, 0);

        self.set_num_chans(0);
        for chan in [ColorChannel::Color0A0, ColorChannel::Color1A1] {
            self.set_chan_ctrl(
                chan,
                false,
                ColorSrc::Register,
                ColorSrc::Vertex,
                crate::LightMask::NONE,
                DiffuseFn::None,
                AttnFn::None,
            );
            self.set_chan_amb_color(chan, Color::BLACK);
            self.set_chan_mat_color(chan, Color::WHITE);
        }

        self.invalidate_tex_all();

        let coords = [
            Coord0, Coord1, Coord2, Coord3, Coord4, Coord5, Coord6, Coord7,
        ];
        for (i, &stage) in TevStage::ALL.iter().enumerate() {
            match coords.get(i) {
                Some(&coord) => {
                    let map = TexMapId::ALL[i];
                    self.set_tev_order(stage, Some(coord), map.into(), RasColor::Color0A0);
                }
                None => self.set_tev_order(stage, None, TevTexMap::Null, RasColor::Null),
            }
        }
        self.set_num_tev_stages(1);
        self.set_tev_op(TevStage::Stage0, TevMode::Replace);
        self.set_alpha_compare(Compare::Always, 0, AlphaOp::And, Compare::Always, 0);
        self.set_z_texture(ZTexOp::Disable, TexFormat::Z8, 0);
        for &stage in TevStage::ALL {
            self.set_tev_k_color_sel(stage, KColorSel::Fourth);
            self.set_tev_k_alpha_sel(stage, KAlphaSel::One);
            self.set_tev_swap_mode(stage, TevSwap::Swap0, TevSwap::Swap0);
        }
        {
            use Channel::*;
            self.set_tev_swap_mode_table(TevSwap::Swap0, Red, Green, Blue, Alpha);
            self.set_tev_swap_mode_table(TevSwap::Swap1, Red, Red, Red, Alpha);
            self.set_tev_swap_mode_table(TevSwap::Swap2, Green, Green, Green, Alpha);
            self.set_tev_swap_mode_table(TevSwap::Swap3, Blue, Blue, Blue, Alpha);
        }
        for &stage in TevStage::ALL {
            self.set_tev_direct(stage);
        }

        self.set_num_ind_stages(0);
        for &stage in IndTexStage::ALL {
            self.set_ind_tex_coord_scale(stage, IndTexScale::Div1, IndTexScale::Div1);
        }

        self.set_fog(FogType::None, 0.0, 1.0, 0.1, 1.0, Color::BLACK);
        self.set_fog_range_adj(0, None);

        self.set_blend_mode(
            BlendMode::None,
            SrcFactor::SrcAlpha,
            DstFactor::InvSrcAlpha,
            LogicOp::Clear,
        );
        self.set_color_update(true);
        self.set_alpha_update(true);
        self.set_z_mode(true, Compare::LessEqual, true);
        self.set_z_comp_loc(true);
        self.set_dither(true);
        self.set_dst_alpha(None);
        self.set_pixel_fmt(PixelFmt::Rgb8Z24, ZFmt::Linear);
        self.set_field_mask(true, true);
        self.set_field_mode(mode.field_rendering, mode.vi_height == mode.xfb_height << 1);

        self.set_copy_clear(Color::new(64, 64, 64, 255), 0x00ff_ffff);
        self.set_disp_copy_src(0, 0, width, height);
        self.set_disp_copy_dst(width);
        self.set_disp_copy_y_scale(1.0);
        self.set_copy_clamp(CopyClamp::Both);
        self.set_copy_filter(None, None);
        self.set_disp_copy_gamma(Gamma::Gamma1_0);
        self.set_disp_copy_frame2field(CopyMode::Progressive);
        self.clear_bounding_box();
    }
}

impl Gx<Vec<u8>> {
    /// Takes the commands encoded so far.
    pub fn take_commands(&mut self) -> Vec<u8> {
        self.finish_primitive();
        core::mem::take(&mut self.fifo)
    }
}
