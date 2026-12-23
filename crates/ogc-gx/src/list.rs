// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::fmt;

use crate::vertex::OpenPrimitive;
use crate::{FifoSink, Gx, PhysAddr};

/// The sink that a display list is recorded with.
pub struct DisplayListSink<'a> {
    buf: &'a mut [u8],
    /// Counts on when the buffer is full, to tell the size that is needed.
    len: usize,
}

impl DisplayListSink<'_> {
    fn write<const N: usize>(&mut self, bytes: [u8; N]) {
        if let Some(dest) = self.buf.get_mut(self.len..self.len + N) {
            dest.copy_from_slice(&bytes);
        }
        self.len += N;
    }
}

impl FifoSink for DisplayListSink<'_> {
    fn u8(&mut self, v: u8) {
        self.write([v]);
    }

    fn u16(&mut self, v: u16) {
        self.write(v.to_be_bytes());
    }

    fn u32(&mut self, v: u32) {
        self.write(v.to_be_bytes());
    }

    fn f32(&mut self, v: f32) {
        self.write(v.to_be_bytes());
    }
}

/// Recorded commands. The length is a multiple of 32 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayList<'a>(&'a [u8]);

impl<'a> DisplayList<'a> {
    pub const fn as_bytes(self) -> &'a [u8] {
        self.0
    }
}

/// The buffer was too small for the display list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayListOverflow {
    /// The number of bytes that the list needs.
    pub needed: usize,
}

impl fmt::Display for DisplayListOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the display list needs {} bytes", self.needed)
    }
}

impl core::error::Error for DisplayListOverflow {}

impl<F: FifoSink> Gx<F> {
    /// Records the commands of a closure into `buf` instead of sending them.
    ///
    /// The state from before the recording comes back afterwards, unless that is turned off with
    /// [`Misc::DisplayListSaveContext`](crate::Misc::DisplayListSaveContext).
    ///
    /// To call the list, `buf` has to be aligned to 32 bytes and be written back from the data
    /// cache.
    #[doc(alias = "GX_BeginDispList", alias = "GX_EndDispList")]
    pub fn record<'a>(
        &mut self,
        buf: &'a mut [u8],
        commands: impl FnOnce(&mut Gx<DisplayListSink<'a>>),
    ) -> Result<DisplayList<'a>, DisplayListOverflow> {
        self.flush();
        let mut list = Gx {
            fifo: DisplayListSink { buf, len: 0 },
            st: self.st.clone(),
            prim: OpenPrimitive::default(),
        };
        commands(&mut list);
        list.send_dirty();
        list.finish_primitive();
        if self.st.save_dl_context {
            self.st.placement = list.st.placement;
        } else {
            self.st = list.st;
        }

        let DisplayListSink { buf, len } = list.fifo;
        let needed = len.next_multiple_of(32);
        if needed > buf.len() {
            return Err(DisplayListOverflow { needed });
        }
        buf[len..needed].fill(0);
        Ok(DisplayList(&buf[..needed]))
    }

    /// Runs a display list of `len` bytes. Lists can't call other lists.
    ///
    /// The context doesn't see what the list changes. Set registers again that later commands
    /// rely on, the vertex descriptor and formats above all.
    ///
    /// # Panics
    ///
    /// Panics if the address or the length isn't a multiple of 32.
    ///
    /// # Safety
    ///
    /// The memory has to hold a display list from [`record`](Self::record), written back from the
    /// data cache, and must not change until the graphics processor has run it. The targets of
    /// copies in the list have to be valid then, too. If the list changes the vertex descriptor or
    /// the vertex formats, both have to be set again before the next primitive.
    #[doc(alias = "GX_CallDispList")]
    #[allow(unsafe_code)]
    pub unsafe fn call_display_list(&mut self, list: PhysAddr, len: u32) {
        assert!(
            list.is_aligned() && len.is_multiple_of(32),
            "unaligned display list"
        );
        self.send_dirty();
        self.command(0x40);
        self.fifo.u32(list.get());
        self.fifo.u32(len);
    }
}
