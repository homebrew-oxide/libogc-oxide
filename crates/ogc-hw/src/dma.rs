// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Memory that devices can access.

use core::alloc::{GlobalAlloc, Layout};
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;

use crate::cache;
use crate::heap::SharedHeap;
use crate::mem::physical_address;

/// Aligns a value to a cache line, for statics that a device accesses.
#[doc(alias = "ATTRIBUTE_ALIGN")]
#[doc(alias = "STACK_ALIGN")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(32))]
pub struct Align32<T>(pub T);

impl<T> Deref for Align32<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Align32<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

/// Buffer on a heap that starts on a cache line and shares none with other data.
///
/// The length is what was asked for. Devices may use the rest of the last line.
pub struct DmaBuf {
    memory: NonNull<u8>,
    layout: Layout,
    /// Size in whole cache lines.
    padded_len: usize,
    len: usize,
    /// Heap that owns the memory, if it is not the global one.
    heap: Option<&'static SharedHeap>,
}

// SAFETY: the buffer owns its memory.
unsafe impl Send for DmaBuf {}
// SAFETY: shared references only read.
unsafe impl Sync for DmaBuf {}

impl DmaBuf {
    fn layout(len: usize) -> Layout {
        Layout::from_size_align(len.max(1).next_multiple_of(cache::LINE), cache::LINE)
            .expect("buffer is too large")
    }

    /// Allocates a buffer filled with zero bytes.
    pub fn zeroed(len: usize) -> Self {
        let layout = Self::layout(len);
        // SAFETY: the layout has a size.
        let memory = unsafe { alloc::alloc::alloc_zeroed(layout) };
        Self {
            memory: NonNull::new(memory)
                .unwrap_or_else(|| alloc::alloc::handle_alloc_error(layout)),
            layout,
            padded_len: len.next_multiple_of(cache::LINE),
            len,
            heap: None,
        }
    }

    /// Same as [`zeroed`](Self::zeroed) with memory from `heap`. Returns `None`
    /// when the heap is full.
    pub fn zeroed_in(heap: &'static SharedHeap, len: usize) -> Option<Self> {
        let layout = Self::layout(len);
        // SAFETY: the layout has a size.
        let memory = NonNull::new(unsafe { heap.alloc_zeroed(layout) })?;
        Some(Self {
            memory,
            layout,
            padded_len: len.next_multiple_of(cache::LINE),
            len,
            heap: Some(heap),
        })
    }

    /// Allocates a copy of `data`.
    pub fn copy_of(data: &[u8]) -> Self {
        let mut buf = Self::zeroed(data.len());
        buf.copy_from_slice(data);
        buf
    }

    /// Whole buffer, rounded up to full cache lines.
    pub fn padded(&self) -> &[u8] {
        // SAFETY: the buffer owns this memory, which is initialized.
        unsafe { core::slice::from_raw_parts(self.memory.as_ptr(), self.padded_len) }
    }

    /// Whole buffer, rounded up to full cache lines.
    pub fn padded_mut(&mut self) -> &mut [u8] {
        // SAFETY: the buffer owns this memory, which is initialized.
        unsafe { core::slice::from_raw_parts_mut(self.memory.as_ptr(), self.padded_len) }
    }

    /// Shortens the visible part of the buffer.
    pub fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }

    /// Changes the size of the visible part.
    ///
    /// # Panics
    ///
    /// When the buffer was allocated with fewer cache lines.
    pub fn set_len(&mut self, len: usize) {
        assert!(len <= self.padded_len);
        self.len = len;
    }

    /// Physical address for a device.
    pub fn physical(&self) -> u32 {
        physical_address(self.memory.as_ptr())
    }

    /// Writes the contents to memory and drops them from the cache. Do this
    /// before a device accesses the buffer.
    pub fn flush(&self) {
        cache::flush_slice(self.padded());
    }

    /// Drops the contents from the cache, so that the next read sees what a
    /// device wrote.
    pub fn invalidate(&mut self) {
        cache::invalidate(self.padded_mut());
    }
}

impl Deref for DmaBuf {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.padded()[..self.len]
    }
}

impl DerefMut for DmaBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        let len = self.len;
        &mut self.padded_mut()[..len]
    }
}

impl Drop for DmaBuf {
    fn drop(&mut self) {
        let memory = self.memory.as_ptr();
        // SAFETY: the memory came from this heap with this layout.
        unsafe {
            match self.heap {
                Some(heap) => heap.dealloc(memory, self.layout),
                None => alloc::alloc::dealloc(memory, self.layout),
            }
        }
    }
}

impl core::fmt::Debug for DmaBuf {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("DmaBuf").field(&self.len).finish()
    }
}

/// Zeroed memory that the processor accesses without the data cache, so that a
/// device sees every write right away.
pub struct UncachedBuf {
    memory: DmaBuf,
    words: *mut u32,
}

// SAFETY: the pointer refers to memory that the buffer owns.
unsafe impl Send for UncachedBuf {}
// SAFETY: shared references only read.
unsafe impl Sync for UncachedBuf {}

impl UncachedBuf {
    /// Allocates a buffer and removes it from the cache.
    pub fn zeroed(len: usize) -> Self {
        let mut memory = DmaBuf::zeroed(len);
        memory.flush();
        let words = memory.padded_mut().as_mut_ptr();
        #[cfg(target_arch = "powerpc")]
        let words = core::ptr::with_exposed_provenance_mut::<u8>(crate::mem::k0_to_k1(
            words.expose_provenance() as u32,
        ) as usize);
        Self {
            memory,
            words: words.cast(),
        }
    }

    /// Physical address for a device.
    pub fn physical(&self) -> u32 {
        self.memory.physical()
    }

    /// Size in bytes.
    pub fn len(&self) -> usize {
        self.memory.len
    }

    /// Whether the buffer has no memory.
    pub fn is_empty(&self) -> bool {
        self.memory.len == 0
    }

    /// Whole 32-bit words of the buffer.
    pub fn words(&self) -> &[u32] {
        // SAFETY: the uncached mirror is as large as the buffer, which nothing
        // accesses through the cache.
        unsafe { core::slice::from_raw_parts(self.words, self.memory.len / 4) }
    }

    /// Whole 32-bit words of the buffer.
    pub fn words_mut(&mut self) -> &mut [u32] {
        // SAFETY: see `words`, and the reference is exclusive.
        unsafe { core::slice::from_raw_parts_mut(self.words, self.memory.len / 4) }
    }
}

impl core::fmt::Debug for UncachedBuf {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("UncachedBuf")
            .field(&self.memory.len)
            .finish()
    }
}

/// Whether a device can access the slice without touching neighbors.
pub fn is_dma_safe(data: &[u8]) -> bool {
    data.as_ptr().addr().is_multiple_of(cache::LINE) && data.len().is_multiple_of(cache::LINE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_fill_whole_lines() {
        let mut buf = DmaBuf::copy_of(&[1; 33]);
        assert_eq!((buf.len(), buf.padded().len()), (33, 64));
        assert!(is_dma_safe(buf.padded()));
        assert!(!is_dma_safe(&buf));
        assert_eq!(buf.padded()[32..35], [1, 0, 0]);
        buf.truncate(2);
        assert_eq!(*buf, [1, 1]);
        assert_eq!(DmaBuf::zeroed(0).padded().len(), 0);
    }

    #[test]
    fn buffers_come_from_the_given_heap() {
        static HEAP: SharedHeap = SharedHeap::new();
        assert!(DmaBuf::zeroed_in(&HEAP, 1).is_none());
        let memory = alloc::vec![0_u8; 4096].leak();
        // SAFETY: the memory is leaked, so only the heap uses it.
        unsafe { HEAP.add_region(memory.as_mut_ptr(), memory.len()) };
        let buf = DmaBuf::zeroed_in(&HEAP, 100).unwrap();
        assert!(is_dma_safe(buf.padded()));
        assert!(DmaBuf::zeroed_in(&HEAP, 4096).is_none());
        assert_eq!(HEAP.info().used_blocks, 1);
        drop(buf);
        assert_eq!(HEAP.info().used_blocks, 0);
    }
}
