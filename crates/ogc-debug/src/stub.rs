// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::num::NonZeroU32;

use ogc_hw::context::Context;
use ogc_hw::exception::Exception;
use ogc_hw::spr::Msr;

use crate::breakpoints::Breakpoints;
use crate::packet::{self, BUFFER_SIZE, Connection, Disconnected, MAX_TEXT, Reply, digit};

/// Number that the debugger knows a thread by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadId(pub NonZeroU32);

/// The stopped program.
pub trait Target {
    /// Copies memory. Returns `false` when the program could not read it either.
    /// The address has its highest bit set.
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> bool;

    /// Exchanges an instruction, also in the instruction cache, and returns the
    /// former one. Returns `None` when there cannot be code at the address.
    fn replace_instruction(&mut self, address: u32, instruction: u32) -> Option<u32>;

    /// The thread that was running.
    #[doc(alias = "gdbstub_getcurrentthread")]
    fn current_thread(&self) -> ThreadId;

    /// The thread after another one, or the first thread.
    #[doc(alias = "gdbstub_getnextthread")]
    fn next_thread(&self, previous: Option<ThreadId>) -> Option<ThreadId>;

    /// Saved state of a thread, or `None` if there is no such thread. Only the
    /// floating point registers have to be right for the thread that was running.
    #[doc(alias = "gdbstub_indextoid")]
    fn context(&self, thread: ThreadId) -> Option<Context>;
}

/// Reason for a stop, with the numbers of the remote protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Signal {
    Hangup = 1,
    Interrupt = 2,
    Trap = 5,
    FloatingPoint = 8,
    Bus = 10,
    Segmentation = 11,
    SystemCall = 12,
    Alarm = 14,
}

impl Signal {
    #[doc(alias = "computeSignal")]
    pub fn from_exception(number: u32) -> Self {
        match Exception::from_number(number) {
            Some(Exception::MachineCheck | Exception::Dsi) => Self::Segmentation,
            Some(Exception::Isi | Exception::Alignment) => Self::Bus,
            Some(Exception::Interrupt) => Self::Interrupt,
            Some(Exception::Program | Exception::Trace | Exception::Breakpoint) => Self::Trap,
            Some(Exception::FloatingPoint) => Self::FloatingPoint,
            Some(Exception::Decrementer) => Self::Alarm,
            Some(Exception::SystemCall) => Self::SystemCall,
            Some(Exception::Reset | Exception::PerformanceMonitor) | None => Self::Hangup,
        }
    }
}

/// Numbers of registers in the protocol.
#[doc(alias = "SP_REGNUM")]
const STACK_POINTER: u8 = 1;
#[doc(alias = "PC_REGNUM")]
const PC: u8 = 64;

/// Threads in one answer to `qL`.
#[doc(alias = "QM_MAXTHREADS")]
const MAX_LISTED: usize = 20;

/// Entry that loaders leave behind for the end of a program.
const LOADER: u32 = 0x8000_1800;

/// Side of the program in a debugging session.
///
/// It holds its buffers itself and needs no heap. It is meant for a `static`.
#[derive(Debug)]
pub struct Stub<C> {
    connection: C,
    command: [u8; BUFFER_SIZE],
    reply: Reply,
    breakpoints: Breakpoints,
    /// The debugger let the program continue and waits for the next stop.
    is_awaited: bool,
    /// Where the next part of the thread list starts.
    unlisted: Option<ThreadId>,
}

impl<C: Connection> Stub<C> {
    pub const fn new(connection: C) -> Self {
        Self {
            connection,
            command: [0; BUFFER_SIZE],
            reply: Reply::new(),
            breakpoints: Breakpoints::new(),
            is_awaited: false,
            unlisted: None,
        }
    }

    /// Serves the debugger after an exception. The arguments are those of the
    /// panic handler, and the program continues with `context` afterwards.
    ///
    /// An error means that there is no debugger and that the exception is still
    /// unhandled. When the connection breaks later, the breakpoints are removed
    /// and the program continues.
    #[doc(alias = "c_debug_handler")]
    pub fn handle(
        &mut self,
        target: &mut impl Target,
        exception: u32,
        context: &mut Context,
    ) -> Result<(), Disconnected> {
        self.connection.open()?;
        let action = self
            .serve(target, Signal::from_exception(exception), context)
            .unwrap_or(Action::Detach);

        self.is_awaited = matches!(action, Action::Continue | Action::Step);
        if self.is_awaited {
            self.connection.pause();
        } else {
            self.breakpoints.clear(target);
            self.connection.close();
        }
        if action == Action::Kill {
            context.pc = LOADER;
        }
        let mut msr = Msr::from_bits_retain(context.msr);
        msr.set(Msr::SE, action == Action::Step);
        // The registers have to be loaded again if this code has used them.
        if msr.contains(Msr::RI) {
            msr.remove(Msr::FP);
        }
        context.msr = msr.bits();
        Ok(())
    }

    fn serve(
        &mut self,
        target: &mut impl Target,
        signal: Signal,
        context: &mut Context,
    ) -> Result<Action, Disconnected> {
        let thread = target.current_thread();
        let mut stop = Stop {
            target,
            context,
            signal,
            thread,
            selected: thread,
            reply: &mut self.reply,
            breakpoints: &mut self.breakpoints,
            unlisted: &mut self.unlisted,
        };
        if self.is_awaited {
            stop.report();
            stop.reply.send(&mut self.connection)?;
        }
        if stop.breakpoints.is_foreign(stop.target, stop.context.pc) {
            stop.context.pc += 4;
        }
        loop {
            let len = packet::receive(&mut self.connection, &mut self.command)?;
            let action = stop.run(&self.command[..len]);
            if matches!(action, Action::Answer | Action::Detach) {
                stop.reply.send(&mut self.connection)?;
            }
            if action != Action::Answer {
                return Ok(action);
            }
        }
    }
}

/// What follows a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Answer,
    Continue,
    Step,
    Detach,
    Kill,
}

/// Number in an error answer.
struct Refusal(u8);

/// One stop of the program.
struct Stop<'a, T> {
    target: &'a mut T,
    context: &'a mut Context,
    signal: Signal,
    /// The thread that was running.
    thread: ThreadId,
    /// The thread whose registers the debugger wants to see.
    selected: ThreadId,
    reply: &'a mut Reply,
    breakpoints: &'a mut Breakpoints,
    unlisted: &'a mut Option<ThreadId>,
}

impl<T: Target> Stop<'_, T> {
    fn run(&mut self, command: &[u8]) -> Action {
        self.reply.clear();
        let Some((kind, arguments)) = command.split_first() else {
            return Action::Answer;
        };
        let arguments = Arguments(arguments);
        let result = match kind {
            b'?' => {
                self.report();
                Ok(())
            }
            b'D' => {
                self.reply.text(b"OK");
                return Action::Detach;
            }
            b'k' => return Action::Kill,
            b'c' => return Action::Continue,
            b's' => return Action::Step,
            b'g' => self.registers(),
            b'm' => self.memory(arguments),
            b'q' => self.query(arguments),
            b'H' => self.select(arguments),
            b'T' => self.is_alive(arguments),
            b'Z' => self.insert_breakpoint(arguments),
            b'z' => self.remove_breakpoint(arguments),
            // An empty answer tells that a command is unknown.
            _ => Ok(()),
        };
        if let Err(Refusal(number)) = result {
            self.reply.clear();
            self.reply.text(b"E");
            self.reply.hex(number.into(), 2);
        }
        Action::Answer
    }

    #[doc(alias = "gdbstub_report_exception")]
    fn report(&mut self) {
        self.reply.clear();
        self.reply.text(b"T");
        self.reply.hex(self.signal as u64, 2);
        for (number, value) in [(STACK_POINTER, self.context.gpr[1]), (PC, self.context.pc)] {
            self.reply.hex(number.into(), 2);
            self.reply.text(b":");
            self.reply.hex(value.into(), 8);
            self.reply.text(b";");
        }
        self.reply.text(b"thread:");
        self.reply.number(self.thread.0.get());
        self.reply.text(b";");
    }

    fn registers(&mut self) -> Result<(), Refusal> {
        let saved = self.target.context(self.selected).ok_or(Refusal(1))?;
        let context = if self.selected == self.thread {
            &*self.context
        } else {
            &saved
        };
        for value in context.gpr {
            self.reply.hex(value.into(), 8);
        }
        for value in saved.fpr {
            self.reply.hex(value, 16);
        }
        let special = [
            context.pc,
            context.msr,
            context.cr,
            context.lr,
            context.ctr,
            context.xer,
            saved.fpscr as u32,
        ];
        for value in special {
            self.reply.hex(value.into(), 8);
        }
        Ok(())
    }

    fn memory(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        let refused = Refusal(0);
        let (Some(address), Some(b','), Some(len)) =
            (arguments.number(), arguments.byte(), arguments.number())
        else {
            return Err(refused);
        };
        // Only addresses in the upper half are mapped.
        if address >> 31 == 0 || len as usize > MAX_TEXT / 2 || address.checked_add(len).is_none() {
            return Err(refused);
        }
        let mut data = [0; MAX_TEXT / 2];
        let data = &mut data[..len as usize];
        if !self.target.read_memory(address, data) {
            return Err(refused);
        }
        for byte in data {
            self.reply.hex((*byte).into(), 2);
        }
        Ok(())
    }

    fn select(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        if arguments.byte() == Some(b'g') {
            self.selected = match arguments.thread().ok_or(Refusal(1))? {
                None => self.thread,
                Some(thread) => self.known(thread)?,
            };
        }
        self.reply.text(b"OK");
        Ok(())
    }

    fn is_alive(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        let thread = arguments.thread().ok_or(Refusal(1))?;
        self.known(thread.ok_or(Refusal(2))?)?;
        self.reply.text(b"OK");
        Ok(())
    }

    fn known(&self, thread: ThreadId) -> Result<ThreadId, Refusal> {
        self.target
            .context(thread)
            .map(|_| thread)
            .ok_or(Refusal(2))
    }

    fn insert_breakpoint(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        let place = arguments.breakpoint().ok_or(Refusal(1))?;
        if place.kind != 0 {
            return Err(Refusal(2));
        }
        if !place.holds_instruction() {
            return Err(Refusal(3));
        }
        if !self.breakpoints.insert(self.target, place.address) {
            return Err(Refusal(4));
        }
        self.reply.text(b"OK");
        Ok(())
    }

    fn remove_breakpoint(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        let place = arguments.breakpoint().ok_or(Refusal(1))?;
        if place.kind != 0 {
            return Ok(());
        }
        if !place.holds_instruction() {
            return Err(Refusal(2));
        }
        if !self.breakpoints.remove(self.target, place.address) {
            return Err(Refusal(3));
        }
        self.reply.text(b"OK");
        Ok(())
    }

    #[doc(alias = "process_query")]
    fn query(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        match arguments.byte() {
            Some(b'C') => {
                self.reply.text(b"QC");
                self.reply.number(self.thread.0.get());
            }
            Some(b'P') => self.describe_thread(arguments)?,
            Some(b'L') => self.list_threads(arguments)?,
            Some(b'f') if arguments.0.starts_with(b"ThreadInfo") => {
                *self.unlisted = self.target.next_thread(None);
                self.continue_thread_list();
            }
            Some(b's') if arguments.0.starts_with(b"ThreadInfo") => self.continue_thread_list(),
            _ => {}
        }
        Ok(())
    }

    fn continue_thread_list(&mut self) {
        let mut mark = b"m";
        while let Some(thread) = *self.unlisted
            && self.reply.room() > 9
        {
            self.reply.text(mark);
            self.reply.number(thread.0.get());
            *self.unlisted = self.target.next_thread(Some(thread));
            mark = b",";
        }
        if mark == b"m" {
            self.reply.text(b"l");
        }
    }

    #[doc(alias = "parseqp")]
    #[doc(alias = "packqq")]
    fn describe_thread(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        let (Some(mask @ 0..=0x1f), Some(thread)) = (arguments.fixed(8), arguments.fixed_thread())
        else {
            return Err(Refusal(1));
        };
        let thread = self.known(thread.ok_or(Refusal(2))?)?;
        let id = thread.0.get().into();

        self.reply.text(b"qQ");
        self.reply.hex(mask.into(), 8);
        self.reply.hex(id, 16);
        // Thread number, whether it exists, display text, name and more text.
        let text = b"libogc task ";
        for (tag, len) in [(1, 16), (2, 1), (4, text.len() + 8), (8, 0), (0x10, 0)] {
            if mask & tag == 0 {
                continue;
            }
            self.reply.hex(tag.into(), 8);
            self.reply.hex(len as u64, 2);
            match tag {
                1 => self.reply.hex(id, 16),
                2 => self.reply.text(b"1"),
                4 => {
                    self.reply.text(text);
                    self.reply.hex(id, 8);
                }
                _ => {}
            }
        }
        Ok(())
    }

    #[doc(alias = "parseql")]
    #[doc(alias = "packqmheader")]
    fn list_threads(&mut self, mut arguments: Arguments<'_>) -> Result<(), Refusal> {
        let (Some(is_first), Some(limit @ 1..), Some(argument)) = (
            arguments.fixed(1),
            arguments.fixed(2),
            arguments.fixed_thread(),
        ) else {
            return Err(Refusal(2));
        };
        let mut previous = argument.filter(|_| is_first == 0);
        let mut threads = [0; MAX_LISTED];
        let mut count = 0;
        let mut is_done = false;
        while count < MAX_LISTED.min(limit as usize) {
            previous = self.target.next_thread(previous);
            let Some(thread) = previous else {
                is_done = true;
                break;
            };
            threads[count] = thread.0.get();
            count += 1;
        }
        self.reply.text(b"qM");
        self.reply.hex(count as u64, 2);
        self.reply.hex(is_done.into(), 1);
        self.reply
            .hex(argument.map_or(0, |thread| thread.0.get()).into(), 16);
        for thread in &threads[..count] {
            self.reply.hex((*thread).into(), 16);
        }
        Ok(())
    }
}

/// Arguments of `Z` and `z`.
struct Place {
    kind: u32,
    address: u32,
    len: u32,
}

impl Place {
    fn holds_instruction(&self) -> bool {
        self.len >= 4 && self.address.is_multiple_of(4)
    }
}

/// Rest of a command.
struct Arguments<'a>(&'a [u8]);

impl Arguments<'_> {
    fn byte(&mut self) -> Option<u8> {
        self.0.split_off_first().copied()
    }

    /// Number with an exact count of digits.
    #[doc(alias = "fhstr2int")]
    fn fixed(&mut self, digits: usize) -> Option<u32> {
        let text = self.0.split_off(..digits)?;
        text.iter().try_fold(0u32, |value, byte| {
            Some(value.checked_mul(16)? | u32::from(digit(*byte)?))
        })
    }

    #[doc(alias = "hexToInt")]
    #[doc(alias = "vhstr2int")]
    fn number(&mut self) -> Option<u32> {
        let digits = self.0.iter().take_while(|byte| digit(**byte).is_some());
        match digits.count() {
            0 => None,
            count => self.fixed(count),
        }
    }

    /// Thread number with any count of digits. 0 and -1 mean any thread.
    #[doc(alias = "vhstr2thread")]
    fn thread(&mut self) -> Option<Option<ThreadId>> {
        if self.0 == b"-1" {
            return Some(None);
        }
        self.number().map(|id| NonZeroU32::new(id).map(ThreadId))
    }

    #[doc(alias = "fhstr2thread")]
    fn fixed_thread(&mut self) -> Option<Option<ThreadId>> {
        self.fixed(16).map(|id| NonZeroU32::new(id).map(ThreadId))
    }

    #[doc(alias = "parsezbreak")]
    fn breakpoint(&mut self) -> Option<Place> {
        let kind = self.fixed(1)?;
        let (Some(b','), Some(address)) = (self.byte(), self.number()) else {
            return None;
        };
        let (Some(b','), Some(len @ 1..)) = (self.byte(), self.number()) else {
            return None;
        };
        Some(Place { kind, address, len })
    }
}
