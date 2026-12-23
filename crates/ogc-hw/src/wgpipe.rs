// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Write gather pipe, the path from the processor to the graphics FIFO.

use ogc_gx::FifoSink;

use crate::mem::WGPIPE;
use crate::mmio::Value;
use crate::spr::{self, Hid2, num};

/// Collects writes of any width into 32-byte bursts for the graphics FIFO.
///
/// Writing is safe because [`WriteGatherPipe::new`] carries the contract.
#[derive(Debug)]
pub struct WriteGatherPipe(());

impl WriteGatherPipe {
    /// Size of one burst. The pipe holds back data until it has this much.
    pub const BURST: usize = 32;

    /// Creates the handle. The pipe itself is off until [`enable`](Self::enable).
    ///
    /// # Safety
    ///
    /// The graphics processor executes what goes through the pipe, and some
    /// commands copy pixels to main memory. Whoever holds the handle must only
    /// send copy commands that target memory set aside for them, and only one
    /// handle may be in use, since interleaved commands decode as garbage.
    pub const unsafe fn new() -> Self {
        Self(())
    }

    /// Points the pipe at the graphics FIFO and turns it on.
    pub fn enable(&mut self) {
        // SAFETY: the pipe only claims the address of the FIFO port, which no
        // memory is mapped to.
        unsafe {
            spr::write::<{ num::WPAR }>(WGPIPE);
            spr::set_hid2(spr::hid2() | Hid2::WPE);
        }
    }

    /// Turns the pipe off. Data that does not fill a burst is lost.
    pub fn disable(&mut self) {
        // SAFETY: writes to the port are ignored from here on.
        unsafe { spr::set_hid2(spr::hid2() & !Hid2::WPE) };
    }

    /// Whether the pipe still holds data that did not reach the FIFO.
    pub fn is_pending(&self) -> bool {
        spr::read::<{ num::WPAR }>() & 1 != 0
    }

    /// Pushes out a partly filled burst by padding with zero bytes, which the
    /// graphics processor treats as no operation.
    pub fn flush(&mut self) {
        for _ in 0..Self::BURST / 4 {
            self.u32(0);
        }
    }
}

impl FifoSink for WriteGatherPipe {
    #[inline(always)]
    fn u8(&mut self, value: u8) {
        // SAFETY: `new` covers what the graphics processor does with the data.
        unsafe { u8::store(WGPIPE, value) }
    }

    #[inline(always)]
    fn u16(&mut self, value: u16) {
        // SAFETY: `new` covers what the graphics processor does with the data.
        unsafe { u16::store(WGPIPE, value) }
    }

    #[inline(always)]
    fn u32(&mut self, value: u32) {
        // SAFETY: `new` covers what the graphics processor does with the data.
        unsafe { u32::store(WGPIPE, value) }
    }

    #[inline(always)]
    fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }

    #[inline(always)]
    fn sync(&mut self) {
        spr::sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_land_on_the_port() {
        // SAFETY: there is no graphics processor on the host.
        let mut pipe = unsafe { WriteGatherPipe::new() };
        pipe.enable();
        assert_eq!(spr::read::<{ num::WPAR }>(), WGPIPE);
        assert!(!pipe.is_pending());
        pipe.f32(1.0);
        // SAFETY: the simulated port can be read back.
        assert_eq!(unsafe { u32::load(WGPIPE) }, 0x3f80_0000);
        pipe.u8(7);
        // SAFETY: as above.
        assert_eq!(unsafe { u32::load(WGPIPE) }, 0x0780_0000);
    }
}
