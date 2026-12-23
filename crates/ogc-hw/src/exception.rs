// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Exception vectors and handlers.

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::context::Context;
use crate::interrupt::IrqCell;

/// Exceptions of the processor, numbered by their vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Exception {
    Reset = 1,
    MachineCheck = 2,
    /// Data access to an address that is not mapped.
    Dsi = 3,
    /// Instruction fetch from an address that is not mapped.
    Isi = 4,
    Interrupt = 5,
    Alignment = 6,
    /// Illegal instruction or trap.
    Program = 7,
    FloatingPoint = 8,
    Decrementer = 9,
    SystemCall = 12,
    Trace = 13,
    PerformanceMonitor = 15,
    Breakpoint = 19,
}

impl Exception {
    pub const ALL: [Self; 13] = [
        Self::Reset,
        Self::MachineCheck,
        Self::Dsi,
        Self::Isi,
        Self::Interrupt,
        Self::Alignment,
        Self::Program,
        Self::FloatingPoint,
        Self::Decrementer,
        Self::SystemCall,
        Self::Trace,
        Self::PerformanceMonitor,
        Self::Breakpoint,
    ];

    pub fn from_number(number: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|e| *e as u32 == number)
    }

    /// Name for an error screen.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Reset => "System Reset",
            Self::MachineCheck => "Machine Check",
            Self::Dsi => "DSI",
            Self::Isi => "ISI",
            Self::Interrupt => "Interrupt",
            Self::Alignment => "Alignment",
            Self::Program => "Program",
            Self::FloatingPoint => "Floating Point",
            Self::Decrementer => "Decrementer",
            Self::SystemCall => "System Call",
            Self::Trace => "Trace",
            Self::PerformanceMonitor => "Performance",
            Self::Breakpoint => "IABR",
        }
    }
}

/// Called for exceptions that nothing else handles. Execution continues with the
/// possibly changed context when it returns.
#[doc(alias = "PPCExcptPanicFn")]
pub type PanicFn = fn(exception: u32, context: &mut Context);

static PANIC: AtomicUsize = AtomicUsize::new(0);

/// Replaces the handler for unexpected exceptions.
#[doc(alias = "PPCExcptCurPanicFn")]
pub fn set_panic_handler(handler: PanicFn) {
    PANIC.store(handler as usize, Relaxed);
}

#[cfg_attr(target_arch = "powerpc", unsafe(no_mangle))]
extern "C" fn __ogc_exception(number: u32, context: &mut Context) {
    let handler = PANIC.load(Relaxed);
    if handler == 0 {
        loop {
            core::hint::spin_loop();
        }
    }
    // SAFETY: only `set_panic_handler` stores a value, and it takes this type.
    let handler = unsafe { core::mem::transmute::<usize, PanicFn>(handler) };
    handler(number, context);
}

/// What the kernel does around interrupts.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// Serves the decrementer exception.
    pub decrementer: fn(),
    /// Called after an interrupt was served. Returns the context to continue, or
    /// null for the interrupted one.
    pub reschedule: fn() -> *mut Context,
}

static HOOKS: IrqCell<Option<Hooks>> = IrqCell::new(None);

/// Installs the kernel.
///
/// # Safety
///
/// `reschedule` must only return contexts that [`switch`](crate::context::switch)
/// would accept.
pub unsafe fn set_hooks(hooks: Hooks) {
    HOOKS.with(|h| *h = Some(hooks));
}

#[cfg_attr(target_arch = "powerpc", unsafe(no_mangle))]
extern "C" fn __ogc_interrupt(number: u32) -> *mut Context {
    let hooks = HOOKS.with(|h| *h);
    if number == Exception::Decrementer as u32 {
        if let Some(hooks) = hooks {
            (hooks.decrementer)();
        }
    } else {
        crate::irq::dispatch();
    }
    hooks.map_or(core::ptr::null_mut(), |hooks| (hooks.reschedule)())
}

/// Code address that the vectors jump to.
///
/// It runs with interrupts off, the exception number in r11, and r11, r12, CR,
/// PC and MSR of the interrupted code in SPRG0, SPRG1 and low memory.
#[doc(alias = "PPCExcptHandlerFn")]
pub type Handler = unsafe extern "C" fn();

/// Table that the vectors read, which must sit in the first 32 KB of memory.
#[cfg(target_arch = "powerpc")]
const TABLE: *mut u32 = core::ptr::with_exposed_provenance_mut(0x8000_3000);

/// Replaces the handler of an exception. Floating point has a fixed handler.
///
/// # Safety
///
/// `handler` must follow the protocol described at [`Handler`].
#[doc(alias = "PPCExcptSetHandler")]
#[cfg(target_arch = "powerpc")]
pub unsafe fn set_handler(exception: Exception, handler: Handler) {
    // SAFETY: the table has an entry for each exception number.
    unsafe {
        TABLE
            .add(exception as usize)
            .write_volatile(handler as usize as u32)
    };
}

/// Address of the current handler of an exception.
#[doc(alias = "PPCExcptGetHandler")]
#[cfg(target_arch = "powerpc")]
pub fn handler(exception: Exception) -> usize {
    // SAFETY: the table has an entry for each exception number.
    unsafe { TABLE.add(exception as usize).read_volatile() as usize }
}

#[cfg(target_arch = "powerpc")]
unsafe extern "C" {
    static __ogc_vector: [u32; 0];
    static __ogc_vector_end: [u32; 0];
    static __ogc_vector_fpu: [u32; 0];
    static __ogc_vector_fpu_end: [u32; 0];

    fn __ogc_irq_entry();
    /// Handler that reports the exception to the panic handler.
    #[doc(alias = "PPCExcptDefaultHandler")]
    #[link_name = "__ogc_default_handler"]
    pub fn default_handler();
    /// Handler for system calls, which waits for memory like `full_sync`.
    #[doc(alias = "PPCExcptDefaultScHandler")]
    #[link_name = "__ogc_system_call_handler"]
    pub fn system_call_handler();
}

/// Installs the exception vectors and the default handlers.
///
/// # Safety
///
/// Must run once during startup, with interrupts off.
#[doc(alias = "PPCExcptInit")]
#[cfg(target_arch = "powerpc")]
pub unsafe fn init() {
    use crate::mem;
    use core::ptr::{self, addr_of};

    let vectors: *mut u32 = ptr::with_exposed_provenance_mut(mem::LOW_MEM as usize);
    for exception in Exception::ALL {
        let number = exception as usize;
        // SAFETY: the templates are shorter than the 256 bytes of a vector, and
        // nothing else uses this memory.
        unsafe {
            let (start, end) = if exception == Exception::FloatingPoint {
                (addr_of!(__ogc_vector_fpu), addr_of!(__ogc_vector_fpu_end))
            } else {
                (addr_of!(__ogc_vector), addr_of!(__ogc_vector_end))
            };
            let vector = vectors.add(number * 0x40);
            let words = (end.addr() - start.addr()) / 4;
            ptr::copy_nonoverlapping(start.cast::<u32>(), vector, words);
            if exception != Exception::FloatingPoint {
                // The instruction that loads the exception number.
                *vector.add(11) |= number as u32;
            }
        }
        // SAFETY: these handlers are written for the vectors.
        unsafe {
            match exception {
                Exception::FloatingPoint => {}
                Exception::Interrupt | Exception::Decrementer => {
                    set_handler(exception, __ogc_irq_entry)
                }
                Exception::SystemCall => set_handler(exception, system_call_handler),
                _ => set_handler(exception, default_handler),
            }
        }
    }
    crate::cache::flush_no_sync(mem::LOW_MEM as usize, 0x3000);
    crate::cache::invalidate_instructions(mem::LOW_MEM as usize, 0x3000);
    crate::spr::sync();
    crate::spr::isync();
}

#[cfg(target_arch = "powerpc")]
core::arch::global_asm!(
    // The vectors run with address translation off and may only touch the first
    // 32 KB. Low memory at 0xd0 holds PC, MSR, CR and GQR0 meanwhile.
    ".section .text.__ogc_vector, \"ax\", @progbits",
    ".balign 4",
    ".global __ogc_vector",
    "__ogc_vector:",
    "mtsprg 0, 11",
    "mtsprg 1, 12",
    "mfcr 11",
    "stw 11, 0xd8(0)",
    "mfsrr0 11",
    "mfsrr1 12",
    "stw 11, 0xd0(0)",
    "stw 12, 0xd4(0)",
    "mfmsr 11",
    "ori 11, 11, 0x30",
    "mtsrr1 11",
    "li 11, 0",
    // An exception inside of an exception cannot be handled.
    "andi. 12, 12, 0x2",
    "beq 2f",
    "li 12, 0x3000",
    "rlwimi 12, 11, 2, 20, 29",
    "lwz 12, 0(12)",
    "mtsrr0 12",
    "rfi",
    "2: lis 12, __ogc_default_handler@h",
    "ori 12, 12, __ogc_default_handler@l",
    "mtsrr0 12",
    "rfi",
    ".global __ogc_vector_end",
    "__ogc_vector_end:",
    //
    ".global __ogc_vector_fpu",
    "__ogc_vector_fpu:",
    "mtsprg 0, 11",
    "mtsprg 1, 12",
    "mfcr 11",
    "stw 11, 0xd8(0)",
    "mfsrr1 12",
    "ori 12, 12, 0x2000",
    "mtsrr1 12",
    "andi. 11, 12, 0x2",
    "beq 2f",
    // The registers still hold the values of this thread, so turning floating
    // point on is enough.
    "mfsprg 11, 2",
    "mfsprg 12, 3",
    "cmplw 2, 11, 12",
    "bne 2, 2f",
    "lwz 11, 0xd8(0)",
    "mtcr 11",
    "mfsprg 11, 0",
    "mfsprg 12, 1",
    "rfi",
    "2: mfsrr0 11",
    "mfsrr1 12",
    "stw 12, 0xd4(0)",
    "mfspr 12, 912",
    "stw 12, 0xdc(0)",
    "li 12, 0",
    "mtspr 912, 12",
    "lis 12, __ogc_fpu_handler@h",
    "ori 12, 12, __ogc_fpu_handler@l",
    "mtsrr0 12",
    "mfmsr 12",
    "ori 12, 12, 0x2030",
    "mtsrr1 12",
    "lwz 12, 0xd4(0)",
    "rfi",
    ".global __ogc_vector_fpu_end",
    "__ogc_vector_fpu_end:",
    // Swaps the floating point registers. `cr0` still says whether the vector was
    // entered from an exception handler.
    ".section .text.__ogc_fpu_handler, \"ax\", @progbits",
    ".balign 4",
    "__ogc_fpu_handler:",
    "mtsrr0 11",
    "mtsrr1 12",
    "mfsprg 11, 2",
    "mfsprg 12, 3",
    "cmpwi 2, 12, 0",
    "beq- 2, 2f",
    // The assembler does not know psq_st and psq_l.
    ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31",
    "stfd \\n, 0xa0+8*\\n(12)",
    ".long (60<<26)|(\\n<<21)|(12<<16)|(0x1c0+8*\\n)",
    ".endr",
    "mffs 0",
    "stfd 0, 0x98(12)",
    // A handler gets free registers and leaves them without an owner.
    "2: bne+ 3f",
    "li 11, 0",
    "b 4f",
    "3: cmpwi 2, 11, 0",
    "beq- 2, 4f",
    "lfd 0, 0x98(11)",
    "mtfsf 0xff, 0",
    ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31",
    ".long (56<<26)|(\\n<<21)|(11<<16)|(0x1c0+8*\\n)",
    "lfd \\n, 0xa0+8*\\n(11)",
    ".endr",
    "4: mtsprg 3, 11",
    "lis 12, 0x8000",
    "lwz 11, 0xd8(12)",
    "mtcr 11",
    "lwz 11, 0xdc(12)",
    "mtspr 912, 11",
    "mfsprg 11, 0",
    "mfsprg 12, 1",
    "rfi",
    //
    ".section .text.__ogc_system_call_handler, \"ax\", @progbits",
    ".balign 4",
    ".global __ogc_system_call_handler",
    "__ogc_system_call_handler:",
    "lis 11, 0x8000",
    "lwz 12, 0xd0(11)",
    "mtsrr0 12",
    "lwz 12, 0xd4(11)",
    "mtsrr1 12",
    "lwz 12, 0xd8(11)",
    "mtcr 12",
    "mfspr 11, 1008",
    "ori 12, 11, 0x8",
    "mtspr 1008, 12",
    "isync",
    "sync",
    "mtspr 1008, 11",
    "isync",
    "mfsprg 11, 0",
    "mfsprg 12, 1",
    "rfi",
    // Entered with `cr0` equal for an exception inside of an exception, which
    // keeps using the stack it is on.
    ".section .text.__ogc_default_handler, \"ax\", @progbits",
    ".balign 4",
    ".global __ogc_default_handler",
    "__ogc_default_handler:",
    "mr 12, 1",
    "beq- 2f",
    "lis 1, __ogc_exception_stack_top@ha",
    "addi 1, 1, __ogc_exception_stack_top@l",
    "2: stwu 1, -0x2e0(1)",
    "stw 0, 0x20+0x18(1)",
    ".irp n, 2, 3, 4, 5, 6, 7, 8, 9, 10",
    "stw \\n, 0x20+0x18+4*\\n(1)",
    ".endr",
    "stmw 13, 0x20+0x18+4*13(1)",
    "mfsprg 4, 0",
    "mfsprg 5, 1",
    "stw 12, 0x20+0x18+4*1(1)",
    "stw 4, 0x20+0x18+4*11(1)",
    "stw 5, 0x20+0x18+4*12(1)",
    "lis 10, 0x8000",
    "lwz 3, 0xd0(10)",
    "lwz 4, 0xd4(10)",
    "lwz 5, 0xd8(10)",
    "stw 3, 0x20+0x00(1)",
    "stw 4, 0x20+0x04(1)",
    "stw 5, 0x20+0x08(1)",
    "mflr 3",
    "mfctr 4",
    "mfxer 5",
    "stw 3, 0x20+0x0c(1)",
    "stw 4, 0x20+0x10(1)",
    "stw 5, 0x20+0x14(1)",
    "lis 2, _SDA2_BASE_@ha",
    "addi 2, 2, _SDA2_BASE_@l",
    "lis 13, _SDA_BASE_@ha",
    "addi 13, 13, _SDA_BASE_@l",
    // Makes the lazy switch save the registers of the interrupted thread.
    "stfd 0, 0x10(1)",
    "mr 3, 11",
    "addi 4, 1, 0x20",
    "bl __ogc_exception",
    "lwz 3, 0x20+0x00(1)",
    "mtsrr0 3",
    "lwz 3, 0x20+0x04(1)",
    "mtsrr1 3",
    "lwz 3, 0x20+0x08(1)",
    "mtcr 3",
    "lwz 3, 0x20+0x0c(1)",
    "mtlr 3",
    "lwz 3, 0x20+0x10(1)",
    "mtctr 3",
    "lwz 3, 0x20+0x14(1)",
    "mtxer 3",
    "lwz 0, 0x20+0x18(1)",
    "lmw 2, 0x20+0x18+4*2(1)",
    "lwz 1, 0x20+0x18+4*1(1)",
    "rfi",
    ".text",
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_round_trip() {
        for exception in Exception::ALL {
            assert_eq!(Exception::from_number(exception as u32), Some(exception));
        }
        assert_eq!(Exception::from_number(10), None);
    }
}
