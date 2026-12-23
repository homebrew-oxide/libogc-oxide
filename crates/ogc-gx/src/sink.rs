// SPDX-License-Identifier: Zlib

use alloc::vec::Vec;

/// Receives the command stream of the graphics processor.
///
/// All values are big endian. The write gather pipe of the console implements this, and so does
/// `Vec<u8>`.
///
/// The graphics processor can write to main memory when it runs a command stream. An
/// implementation that feeds real hardware therefore needs an `unsafe` constructor that makes the
/// caller promise to send valid commands only. [`Gx`](crate::Gx) keeps that promise.
#[doc(alias = "WGPipe", alias = "_wgpipe")]
pub trait FifoSink {
    fn u8(&mut self, v: u8);
    fn u16(&mut self, v: u16);
    fn u32(&mut self, v: u32);
    fn f32(&mut self, v: f32);

    /// Waits until everything has left the processor. Runs at the end of
    /// [`Gx::flush`](crate::Gx::flush).
    fn sync(&mut self) {}
}

impl FifoSink for Vec<u8> {
    fn u8(&mut self, v: u8) {
        self.push(v);
    }

    fn u16(&mut self, v: u16) {
        self.extend(v.to_be_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.extend(v.to_be_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.extend(v.to_be_bytes());
    }
}

impl<F: FifoSink + ?Sized> FifoSink for &mut F {
    #[inline]
    fn u8(&mut self, v: u8) {
        (**self).u8(v);
    }

    #[inline]
    fn u16(&mut self, v: u16) {
        (**self).u16(v);
    }

    #[inline]
    fn u32(&mut self, v: u32) {
        (**self).u32(v);
    }

    #[inline]
    fn f32(&mut self, v: f32) {
        (**self).f32(v);
    }

    fn sync(&mut self) {
        (**self).sync();
    }
}
