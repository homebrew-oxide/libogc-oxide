// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Memory of the program: the arenas and the heap that grows out of them.

use core::alloc::{GlobalAlloc, Layout};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use ogc_hw::heap::SharedHeap;
use ogc_hw::interrupt::{self, IrqCell};

pub use ogc_hw::heap::HeapInfo;

/// Range of memory that nothing uses yet, as cached addresses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arena {
    /// First free byte.
    pub start: usize,
    /// End of the free range.
    pub end: usize,
}

impl Arena {
    /// Free bytes.
    #[doc(alias = "SYS_GetArena1Size")]
    #[doc(alias = "SYS_GetArena2Size")]
    #[doc(alias = "SYS_GetArenaSize")]
    pub fn size(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Takes memory from the start.
    #[doc(alias = "SYS_AllocArena1MemLo")]
    #[doc(alias = "SYS_AllocArena2MemLo")]
    pub fn take_low(&mut self, size: usize, align: usize) -> Option<usize> {
        let start = self.start.checked_next_multiple_of(align)?;
        let end = start.checked_add(size)?;
        (end <= self.end).then(|| {
            self.start = end;
            start
        })
    }

    /// Takes memory from the end.
    pub fn take_high(&mut self, size: usize, align: usize) -> Option<usize> {
        let start = self.end.checked_sub(size)?;
        let start = start - start % align;
        (start >= self.start).then(|| {
            self.end = start;
            start
        })
    }
}

/// Selects one of the two memories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// Fast memory of both consoles.
    Mem1 = 0,
    /// Additional memory of the Wii. It is empty on the GameCube.
    Mem2 = 1,
}

static ARENAS: IrqCell<[Arena; 2]> = IrqCell::new([Arena { start: 0, end: 0 }; 2]);

/// Memory that neither the program nor its heap uses so far.
#[doc(alias = "SYS_GetArena1Lo")]
#[doc(alias = "SYS_GetArena1Hi")]
#[doc(alias = "SYS_GetArena2Lo")]
#[doc(alias = "SYS_GetArena2Hi")]
#[doc(alias = "SYS_GetArenaLo")]
#[doc(alias = "SYS_GetArenaHi")]
pub fn arena(memory: Memory) -> Arena {
    ARENAS.with(|a| a[memory as usize])
}

/// Takes memory from the end of an arena for good. The heap never gets it.
pub fn reserve(memory: Memory, size: usize, align: usize) -> Option<usize> {
    ARENAS.with(|a| a[memory as usize].take_high(size, align))
}

/// Replaces an arena.
///
/// # Safety
///
/// The range must be free memory in the cached mapping.
#[doc(alias = "SYS_SetArena1Lo")]
#[doc(alias = "SYS_SetArena1Hi")]
#[doc(alias = "SYS_SetArena2Lo")]
#[doc(alias = "SYS_SetArena2Hi")]
#[doc(alias = "SYS_SetArenaLo")]
#[doc(alias = "SYS_SetArenaHi")]
#[allow(unsafe_code)]
pub unsafe fn set_arena(memory: Memory, arena: Arena) {
    ARENAS.with(|a| a[memory as usize] = arena);
}

/// Fills the arenas with the memory after the program, as the boot code left it.
#[doc(alias = "__lowmem_init")]
#[cfg(target_arch = "powerpc")]
pub(crate) fn init(arena_lo: usize) {
    use ogc_hw::lowmem;

    const MEM1_END: u32 = 0x8180_0000;
    let or = |value: u32, default: u32| if value == 0 { default } else { value } as usize;
    #[cfg(not(feature = "wii"))]
    let arenas = {
        let end = or(lowmem::LOW_MEM.read().boot_info.arena_hi, MEM1_END);
        [
            Arena {
                start: arena_lo,
                end,
            },
            Arena::default(),
        ]
    };
    #[cfg(feature = "wii")]
    let arenas = {
        let info = lowmem::RVL_LOW_MEM.read();
        [
            Arena {
                start: arena_lo,
                end: or(info.mem1.arena_hi, MEM1_END),
            },
            Arena {
                start: or(info.mem2.arena_lo, 0x9000_2000),
                end: or(info.mem2.arena_hi, 0x933e_0000),
            },
        ]
    };
    ARENAS.with(|a| *a = arenas);
}

static USE_MEM2: AtomicBool = AtomicBool::new(true);

/// Decides whether the heap may grow into the second memory of the Wii.
#[doc(alias = "MALLOC_MEM2")]
pub fn use_mem2(allow: bool) {
    USE_MEM2.store(allow, Relaxed);
}

/// Global allocator. It takes memory from the arenas when it needs more.
#[doc(alias = "_sbrk_r")]
#[doc(alias = "__libogc_sbrk")]
pub struct ArenaHeap(SharedHeap);

/// Least amount that the heap asks an arena for.
const CHUNK: usize = 0x1_0000;

impl ArenaHeap {
    /// A heap without memory.
    pub const fn new() -> ArenaHeap {
        ArenaHeap(SharedHeap::new())
    }

    fn grow(&self, layout: Layout) -> bool {
        // Room for block headers and alignment.
        let Some(least) = layout.size().checked_add(layout.align() + 64) else {
            return false;
        };
        let last = if USE_MEM2.load(Relaxed) { 2 } else { 1 };
        let region = ARENAS.with(|arenas| {
            arenas[..last].iter_mut().find_map(|arena| {
                let size = least.next_multiple_of(CHUNK).min(arena.size() & !31);
                (size >= least).then(|| arena.take_low(size, 32).map(|start| (start, size)))?
            })
        });
        let Some((start, size)) = region else {
            return false;
        };
        // SAFETY: the arena held this range, which nothing else uses.
        #[allow(unsafe_code)]
        let added = unsafe {
            self.0
                .add_region(core::ptr::with_exposed_provenance_mut(start), size)
        };
        added != 0
    }
}

impl Default for ArenaHeap {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: forwards to a heap that fulfills the contract.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for ArenaHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // A handler must not grow the heap between the two steps.
        interrupt::free(|| {
            // SAFETY: forwarded to the caller.
            let block = unsafe { self.0.alloc(layout) };
            if !block.is_null() || !self.grow(layout) {
                return block;
            }
            // SAFETY: forwarded to the caller.
            unsafe { self.0.alloc(layout) }
        })
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: forwarded to the caller.
        unsafe { self.0.dealloc(block, layout) };
    }
}

#[cfg_attr(target_arch = "powerpc", global_allocator)]
static HEAP: ArenaHeap = ArenaHeap::new();

/// How much of the heap is in use.
pub fn heap_info() -> HeapInfo {
    HEAP.0.info()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arenas_shrink_from_both_ends() {
        let mut arena = Arena {
            start: 0x101,
            end: 0x1000,
        };
        assert_eq!(arena.take_low(0x10, 0x20), Some(0x120));
        assert_eq!(arena.take_high(0x10, 0x100), Some(0xf00));
        assert_eq!(arena.size(), 0xf00 - 0x130);
        assert_eq!(arena.take_low(0x1000, 1), None);
        assert_eq!(arena.take_high(0xf00, 1), None);
    }
}
