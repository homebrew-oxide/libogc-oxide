// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::set;
use crate::enums::*;
use crate::{CpReg, DrawDoneSignal, FifoSink, GpRegs, Gx};

/// Counters of the vertex cache, see [`GpRegs::vcache_metric`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VCacheCounters {
    pub check: u32,
    pub miss: u32,
    pub stall: u32,
}

/// Counters of the transform unit and the rasterizer, see [`GpRegs::xf_ras_metric`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XfRasCounters {
    pub xf_wait_in: u32,
    pub xf_wait_out: u32,
    pub ras_busy: u32,
    pub clocks: u32,
}

/// The place that a counter gets selected in.
#[derive(Clone, Copy)]
enum Select {
    Bp(u32),
    Xf(u32),
    CpCommand(u32),
    CpReg(u16),
    None,
}

const fn select0(metric: Perf0) -> Select {
    use Perf0::*;
    use Select::{Bp, Xf};
    match metric {
        Vertices => Xf(0x14a),
        ClipVtx => Xf(0x16b),
        ClipClks => Xf(0x084),
        XfWaitIn => Xf(0x0c6),
        XfWaitOut => Xf(0x210),
        XfXfrmClks => Xf(0x252),
        XfLitClks => Xf(0x231),
        XfBotClks => Xf(0x1ad),
        XfRegldClks => Xf(0x1ce),
        XfRegrdClks => Xf(0x021),
        ClipRatio => Xf(0x153),
        Clocks => Xf(0x273),
        Triangles => Bp(0x2300_ae7f),
        TrianglesCulled => Bp(0x2300_8e7f),
        TrianglesPassed => Bp(0x2300_9e7f),
        TrianglesScissored => Bp(0x2300_1e7f),
        Triangles0tex => Bp(0x2300_ac3f),
        Triangles1tex => Bp(0x2300_ac7f),
        Triangles2tex => Bp(0x2300_acbf),
        Triangles3tex => Bp(0x2300_acff),
        Triangles4tex => Bp(0x2300_ad3f),
        Triangles5tex => Bp(0x2300_ad7f),
        Triangles6tex => Bp(0x2300_adbf),
        Triangles7tex => Bp(0x2300_adff),
        Triangles8tex => Bp(0x2300_ae3f),
        Triangles0clr => Bp(0x2300_a27f),
        Triangles1clr => Bp(0x2300_a67f),
        Triangles2clr => Bp(0x2300_aa7f),
        Quad0cvg => Bp(0x2402_c0c6),
        QuadNon0cvg => Bp(0x2402_c16b),
        Quad1cvg => Bp(0x2402_c0e7),
        Quad2cvg => Bp(0x2402_c108),
        Quad3cvg => Bp(0x2402_c129),
        Quad4cvg => Bp(0x2402_c14a),
        AvgQuadCnt => Bp(0x2402_c1ad),
        None => Select::None,
    }
}

const fn select1(metric: Perf1) -> Select {
    use Perf1::*;
    use Select::{Bp, CpCommand, CpReg};
    match metric {
        Texels => Bp(0x6700_0084),
        TxIdle => Bp(0x6700_0063),
        TxRegs => Bp(0x6700_0129),
        TxMemstall => Bp(0x6700_0252),
        TcCheck12 => Bp(0x6700_0021),
        TcCheck34 => Bp(0x6700_014b),
        TcCheck56 => Bp(0x6700_018d),
        TcCheck78 => Bp(0x6700_01cf),
        TcMiss => Bp(0x6700_0211),
        Clocks => Bp(0x6700_0042),
        VcElemqFull => CpCommand(2),
        VcMissqFull => CpCommand(3),
        VcMemreqFull => CpCommand(4),
        VcStatus7 => CpCommand(5),
        VcMissrepFull => CpCommand(6),
        VcStreambufLow => CpCommand(7),
        Vertices => CpCommand(8),
        VcAllStalls => CpCommand(9),
        FifoReq => CpReg(2),
        CallReq => CpReg(3),
        VcMissReq => CpReg(4),
        CpAllReq => CpReg(5),
        None => Select::None,
    }
}

impl<F: FifoSink> Gx<F> {
    /// Selects what the two performance counters count.
    #[doc(alias = "GX_SetGPMetric")]
    pub fn set_gp_metric(&mut self, regs: &mut impl GpRegs, perf0: Perf0, perf1: Perf1) {
        // Turns the previous selection off, it may be in another unit.
        for previous in [select0(self.st.perf0), select1(self.st.perf1)] {
            self.select(
                regs,
                match previous {
                    Select::Bp(value) => Select::Bp(value & 0xff00_0000),
                    Select::Xf(_) => Select::Xf(0),
                    Select::CpCommand(_) => Select::CpCommand(0),
                    Select::CpReg(_) => Select::CpReg(0),
                    Select::None => Select::None,
                },
            );
        }
        self.st.perf0 = perf0;
        self.st.perf1 = perf1;
        self.select(regs, select0(perf0));
        self.select(regs, select1(perf1));
    }

    fn select(&mut self, regs: &mut impl GpRegs, select: Select) {
        match select {
            Select::Bp(value) => self.bp(value),
            Select::Xf(value) => self.xf(0x1006, value),
            Select::CpCommand(value) => {
                set(&mut self.st.cp_perf_mode, value, 4, 4);
                self.cp(0x20, self.st.cp_perf_mode);
            }
            Select::CpReg(value) => regs.set_cp(CpReg::PerfSelect, value),
            Select::None => {}
        }
    }

    /// Reads the first performance counter.
    ///
    /// [`Perf0::ClipRatio`] gives a ratio in thousandths.
    #[doc(alias = "GX_ReadGPMetric")]
    pub fn gp_metric(&self, regs: &impl GpRegs) -> u32 {
        let count = regs.cp32(CpReg::COUNTER0);
        match self.st.perf0 {
            Perf0::None => 0,
            Perf0::ClipRatio => {
                let clipped = regs.cp32(CpReg::COUNTER1);
                clipped.wrapping_mul(1000).checked_div(count).unwrap_or(0)
            }
            _ => count,
        }
    }

    /// Selects the counters for [`GpRegs::xf_ras_metric`].
    #[doc(alias = "GX_InitXfRasMetric")]
    pub fn init_xf_ras_metric(&mut self) {
        self.bp(0x2402_c022);
        self.xf(0x1006, 0x31000);
    }

    #[doc(alias = "GX_ClearVCacheMetric")]
    pub fn clear_vcache_metric(&mut self) {
        self.cp(0, 0);
    }

    /// Waits for the graphics processor and reads how many clocks a vertex takes.
    #[doc(alias = "GX_ReadClksPerVtx")]
    pub fn read_clks_per_vtx(
        &mut self,
        regs: &mut impl GpRegs,
        signal: &mut impl DrawDoneSignal,
    ) -> u32 {
        self.draw_done(signal);
        regs.set_cp(CpReg::ClocksPerVertexY, 0x1007);
        regs.set_cp(CpReg::ClocksPerVertexX, 0x1007);
        u32::from(regs.cp(CpReg::ClocksPerVertexOut) >> 8)
    }
}
