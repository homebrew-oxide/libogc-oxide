// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! Requests to the services on the I/O processor.
//!
//! [`open`] connects to a service or a file. The methods of [`Fd`] wait for the
//! answer. The ones that return a [`Request`] can also run in the background, and
//! then own their buffers until the answer is there.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ops::Deref;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use core::time::Duration;

use ogc_core::ipc::{Channel, Command, MESSAGE_SIZE, RESULT_OFFSET, Relaunch, VECTOR_SIZE, encode};
use ogc_hw::cache;
use ogc_hw::dma::{Align32, is_dma_safe};
use ogc_hw::heap::SharedHeap;
use ogc_hw::interrupt::{self, IrqCell, in_exception};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mem::physical_address;
use ogc_hw::mmio::{Block, Reg};

pub use ogc_core::ipc::MAX_PATH;
pub use ogc_hw::dma::DmaBuf;

use crate::heap::Arena;
use crate::kernel;
use crate::sync::WaitQueue;
use crate::time::busy_wait;

/// Error code of a service.
///
/// Each service has codes of its own. The modules for them name the usual ones.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Error(pub i32);

impl Error {
    /// An argument is invalid.
    #[doc(alias = "IPC_EINVAL")]
    pub const INVALID: Error = Error(-4);
    /// There are too many heaps.
    #[doc(alias = "IPC_ENOHEAP")]
    pub const NO_HEAP: Error = Error(-5);
    /// No service or file has this name.
    #[doc(alias = "IPC_ENOENT")]
    pub const NOT_FOUND: Error = Error(-6);
    /// The service has too many requests.
    #[doc(alias = "IPC_EQUEUEFULL")]
    pub const QUEUE_FULL: Error = Error(-8);
    /// The memory is full.
    #[doc(alias = "IPC_ENOMEM")]
    pub const NO_MEMORY: Error = Error(-22);
    /// The I/O processor restarted before it answered.
    pub const RESTARTED: Error = Error(-0x31ff);
}

impl core::fmt::Debug for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0 > -0x1000 {
            write!(f, "Error({})", self.0)
        } else {
            write!(f, "Error(-{:#x})", self.0.unsigned_abs())
        }
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "service error {}", self.0)
    }
}

impl core::error::Error for Error {}

/// Answer of a service, which is a number from zero on.
#[doc(alias = "IPC_OK")]
pub type Result<T> = core::result::Result<T, Error>;

pub(crate) fn check(result: i32) -> Result<u32> {
    u32::try_from(result).map_err(|_| Error(result))
}

/// How a file is opened. Most services ignore it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Mode {
    #[default]
    #[doc(alias = "IPC_OPEN_NONE")]
    None = 0,
    #[doc(alias = "IPC_OPEN_READ")]
    #[doc(alias = "ISFS_OPEN_READ")]
    Read = 1,
    #[doc(alias = "IPC_OPEN_WRITE")]
    #[doc(alias = "ISFS_OPEN_WRITE")]
    Write = 2,
    #[doc(alias = "IPC_OPEN_RW")]
    #[doc(alias = "ISFS_OPEN_RW")]
    ReadWrite = 3,
}

/// Where a position counts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Whence {
    Start = 0,
    Current = 1,
    End = 2,
}

/// What a service answered, with the buffers of the request.
#[derive(Debug)]
pub struct Reply {
    pub result: Result<u32>,
    pub inputs: Vec<DmaBuf>,
    pub outputs: Vec<DmaBuf>,
}

#[derive(Clone, Copy, Debug)]
enum Call {
    Open(u32),
    Close,
    Read,
    Write,
    Seek(i32, Whence),
    Ioctl(u32),
    Ioctlv(u32),
}

/// Memory for the I/O processor.
#[derive(Clone, Copy, Default)]
struct Span {
    address: u32,
    len: u32,
}

impl Span {
    /// An empty buffer has no address.
    fn of(data: &[u8]) -> Span {
        match data.len() {
            0 => Span::default(),
            len => Span {
                address: physical_address(data.as_ptr()),
                len: len as u32,
            },
        }
    }
}

/// Offset of the vector table, behind the message.
const TABLE: usize = MESSAGE_SIZE;

/// Size of the message with the table for a number of buffers.
fn message_size(call: Call, buffers: usize) -> usize {
    match call {
        Call::Ioctlv(_) => TABLE + (buffers * VECTOR_SIZE).next_multiple_of(cache::LINE),
        _ => MESSAGE_SIZE,
    }
}

fn write_message(frame: &mut DmaBuf, call: Call, fd: i32, inputs: &[Span], outputs: &[Span]) {
    let first = |spans: &[Span]| spans.first().copied().unwrap_or_default();
    let (input, output) = (first(inputs), first(outputs));
    let (command, args) = match call {
        Call::Open(mode) => (Command::Open, [input.address, mode, 0, 0, 0]),
        Call::Close => (Command::Close, [0; 5]),
        Call::Read => (Command::Read, [output.address, output.len, 0, 0, 0]),
        Call::Write => (Command::Write, [input.address, input.len, 0, 0, 0]),
        Call::Seek(to, whence) => (Command::Seek, [to as u32, whence as u32, 0, 0, 0]),
        Call::Ioctl(number) => {
            let args = [number, input.address, input.len, output.address, output.len];
            (Command::Ioctl, args)
        }
        Call::Ioctlv(number) => {
            let table = frame.physical() + TABLE as u32;
            let (entries, _) = frame[TABLE..].as_chunks_mut::<VECTOR_SIZE>();
            for (entry, span) in entries.iter_mut().zip(inputs.iter().chain(outputs)) {
                *entry = ogc_core::ipc::encode_vector(span.address, span.len);
            }
            let counts = [inputs.len() as u32, outputs.len() as u32];
            (Command::Ioctlv, [number, counts[0], counts[1], table, 0])
        }
    };
    frame[..MESSAGE_SIZE].copy_from_slice(&ogc_core::ipc::encode(command, fd, args));
}

/// Where a waiting thread finds its answer.
struct Waiter {
    queue: WaitQueue,
    answer: IrqCell<Option<(DmaBuf, Reply)>>,
}

enum Done {
    Thread(Arc<Waiter>),
    Callback(Box<dyn FnOnce(Reply) + Send>),
}

/// Request that the I/O processor works on.
struct Transfer {
    /// Message, vector table and copies of small buffers.
    frame: DmaBuf,
    inputs: Vec<DmaBuf>,
    outputs: Vec<DmaBuf>,
    done: Done,
}

impl Transfer {
    fn finish(mut self, result: Result<u32>) {
        for output in &mut self.outputs {
            output.invalidate();
        }
        let reply = Reply {
            result,
            inputs: self.inputs,
            outputs: self.outputs,
        };
        match self.done {
            Done::Callback(callback) => callback(reply),
            Done::Thread(waiter) => {
                waiter.answer.with(|a| *a = Some((self.frame, reply)));
                waiter.queue.broadcast();
            }
        }
    }
}

// SAFETY: this is the address of the mailbox. Every message only names buffers
// that belong to the request until its answer, see `Transfer` and `call`.
#[allow(unsafe_code)]
const REGS: Block = unsafe { Block::new(0x0d00_0000) };
const MESSAGE: Reg<u32> = REGS.word(0);
const CONTROL: Reg<u32> = REGS.word(4);
const ANSWER: Reg<u32> = REGS.word(8);
const IRQ_FLAG: Reg<u32> = REGS.word(0x30);

/// Bits of the control register. The ones that report an event clear with a one.
mod control {
    pub const SEND: u32 = 0x01;
    pub const TAKEN: u32 = 0x02;
    pub const ANSWERED: u32 = 0x04;
    /// This processor is done with the answer.
    pub const RELEASE: u32 = 0x08;
    pub const ANSWERED_IRQ: u32 = 0x10;
    pub const TAKEN_IRQ: u32 = 0x20;
    pub const IRQS: u32 = ANSWERED_IRQ | TAKEN_IRQ;
}

static CHANNEL: IrqCell<Channel<Transfer>> = IrqCell::new(Channel::new());

/// Sets a flag and keeps the interrupts on.
fn signal(flag: u32) {
    CONTROL.modify(|c| c & control::IRQS | flag);
}

#[doc(alias = "__ipc_sendrequest")]
fn pump(channel: &mut Channel<Transfer>) {
    if let Some(address) = channel.send() {
        MESSAGE.write(address);
        signal(control::SEND);
    }
}

#[doc(alias = "__ipc_queuerequest")]
fn submit(transfer: Transfer, relaunch: Relaunch) {
    transfer.frame.flush();
    for buf in transfer.inputs.iter().chain(&transfer.outputs) {
        buf.flush();
    }
    CHANNEL.with(|channel| {
        channel.submit(transfer.frame.physical(), relaunch, transfer);
        pump(channel);
    });
}

fn acknowledge_irq() {
    IRQ_FLAG.write(0x4000_0000);
}

#[doc(alias = "__ipc_interrupthandler")]
fn on_interrupt(_: Irq) {
    let raised = |flags| CONTROL.read() & flags == flags;
    if raised(control::ANSWERED | control::ANSWERED_IRQ) {
        on_answer();
    }
    if raised(control::TAKEN | control::TAKEN_IRQ) {
        on_taken();
    }
}

#[doc(alias = "__ipc_replyhandler")]
fn on_answer() {
    let address = ANSWER.read();
    if address == 0 {
        return;
    }
    signal(control::ANSWERED);
    acknowledge_irq();
    if let Some(mut transfer) = CHANNEL.with(|c| c.reply(address)) {
        transfer.frame.invalidate();
        let mut result = [0; 4];
        result.copy_from_slice(&transfer.frame[RESULT_OFFSET..RESULT_OFFSET + 4]);
        transfer.finish(check(i32::from_be_bytes(result)));
    }
    signal(control::RELEASE);
    // A restart that failed held back the requests after it.
    CHANNEL.with(pump);
}

#[doc(alias = "__ipc_ackhandler")]
fn on_taken() {
    signal(control::TAKEN);
    acknowledge_irq();
    let restarted = CHANNEL.with(|c| c.acknowledge());
    if let Some(mut transfer) = restarted {
        // The processor may still use the buffers of the request that restarts it.
        let frame = core::mem::replace(&mut transfer.frame, DmaBuf::zeroed(0));
        core::mem::forget((frame, core::mem::take(&mut transfer.inputs)));
        transfer.finish(Ok(0));
        signal(control::RELEASE);
    }
    CHANNEL.with(pump);
}

/// The message after a crash, its input and its output.
static LAST: IrqCell<Align32<[[u8; 32]; 3]>> = IrqCell::new(Align32([[0; 32]; 3]));

/// Sends a command with empty buffers after a crash, when no thread can wait and the
/// heap may be damaged. Nothing reads the answer.
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn send_after_crash(fd: Fd, command: u32) {
    let address = LAST.with(|memory| {
        let base = physical_address(memory.as_ptr());
        let args = [command, base + 32, 32, base + 64, 32];
        memory[0] = encode(Command::Ioctl, fd.0, args);
        cache::flush_slice(&memory[..]);
        base
    });
    // The processor may still have to take the last message.
    for _ in 0..1000 {
        skip_events();
        if CONTROL.read() & control::SEND == 0 {
            break;
        }
        busy_wait(Duration::from_millis(1));
    }
    MESSAGE.write(address);
    signal(control::SEND);
}

/// Confirms what the processor reports without looking at it. It does nothing else
/// before that.
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn skip_events() {
    if CONTROL.read() & control::ANSWERED != 0 {
        signal(control::ANSWERED);
        acknowledge_irq();
        signal(control::RELEASE);
    }
    if CONTROL.read() & control::TAKEN != 0 {
        signal(control::TAKEN);
        acknowledge_irq();
    }
}

/// Memory that the system program sets aside for requests, without the part that
/// [`HEAP`] has.
static ARENA: IrqCell<Arena> = IrqCell::new(Arena { start: 0, end: 0 });

/// Buffers of requests.
static HEAP: SharedHeap = SharedHeap::new();

/// Least amount that the heap takes from the arena.
const CHUNK: usize = 0x4000;

/// Memory for requests that nothing uses so far.
#[doc(alias = "IPC_GetBufferLo")]
#[doc(alias = "IPC_GetBufferHi")]
pub fn arena() -> Arena {
    ARENA.with(|a| *a)
}

/// Takes memory from the end of [`arena`] for good. [`buffer`] never uses it.
pub fn reserve(size: usize, align: usize) -> Option<usize> {
    ARENA.with(|a| a.take_high(size, align))
}

/// Replaces the arena.
///
/// # Safety
///
/// The range must be free memory in the cached mapping.
#[doc(alias = "IPC_SetBufferLo")]
#[doc(alias = "IPC_SetBufferHi")]
#[allow(unsafe_code)]
pub unsafe fn set_arena(arena: Arena) {
    ARENA.with(|a| *a = arena);
}

/// Moves memory from the arena to the heap, enough for a buffer.
fn grow(len: usize) -> bool {
    // Room for block headers and alignment.
    let Some(least) = len.checked_add(4 * cache::LINE) else {
        return false;
    };
    let region = ARENA.with(|a| {
        let start = a.start.next_multiple_of(cache::LINE);
        let size = least
            .next_multiple_of(CHUNK)
            .min(a.end.saturating_sub(start) & !(cache::LINE - 1));
        (size >= least).then(|| a.take_low(size, cache::LINE).map(|start| (start, size)))?
    });
    let Some((start, size)) = region else {
        return false;
    };
    // SAFETY: the arena held this range, which nothing else uses.
    #[allow(unsafe_code)]
    let added = unsafe { HEAP.add_region(core::ptr::with_exposed_provenance_mut(start), size) };
    added != 0
}

/// Allocates a zeroed buffer for requests. It is in the memory that the system
/// program sets aside for them, unless that is full.
#[doc(alias = "iosAlloc")]
pub fn buffer(len: usize) -> DmaBuf {
    DmaBuf::zeroed_in(&HEAP, len)
        .or_else(|| grow(len).then(|| DmaBuf::zeroed_in(&HEAP, len)).flatten())
        .unwrap_or_else(|| DmaBuf::zeroed(len))
}

/// Same as [`buffer`] with a copy of `data`.
pub fn buffer_of(data: &[u8]) -> DmaBuf {
    let mut buf = buffer(data.len());
    buf.copy_from_slice(data);
    buf
}

/// Input of [`Fd::ioctlv_with`].
#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    Data(&'a [u8]),
    /// No data, where the service expects this many bytes or nothing.
    Missing(u32),
}

impl<'a> Input<'a> {
    fn data(self) -> &'a [u8] {
        match self {
            Input::Data(data) => data,
            Input::Missing(_) => &[],
        }
    }
}

/// Waits for the answer to a request with buffers of the caller.
#[doc(alias = "__ipc_syncrequest")]
#[track_caller]
fn call(call: Call, fd: i32, inputs: &[Input<'_>], outputs: &mut [&mut [u8]]) -> Result<u32> {
    kernel::assert_can_block();
    let head = message_size(call, inputs.len() + outputs.len());
    let is_aligned = |data: &[u8]| data.as_ptr().addr().is_multiple_of(cache::LINE);
    // The cache works on lines, so a buffer that shares one with other data needs
    // a copy. Inputs only need the alignment that some services insist on.
    let copied = |len: usize| len.next_multiple_of(cache::LINE);
    let size = head
        + inputs
            .iter()
            .map(|input| input.data())
            .filter(|d| !is_aligned(d))
            .map(|d| copied(d.len()))
            .sum::<usize>()
        + outputs
            .iter()
            .filter(|d| !is_dma_safe(d))
            .map(|d| copied(d.len()))
            .sum::<usize>();
    let mut frame = buffer(size);
    let base = frame.physical();
    let mut at = head;
    let mut copy = |len: usize| {
        let start = at;
        at += copied(len);
        let address = if len == 0 { 0 } else { base + start as u32 };
        (
            start,
            Span {
                address,
                len: len as u32,
            },
        )
    };
    let input_spans: Vec<Span> = inputs
        .iter()
        .map(|input| {
            let data = match *input {
                Input::Data(data) => data,
                Input::Missing(len) => return Span { address: 0, len },
            };
            if is_aligned(data) {
                cache::flush_slice(data);
                return Span::of(data);
            }
            let (start, span) = copy(data.len());
            frame[start..start + data.len()].copy_from_slice(data);
            span
        })
        .collect();
    let mut copies = Vec::new();
    let output_spans: Vec<Span> = outputs
        .iter()
        .map(|data| {
            if is_dma_safe(data) {
                cache::flush_slice(data);
                copies.push(None);
                return Span::of(data);
            }
            // Services also read some of the buffers that they write.
            let (start, span) = copy(data.len());
            frame[start..start + data.len()].copy_from_slice(data);
            copies.push(Some(start));
            span
        })
        .collect();
    write_message(&mut frame, call, fd, &input_spans, &output_spans);

    let (frame, reply) = wait_for(frame, Vec::new(), Vec::new(), Relaunch::No);
    for (data, copy) in outputs.iter_mut().zip(copies) {
        match copy {
            Some(start) => data.copy_from_slice(&frame[start..start + data.len()]),
            None => cache::invalidate(data),
        }
    }
    reply.result
}

/// Sends a request and sleeps until its answer.
#[track_caller]
fn wait_for(
    frame: DmaBuf,
    inputs: Vec<DmaBuf>,
    outputs: Vec<DmaBuf>,
    relaunch: Relaunch,
) -> (DmaBuf, Reply) {
    kernel::assert_can_block();
    let waiter = Arc::new(Waiter {
        queue: WaitQueue::new(),
        answer: IrqCell::new(None),
    });
    let transfer = Transfer {
        frame,
        inputs,
        outputs,
        done: Done::Thread(waiter.clone()),
    };
    submit(transfer, relaunch);
    waiter.queue.wait_for(|| waiter.answer.with(Option::take))
}

/// Request that owns its buffers.
///
/// Nothing happens until [`wait`](Self::wait) or [`then`](Self::then).
#[must_use = "requests do nothing until they are sent"]
pub struct Request<T> {
    target: Result<(Call, i32)>,
    inputs: Vec<DmaBuf>,
    outputs: Vec<DmaBuf>,
    decode: fn(Reply) -> Result<T>,
}

impl<T> Request<T> {
    fn new(
        call: Call,
        fd: i32,
        inputs: Vec<DmaBuf>,
        outputs: Vec<DmaBuf>,
        decode: fn(Reply) -> Result<T>,
    ) -> Self {
        Request {
            target: Ok((call, fd)),
            inputs,
            outputs,
            decode,
        }
    }

    /// A request that fails with this error.
    pub(crate) fn failed(error: Error) -> Self {
        Request {
            target: Err(error),
            inputs: Vec::new(),
            outputs: Vec::new(),
            decode: |_| unreachable!("the request is never sent"),
        }
    }

    /// Changes how the answer is decoded.
    pub(crate) fn decode<U>(self, decode: fn(Reply) -> Result<U>) -> Request<U> {
        Request {
            target: self.target,
            inputs: self.inputs,
            outputs: self.outputs,
            decode,
        }
    }

    fn frame(&self, call: Call, fd: i32) -> DmaBuf {
        let mut frame = buffer(message_size(call, self.inputs.len() + self.outputs.len()));
        let spans = |bufs: &[DmaBuf]| bufs.iter().map(|b| Span::of(b)).collect::<Vec<_>>();
        write_message(
            &mut frame,
            call,
            fd,
            &spans(&self.inputs),
            &spans(&self.outputs),
        );
        frame
    }

    /// Sends the request and sleeps until the answer is there.
    #[track_caller]
    pub fn wait(self) -> Result<T> {
        let (call, fd) = self.target?;
        let frame = self.frame(call, fd);
        (self.decode)(wait_for(frame, self.inputs, self.outputs, Relaunch::No).1)
    }

    /// Same as [`wait`](Self::wait) for a limited time. Returns `None` when the time
    /// ran out. The service still works on the request then, which keeps its
    /// buffers until the answer.
    #[track_caller]
    pub fn wait_timeout(self, timeout: Duration) -> Option<Result<T>>
    where
        T: Send + 'static,
    {
        kernel::assert_can_block();
        let waiter = Arc::new((WaitQueue::new(), IrqCell::new(None)));
        let answered = waiter.clone();
        self.then(move |result| {
            answered.1.with(|answer| *answer = Some(result));
            answered.0.broadcast();
        });
        let (queue, answer) = &*waiter;
        let _guard = interrupt::disable();
        if answer.with(|answer| answer.is_none()) {
            queue.wait_timeout(timeout);
        }
        answer.with(Option::take)
    }

    /// Sends the request. An interrupt handler calls `done` with the answer. When
    /// the request cannot be sent, this call does it.
    #[doc(alias = "ipccallback")]
    pub fn then(self, done: impl FnOnce(Result<T>) + Send + 'static)
    where
        T: 'static,
    {
        let decode = self.decode;
        match self.target {
            Ok(_) => self.send(move |reply| done(decode(reply))),
            Err(error) => done(Err(error)),
        }
    }

    /// Same as [`then`](Self::then), and gives the buffers back.
    #[doc(alias = "__ipc_asyncrequest")]
    pub(crate) fn send(self, done: impl FnOnce(Reply) + Send + 'static) {
        match self.target {
            Ok((call, fd)) => {
                let transfer = Transfer {
                    frame: self.frame(call, fd),
                    inputs: self.inputs,
                    outputs: self.outputs,
                    done: Done::Callback(Box::new(done)),
                };
                submit(transfer, Relaunch::No);
            }
            Err(error) => done(Reply {
                result: Err(error),
                inputs: self.inputs,
                outputs: self.outputs,
            }),
        }
    }
}

/// Number of an open service or file.
///
/// A [`Device`] closes its number when it is dropped. Copies of the number fail
/// after that, or reach whatever was opened next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fd(i32);

impl Fd {
    /// Wraps a number that a service returned.
    pub const fn from_raw(fd: i32) -> Fd {
        Fd(fd)
    }

    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Closes the service or file.
    #[doc(alias = "IOS_Close")]
    pub fn close(self) -> Result<()> {
        call(Call::Close, self.0, &[], &mut []).map(drop)
    }

    /// Same as [`close`](Self::close) as a request.
    #[doc(alias = "IOS_CloseAsync")]
    pub fn close_request(self) -> Request<()> {
        Request::new(Call::Close, self.0, Vec::new(), Vec::new(), |r| {
            r.result.map(drop)
        })
    }

    /// Reads up to `data.len()` bytes and returns how many there were.
    ///
    /// Buffers of whole cache lines avoid a copy.
    #[doc(alias = "IOS_Read")]
    pub fn read(self, data: &mut [u8]) -> Result<u32> {
        call(Call::Read, self.0, &[], &mut [data])
    }

    /// Same as [`read`](Self::read) as a request, which returns the bytes.
    #[doc(alias = "IOS_ReadAsync")]
    pub fn read_request(self, len: usize) -> Request<DmaBuf> {
        self.read_into(buffer(len))
    }

    /// Same as [`read_request`](Self::read_request) with an existing buffer.
    pub fn read_into(self, buf: DmaBuf) -> Request<DmaBuf> {
        Request::new(
            Call::Read,
            self.0,
            Vec::new(),
            Vec::from([buf]),
            |mut reply| {
                let len = reply.result?;
                let mut buf = reply.outputs.remove(0);
                buf.truncate(len as usize);
                Ok(buf)
            },
        )
    }

    /// Writes bytes and returns how many were written.
    #[doc(alias = "IOS_Write")]
    pub fn write(self, data: &[u8]) -> Result<u32> {
        call(Call::Write, self.0, &[Input::Data(data)], &mut [])
    }

    /// Same as [`write`](Self::write) as a request.
    #[doc(alias = "IOS_WriteAsync")]
    pub fn write_request(self, data: DmaBuf) -> Request<u32> {
        Request::new(Call::Write, self.0, Vec::from([data]), Vec::new(), |r| {
            r.result
        })
    }

    /// Moves the position and returns the new one.
    #[doc(alias = "IOS_Seek")]
    pub fn seek(self, to: i32, whence: Whence) -> Result<u32> {
        call(Call::Seek(to, whence), self.0, &[], &mut [])
    }

    /// Same as [`seek`](Self::seek) as a request.
    #[doc(alias = "IOS_SeekAsync")]
    pub fn seek_request(self, to: i32, whence: Whence) -> Request<u32> {
        Request::new(
            Call::Seek(to, whence),
            self.0,
            Vec::new(),
            Vec::new(),
            |r| r.result,
        )
    }

    /// Sends a command with one buffer in each direction. They can be empty.
    ///
    /// # Safety
    ///
    /// The command must not make the service access memory other than the
    /// buffers. Some commands take an address in their input.
    #[doc(alias = "IOS_Ioctl")]
    #[allow(unsafe_code)]
    pub unsafe fn ioctl(self, command: u32, input: &[u8], output: &mut [u8]) -> Result<u32> {
        call(
            Call::Ioctl(command),
            self.0,
            &[Input::Data(input)],
            &mut [output],
        )
    }

    /// Same as [`ioctl`](Self::ioctl) as a request.
    ///
    /// # Safety
    ///
    /// Same as [`ioctl`](Self::ioctl).
    #[doc(alias = "IOS_IoctlAsync")]
    #[allow(unsafe_code)]
    pub unsafe fn ioctl_request(
        self,
        command: u32,
        input: DmaBuf,
        output: DmaBuf,
    ) -> Request<Reply> {
        Request::new(
            Call::Ioctl(command),
            self.0,
            Vec::from([input]),
            Vec::from([output]),
            Ok,
        )
    }

    /// Sends a command with any number of buffers.
    ///
    /// # Safety
    ///
    /// Same as [`ioctl`](Self::ioctl).
    #[doc(alias = "IOS_Ioctlv")]
    #[doc(alias = "IOS_IoctlvFormat")]
    #[allow(unsafe_code)]
    pub unsafe fn ioctlv(
        self,
        command: u32,
        inputs: &[&[u8]],
        outputs: &mut [&mut [u8]],
    ) -> Result<u32> {
        let inputs: Vec<Input<'_>> = inputs.iter().copied().map(Input::Data).collect();
        call(Call::Ioctlv(command), self.0, &inputs, outputs)
    }

    /// Same as [`ioctlv`](Self::ioctlv) for commands with optional inputs.
    ///
    /// # Safety
    ///
    /// Same as [`ioctl`](Self::ioctl).
    #[allow(unsafe_code)]
    pub unsafe fn ioctlv_with(
        self,
        command: u32,
        inputs: &[Input<'_>],
        outputs: &mut [&mut [u8]],
    ) -> Result<u32> {
        call(Call::Ioctlv(command), self.0, inputs, outputs)
    }

    /// Same as [`ioctlv`](Self::ioctlv) as a request.
    ///
    /// # Safety
    ///
    /// Same as [`ioctl`](Self::ioctl).
    #[doc(alias = "IOS_IoctlvAsync")]
    #[doc(alias = "IOS_IoctlvFormatAsync")]
    #[allow(unsafe_code)]
    pub unsafe fn ioctlv_request(
        self,
        command: u32,
        inputs: Vec<DmaBuf>,
        outputs: Vec<DmaBuf>,
    ) -> Request<Reply> {
        Request::new(Call::Ioctlv(command), self.0, inputs, outputs, Ok)
    }

    /// Sends a command that restarts the I/O processor. With `background` this
    /// program keeps running, and the call returns as soon as the processor has
    /// the command. The memory of `inputs` is not used again.
    ///
    /// # Safety
    ///
    /// Same as [`ioctl`](Self::ioctl).
    #[doc(alias = "IOS_IoctlvReboot")]
    #[doc(alias = "IOS_IoctlvRebootBackground")]
    #[allow(unsafe_code)]
    pub(crate) unsafe fn ioctlv_restart(
        self,
        command: u32,
        inputs: Vec<DmaBuf>,
        background: bool,
    ) -> Result<u32> {
        let request = Request::new(Call::Ioctlv(command), self.0, inputs, Vec::new(), Ok);
        let frame = request.frame(Call::Ioctlv(command), self.0);
        let relaunch = if background {
            Relaunch::Background
        } else {
            Relaunch::Full
        };
        wait_for(frame, request.inputs, request.outputs, relaunch)
            .1
            .result
    }
}

/// Counts the restarts of the I/O processor, which close everything.
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Open service or file.
#[derive(Debug)]
pub struct Device {
    fd: Fd,
    generation: u32,
}

impl Device {
    fn new(fd: u32) -> Device {
        Device {
            fd: Fd(fd as i32),
            generation: GENERATION.load(Relaxed),
        }
    }

    /// Number of the service or file. After a restart of the I/O processor every
    /// request with it fails.
    pub fn fd(&self) -> Fd {
        **self
    }

    /// Whether the I/O processor has restarted since.
    pub fn is_stale(&self) -> bool {
        self.generation != GENERATION.load(Relaxed)
    }
}

impl Deref for Device {
    type Target = Fd;

    fn deref(&self) -> &Fd {
        // The number may stand for another service since the restart.
        if self.is_stale() { &Fd(-1) } else { &self.fd }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if self.is_stale() {
            return;
        }
        if in_exception() {
            self.fd.close_request().then(drop);
        } else {
            let _ = self.fd.close();
        }
    }
}

/// Copies a path with a zero at the end.
pub(crate) fn path_buffer(path: &str) -> Result<DmaBuf> {
    if path.len() >= MAX_PATH || path.contains('\0') {
        return Err(Error::INVALID);
    }
    let mut buf = buffer(MAX_PATH);
    buf[..path.len()].copy_from_slice(path.as_bytes());
    Ok(buf)
}

/// Opens a service or a file by its path.
#[doc(alias = "IOS_Open")]
pub fn open(path: &str, mode: Mode) -> Result<Device> {
    open_request(path, mode).wait()
}

/// Same as [`open`] as a request.
#[doc(alias = "IOS_OpenAsync")]
pub fn open_request(path: &str, mode: Mode) -> Request<Device> {
    open_as(path, mode)
}

/// Same as [`open_request`] with a type around the device.
pub(crate) fn open_as<T: From<Device>>(path: &str, mode: Mode) -> Request<T> {
    open_with(path, mode as u32)
}

/// Same as [`open_as`] for services with modes of their own.
pub(crate) fn open_with<T: From<Device>>(path: &str, mode: u32) -> Request<T> {
    match path_buffer(path) {
        Ok(path) => Request::new(
            Call::Open(mode),
            0,
            Vec::from([path]),
            Vec::new(),
            |reply| reply.result.map(|fd| Device::new(fd).into()),
        ),
        Err(error) => Request::failed(error),
    }
}

/// Connects to the I/O processor.
#[doc(alias = "__IPC_Init")]
#[doc(alias = "__IPC_ClntInit")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn init() {
    let info = ogc_hw::lowmem::RVL_LOW_MEM.read();
    let (start, end) = match (info.ios_ipc_lo, info.ios_ipc_hi) {
        (0, _) | (_, 0) => (0x933e_0000, 0x9340_0000),
        range => range,
    };
    ARENA.with(|a| {
        *a = Arena {
            start: start as usize,
            end: end as usize,
        };
    });
    irq::set_handler(Irq::PiAcr, Some(on_interrupt));
    irq::enable(IrqMask::PI_ACR);
    CONTROL.write(control::IRQS | control::RELEASE);
}

/// Keeps the handler from seeing the messages of a processor that restarts.
pub(crate) fn pause() {
    irq::mask(IrqMask::PI_ACR);
    GENERATION.fetch_add(1, Relaxed);
}

/// Whether the new program on the I/O processor uses the mailbox.
pub(crate) fn is_ready() -> bool {
    CONTROL.read() & (control::TAKEN | control::ANSWERED) != 0
}

/// Starts over with the new program on the I/O processor. Requests without an
/// answer end with [`Error::RESTARTED`].
#[doc(alias = "__IPC_Reinitialize")]
pub(crate) fn resume() {
    let lost: Vec<Transfer> = CHANNEL.with(|c| {
        CONTROL.write(control::IRQS | control::RELEASE);
        c.reset().collect()
    });
    irq::enable(IrqMask::PI_ACR);
    for transfer in lost {
        transfer.finish(Err(Error::RESTARTED));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(bytes: &[u8]) -> Vec<u32> {
        bytes
            .as_chunks()
            .0
            .iter()
            .copied()
            .map(u32::from_be_bytes)
            .collect()
    }

    #[test]
    fn requests_name_their_buffers() {
        let fd = Fd::from_raw(5);
        let (input, output) = (buffer_of(b"in"), buffer(40));
        let (from, to) = (input.physical(), output.physical());
        // SAFETY: the request is not sent.
        #[allow(unsafe_code)]
        let request = unsafe { fd.ioctl_request(7, input, output) };
        let frame = request.frame(Call::Ioctl(7), 5);
        assert_eq!(words(&frame), [6, 0, 5, 7, from, 2, to, 40]);

        let (input, output) = (buffer_of(b"in"), buffer(40));
        let (from, to) = (input.physical(), output.physical());
        // SAFETY: the request is not sent.
        #[allow(unsafe_code)]
        let request =
            unsafe { fd.ioctlv_request(9, Vec::from([input, buffer(0)]), Vec::from([output])) };
        let frame = request.frame(Call::Ioctlv(9), 5);
        let table = frame.physical() + 32;
        assert_eq!(words(&frame)[..8], [7, 0, 5, 9, 2, 1, table, 0]);
        assert_eq!(words(&frame)[8..14], [from, 2, 0, 0, to, 40]);
    }

    #[test]
    fn crashes_send_without_a_heap() {
        send_after_crash(Fd(3), 0x2001);
        assert_eq!(CONTROL.read(), control::SEND);
        let base = MESSAGE.read();
        let expected = [6, 0, 3, 0x2001, base + 32, 32, base + 64, 32];
        assert_eq!(LAST.with(|memory| words(&memory[0])), expected);
    }

    #[test]
    fn devices_lose_their_number_in_a_restart() {
        let device = Device::new(5);
        assert_eq!((device.fd(), *device), (Fd(5), Fd(5)));
        let old = Device {
            fd: Fd(5),
            generation: device.generation.wrapping_sub(1),
        };
        assert_eq!((old.fd(), *old), (Fd(-1), Fd(-1)));
        core::mem::forget(device);
    }

    #[test]
    fn buffers_come_from_the_arena() {
        let memory = alloc::vec![0_u8; 0x1_0000].leak().as_mut_ptr();
        let start = memory.expose_provenance();
        let end = start + 0x1_0000;
        // SAFETY: the memory is leaked, so nothing else uses it.
        #[allow(unsafe_code)]
        unsafe {
            set_arena(Arena { start, end })
        };
        // Other tests may allocate at the same time.
        let is_inside = |address| (start..end).contains(&address);
        assert!(is_inside(buffer(0x3000).as_ptr().addr()));
        assert!(arena().start >= start + 0x3000);
        let reserved = reserve(0x1000, 32).unwrap();
        assert!(is_inside(reserved) && arena().end == reserved);
        assert_eq!(buffer(0x2_0000).len(), 0x2_0000);
        assert_eq!(reserve(0x2_0000, 32), None);
    }

    #[test]
    fn long_paths_fail_without_a_request() {
        let path = "/".repeat(MAX_PATH);
        assert_eq!(open(&path, Mode::Read).err(), Some(Error::INVALID));
        assert_eq!(path_buffer(&path[1..]).unwrap().len(), MAX_PATH);
        static RESULT: IrqCell<Option<Error>> = IrqCell::new(None);
        open_request(&path, Mode::Read).then(|r| RESULT.with(|e| *e = r.err()));
        assert_eq!(RESULT.with(|e| *e), Some(Error::INVALID));
    }
}
