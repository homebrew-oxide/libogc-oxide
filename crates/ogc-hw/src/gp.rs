// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Registers of the graphics processor.

use ogc_gx::{CpReg, GpRegs, MiReg, PeReg, PiReg, PixelRegs};

use crate::mem;
use crate::mmio::{Block, Reg};
use crate::spr::{self, num};

// SAFETY: writes go through `GpRegisters`, whose constructor carries the contract.
const CP: Block = unsafe { Block::new(mem::IO_CP) };
// SAFETY: the pixel engine only accesses the embedded framebuffer.
const PE: Block = unsafe { Block::new(mem::IO_PE) };
// SAFETY: see `CP`.
const PI: Block = unsafe { Block::new(mem::IO_PI) };
// SAFETY: this module only reads counters.
const MI: Block = unsafe { Block::new(mem::IO_MI) };

/// Size of the window to the embedded framebuffer, which holds colors and depth.
const EFB_WINDOW: u32 = 0x0100_0000;

fn efb(offset: u32) -> Reg<u32> {
    // SAFETY: the address is inside of the window.
    unsafe { Reg::new(mem::EFB + ((offset % EFB_WINDOW) & !3)) }
}

/// The pixel engine and the embedded framebuffer.
#[doc(alias = "GX_PokeARGB")]
#[derive(Debug, Default)]
pub struct PixelRegisters(());

impl PixelRegs for PixelRegisters {
    fn pe(&self, reg: PeReg) -> u16 {
        PE.half(reg.offset() as u32).read()
    }

    fn set_pe(&mut self, reg: PeReg, value: u16) {
        PE.half(reg.offset() as u32).write(value);
    }

    fn efb(&self, offset: u32) -> u32 {
        efb(offset).read()
    }

    fn set_efb(&mut self, offset: u32, value: u32) {
        efb(offset).write(value);
    }
}

/// All registers of the graphics processor, with the addresses of its FIFO.
#[derive(Debug)]
pub struct GpRegisters(PixelRegisters);

impl GpRegisters {
    /// Creates the handle.
    ///
    /// # Safety
    ///
    /// The processor writes commands to the FIFO that the registers name, and the
    /// graphics processor runs them. Addresses must belong to memory that is set
    /// aside for this.
    pub const unsafe fn new() -> Self {
        Self(PixelRegisters(()))
    }
}

impl PixelRegs for GpRegisters {
    fn pe(&self, reg: PeReg) -> u16 {
        self.0.pe(reg)
    }

    fn set_pe(&mut self, reg: PeReg, value: u16) {
        self.0.set_pe(reg, value);
    }

    fn efb(&self, offset: u32) -> u32 {
        self.0.efb(offset)
    }

    fn set_efb(&mut self, offset: u32, value: u32) {
        self.0.set_efb(offset, value);
    }
}

impl GpRegs for GpRegisters {
    fn cp(&self, reg: CpReg) -> u16 {
        CP.half(reg.offset() as u32).read()
    }

    fn set_cp(&mut self, reg: CpReg, value: u16) {
        CP.half(reg.offset() as u32).write(value);
    }

    fn pi(&self, reg: PiReg) -> u32 {
        PI.word(reg.offset() as u32).read()
    }

    fn set_pi(&mut self, reg: PiReg, value: u32) {
        PI.word(reg.offset() as u32).write(value);
    }

    fn mi(&self, reg: MiReg) -> u16 {
        MI.half(reg.offset() as u32).read()
    }

    fn sync(&mut self) {
        spr::sync();
    }

    fn delay(&mut self, ticks: u32) {
        let start = spr::time_base_low();
        while spr::time_base_low().wrapping_sub(start) < ticks {}
    }

    #[doc(alias = "__GX_ResetWriteGatherPipe")]
    fn reset_write_gather_pipe(&mut self) {
        while spr::read::<{ num::WPAR }>() & 1 != 0 {}
        // SAFETY: the pipe only claims the address of the FIFO port, which no
        // memory is mapped to.
        unsafe { spr::write::<{ num::WPAR }>(mem::WGPIPE) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_sit_at_their_offsets() {
        // SAFETY: there is no graphics processor on the host.
        let mut regs = unsafe { GpRegisters::new() };
        regs.set_cp(CpReg::ReadPtrHi, 0x1234);
        regs.set_pe(PeReg::Token, 0x5678);
        regs.set_pi(PiReg::FifoWritePtr, 0x0123_4560);
        assert_eq!(CP.half(0x3a).read(), 0x1234);
        assert_eq!(PE.half(0x0e).read(), 0x5678);
        assert_eq!(PI.word(0x14).read(), 0x0123_4560);
        assert_eq!(regs.draw_sync(), 0x5678);
    }
}
