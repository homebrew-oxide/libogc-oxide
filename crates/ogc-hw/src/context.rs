// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Saved processor state and switching between threads.
//!
//! `SPRG2` holds the context of the running thread and `SPRG3` the one whose
//! values sit in the floating point registers. Those are swapped lazily: a
//! thread runs with floating point off until it uses a register.

use core::ptr;

use crate::interrupt::Guard;
use crate::spr::{self, Msr, num};

/// Processor state of a thread that is not running.
#[doc(alias = "PPCContext")]
#[derive(Clone, Debug)]
#[repr(C, align(8))]
pub struct Context {
    pub pc: u32,
    pub msr: u32,
    pub cr: u32,
    pub lr: u32,
    pub ctr: u32,
    pub xer: u32,
    pub gpr: [u32; 32],
    pub fpscr: u64,
    pub fpr: [u64; 32],
    pub gqr: [u32; 8],
    /// Second halves of the paired singles.
    pub ps: [u64; 32],
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Context>() == 0x2c0);
    assert!(offset_of!(Context, gpr) == 0x018);
    assert!(offset_of!(Context, fpscr) == 0x098);
    assert!(offset_of!(Context, fpr) == 0x0a0);
    assert!(offset_of!(Context, gqr) == 0x1a0);
    assert!(offset_of!(Context, ps) == 0x1c0);
};

/// Machine state of a new thread: interrupts and address translation on.
const THREAD_MSR: Msr = Msr::EE
    .union(Msr::ME)
    .union(Msr::IR)
    .union(Msr::DR)
    .union(Msr::RI);

impl Context {
    pub const fn zeroed() -> Self {
        Self {
            pc: 0,
            msr: 0,
            cr: 0,
            lr: 0,
            ctr: 0,
            xer: 0,
            gpr: [0; 32],
            fpscr: 0,
            fpr: [0; 32],
            gqr: [0; 8],
            ps: [0; 32],
        }
    }

    /// Prepares a context that enters `entry(arg)` on the given stack.
    ///
    /// The small data bases and quantization registers come from the caller, so
    /// paired single conversions keep working in the new thread.
    pub fn for_entry(entry: extern "C" fn(usize) -> !, arg: usize, stack: &mut [u8]) -> Self {
        let mut ctx = Self::zeroed();
        ctx.pc = entry as usize as u32;
        ctx.msr = THREAD_MSR.bits();
        (ctx.gpr[2], ctx.gpr[13]) = small_data_bases();
        ctx.gpr[3] = arg as u32;
        ctx.gqr = quantization();
        // The first frame ends the back chain for stack traces.
        let frame = (stack.len() - 8) & !7;
        stack[frame..frame + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        ctx.gpr[1] = stack[frame..].as_mut_ptr().expose_provenance() as u32;
        ctx
    }

    /// Context that spins with interrupts on. It needs no stack.
    pub fn idle() -> Self {
        extern "C" fn idle() -> ! {
            loop {
                core::hint::spin_loop();
            }
        }
        let mut ctx = Self::zeroed();
        ctx.pc = idle as extern "C" fn() -> ! as usize as u32;
        ctx.msr = THREAD_MSR.bits();
        ctx
    }
}

fn quantization() -> [u32; 8] {
    [
        spr::read::<{ num::GQR0 }>(),
        spr::read::<{ num::GQR1 }>(),
        spr::read::<{ num::GQR2 }>(),
        spr::read::<{ num::GQR3 }>(),
        spr::read::<{ num::GQR4 }>(),
        spr::read::<{ num::GQR5 }>(),
        spr::read::<{ num::GQR6 }>(),
        spr::read::<{ num::GQR7 }>(),
    ]
}

#[cfg(target_arch = "powerpc")]
fn small_data_bases() -> (u32, u32) {
    let (r2, r13);
    // SAFETY: only copies two registers that startup code has set.
    unsafe {
        core::arch::asm!("mr {}, 2", "mr {}, 13", out(reg) r2, out(reg) r13, options(nomem, nostack, preserves_flags))
    };
    (r2, r13)
}

#[cfg(not(target_arch = "powerpc"))]
fn small_data_bases() -> (u32, u32) {
    (0, 0)
}

/// Context of the running thread, or of the interrupted one in a handler.
#[inline]
pub fn current() -> *mut Context {
    ptr::with_exposed_provenance_mut(spr::read::<{ num::SPRG2 }>() as usize)
}

/// Declares that the running code belongs to `ctx`, including the values in the
/// floating point registers.
///
/// # Safety
///
/// `ctx` must stay valid and must not be accessed for as long as the thread
/// exists.
pub unsafe fn adopt(ctx: *mut Context) {
    let addr = ctx.expose_provenance() as u32;
    // SAFETY: the exception handlers expect these two registers to hold contexts.
    unsafe {
        spr::write::<{ num::SPRG2 }>(addr);
        spr::write::<{ num::SPRG3 }>(addr);
    }
}

/// Forgets floating point values that belong to `ctx`, so that its memory can be
/// released.
pub fn release_fpu(ctx: *const Context, _interrupts_off: &Guard) {
    if spr::read::<{ num::SPRG3 }>() as usize == ctx.addr() {
        // SAFETY: a null owner means that the registers hold nothing of value.
        unsafe { spr::write::<{ num::SPRG3 }>(0) };
    }
}

/// Saves the running thread and continues `next`. Returns when something
/// switches back.
///
/// # Safety
///
/// Must not be called from an exception handler. `next` must point to a valid
/// context that was saved by a switch or built by one of the constructors, and
/// that is not running. Both contexts must stay valid while they are not running.
#[inline]
pub unsafe fn switch(next: *mut Context, _interrupts_off: &Guard) {
    // SAFETY: forwarded to the caller.
    unsafe { imp::switch(next) }
}

/// Continues `next` and drops the running thread for good.
///
/// # Safety
///
/// Same as [`switch`].
#[inline]
pub unsafe fn jump(next: *mut Context, _interrupts_off: &Guard) -> ! {
    // SAFETY: forwarded to the caller.
    unsafe { imp::jump(next) }
}

#[cfg(not(target_arch = "powerpc"))]
mod imp {
    use super::Context;

    pub unsafe fn switch(_next: *mut Context) {
        unimplemented!("threads only switch on the console");
    }

    pub unsafe fn jump(_next: *mut Context) -> ! {
        unimplemented!("threads only switch on the console");
    }
}

#[cfg(target_arch = "powerpc")]
mod imp {
    use core::arch::naked_asm;

    use super::Context;

    #[unsafe(naked)]
    pub unsafe extern "C" fn switch(next: *mut Context) {
        naked_asm!(
            "mfsprg 5, 2",
            "stw 1, 0x1c(5)",
            "stw 2, 0x20(5)",
            "stmw 13, 0x4c(5)",
            "mflr 6",
            "stw 6, 0x00(5)",
            "stw 6, 0x0c(5)",
            "mfcr 6",
            "stw 6, 0x08(5)",
            ".irp n, 0, 1, 2, 3, 4, 5, 6, 7",
            "mfspr 6, 912+\\n",
            "stw 6, 0x1a0+4*\\n(5)",
            ".endr",
            "mfmsr 6",
            "stw 6, 0x04(5)",
            // Clear FP and RI: from here on this is exception context.
            "rlwinm 6, 6, 0, 19, 17",
            "rlwinm 6, 6, 0, 31, 29",
            "mtmsr 6",
            "mr 11, 3",
            "b __ogc_context_load",
        )
    }

    #[unsafe(naked)]
    pub unsafe extern "C" fn jump(next: *mut Context) -> ! {
        naked_asm!(
            "mfmsr 6",
            "rlwinm 6, 6, 0, 19, 17",
            "rlwinm 6, 6, 0, 31, 29",
            "mtmsr 6",
            "mr 11, 3",
            "b __ogc_context_load",
        )
    }

    // Entered from the exception vectors with r11 holding the exception number and
    // r11, r12, CR, PC and MSR of the interrupted code in SPRG0, SPRG1 and low
    // memory.
    core::arch::global_asm!(
        ".section .text.__ogc_irq_entry, \"ax\", @progbits",
        ".balign 4",
        ".global __ogc_irq_entry",
        "__ogc_irq_entry:",
        "mfsprg 12, 2",
        ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10",
        "stw \\n, 0x18+4*\\n(12)",
        ".endr",
        "mfsprg 3, 0",
        "mfsprg 4, 1",
        "stw 3, 0x18+4*11(12)",
        "stw 4, 0x18+4*12(12)",
        "stw 13, 0x18+4*13(12)",
        "lis 10, 0x8000",
        "lwz 3, 0xd0(10)",
        "lwz 4, 0xd4(10)",
        "lwz 5, 0xd8(10)",
        "stw 3, 0x00(12)",
        "stw 4, 0x04(12)",
        "stw 5, 0x08(12)",
        "mflr 3",
        "mfctr 4",
        "mfxer 5",
        "stw 3, 0x0c(12)",
        "stw 4, 0x10(12)",
        "stw 5, 0x14(12)",
        "lis 2, _SDA2_BASE_@ha",
        "addi 2, 2, _SDA2_BASE_@l",
        "lis 13, _SDA_BASE_@ha",
        "addi 13, 13, _SDA_BASE_@l",
        "lis 1, __ogc_exception_stack_top@ha",
        "addi 1, 1, __ogc_exception_stack_top@l",
        "stwu 1, -16(1)",
        "mr 3, 11",
        "bl __ogc_interrupt",
        "mr. 11, 3",
        "mfsprg 12, 2",
        "beq+ 3f",
        "stmw 14, 0x18+4*14(12)",
        ".irp n, 0, 1, 2, 3, 4, 5, 6, 7",
        "mfspr 10, 912+\\n",
        "stw 10, 0x1a0+4*\\n(12)",
        ".endr",
        ".global __ogc_context_load",
        "__ogc_context_load:",
        "mtsprg 2, 11",
        "mr 12, 11",
        ".irp n, 0, 1, 2, 3, 4, 5, 6, 7",
        "lwz 10, 0x1a0+4*\\n(12)",
        "mtspr 912+\\n, 10",
        ".endr",
        "lmw 14, 0x18+4*14(12)",
        // Drop a reservation, so that an interrupted atomic update starts over.
        "3: lis 10, __ogc_reservation@ha",
        "addi 10, 10, __ogc_reservation@l",
        "stwcx. 10, 0, 10",
        // Floating point stays on only for the owner of the registers.
        "mfsprg 11, 3",
        "lwz 3, 0x04(12)",
        "cmplw 11, 12",
        "rlwinm 3, 3, 0, 19, 17",
        "bne- 4f",
        "ori 3, 3, 0x2000",
        "4: mtsrr1 3",
        "lwz 3, 0x00(12)",
        "mtsrr0 3",
        "lwz 3, 0x08(12)",
        "mtcr 3",
        "lwz 3, 0x0c(12)",
        "mtlr 3",
        "lwz 3, 0x10(12)",
        "mtctr 3",
        "lwz 3, 0x14(12)",
        "mtxer 3",
        ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        "lwz \\n, 0x18+4*\\n(12)",
        ".endr",
        "lwz 13, 0x18+4*13(12)",
        "lwz 12, 0x18+4*12(12)",
        "rfi",
        ".section .bss.__ogc_reservation, \"aw\", @nobits",
        ".balign 4",
        "__ogc_reservation: .space 4",
        ".text",
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn entry(_: usize) -> ! {
        unreachable!()
    }

    #[test]
    fn entry_context_terminates_the_back_chain() {
        let mut stack = [0u8; 64];
        let ctx = Context::for_entry(entry, 0x55, &mut stack);
        assert_eq!(ctx.gpr[3], 0x55);
        assert_eq!(ctx.msr, 0x9032);
        assert_eq!(stack[56..60], [0xff; 4]);
    }
}
