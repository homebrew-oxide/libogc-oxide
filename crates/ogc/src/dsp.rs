// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Digital signal processor.

use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

use crate::time;

// SAFETY: this module only names registers without access to memory.
#[allow(unsafe_code)]
const DSP: Block = unsafe { Block::new(mem::IO_DSP) };
const TO_DSP_HIGH: Reg<u16> = DSP.half(0x00);
const FROM_DSP_HIGH: Reg<u16> = DSP.half(0x04);
const FROM_DSP_LOW: Reg<u16> = DSP.half(0x06);
const CONTROL: Reg<u16> = DSP.half(0x0a);
const AUDIO_DMA_LENGTH: Reg<u16> = DSP.half(0x36);

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Control: u16 {
        #[doc(alias = "DSPCR_RES")]
        const RESET = 0x0001;
        #[doc(alias = "DSPCR_PIINT")]
        const INTERRUPT_DSP = 0x0002;
        #[doc(alias = "DSPCR_HALT")]
        const HALT = 0x0004;
        #[doc(alias = "DSPCR_AIINT")]
        const AUDIO = 0x0008;
        #[doc(alias = "DSPCR_AIINTMSK")]
        const AUDIO_ENABLE = 0x0010;
        #[doc(alias = "DSPCR_ARINT")]
        const ARAM = 0x0020;
        #[doc(alias = "DSPCR_ARINTMSK")]
        const ARAM_ENABLE = 0x0040;
        #[doc(alias = "DSPCR_DSPINT")]
        const DSP = 0x0080;
        #[doc(alias = "DSPCR_DSPINTMSK")]
        const DSP_ENABLE = 0x0100;
        #[doc(alias = "DSPCR_DSPDMA")]
        const DMA_BUSY = 0x0200;
        const BOOTING = 0x0400;
        #[doc(alias = "DSPCR_DSPRESET")]
        const BOOT_FROM_ROM = 0x0800;
        const _ = !0;
    }
}

/// Stops the processor and all its transfers.
#[doc(alias = "__dsp_shutdown")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn shut_down() {
    let control = || Control::from_bits_retain(CONTROL.read());
    CONTROL.write((Control::BOOT_FROM_ROM | Control::HALT).bits());
    AUDIO_DMA_LENGTH.modify(|v| v & !0x8000);
    while control().intersects(Control::BOOTING | Control::DMA_BUSY) {}
    let stopped =
        Control::BOOT_FROM_ROM | Control::DSP | Control::ARAM | Control::AUDIO | Control::HALT;
    CONTROL.write(stopped.bits());
    TO_DSP_HIGH.write(0);
    while FROM_DSP_HIGH.read() & 0x8000 != 0 {
        FROM_DSP_LOW.read();
    }
    let start = time::tick();
    while time::tick().wrapping_sub(start) < 44 {}
    CONTROL.modify(|v| v | Control::RESET.bits());
    while control().contains(Control::RESET) {}
}
