// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Data, instruction and locked cache, and coherency with other bus masters.

use crate::interrupt::disable;
use crate::spr::{self, Hid0, Hid2, num};

/// Size of a line in both cache levels. Devices need buffers aligned to it.
pub const LINE: usize = 32;
/// Size of each of the first level caches.
pub const L1_SIZE: usize = 0x8000;
pub const L1_WAYS: usize = 8;
pub const L2_SIZE: usize = 0x4_0000;
pub const L2_WAYS: usize = 2;

macro_rules! line_ops {
    ($($(#[$doc:meta])* $name:ident = $op:literal;)*) => {$(
        $(#[$doc])*
        #[inline(always)]
        pub unsafe fn $name(addr: usize) {
            #[cfg(target_arch = "powerpc")]
            // SAFETY: forwarded to the caller.
            unsafe { core::arch::asm!(concat!($op, " 0, {}"), in(reg) addr, options(nostack, preserves_flags)) };
            #[cfg(not(target_arch = "powerpc"))]
            let _ = addr;
        }
    )*};
}

/// Instructions that work on one cache line.
///
/// # Safety
///
/// The operations that drop or zero a line change memory contents, so the caller
/// must own the whole line. The others are harmless for any mapped address.
#[allow(clippy::missing_safety_doc, reason = "the module documents it")]
pub mod line {
    line_ops! {
        /// Claims a line without reading memory. Its contents are undefined.
        #[doc(alias = "PPCDcba")]
        allocate = "dcba";
        /// Writes back and drops a line.
        #[doc(alias = "PPCDcbf")]
        flush = "dcbf";
        /// Drops a line, including changes that are not in memory yet.
        #[doc(alias = "PPCDcbi")]
        invalidate = "dcbi";
        /// Writes back a line and keeps it.
        #[doc(alias = "PPCDcbst")]
        store = "dcbst";
        /// Hints that a line will be read.
        #[doc(alias = "PPCDcbt")]
        touch = "dcbt";
        /// Hints that a line will be written.
        #[doc(alias = "PPCDcbtst")]
        touch_for_store = "dcbtst";
        /// Claims a line and fills it with zero bytes.
        #[doc(alias = "PPCDcbz")]
        zero = "dcbz";
        /// Drops a line of the instruction cache.
        #[doc(alias = "PPCIcbi")]
        invalidate_instructions = "icbi";
    }

    /// Claims a line in the locked half of the cache and fills it with zero bytes.
    #[doc(alias = "PPCDcbz_l")]
    #[inline(always)]
    pub unsafe fn zero_locked(addr: usize) {
        #[cfg(target_arch = "powerpc")]
        // SAFETY: forwarded to the caller. This is `dcbz_l 0, r3`, which the
        // assembler does not know.
        unsafe {
            core::arch::asm!(".long 0x10001fec", in("r3") addr, options(nostack, preserves_flags))
        };
        #[cfg(not(target_arch = "powerpc"))]
        let _ = addr;
    }
}

/// Addresses of the lines that a range touches.
fn lines(addr: usize, len: usize) -> impl Iterator<Item = usize> {
    let start = addr & !(LINE - 1);
    let end = if len == 0 { start } else { addr + len };
    (start..end).step_by(LINE)
}

/// Writes back and drops the lines of an address range, without waiting.
#[doc(alias = "PPCDCacheFlushAsync")]
#[doc(alias = "DCFlushRangeNoSync")]
pub fn flush_no_sync(addr: usize, len: usize) {
    for line in lines(addr, len) {
        // SAFETY: writing back does not change what memory holds.
        unsafe { line::flush(line) };
    }
}

/// Writes back and drops the lines of an address range, then waits until the data
/// is in memory. Do this before a device reads or writes the range.
#[doc(alias = "PPCDCacheFlush")]
#[doc(alias = "DCFlushRange")]
pub fn flush(addr: usize, len: usize) {
    flush_no_sync(addr, len);
    spr::full_sync();
}

/// Writes back the lines of an address range, without waiting.
#[doc(alias = "PPCDCacheStoreAsync")]
#[doc(alias = "DCStoreRangeNoSync")]
pub fn store_no_sync(addr: usize, len: usize) {
    for line in lines(addr, len) {
        // SAFETY: writing back does not change what memory holds.
        unsafe { line::store(line) };
    }
}

/// Writes back the lines of an address range, then waits until the data is in
/// memory. Do this before a device reads the range.
#[doc(alias = "PPCDCacheStore")]
#[doc(alias = "DCStoreRange")]
pub fn store(addr: usize, len: usize) {
    store_no_sync(addr, len);
    spr::full_sync();
}

/// Same as [`store`] for a slice.
pub fn store_slice<T>(data: &[T]) {
    store(data.as_ptr().addr(), size_of_val(data));
}

/// Same as [`flush`] for a slice.
pub fn flush_slice<T>(data: &[T]) {
    flush(data.as_ptr().addr(), size_of_val(data));
}

/// Loads the lines of an address range ahead of use.
#[doc(alias = "PPCDCacheTouch")]
#[doc(alias = "DCTouchRange")]
pub fn touch(addr: usize, len: usize) {
    for line in lines(addr, len) {
        // SAFETY: a hint does not change memory, even for unmapped addresses.
        unsafe { line::touch(line) };
    }
}

/// Drops the lines of a buffer, so that the next read sees what a device wrote.
///
/// # Panics
///
/// Panics when the buffer does not start and end on a line, because dropping a
/// shared line would lose changes to its neighbors.
#[doc(alias = "PPCDCacheInvalidate")]
#[doc(alias = "DCInvalidateRange")]
pub fn invalidate(buffer: &mut [u8]) {
    let addr = buffer.as_ptr().addr();
    assert!(
        addr.is_multiple_of(LINE) && buffer.len().is_multiple_of(LINE),
        "buffer shares a cache line"
    );
    for line in lines(addr, buffer.len()) {
        // SAFETY: the buffer owns the whole line, and any bytes are valid in it.
        unsafe { line::invalidate(line) };
    }
}

/// Fills a buffer with zero bytes, a line at a time.
///
/// # Panics
///
/// Panics when the buffer does not start and end on a line.
#[doc(alias = "PPCDCacheZero")]
#[doc(alias = "DCZeroRange")]
pub fn zero(buffer: &mut [u8]) {
    let addr = buffer.as_ptr().addr();
    assert!(
        addr.is_multiple_of(LINE) && buffer.len().is_multiple_of(LINE),
        "buffer shares a cache line"
    );
    if cfg!(target_arch = "powerpc") {
        for line in lines(addr, buffer.len()) {
            // SAFETY: the buffer owns the whole line.
            unsafe { line::zero(line) };
        }
    } else {
        buffer.fill(0);
    }
}

/// Drops the lines of an address range from the instruction cache. Do this after
/// writing code.
#[doc(alias = "PPCICacheInvalidate")]
#[doc(alias = "ICInvalidateRange")]
pub fn invalidate_instructions(addr: usize, len: usize) {
    for line in lines(addr, len) {
        // SAFETY: instructions are fetched again from memory.
        unsafe { line::invalidate_instructions(line) };
    }
}

/// Drops one line from the instruction cache.
#[doc(alias = "ICBlockInvalidate")]
pub fn invalidate_instruction_line(addr: usize) {
    // SAFETY: instructions are fetched again from memory.
    unsafe { line::invalidate_instructions(addr) };
}

/// Waits for the instruction cache.
#[doc(alias = "ICSync")]
pub fn instruction_sync() {
    spr::isync();
}

fn change_hid0(set: Hid0, clear: Hid0) {
    // SAFETY: the callers only pass cache control bits. They affect speed, and
    // the one that drops data is behind an unsafe function.
    unsafe { spr::set_hid0(spr::hid0() & !clear | set) };
    spr::isync();
}

/// Turns the data cache on.
#[doc(alias = "DCEnable")]
pub fn enable_data() {
    change_hid0(Hid0::DCE, Hid0::empty());
}

/// Turns the data cache off.
///
/// # Safety
///
/// Changes that are only in the cache disappear from view, so flush first. Atomic
/// operations do not work without the data cache.
#[doc(alias = "DCDisable")]
pub unsafe fn disable_data() {
    change_hid0(Hid0::empty(), Hid0::DCE);
}

/// Keeps the contents of the data cache, so that misses go to memory.
#[doc(alias = "DCFreeze")]
pub fn freeze_data() {
    change_hid0(Hid0::DLOCK, Hid0::empty());
}

#[doc(alias = "DCUnfreeze")]
pub fn unfreeze_data() {
    change_hid0(Hid0::empty(), Hid0::DLOCK);
}

/// Drops the whole data cache.
///
/// # Safety
///
/// Every change that is not in memory yet is lost, including the stack.
#[doc(alias = "DCFlashInvalidate")]
pub unsafe fn flash_invalidate_data() {
    change_hid0(Hid0::DCFI, Hid0::empty());
}

/// Turns the instruction cache on.
#[doc(alias = "ICEnable")]
pub fn enable_instructions() {
    change_hid0(Hid0::ICE, Hid0::empty());
}

/// Turns the instruction cache off.
#[doc(alias = "ICDisable")]
pub fn disable_instructions() {
    change_hid0(Hid0::empty(), Hid0::ICE);
}

/// Keeps the contents of the instruction cache.
#[doc(alias = "ICFreeze")]
pub fn freeze_instructions() {
    change_hid0(Hid0::ILOCK, Hid0::empty());
}

#[doc(alias = "ICUnfreeze")]
pub fn unfreeze_instructions() {
    change_hid0(Hid0::empty(), Hid0::ILOCK);
}

/// Drops the whole instruction cache.
#[doc(alias = "ICFlashInvalidate")]
pub fn flash_invalidate_instructions() {
    change_hid0(Hid0::ICFI, Hid0::empty());
}

/// Tunes the second level cache of the Wii: 64-byte fetches and more misses in
/// flight.
///
/// It also patches the loader stub, which would otherwise undo the setting in a
/// way that breaks the cache.
#[doc(alias = "L2Enhance")]
#[cfg(all(feature = "wii", target_arch = "powerpc"))]
pub fn enhance_l2() {
    use crate::mem;
    use crate::spr::{Hid4, L2cr};

    let _guard = disable();
    let hid4 = spr::hid4();
    if !hid4.contains(Hid4::H4A) {
        return;
    }
    // Only the whole cache hierarchy can be flushed, so walk all of memory.
    flush_no_sync(mem::cached(mem::MEM1) as usize, mem::MEM1_SIZE as usize);
    flush_no_sync(mem::cached(mem::MEM2) as usize, mem::MEM2_SIZE as usize);
    // SAFETY: the second level cache holds nothing after the flush, so it can be
    // dropped and set up again. The sequence is the one from the manual.
    unsafe {
        spr::sync();
        spr::set_l2cr(spr::l2cr() & !L2cr::L2E);
        spr::sync();
        spr::set_l2cr(spr::l2cr() | L2cr::L2I);
        while spr::l2cr().contains(L2cr::L2IP) {}
        spr::set_l2cr(spr::l2cr() & !L2cr::L2I);
        while spr::l2cr().contains(L2cr::L2IP) {}
        spr::set_hid4(hid4 | Hid4::l2_fetch_mode(1) | Hid4::BCO | Hid4::L2MUM);
        spr::sync();
        spr::set_l2cr((spr::l2cr() | L2cr::L2E) & !L2cr::L2I);
        spr::sync();
    }

    let stub = core::ptr::with_exposed_provenance_mut::<u32>(mem::BOOTSTUB as usize);
    // SAFETY: the stub area is set aside for the loader, and nothing in this
    // program refers to it.
    unsafe {
        if stub.add(1).read_volatile() != 0x5354_5542 || stub.add(2).read_volatile() != 0x4841_5858
        {
            return;
        }
        for i in 3..mem::BOOTSTUB_SIZE as usize / 4 {
            // `mtspr HID4, rN`
            if stub.add(i).read_volatile() & 0xfc1f_ffff == 0x7c13_fba6 {
                let word = stub.add(i);
                crate::mmio::write32(mem::virtual_to_physical(word.addr() as u32), 0x6000_0000);
                break;
            }
        }
    }
}

/// Address of the locked cache while it is on.
#[doc(alias = "LCGetBase")]
pub const LOCKED_BASE: usize = 0xe000_0000;
/// Size of the locked cache.
pub const LOCKED_SIZE: usize = 16 * 1024;
/// Largest number of lines that one transfer moves.
const LOCKED_MAX_LINES: usize = 128;

fn is_locked_range(offset: usize, len: usize) -> bool {
    offset <= LOCKED_SIZE && len <= LOCKED_SIZE - offset
}

/// Half of the data cache, used as 16 KB of fast memory.
///
/// Dropping the handle turns it back into normal cache.
pub struct LockedCache(());

/// Direction of a [`LockedCache`] transfer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Load,
    Store,
}

/// Values for the two transfer registers.
fn transfer_command(direction: Transfer, main: usize, locked: usize, lines: usize) -> (u32, u32) {
    // 128 lines are encoded as zero.
    let count = lines as u32 & 0x7f;
    let upper = count >> 2 | main as u32 & 0x1fff_ffe0;
    let load = if direction == Transfer::Load { 0x10 } else { 0 };
    (upper, (count & 3) << 2 | locked as u32 | load | 2)
}

impl LockedCache {
    /// Takes half of the data cache.
    ///
    /// # Safety
    ///
    /// No other handle may exist. The memory behind [`LOCKED_BASE`] comes from
    /// this handle only.
    #[doc(alias = "LCEnable")]
    #[doc(alias = "LCAlloc")]
    #[doc(alias = "LCAllocNoInvalidate")]
    pub unsafe fn enable() -> Self {
        let _guard = disable();
        // SAFETY: sequence from upstream. The cache is filled with clean lines
        // first, so that locking does not lose changes, then a free address range
        // is mapped and backed with locked lines.
        unsafe {
            for line in lines(crate::mem::LOW_MEM as usize, L1_SIZE) {
                line::touch(line);
                line::store(line);
            }
            spr::set_hid2(
                spr::hid2() | Hid2::LCE | Hid2::DCHEE | Hid2::DNCEE | Hid2::DCMEE | Hid2::DQOEE,
            );
            for _ in 0..12 {
                spr::nop();
            }
            spr::write::<{ num::DBAT3L }>(LOCKED_BASE as u32 | 2);
            spr::write::<{ num::DBAT3U }>(LOCKED_BASE as u32 | 0x1fe);
            spr::isync();
            for line in lines(LOCKED_BASE, LOCKED_SIZE) {
                line::zero_locked(line);
            }
            for _ in 0..12 {
                spr::nop();
            }
        }
        Self(())
    }

    /// The memory of the locked cache.
    #[cfg(target_arch = "powerpc")]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        let base = core::ptr::with_exposed_provenance_mut(LOCKED_BASE);
        // SAFETY: `enable` mapped and zeroed the range, and the handle is unique.
        unsafe { core::slice::from_raw_parts_mut(base, LOCKED_SIZE) }
    }

    /// Clears a range of lines without reading main memory.
    #[doc(alias = "LCAllocOneTag")]
    #[doc(alias = "LCAllocTags")]
    pub fn clear(&mut self, offset: usize, len: usize) {
        assert!(
            is_locked_range(offset, len),
            "range exceeds the locked cache"
        );
        for line in lines(LOCKED_BASE + offset, len) {
            // SAFETY: the line is part of the locked cache, which this handle owns.
            unsafe {
                line::invalidate(line);
                line::zero_locked(line);
            }
        }
    }

    fn transfer(&mut self, direction: Transfer, main: usize, offset: usize, len: usize) -> usize {
        assert!(
            main.is_multiple_of(LINE) && offset.is_multiple_of(LINE),
            "transfer needs whole cache lines"
        );
        assert!(
            is_locked_range(offset, len),
            "range exceeds the locked cache"
        );
        let total = len.div_ceil(LINE);
        for start in (0..total).step_by(LOCKED_MAX_LINES) {
            let count = (total - start).min(LOCKED_MAX_LINES);
            let at = start * LINE;
            let (upper, lower) =
                transfer_command(direction, main + at, LOCKED_BASE + offset + at, count);
            // SAFETY: the ranges were checked above, and `finish` runs before the
            // borrow of main memory ends.
            unsafe {
                spr::write::<{ num::DMAU }>(upper);
                spr::write::<{ num::DMAL }>(lower);
            }
        }
        total.div_ceil(LOCKED_MAX_LINES)
    }

    /// Copies from main memory at `offset`, and returns the number of transfers.
    /// Data reaches the locked cache in the background until
    /// [`wait_queue`](Self::wait_queue).
    ///
    /// # Panics
    ///
    /// Panics when the source or the offset is not aligned to a line.
    #[doc(alias = "LCLoadData")]
    #[doc(alias = "LCLoadBlocks")]
    pub fn load(&mut self, offset: usize, source: &[u8]) -> usize {
        store(source.as_ptr().addr(), source.len());
        let count = self.transfer(Transfer::Load, source.as_ptr().addr(), offset, source.len());
        self.wait_queue(0);
        count
    }

    /// Copies from `offset` to main memory, and returns the number of transfers.
    ///
    /// # Panics
    ///
    /// Panics when the target does not start and end on a line, or the offset is
    /// not aligned to one.
    #[doc(alias = "LCStoreData")]
    #[doc(alias = "LCStoreBlocks")]
    pub fn store(&mut self, target: &mut [u8], offset: usize) -> usize {
        invalidate(target);
        let count = self.transfer(
            Transfer::Store,
            target.as_ptr().addr(),
            offset,
            target.len(),
        );
        self.wait_queue(0);
        count
    }

    /// Number of transfers that are not done.
    #[doc(alias = "LCQueueLength")]
    pub fn queue_length(&self) -> usize {
        (spr::hid2().bits() >> 24 & 0xf) as usize
    }

    /// Waits until at most `len` transfers are left.
    #[doc(alias = "LCQueueWait")]
    pub fn wait_queue(&self, len: usize) {
        while self.queue_length() > len {}
    }

    /// Cancels all transfers.
    #[doc(alias = "LCFlushQueue")]
    pub fn cancel_queue(&mut self) {
        // SAFETY: the flush bit starts no transfer.
        unsafe {
            spr::write::<{ num::DMAU }>(0);
            spr::write::<{ num::DMAL }>(1);
        }
        spr::full_sync();
    }
}

impl Drop for LockedCache {
    #[doc(alias = "LCDisable")]
    fn drop(&mut self) {
        // SAFETY: the handle owned the locked lines, and nothing refers to them.
        unsafe { disable_locked() };
    }
}

/// Turns the locked cache back into normal cache without a handle.
///
/// # Safety
///
/// Nothing may use the locked cache any more.
pub unsafe fn disable_locked() {
    for line in lines(LOCKED_BASE, LOCKED_SIZE) {
        // SAFETY: the caller gives up the contents.
        unsafe { line::invalidate(line) };
    }
    // SAFETY: the lines were dropped above.
    unsafe { spr::set_hid2(spr::hid2() & !Hid2::LCE) };
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn ranges_cover_partial_lines() {
        assert_eq!(lines(0x101f, 2).collect::<Vec<_>>(), [0x1000, 0x1020]);
        assert_eq!(lines(0x1000, 32).count(), 1);
        assert_eq!(lines(0x1010, 0).count(), 0);
    }

    #[test]
    fn locked_ranges_do_not_wrap_around() {
        assert!(is_locked_range(LOCKED_SIZE - 20, 20));
        assert!(!is_locked_range(LOCKED_SIZE - 20, 21));
        assert!(!is_locked_range(usize::MAX - 31, 32));
    }

    #[test]
    fn transfer_commands_split_the_count() {
        let main = 0x8012_3400;
        assert_eq!(
            transfer_command(Transfer::Load, main, LOCKED_BASE, 5),
            (0x0012_3401, 0xe000_0016)
        );
        assert_eq!(
            transfer_command(Transfer::Store, main, LOCKED_BASE + 32, 128),
            (0x0012_3400, 0xe000_0022)
        );
    }
}
