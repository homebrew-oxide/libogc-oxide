// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Digital signal processor.
//!
//! The crate has no programs for the processor. Callers bring their own, and
//! starting one is unsafe because it can access all memory.

use alloc::boxed::Box;
use alloc::vec::Vec;

pub use ogc_core::dsp::{Event, State};
use ogc_core::dsp::{Image, Tasks};
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

use crate::time;

// SAFETY: this module only names registers without access to memory.
#[allow(unsafe_code)]
pub(crate) const DSP: Block = unsafe { Block::new(mem::IO_DSP) };
const TO_DSP_HIGH: Reg<u16> = DSP.half(0x00);
const TO_DSP_LOW: Reg<u16> = DSP.half(0x02);
const FROM_DSP_HIGH: Reg<u16> = DSP.half(0x04);
const FROM_DSP_LOW: Reg<u16> = DSP.half(0x06);
const CONTROL: Reg<u16> = DSP.half(0x0a);
pub(crate) const AUDIO_DMA_LENGTH: Reg<u16> = DSP.half(0x36);

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Control: u16 {
        #[doc(alias = "DSPCR_RES")]
        const RESET = 0x0001;
        #[doc(alias = "DSPCR_PIINT")]
        const INTERRUPT_DSP = 0x0002;
        #[doc(alias = "DSPCR_HALT")]
        const HALT = 0x0004;
        #[doc(alias = "DSPCR_AIINT")]
        const AUDIO = 0x0008;
        #[doc(alias = "DSPCR_AIINTMSK")]
        const AUDIO_ENABLE = 0x0010;
        #[doc(alias = "DSPCR_ARINT")]
        const ARAM = 0x0020;
        #[doc(alias = "DSPCR_ARINTMSK")]
        const ARAM_ENABLE = 0x0040;
        #[doc(alias = "DSPCR_DSPINT")]
        const DSP = 0x0080;
        #[doc(alias = "DSPCR_DSPINTMSK")]
        const DSP_ENABLE = 0x0100;
        #[doc(alias = "DSPCR_DSPDMA")]
        const DMA_BUSY = 0x0200;
        const BOOTING = 0x0400;
        #[doc(alias = "DSPCR_DSPRESET")]
        const BOOT_FROM_ROM = 0x0800;
        const _ = !0;
    }
}

/// Interrupt flags. Writing one clears it.
const FLAGS: Control = Control::AUDIO.union(Control::ARAM).union(Control::DSP);

/// Changes control bits and keeps the interrupts that wait.
fn change_control(clear: Control, set: Control) {
    interrupt::free(|| CONTROL.modify(|v| v & !(FLAGS | clear).bits() | set.bits()));
}

/// Clears an interrupt flag.
pub(crate) fn acknowledge(flag: Control) {
    change_control(Control::empty(), flag);
}

pub(crate) fn is_set(flag: Control) -> bool {
    CONTROL.read() & flag.bits() != 0
}

/// Function that is called for each interrupt of the processor. It runs as an
/// interrupt handler.
#[doc(alias = "DSPCallback")]
pub type Callback = fn();

struct Job {
    id: u32,
    /// Memory that the processor uses until the task ends.
    _memory: [DmaBuf; 2],
    on_event: Option<Box<dyn FnMut(Task, Event) + Send>>,
}

struct Dsp {
    is_ready: bool,
    callback: Option<Callback>,
    tasks: Tasks,
    jobs: Vec<Job>,
}

static STATE: IrqCell<Dsp> = IrqCell::new(Dsp {
    is_ready: false,
    callback: None,
    tasks: Tasks::new(),
    jobs: Vec::new(),
});

/// Starts the processor. It runs the boot program in its own memory and waits for
/// the first task. Later calls do nothing.
#[doc(alias = "DSP_Init")]
pub fn init() {
    interrupt::free(|| {
        if STATE.with(|s| core::mem::replace(&mut s.is_ready, true)) {
            return;
        }
        irq::set_handler(Irq::DspDsp, Some(on_interrupt));
        irq::enable(IrqMask::DSP_DSP);
        change_control(Control::empty(), Control::BOOT_FROM_ROM);
        change_control(Control::HALT, Control::empty());
    });
}

/// Sets the function for interrupts of the processor. Without one they drive the
/// tasks. Returns the earlier function.
#[doc(alias = "DSP_RegisterCallback")]
pub fn set_callback(callback: Option<Callback>) -> Option<Callback> {
    STATE.with(|s| core::mem::replace(&mut s.callback, callback))
}

#[doc(alias = "__dsp_inthandler")]
fn on_interrupt(_: Irq) {
    acknowledge(Control::DSP);
    match STATE.with(|s| s.callback) {
        Some(callback) => callback(),
        None => serve_task(),
    }
}

/// Whether the processor has not taken the last mail yet.
#[doc(alias = "DSP_CheckMailTo")]
pub fn is_mail_pending() -> bool {
    TO_DSP_HIGH.read() & 0x8000 != 0
}

/// Whether the processor sent a mail.
#[doc(alias = "DSP_CheckMailFrom")]
pub fn has_mail() -> bool {
    FROM_DSP_HIGH.read() & 0x8000 != 0
}

/// Takes the mail of the processor.
#[doc(alias = "DSP_ReadMailFrom")]
pub fn read_mail() -> u32 {
    u32::from(FROM_DSP_HIGH.read()) << 16 | u32::from(FROM_DSP_LOW.read())
}

/// Waits for a mail of the processor and takes it.
pub fn wait_mail() -> u32 {
    while !has_mail() {}
    read_mail()
}

/// The last mail to the processor. The top bit tells whether it is still there.
#[doc(alias = "DSP_ReadCPUtoDSP")]
pub fn sent_mail() -> u32 {
    u32::from(TO_DSP_HIGH.read()) << 16 | u32::from(TO_DSP_LOW.read())
}

/// Sends a mail to the processor. The top bit does not arrive.
///
/// # Safety
///
/// Programs take addresses from mails. The program that runs must not write to
/// memory in use because of this one.
#[doc(alias = "DSP_SendMailTo")]
#[allow(unsafe_code)]
pub unsafe fn send_mail(mail: u32) {
    post(mail);
}

fn post(mail: u32) {
    TO_DSP_HIGH.write((mail >> 16) as u16);
    TO_DSP_LOW.write(mail as u16);
}

fn post_all(mails: &[u32]) {
    for &mail in mails {
        post(mail);
        while is_mail_pending() {}
    }
}

/// Interrupts the program on the processor.
#[doc(alias = "DSP_AssertInt")]
pub fn interrupt() {
    change_control(Control::empty(), Control::INTERRUPT_DSP);
}

/// Restarts the processor with its boot program.
#[doc(alias = "DSP_Reset")]
pub fn reset() {
    change_control(Control::empty(), Control::BOOT_FROM_ROM | Control::RESET);
}

/// Stops the processor until [`resume`].
#[doc(alias = "DSP_Halt")]
pub fn halt() {
    change_control(Control::empty(), Control::HALT);
}

/// Lets the processor go on after [`halt`].
#[doc(alias = "DSP_Unhalt")]
pub fn resume() {
    change_control(Control::HALT, Control::empty());
}

/// Whether a transfer between main memory and audio memory runs.
#[doc(alias = "DSP_GetDMAStatus")]
pub fn is_dma_busy() -> bool {
    is_set(Control::DMA_BUSY)
}

/// Program for the processor and how to run it.
#[doc(alias = "dsptask_t")]
#[doc(alias = "_dsp_task")]
#[derive(Debug)]
pub struct Program {
    /// Programs with a low number are more important.
    pub priority: u32,
    /// Instructions, in the byte order of the processor.
    pub code: DmaBuf,
    /// Where the instructions go in the processor's memory.
    pub code_address: u16,
    /// Room for the data of the program while others run.
    pub data: DmaBuf,
    /// Where that data is in the processor's memory.
    pub data_address: u16,
    /// Address of the first instruction.
    pub start: u16,
    /// Address where the program goes on after others ran.
    pub resume: u16,
}

/// Program that was handed to the processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task(u32);

impl Task {
    /// Adds a program to the ones that take turns on the processor. An interrupt
    /// handler calls `on_event` with news about it.
    ///
    /// The programs have to follow the protocol for tasks, and must offer to make
    /// room from time to time. Call [`init`] first.
    ///
    /// # Safety
    ///
    /// The program must only write to memory that it may use, which includes its
    /// own `data`.
    #[doc(alias = "DSP_AddTask")]
    #[doc(alias = "DSPTaskCallback")]
    #[allow(unsafe_code)]
    pub unsafe fn start(
        program: Program,
        on_event: impl FnMut(Task, Event) + Send + 'static,
    ) -> Task {
        let image = |buf: &DmaBuf, target| {
            buf.flush();
            Image {
                memory: buf.physical(),
                len: buf.padded().len() as u32,
                target,
            }
        };
        let task = ogc_core::dsp::Task {
            priority: program.priority,
            code: image(&program.code, program.code_address),
            data: image(&program.data, program.data_address),
            start: program.start,
            resume: program.resume,
        };
        let on_event = Box::new(on_event);
        let (id, boot) = STATE.with(|s| {
            let (id, boot) = s.tasks.add(task);
            s.jobs.push(Job {
                id,
                _memory: [program.code, program.data],
                on_event: Some(on_event),
            });
            (id, boot)
        });
        if let Some(mails) = boot {
            // The boot program announces itself. What it says does not matter.
            wait_mail();
            post_all(&mails);
        }
        Task(id)
    }

    /// What the task is doing.
    pub fn state(self) -> State {
        STATE.with(|s| s.tasks.state(self.0))
    }

    /// Ends the task the next time it offers to make room.
    #[doc(alias = "DSP_CancelTask")]
    pub fn cancel(self) {
        STATE.with(|s| s.tasks.cancel(self.0));
    }

    /// Asks for this task to run next. That works for the running task and for
    /// ones that are more important. Returns whether it did.
    #[doc(alias = "DSP_AssertTask")]
    pub fn prefer(self) -> bool {
        let (is_next, interrupts) = STATE.with(|s| s.tasks.prefer(self.0));
        if interrupts {
            interrupt();
        }
        is_next
    }
}

fn notify(news: Option<(u32, Event)>) {
    let Some((id, event)) = news else { return };
    let job = |s: &mut Dsp| s.jobs.iter().position(|job| job.id == id);
    let on_event = STATE.with(|s| job(s).and_then(|at| s.jobs[at].on_event.take()));
    // The function may use its task, so it runs outside of the cell.
    if let Some(mut on_event) = on_event {
        on_event(Task(id), event);
        STATE.with(|s| {
            if let Some(at) = job(s) {
                s.jobs[at].on_event = Some(on_event);
            }
        });
    }
}

fn serve_task() {
    let mail = wait_mail();
    let step = STATE.with(|s| s.tasks.handle(mail));
    notify(step.before);
    post_all(&step.mails);
    if let Some((id, Event::Finished)) = step.before {
        let ended = STATE.with(|s| {
            let at = s.jobs.iter().position(|job| job.id == id);
            at.map(|at| s.jobs.swap_remove(at))
        });
        drop(ended);
    }
    notify(step.after);
}

/// Loads a program of at most 1024 bytes through the reset vector, runs it until
/// it sends a mail, and leaves the processor stopped. This brings audio memory
/// into a known state after another program used it.
///
/// # Safety
///
/// The program must not write to memory in use. For a moment the start of the
/// second 16 MB of memory holds the program, so nothing there may be in use by
/// this function's caller, by devices or as code.
#[doc(alias = "__dsp_bootstrap")]
#[cfg(target_arch = "powerpc")]
#[allow(unsafe_code)]
pub unsafe fn bootstrap(program: &[u8]) {
    const TRANSFER: Reg<u32> = DSP.word(0x20);
    const TRANSFER_ARAM: Reg<u32> = DSP.word(0x24);
    const TRANSFER_LENGTH: Reg<u32> = DSP.word(0x28);
    const ARAM_SIZE: Reg<u16> = DSP.half(0x12);
    const VECTOR: u32 = 0x0100_0000;
    const STOPPED: Control = Control::BOOT_FROM_ROM.union(FLAGS).union(Control::HALT);

    assert!(program.len() <= 1024, "the program is too large");
    let _guard = interrupt::disable();
    let vector = core::ptr::with_exposed_provenance_mut::<u8>(mem::cached(VECTOR) as usize);
    // SAFETY: the memory exists, and the caller promises that nothing uses it now.
    let vector = unsafe { core::slice::from_raw_parts_mut(vector, 1024) };
    let saved = DmaBuf::copy_of(vector);
    vector[..program.len()].copy_from_slice(program);
    ogc_hw::cache::flush_slice(vector);

    let restart = || {
        CONTROL.write(STOPPED.bits());
        CONTROL.modify(|v| v | Control::RESET.bits());
        while is_set(Control::RESET) {}
    };
    ARAM_SIZE.write(0x43);
    restart();
    TO_DSP_HIGH.write(0);
    while has_mail() {
        read_mail();
    }
    let transfer = || {
        TRANSFER.write(VECTOR);
        TRANSFER_ARAM.write(0);
        TRANSFER_LENGTH.write(32);
        while !is_set(Control::ARAM) {}
        CONTROL.write(CONTROL.read());
    };
    transfer();
    let start = time::tick();
    while time::tick().wrapping_sub(start) < 2194 {}
    transfer();
    CONTROL.modify(|v| v & !Control::BOOT_FROM_ROM.bits());
    while is_set(Control::BOOTING) {}
    CONTROL.modify(|v| v & !Control::HALT.bits());
    wait_mail();
    CONTROL.modify(|v| v | Control::HALT.bits());
    restart();
    vector.copy_from_slice(&saved);
}

/// Stops the processor and all its transfers.
#[doc(alias = "__dsp_shutdown")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn shut_down() {
    let control = || Control::from_bits_retain(CONTROL.read());
    CONTROL.write((Control::BOOT_FROM_ROM | Control::HALT).bits());
    AUDIO_DMA_LENGTH.modify(|v| v & !0x8000);
    while control().intersects(Control::BOOTING | Control::DMA_BUSY) {}
    let stopped =
        Control::BOOT_FROM_ROM | Control::DSP | Control::ARAM | Control::AUDIO | Control::HALT;
    CONTROL.write(stopped.bits());
    TO_DSP_HIGH.write(0);
    while FROM_DSP_HIGH.read() & 0x8000 != 0 {
        FROM_DSP_LOW.read();
    }
    let start = time::tick();
    while time::tick().wrapping_sub(start) < 44 {}
    CONTROL.modify(|v| v | Control::RESET.bits());
    while control().contains(Control::RESET) {}
}
