// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::{field, set};
use crate::enums::*;
use crate::pixel::set_blend;
use crate::{Color, GpEvents, VCacheCounters, XfRasCounters};

macro_rules! registers {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $offset:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum $name {
            $($(#[$vmeta])* $variant = $offset,)+
        }

        impl $name {
            /// Offset from the start of the block in bytes.
            pub const fn offset(self) -> usize {
                self as usize
            }
        }
    };
}

registers! {
    /// Registers of the command processor, 16 bits each, at physical address 0x0C000000.
    CpReg {
        Status = 0x00,
        Control = 0x02,
        Clear = 0x04,
        PerfSelect = 0x06,
        FifoBaseLo = 0x20,
        FifoBaseHi = 0x22,
        FifoEndLo = 0x24,
        FifoEndHi = 0x26,
        HighWatermarkLo = 0x28,
        HighWatermarkHi = 0x2a,
        LowWatermarkLo = 0x2c,
        LowWatermarkHi = 0x2e,
        DistanceLo = 0x30,
        DistanceHi = 0x32,
        WritePtrLo = 0x34,
        WritePtrHi = 0x36,
        ReadPtrLo = 0x38,
        ReadPtrHi = 0x3a,
        BreakPtLo = 0x3c,
        BreakPtHi = 0x3e,
        Counter0Lo = 0x40,
        Counter0Hi = 0x42,
        Counter1Lo = 0x44,
        Counter1Hi = 0x46,
        Counter2Lo = 0x48,
        Counter2Hi = 0x4a,
        Counter3Lo = 0x4c,
        Counter3Hi = 0x4e,
        VCacheCheckLo = 0x50,
        VCacheCheckHi = 0x52,
        VCacheMissLo = 0x54,
        VCacheMissHi = 0x56,
        VCacheStallLo = 0x58,
        VCacheStallHi = 0x5a,
        ClocksPerVertexX = 0x60,
        ClocksPerVertexY = 0x62,
        ClocksPerVertexOut = 0x64,
    }
}

/// Low and high half of a 32 bit value.
pub(crate) type CpPair = (CpReg, CpReg);

impl CpReg {
    pub(crate) const FIFO_BASE: CpPair = (Self::FifoBaseLo, Self::FifoBaseHi);
    pub(crate) const FIFO_END: CpPair = (Self::FifoEndLo, Self::FifoEndHi);
    pub(crate) const HIGH_WATERMARK: CpPair = (Self::HighWatermarkLo, Self::HighWatermarkHi);
    pub(crate) const LOW_WATERMARK: CpPair = (Self::LowWatermarkLo, Self::LowWatermarkHi);
    pub(crate) const DISTANCE: CpPair = (Self::DistanceLo, Self::DistanceHi);
    pub(crate) const WRITE_PTR: CpPair = (Self::WritePtrLo, Self::WritePtrHi);
    pub(crate) const READ_PTR: CpPair = (Self::ReadPtrLo, Self::ReadPtrHi);
    pub(crate) const BREAK_PT: CpPair = (Self::BreakPtLo, Self::BreakPtHi);
    pub(crate) const COUNTER0: CpPair = (Self::Counter0Lo, Self::Counter0Hi);
    pub(crate) const COUNTER1: CpPair = (Self::Counter1Lo, Self::Counter1Hi);
    pub(crate) const COUNTER2: CpPair = (Self::Counter2Lo, Self::Counter2Hi);
    pub(crate) const COUNTER3: CpPair = (Self::Counter3Lo, Self::Counter3Hi);
    pub(crate) const VCACHE_CHECK: CpPair = (Self::VCacheCheckLo, Self::VCacheCheckHi);
    pub(crate) const VCACHE_MISS: CpPair = (Self::VCacheMissLo, Self::VCacheMissHi);
    pub(crate) const VCACHE_STALL: CpPair = (Self::VCacheStallLo, Self::VCacheStallHi);
}

registers! {
    /// Registers of the pixel engine, 16 bits each, at physical address 0x0C001000.
    PeReg {
        ZMode = 0x00,
        ColorMode = 0x02,
        DstAlpha = 0x04,
        AlphaMode = 0x06,
        AlphaRead = 0x08,
        Interrupt = 0x0a,
        Token = 0x0e,
        BoxLeft = 0x10,
        BoxRight = 0x12,
        BoxTop = 0x14,
        BoxBottom = 0x16,
    }
}

registers! {
    /// Registers of the processor interface that belong to the FIFO, 32 bits each, at physical
    /// address 0x0C003000.
    PiReg {
        FifoBase = 0x0c,
        FifoEnd = 0x10,
        FifoWritePtr = 0x14,
        GpReset = 0x18,
    }
}

registers! {
    /// Memory interface counters of the pixel engine, 16 bits each, at physical address
    /// 0x0C004000. Only the Wii needs them.
    MiReg {
        PixelEngineHi = 0x4e,
        PixelEngineLo = 0x50,
    }
}

/// State of the command processor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpStatus {
    /// The FIFO is fuller than the high watermark.
    pub over_high: bool,
    /// The FIFO is emptier than the low watermark.
    pub under_low: bool,
    /// Nothing is being read.
    pub read_idle: bool,
    /// All commands are done.
    pub command_idle: bool,
    /// The read pointer reached the breakpoint.
    pub breakpoint: bool,
}

/// A rectangle that covers all pixels drawn since [`Gx::clear_bounding_box`].
///
/// [`Gx::clear_bounding_box`]: crate::Gx::clear_bounding_box
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoundingBox {
    pub top: u16,
    pub bottom: u16,
    pub left: u16,
    pub right: u16,
}

/// Address of a pixel for processor access, relative to 0x08000000.
const fn efb_offset(x: u16, y: u16) -> u32 {
    field(y as u32, 12, 10) | field(x as u32, 2, 10)
}

const EFB_Z: u32 = 0x40_0000;

/// Access to the pixel engine and the embedded framebuffer, which can't reach main memory.
///
/// Implement the methods without a body for the hardware. The others build on them.
pub trait PixelRegs {
    fn pe(&self, reg: PeReg) -> u16;
    fn set_pe(&mut self, reg: PeReg, value: u16);
    /// Reads the embedded framebuffer, `offset` is relative to physical address 0x08000000.
    fn efb(&self, offset: u32) -> u32;
    /// Writes the embedded framebuffer, `offset` is relative to physical address 0x08000000.
    fn set_efb(&mut self, offset: u32, value: u32);

    /// Returns the last token that the graphics processor reached.
    #[doc(alias = "GX_GetDrawSync")]
    fn draw_sync(&self) -> u16 {
        self.pe(PeReg::Token)
    }

    #[doc(alias = "GX_ReadBoundingBox")]
    fn bounding_box(&self) -> BoundingBox {
        BoundingBox {
            top: self.pe(PeReg::BoxTop),
            bottom: self.pe(PeReg::BoxBottom),
            left: self.pe(PeReg::BoxLeft),
            right: self.pe(PeReg::BoxRight),
        }
    }

    /// Sets the alpha test for pixels that the processor writes.
    #[doc(alias = "GX_PokeAlphaMode")]
    fn poke_alpha_mode(&mut self, func: Compare, threshold: u8) {
        self.set_pe(
            PeReg::AlphaMode,
            (func.bits() << 8) as u16 | u16::from(threshold),
        );
    }

    /// Sets the alpha that the processor reads when the framebuffer has none.
    #[doc(alias = "GX_PokeAlphaRead")]
    fn poke_alpha_read(&mut self, mode: AlphaRead) {
        self.set_pe(PeReg::AlphaRead, mode.bits() as u16 | 0x4);
    }

    #[doc(alias = "GX_PokeDstAlpha")]
    fn poke_dst_alpha(&mut self, alpha: Option<u8>) {
        let enable = u16::from(alpha.is_some());
        self.set_pe(PeReg::DstAlpha, enable << 8 | u16::from(alpha.unwrap_or(0)));
    }

    #[doc(alias = "GX_PokeAlphaUpdate")]
    fn poke_alpha_update(&mut self, enable: bool) {
        set_color_mode(self, |mode| set(mode, enable.into(), 4, 1));
    }

    #[doc(alias = "GX_PokeColorUpdate")]
    fn poke_color_update(&mut self, enable: bool) {
        set_color_mode(self, |mode| set(mode, enable.into(), 3, 1));
    }

    #[doc(alias = "GX_PokeDither")]
    fn poke_dither(&mut self, enable: bool) {
        set_color_mode(self, |mode| set(mode, enable.into(), 2, 1));
    }

    #[doc(alias = "GX_PokeBlendMode")]
    fn poke_blend_mode(&mut self, mode: BlendMode, src: SrcFactor, dst: DstFactor, op: LogicOp) {
        set_color_mode(self, |reg| set_blend(reg, mode, src, dst, op));
    }

    #[doc(alias = "GX_PokeZMode")]
    fn poke_z_mode(&mut self, enable: bool, func: Compare, update: bool) {
        let value = u32::from(update) << 4 | func.bits() << 1 | u32::from(enable);
        self.set_pe(PeReg::ZMode, value as u16);
    }

    #[doc(alias = "GX_PokeARGB")]
    fn poke_argb(&mut self, x: u16, y: u16, color: Color) {
        self.set_efb(efb_offset(x, y), color.to_rgba().rotate_right(8));
    }

    #[doc(alias = "GX_PeekARGB")]
    fn peek_argb(&self, x: u16, y: u16) -> Color {
        let [a, r, g, b] = self.efb(efb_offset(x, y)).to_be_bytes();
        Color { r, g, b, a }
    }

    #[doc(alias = "GX_PokeZ")]
    fn poke_z(&mut self, x: u16, y: u16, z: u32) {
        self.set_efb(EFB_Z | efb_offset(x, y), z);
    }

    #[doc(alias = "GX_PeekZ")]
    fn peek_z(&self, x: u16, y: u16) -> u32 {
        self.efb(EFB_Z | efb_offset(x, y))
    }
}

/// Access to the memory mapped registers of the graphics processor.
///
/// Implement the methods without a body for the hardware. The others build on them.
///
/// The registers hold the addresses of the FIFO, so an implementation for real hardware needs an
/// `unsafe` constructor.
pub trait GpRegs: PixelRegs {
    fn cp(&self, reg: CpReg) -> u16;
    fn set_cp(&mut self, reg: CpReg, value: u16);
    fn pi(&self, reg: PiReg) -> u32;
    fn set_pi(&mut self, reg: PiReg, value: u32);
    fn mi(&self, reg: MiReg) -> u16;

    /// Waits until all register writes are done (`sync`).
    fn sync(&mut self);
    /// Waits for a number of time base ticks.
    fn delay(&mut self, ticks: u32);
    /// Waits until the write gather pipe is empty and points it at the FIFO again.
    fn reset_write_gather_pipe(&mut self);

    /// Reads a 32 bit value from its low and high half.
    fn cp32(&self, (lo, hi): (CpReg, CpReg)) -> u32 {
        u32::from(self.cp(hi)) << 16 | u32::from(self.cp(lo))
    }

    /// Writes a 32 bit value to its low and high half.
    fn set_cp32(&mut self, (lo, hi): (CpReg, CpReg), value: u32) {
        self.set_cp(lo, value as u16);
        self.set_cp(hi, (value >> 16) as u16);
    }

    #[doc(alias = "GX_GetGPStatus")]
    fn gp_status(&self) -> GpStatus {
        let status = self.cp(CpReg::Status);
        GpStatus {
            over_high: status & 0x01 != 0,
            under_low: status & 0x02 != 0,
            read_idle: status & 0x04 != 0,
            command_idle: status & 0x08 != 0,
            breakpoint: status & 0x10 != 0,
        }
    }

    /// Clears the performance counters.
    #[doc(alias = "GX_ClearGPMetric")]
    fn clear_gp_metric(&mut self) {
        self.set_cp(CpReg::Clear, 4);
    }

    #[doc(alias = "GX_ReadXfRasMetric")]
    fn xf_ras_metric(&self) -> XfRasCounters {
        XfRasCounters {
            ras_busy: self.cp32(CpReg::COUNTER0),
            clocks: self.cp32(CpReg::COUNTER1),
            xf_wait_in: self.cp32(CpReg::COUNTER2),
            xf_wait_out: self.cp32(CpReg::COUNTER3),
        }
    }

    #[doc(alias = "GX_ReadVCacheMetric")]
    fn vcache_metric(&self) -> VCacheCounters {
        VCacheCounters {
            check: self.cp32(CpReg::VCACHE_CHECK),
            miss: self.cp32(CpReg::VCACHE_MISS),
            stall: self.cp32(CpReg::VCACHE_STALL),
        }
    }

    /// Handles the pixel engine's token interrupt.
    fn handle_token_interrupt(&mut self, events: &mut impl GpEvents)
    where
        Self: Sized,
    {
        events.draw_sync(self.draw_sync());
        self.set_pe(PeReg::Interrupt, self.pe(PeReg::Interrupt) | 0x04);
    }

    /// Handles the pixel engine's finish interrupt.
    fn handle_finish_interrupt(&mut self, events: &mut impl GpEvents)
    where
        Self: Sized,
    {
        self.set_pe(PeReg::Interrupt, self.pe(PeReg::Interrupt) | 0x08);
        events.draw_done();
    }
}

fn set_color_mode<R: PixelRegs + ?Sized>(regs: &mut R, change: impl FnOnce(&mut u32)) {
    let mut mode = regs.pe(PeReg::ColorMode).into();
    change(&mut mode);
    regs.set_pe(PeReg::ColorMode, mode as u16);
}
