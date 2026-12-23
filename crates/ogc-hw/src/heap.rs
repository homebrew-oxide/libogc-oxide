// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! First-fit heap over raw memory regions.

use core::alloc::{GlobalAlloc, Layout};
use core::ptr;

use crate::interrupt::IrqCell;

/// Header in front of every block. The links are part of the payload while a
/// block is in use.
#[doc(alias = "heap_block")]
#[doc(alias = "_heap_block_st")]
#[repr(C)]
struct Block {
    /// Size of the block before this one in memory, or 0 for the first block.
    prev_size: usize,
    /// Size of this block with its header. Bit 0 is set while it is in use.
    size: usize,
    next: *mut Block,
    prev: *mut Block,
}

const HEADER: usize = 2 * size_of::<usize>();
const MIN_BLOCK: usize = size_of::<Block>();
/// Smallest alignment of a payload.
const GRANULE: usize = HEADER;
const USED: usize = 1;

/// Occupancy of a [`Heap`].
#[doc(alias = "heap_iblock")]
#[doc(alias = "_heap_iblock_st")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeapInfo {
    pub free_blocks: usize,
    /// Free bytes, including the headers of free blocks.
    pub free_size: usize,
    pub used_blocks: usize,
    /// Used bytes, including headers.
    pub used_size: usize,
}

/// Memory allocator that manages one or more regions.
#[doc(alias = "heap_cntrl")]
#[doc(alias = "_heap_cntrl_st")]
pub struct Heap {
    free: *mut Block,
    /// Header behind the region that was added last.
    end: *mut Block,
    info: HeapInfo,
}

// SAFETY: the pointers refer to memory that only this heap manages.
unsafe impl Send for Heap {}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}

impl Heap {
    /// Creates a heap without memory.
    pub const fn new() -> Self {
        Self {
            free: ptr::null_mut(),
            end: ptr::null_mut(),
            info: HeapInfo {
                free_blocks: 0,
                free_size: 0,
                used_blocks: 0,
                used_size: 0,
            },
        }
    }

    /// Hands a memory region to the heap and returns the usable size.
    ///
    /// # Safety
    ///
    /// The region must be valid memory that nothing else uses for as long as the
    /// heap or any allocation from it exists.
    #[doc(alias = "__lwp_heap_init")]
    pub unsafe fn add_region(&mut self, start: *mut u8, len: usize) -> usize {
        if !self.end.is_null() && start == self.end.wrapping_byte_add(HEADER).cast() {
            // SAFETY: the region continues the last one, which ends with a header.
            return unsafe { self.extend(len & !(GRANULE - 1)) };
        }
        let skip = start.align_offset(GRANULE);
        let len = len.saturating_sub(skip) & !(GRANULE - 1);
        // One block and the header that ends the region.
        if len < MIN_BLOCK + HEADER {
            return 0;
        }
        let size = len - HEADER;
        // SAFETY: both headers lie inside of the region.
        unsafe {
            let block = start.add(skip).cast::<Block>();
            (*block).prev_size = 0;
            (*block).size = size;
            let end = Self::after(block);
            (*end).prev_size = size;
            (*end).size = USED;
            self.end = end;
            self.link(block);
        }
        size - HEADER
    }

    /// Turns the header that ends the last region into a block of `len` bytes, so
    /// that it merges with free memory in front of it.
    ///
    /// # Safety
    ///
    /// `len` bytes behind the header must be free for the heap to use.
    unsafe fn extend(&mut self, len: usize) -> usize {
        if len < MIN_BLOCK {
            return 0;
        }
        let block = self.end;
        // SAFETY: the new last header lies inside of the added memory.
        unsafe {
            (*block).size = len | USED;
            let end = Self::after(block);
            (*end).prev_size = len;
            (*end).size = USED;
            self.end = end;
            self.info.used_blocks += 1;
            self.info.used_size += len;
            self.free(block.cast::<u8>().add(HEADER));
        }
        len
    }

    /// The block behind `block` in memory.
    ///
    /// # Safety
    ///
    /// `block` must be a valid block that does not end its region.
    unsafe fn after(block: *mut Block) -> *mut Block {
        // SAFETY: forwarded to the caller.
        unsafe { block.byte_add((*block).size & !USED) }
    }

    /// Adds a block to the free list.
    ///
    /// # Safety
    ///
    /// `block` must be valid, marked free and not in the list.
    unsafe fn link(&mut self, block: *mut Block) {
        // SAFETY: every pointer in the list is valid.
        unsafe {
            (*block).prev = ptr::null_mut();
            (*block).next = self.free;
            if !self.free.is_null() {
                (*self.free).prev = block;
            }
            self.free = block;
            self.info.free_blocks += 1;
            self.info.free_size += (*block).size;
        }
    }

    /// Takes a block out of the free list.
    ///
    /// # Safety
    ///
    /// `block` must be in the list.
    unsafe fn unlink(&mut self, block: *mut Block) {
        // SAFETY: every pointer in the list is valid.
        unsafe {
            let (prev, next) = ((*block).prev, (*block).next);
            if prev.is_null() {
                self.free = next;
            } else {
                (*prev).next = next;
            }
            if !next.is_null() {
                (*next).prev = prev;
            }
            self.info.free_blocks -= 1;
            self.info.free_size -= (*block).size;
        }
    }

    /// Changes the size of a block and tells the block behind it.
    ///
    /// # Safety
    ///
    /// The new extent must end at a block.
    unsafe fn resize(block: *mut Block, size: usize, used: usize) {
        // SAFETY: forwarded to the caller.
        unsafe {
            (*block).size = size | used;
            (*Self::after(block)).prev_size = size;
        }
    }

    /// Allocates memory, or returns null when no block is large enough.
    #[doc(alias = "__lwp_heap_allocate")]
    pub fn allocate(&mut self, layout: Layout) -> *mut u8 {
        let align = layout.align().max(GRANULE);
        let Some(needed) = layout.size().checked_add(HEADER + GRANULE - 1) else {
            return ptr::null_mut();
        };
        let needed = (needed & !(GRANULE - 1)).max(MIN_BLOCK);

        let mut block = self.free;
        while !block.is_null() {
            // SAFETY: `block` comes from the free list. All writes stay inside of
            // it or go to the header behind it.
            unsafe {
                let size = (*block).size;
                let payload = block.byte_add(HEADER);
                let mut lead = payload.addr().next_multiple_of(align) - payload.addr();
                // Memory in front of an aligned payload becomes a block again, so
                // it has to be large enough for one.
                while lead != 0 && lead < MIN_BLOCK {
                    lead += align;
                }
                if lead + needed <= size {
                    self.unlink(block);
                    let mut rest = size;
                    if lead != 0 {
                        let front = block;
                        block = block.byte_add(lead);
                        (*block).size = size - lead;
                        Self::resize(front, lead, 0);
                        self.link(front);
                        rest -= lead;
                    }
                    if rest - needed >= MIN_BLOCK {
                        let tail = block.byte_add(needed);
                        Self::resize(tail, rest - needed, 0);
                        self.link(tail);
                        rest = needed;
                    }
                    Self::resize(block, rest, USED);
                    self.info.used_blocks += 1;
                    self.info.used_size += rest;
                    return block.byte_add(HEADER).cast();
                }
                block = (*block).next;
            }
        }
        ptr::null_mut()
    }

    /// Returns memory to the heap and joins it with free neighbors.
    ///
    /// # Safety
    ///
    /// `payload` must come from [`allocate`](Self::allocate) of this heap and must
    /// not have been freed since.
    #[doc(alias = "__lwp_heap_free")]
    pub unsafe fn free(&mut self, payload: *mut u8) {
        // SAFETY: the caller passes a block in use, and its neighbors are valid.
        unsafe {
            let mut block = payload.sub(HEADER).cast::<Block>();
            debug_assert!((*block).size & USED != 0, "block is not in use");
            let mut size = (*block).size & !USED;
            self.info.used_blocks -= 1;
            self.info.used_size -= size;

            let next = block.byte_add(size);
            if (*next).size & USED == 0 {
                self.unlink(next);
                size += (*next).size;
            }
            if (*block).prev_size != 0 {
                let prev = block.byte_sub((*block).prev_size);
                if (*prev).size & USED == 0 {
                    self.unlink(prev);
                    size += (*prev).size;
                    block = prev;
                }
            }
            Self::resize(block, size, 0);
            self.link(block);
        }
    }

    /// How much of the heap is in use.
    #[doc(alias = "__lwp_heap_getinfo")]
    pub fn info(&self) -> HeapInfo {
        self.info
    }
}

/// Heap that threads and interrupt handlers can share. It can serve as the global
/// allocator.
pub struct SharedHeap(IrqCell<Heap>);

impl Default for SharedHeap {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedHeap {
    pub const fn new() -> Self {
        Self(IrqCell::new(Heap::new()))
    }

    /// Hands a memory region to the heap and returns the usable size.
    ///
    /// # Safety
    ///
    /// Same as [`Heap::add_region`].
    pub unsafe fn add_region(&self, start: *mut u8, len: usize) -> usize {
        // SAFETY: forwarded to the caller.
        self.0.with(|heap| unsafe { heap.add_region(start, len) })
    }

    pub fn info(&self) -> HeapInfo {
        self.0.with(|heap| heap.info())
    }
}

// SAFETY: blocks do not overlap, are aligned as requested and stay valid until
// they are freed. The cell serializes access.
unsafe impl GlobalAlloc for SharedHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.with(|heap| heap.allocate(layout))
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        // SAFETY: the allocator contract requires a pointer from `alloc`.
        self.0.with(|heap| unsafe { heap.free(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn heap(memory: &mut Vec<u64>) -> Heap {
        let mut heap = Heap::new();
        // SAFETY: the vector outlives the heap in each test.
        assert!(unsafe { heap.add_region(memory.as_mut_ptr().cast(), memory.len() * 8) } > 0);
        heap
    }

    #[test]
    fn freeing_everything_joins_all_blocks() {
        let mut memory = vec![0u64; 4096];
        let mut heap = heap(&mut memory);
        let before = heap.info();
        let mut live: Vec<(*mut u8, usize, u8)> = Vec::new();
        let mut seed = 12345u32;
        for round in 0..4000u32 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let r = (seed >> 16) as usize;
            if live.len() < 24 && r % 3 != 0 {
                let size = 1 + r % 700;
                let align = 1 << (r % 8);
                let p = heap.allocate(Layout::from_size_align(size, align).unwrap());
                if !p.is_null() {
                    assert!(p.addr().is_multiple_of(align));
                    // SAFETY: the heap returned `size` bytes.
                    unsafe { p.write_bytes(round as u8, size) };
                    live.push((p, size, round as u8));
                }
            } else if !live.is_empty() {
                let (p, size, fill) = live.swap_remove(r % live.len());
                // SAFETY: the block is live and was filled above.
                unsafe {
                    assert!(
                        core::slice::from_raw_parts(p, size)
                            .iter()
                            .all(|b| *b == fill)
                    );
                    heap.free(p);
                }
            }
        }
        for (p, ..) in live {
            // SAFETY: the block is live.
            unsafe { heap.free(p) };
        }
        assert_eq!(heap.info(), before);
    }

    #[test]
    fn exhausted_heap_returns_null() {
        let mut memory = vec![0u64; 64];
        let mut heap = heap(&mut memory);
        assert!(
            heap.allocate(Layout::from_size_align(4096, 8).unwrap())
                .is_null()
        );
        assert!(
            heap.allocate(Layout::from_size_align(isize::MAX as usize - 7, 8).unwrap())
                .is_null()
        );
        assert!(
            !heap
                .allocate(Layout::from_size_align(100, 32).unwrap())
                .is_null()
        );
    }

    #[test]
    fn continued_regions_merge() {
        let mut memory = vec![0u64; 128];
        let start = memory.as_mut_ptr().cast::<u8>();
        let mut heap = Heap::new();
        // SAFETY: both halves belong to the vector, which outlives the heap.
        unsafe {
            heap.add_region(start, 512);
            assert_eq!(heap.add_region(start.add(512), 512), 512);
        }
        assert_eq!(heap.info().free_blocks, 1);
        let layout = Layout::from_size_align(900, 8).unwrap();
        let block = heap.allocate(layout);
        assert!(!block.is_null());
        // SAFETY: the block is live.
        unsafe { heap.free(block) };
        assert_eq!((heap.info().free_blocks, heap.info().used_blocks), (1, 0));
    }

    #[test]
    fn regions_add_up() {
        // The gap keeps the regions apart, they would merge otherwise.
        let mut memory = vec![0u64; 64 + 8 + 64];
        let start = memory.as_mut_ptr().cast::<u8>();
        let mut heap = Heap::new();
        // SAFETY: both regions belong to the vector, which outlives the heap.
        unsafe {
            heap.add_region(start, 512);
            heap.add_region(start.add(576), 512);
        }
        let layout = Layout::from_size_align(300, 8).unwrap();
        assert!(!heap.allocate(layout).is_null());
        assert!(!heap.allocate(layout).is_null());
        assert!(heap.allocate(layout).is_null());
    }
}
