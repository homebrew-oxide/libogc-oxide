// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Startup code, command line and reset.
//!
//! The linker scripts in `link/` make `__ogc_entry` the entry point. It sets up
//! the processor and calls `__ogc_start(arena_lo)`, which the `ogc` crate
//! provides.

/// Command line block that loaders fill in.
#[doc(alias = "__argv")]
#[cfg(target_arch = "powerpc")]
#[repr(C)]
struct RawArgs {
    magic: u32,
    command_line: *mut u8,
    length: u32,
    reserved: [u32; 3],
}

#[cfg(target_arch = "powerpc")]
const ARGS_MAGIC: u32 = 0x5f61_7267; // "_arg"

/// Splits a command line into arguments, which end with a zero byte each.
pub fn split_args(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split_inclusive(|b| *b == 0)
        .map(|arg| arg.strip_suffix(&[0]).unwrap_or(arg))
}

/// Arguments that the loader passed, starting with the path of the program.
#[cfg(target_arch = "powerpc")]
pub fn args() -> impl Iterator<Item = &'static [u8]> {
    // SAFETY: startup code moved the command line to memory that is not reused,
    // and nothing changes the block afterwards.
    let line: &'static [u8] = unsafe {
        let args = &raw const __ogc_args;
        if (*args).magic == ARGS_MAGIC && !(*args).command_line.is_null() {
            core::slice::from_raw_parts((*args).command_line, (*args).length as usize)
        } else {
            &[]
        }
    };
    split_args(line)
}

#[cfg(target_arch = "powerpc")]
unsafe extern "C" {
    static mut __ogc_args: RawArgs;
    static __ogc_arena_lo: [u8; 0];
}

/// Moves the command line out of the memory that is about to be cleared, and
/// returns the first free address after it.
///
/// Runs before statics are set up, so it must not use any that start as zero.
#[cfg(target_arch = "powerpc")]
#[unsafe(no_mangle)]
unsafe extern "C" fn __ogc_shelter_args() -> usize {
    let free = (&raw const __ogc_arena_lo).expose_provenance();
    let args = &raw mut __ogc_args;
    // SAFETY: only this code runs, and the memory after the program is free.
    unsafe {
        if (*args).magic != ARGS_MAGIC || (*args).command_line.is_null() || (*args).length == 0 {
            (*args).command_line = core::ptr::null_mut();
            return free;
        }
        let dest = core::ptr::with_exposed_provenance_mut::<u8>(free);
        core::ptr::copy((*args).command_line, dest, (*args).length as usize);
        (*args).command_line = dest;
        (free + (*args).length as usize).next_multiple_of(32)
    }
}

/// Whether the program runs instead of the boot ROM, which prepares nothing then.
/// Such programs are linked with `--defsym=__ogc_replaces_ipl=1`.
#[doc(alias = "__isIPL")]
#[cfg(target_arch = "powerpc")]
pub fn replaces_ipl() -> bool {
    unsafe extern "C" {
        static __ogc_replaces_ipl_value: u32;
    }
    // SAFETY: a constant in the program.
    unsafe { (&raw const __ogc_replaces_ipl_value).read_volatile() != 0 }
}

/// Resets the console through the processor interface.
#[doc(alias = "PPCHotReset")]
#[cfg(target_arch = "powerpc")]
pub fn hot_reset(code: u32) -> ! {
    unsafe extern "C" {
        fn __ogc_hot_reset(code: u32) -> !;
    }
    // SAFETY: nothing runs after the reset.
    unsafe { __ogc_hot_reset(code) }
}

/// Jumps to the stub that the homebrew loader left in memory.
///
/// # Safety
///
/// The stub must be present. It replaces this program, so devices must have
/// stopped writing to memory.
#[cfg(target_arch = "powerpc")]
pub unsafe fn jump_to_stub() -> ! {
    use crate::spr::{Msr, msr, set_msr};
    // SAFETY: the caller checked that the stub exists. It runs with interrupts off
    // and may use floating point.
    unsafe {
        set_msr(msr().difference(Msr::EE) | Msr::FP | Msr::RI);
        let stub =
            core::mem::transmute::<usize, extern "C" fn() -> !>(crate::mem::BOOTSTUB as usize);
        stub()
    }
}

/// Stack pointer of the caller, for stack traces.
#[cfg(target_arch = "powerpc")]
#[inline(always)]
pub fn stack_pointer() -> usize {
    let sp;
    // SAFETY: only copies a register.
    unsafe { core::arch::asm!("mr {}, 1", out(reg) sp, options(nomem, nostack, preserves_flags)) };
    sp
}

#[cfg(target_arch = "powerpc")]
core::arch::global_asm!(
    ".section .init, \"ax\", @progbits",
    ".global __ogc_entry",
    "__ogc_entry:",
    "b 2f",
    // Loaders look for this magic and fill in the block behind it.
    ".ascii \"_arg\"",
    ".global __ogc_args",
    "__ogc_args:",
    ".space 6*4",
    // Emulators take a program for a Wii one when its code touches HID4.
    ".if {wii}",
    "mtspr 1011, 0",
    ".endif",
    "2:",
    "bl __ogc_early_init",
    "lis 2, _SDA2_BASE_@ha",
    "addi 2, 2, _SDA2_BASE_@l",
    "lis 13, _SDA_BASE_@ha",
    "addi 13, 13, _SDA_BASE_@l",
    "lis 1, __ogc_exception_stack_top@ha",
    "addi 1, 1, __ogc_exception_stack_top@l",
    "stwu 1, -16(1)",
    "bl __ogc_shelter_args",
    "lis 4, __bss_start@ha",
    "addi 4, 4, __bss_start@l",
    "lis 5, __bss_end@ha",
    "addi 5, 5, __bss_end@l",
    "li 0, 0",
    "b 4f",
    "3: stw 0, 0(4)",
    "addi 4, 4, 4",
    "4: cmplw 4, 5",
    "blt 3b",
    "lis 1, __ogc_main_stack_top@ha",
    "addi 1, 1, __ogc_main_stack_top@l",
    "li 14, -1",
    "stwu 14, -16(1)",
    "mtlr 0",
    "bl __ogc_start",
    "5: b 5b",
    ".section .rodata.__ogc_replaces_ipl_value, \"a\", @progbits",
    ".balign 4",
    ".weak __ogc_replaces_ipl",
    ".global __ogc_replaces_ipl_value",
    "__ogc_replaces_ipl_value: .long __ogc_replaces_ipl",
    //
    ".section .bss.__ogc_stacks, \"aw\", @nobits",
    ".balign 32",
    ".space 0x4000",
    ".global __ogc_exception_stack_top",
    "__ogc_exception_stack_top:",
    ".space 0x20000",
    ".global __ogc_main_stack_top",
    "__ogc_main_stack_top:",
    // Loaders may start the program with address translation on or off, so this
    // goes to real mode first.
    ".section .text.__ogc_early_init, \"ax\", @progbits",
    ".balign 4",
    "__ogc_early_init:",
    "mflr 3",
    "oris 3, 3, 0x8000",
    "mtlr 3",
    "lis 3, 2f@h",
    "ori 3, 3, 2f@l",
    "clrlwi 3, 3, 1",
    "mtsrr0 3",
    "li 3, 0x3002",
    "mtsrr1 3",
    "rfi",
    "2: li 0, 0",
    // Caches off and invalidated, with the branch units on.
    "lis 3, {hid0}@h",
    "ori 3, 3, {hid0}@l",
    "mtspr 1008, 3",
    "isync",
    "sync",
    "mtspr 1017, 0",
    "sync",
    // Quantized loads and paired singles.
    "lis 3, 0xa000",
    "mtspr 920, 3",
    "isync",
    ".if {wii}",
    "lis 3, 0x8390",
    "mtspr 1011, 3",
    "isync",
    ".endif",
    "lis 3, 0x0020",
    "mtspr 1017, 3",
    ".irp n, 528, 530, 532, 534, 536, 538, 540, 542",
    "mtspr \\n, 0",
    ".endr",
    ".if {wii}",
    ".irp n, 560, 562, 564, 566, 568, 570, 572, 574",
    "mtspr \\n, 0",
    ".endr",
    ".endif",
    // Direct-store segments, which the processor does not support. Any access
    // that no BAT covers faults.
    "lis 3, 0x8000",
    ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15",
    "mtsr \\n, 3",
    ".endr",
    // 256 MB at 0x80000000, cached.
    "li 3, 2",
    "lis 4, 0x8000",
    "ori 4, 4, 0x1fff",
    "mtspr 529, 3",
    "mtspr 528, 4",
    "mtspr 537, 3",
    "mtspr 536, 4",
    ".if {wii}",
    "addis 3, 3, 0x1000",
    "addis 4, 4, 0x1000",
    "mtspr 561, 3",
    "mtspr 560, 4",
    "mtspr 569, 3",
    "mtspr 568, 4",
    ".endif",
    // 256 MB at 0xc0000000, uncached and guarded.
    "li 3, 0x2a",
    "lis 4, 0xc000",
    "ori 4, 4, 0x1fff",
    "mtspr 539, 3",
    "mtspr 538, 4",
    ".if {wii}",
    "addis 3, 3, 0x1000",
    "addis 4, 4, 0x1000",
    "mtspr 571, 3",
    "mtspr 570, 4",
    ".endif",
    ".irp n, 912, 913, 914, 915, 916, 917, 918, 919, 952, 956, 953, 954, 957, 958",
    "mtspr \\n, 0",
    ".endr",
    "3: mfspr 3, 1017",
    "andi. 3, 3, 1",
    "bne 3b",
    "lis 3, 0x8000",
    "mtspr 1017, 3",
    "mfspr 3, 1008",
    "ori 3, 3, 0xc000",
    "mtspr 1008, 3",
    "isync",
    // Floating point registers can only be loaded from memory. Denormals count as
    // zero from here on.
    "stw 0, 0xd0(0)",
    "stw 0, 0xd4(0)",
    "lfd 0, 0xd0(0)",
    "mtfsf 0xff, 0",
    "mtfsb1 29",
    "mflr 3",
    "mtsrr0 3",
    "mfmsr 3",
    "ori 3, 3, 0x30",
    "mtsrr1 3",
    "rfi",
    // The jumps pull the whole function into the instruction cache before the
    // reset, because memory is not available afterwards.
    ".section .text.__ogc_hot_reset, \"ax\", @progbits",
    ".balign 32",
    ".global __ogc_hot_reset",
    "__ogc_hot_reset:",
    "b 11f",
    "19: mfspr 8, 1008",
    "ori 8, 8, 0x8",
    "mtspr 1008, 8",
    "isync",
    "sync",
    "nop",
    "b 12f",
    "11: b 13f",
    "12: mftb 5",
    "14: mftb 6",
    "subf 7, 5, 6",
    "cmplwi 7, 0x1124",
    "blt 14b",
    "nop",
    "b 15f",
    "13: b 16f",
    "15: lis 8, 0xcc00",
    "ori 8, 8, 0x3000",
    "li 4, 3",
    "stw 4, 0x24(8)",
    "stw 3, 0x24(8)",
    "nop",
    "b 17f",
    "16: b 18f",
    "17: nop",
    "b 17b",
    "18: b 19b",
    ".text",
    wii = const cfg!(feature = "wii") as u32,
    hid0 = const 0x0011_0e64_u32,
);

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn args_split_at_zero_bytes() {
        let args: Vec<_> = split_args(b"sd:/app/boot.dol\0--fast\0\0last").collect();
        assert_eq!(args, [&b"sd:/app/boot.dol"[..], b"--fast", b"", b"last"]);
        assert_eq!(split_args(b"").count(), 0);
    }
}
