// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Audio memory of the GameCube.
//!
//! The processor cannot address this memory. [`Transfer`]s copy data in the
//! background, and [`write`] and [`read`] wait for that.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

use ogc_core::aram::{self as logic, Canceled, Queue};
pub use ogc_core::aram::{CHUNK_SIZE, Direction, Priority, Stack, State};
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mmio::Reg;

use crate::dsp::{self, Control, DSP};
use crate::kernel;
use crate::sync::WaitQueue;
use crate::thread;

const SIZE: Reg<u16> = DSP.half(0x12);
const MODE: Reg<u16> = DSP.half(0x16);
const MEMORY_HIGH: Reg<u16> = DSP.half(0x20);
const MEMORY_LOW: Reg<u16> = DSP.half(0x22);
const ARAM_HIGH: Reg<u16> = DSP.half(0x24);
const ARAM_LOW: Reg<u16> = DSP.half(0x26);
const LENGTH_HIGH: Reg<u16> = DSP.half(0x28);
const LENGTH_LOW: Reg<u16> = DSP.half(0x2a);

/// First address for programs. The memory below belongs to the system.
#[doc(alias = "AR_GetBaseAddress")]
pub const BASE: u32 = 0x4000;
/// Size of the memory in the console.
#[doc(alias = "AR_GetInternalSize")]
pub const INTERNAL_SIZE: u32 = 0x100_0000;

/// What happens with the memory of a transfer after it ended.
enum Done {
    Thread(Arc<Waiter>),
    Call(Box<dyn FnOnce(DmaBuf) + Send>),
}

struct Waiter {
    queue: WaitQueue,
    /// The buffer is missing when the transfer was canceled.
    answer: IrqCell<Option<Option<DmaBuf>>>,
}

struct Job {
    id: u32,
    direction: Direction,
    buffer: DmaBuf,
    done: Done,
}

impl Job {
    fn finish(mut self, is_canceled: bool) {
        if self.direction == Direction::ToMain {
            self.buffer.invalidate();
        }
        match self.done {
            Done::Thread(waiter) => {
                let answer = (!is_canceled).then_some(self.buffer);
                waiter.answer.with(|a| *a = Some(answer));
                waiter.queue.signal();
            }
            Done::Call(done) if !is_canceled => done(self.buffer),
            Done::Call(_) => {}
        }
    }
}

struct Aram {
    /// Size of the memory in the expansion slot, once known.
    expansion: Option<u32>,
    queue: Queue,
    jobs: Vec<Job>,
    blocks: Option<Stack>,
}

static STATE: IrqCell<Aram> = IrqCell::new(Aram {
    expansion: None,
    queue: Queue::new(),
    jobs: Vec::new(),
    blocks: None,
});

/// Measures the memory and gets ready for transfers. Later calls do nothing, and
/// all other functions of this module do this when needed.
#[doc(alias = "AR_Init")]
#[doc(alias = "ARQ_Init")]
pub fn init() {
    if is_ready() {
        return;
    }
    // Interrupts stay off for the few microseconds that this takes, so nobody
    // sees half of it.
    interrupt::free(|| {
        let expansion = measure();
        let size = INTERNAL_SIZE + expansion;
        ogc_hw::lowmem::ARAM_SIZE.write(size);
        STATE.with(|s| {
            s.expansion = Some(expansion);
            s.blocks = Some(Stack::new(BASE, size - BASE));
        });
        irq::set_handler(Irq::DspAram, Some(on_interrupt));
        irq::enable(IrqMask::DSP_ARAM);
    });
}

/// Calls a function after [`init`], without a [`reset`] in between.
fn with_state<R>(f: impl FnOnce(&mut Aram) -> R) -> R {
    interrupt::free(|| {
        init();
        STATE.with(f)
    })
}

/// Whether [`init`] ran.
#[doc(alias = "AR_CheckInit")]
pub fn is_ready() -> bool {
    STATE.with(|s| s.expansion.is_some())
}

/// Stops all transfers and forgets the size, the blocks of [`alloc`] and the chunk
/// size. The next [`init`] measures the memory again, which overwrites a part of the
/// memory in the expansion slot.
#[doc(alias = "AR_Reset")]
#[doc(alias = "ARQ_Reset")]
#[track_caller]
pub fn reset() {
    kernel::assert_can_block();
    loop {
        cancel_all();
        let is_idle = STATE.with(|s| {
            if !s.jobs.is_empty() {
                return false;
            }
            s.queue.set_chunk_size(CHUNK_SIZE);
            s.expansion = None;
            s.blocks = None;
            true
        });
        if is_idle {
            return;
        }
        // The piece that the hardware moves ends within microseconds.
        thread::yield_now();
    }
}

fn copy_now(direction: Direction, buffer: &DmaBuf, aram: u32) {
    start_hardware(logic::Transfer {
        direction,
        memory: buffer.physical(),
        aram,
        len: buffer.padded().len() as u32,
    });
    while dsp::is_dma_busy() {}
    dsp::acknowledge(Control::ARAM);
}

fn measure() -> u32 {
    const MARKER: u8 = 0xde;

    while MODE.read() & 1 == 0 {}
    SIZE.modify(|v| v & !0x3f | 0x23);
    let block = |value: u8| {
        let mut buf = DmaBuf::zeroed(32);
        buf.fill(value);
        buf.flush();
        buf
    };
    let other = block(0xba);
    for address in [0x100_0000, 0x120_0000, 0x200_0000, 0x100_0200, 0x140_0000] {
        copy_now(Direction::ToAram, &other, address);
    }
    copy_now(Direction::ToAram, &block(MARKER), 0x100_0000);
    let expansion = logic::expansion_size(|address| {
        let mut found = block(0);
        copy_now(Direction::ToMain, &found, address);
        found.invalidate();
        found.iter().all(|&b| b == MARKER)
    });
    let Some((size, mode)) = expansion else {
        return 0;
    };
    SIZE.modify(|v| v & !0x3f | mode);
    size
}

/// Size of the memory in the expansion slot, or zero.
pub fn expansion_size() -> u32 {
    with_state(|s| s.expansion.unwrap_or(0))
}

/// Size of all audio memory in bytes.
#[doc(alias = "AR_GetSize")]
pub fn size() -> u32 {
    INTERNAL_SIZE + expansion_size()
}

#[doc(alias = "AR_StartDMA")]
fn start_hardware(transfer: logic::Transfer) {
    let halves = |value: u32| ((value >> 16) as u16, value as u16);
    let write = |high: Reg<u16>, low: Reg<u16>, value| {
        let (h, l) = halves(value);
        high.modify(|v| v & !0x03ff | h);
        low.modify(|v| v & !0xffe0 | l);
    };
    write(MEMORY_HIGH, MEMORY_LOW, transfer.memory);
    write(ARAM_HIGH, ARAM_LOW, transfer.aram);
    LENGTH_HIGH.modify(|v| v & !0x8000 | (transfer.direction as u16) << 15);
    // The low half starts the transfer.
    write(LENGTH_HIGH, LENGTH_LOW, transfer.len);
}

fn pump(state: &mut Aram) {
    if let Some(piece) = state.queue.start() {
        start_hardware(piece);
    }
}

impl Aram {
    fn take_job(&mut self, id: u32) -> Option<Job> {
        let at = self.jobs.iter().position(|job| job.id == id)?;
        Some(self.jobs.swap_remove(at))
    }
}

#[doc(alias = "__ARHandler")]
#[doc(alias = "__ARInterruptServiceRoutine")]
fn on_interrupt(_: Irq) {
    dsp::acknowledge(Control::ARAM);
    let ended = STATE.with(|s| {
        let ended = s.queue.finish()?;
        Some((s.take_job(ended.id)?, ended.is_canceled))
    });
    if let Some((job, is_canceled)) = ended {
        job.finish(is_canceled);
    }
    STATE.with(pump);
}

/// Copy between main memory and audio memory in units of 32 bytes.
///
/// Nothing happens until [`wait`](Self::wait) or [`then`](Self::then).
#[doc(alias = "ARQRequest")]
#[doc(alias = "_arq_request")]
#[must_use = "transfers do nothing until they are started"]
#[derive(Debug)]
pub struct Transfer {
    direction: Direction,
    address: u32,
    buffer: DmaBuf,
    priority: Priority,
    owner: u32,
}

impl Transfer {
    /// Copies the buffer to audio memory at `address`.
    ///
    /// # Panics
    ///
    /// Panics when the address is not a multiple of 32.
    #[doc(alias = "AR_StartDMAWrite")]
    #[track_caller]
    pub fn to_aram(address: u32, buffer: DmaBuf) -> Transfer {
        Transfer::new(Direction::ToAram, address, buffer)
    }

    /// Fills the buffer with audio memory from `address`.
    ///
    /// # Panics
    ///
    /// Panics when the address is not a multiple of 32.
    #[doc(alias = "AR_StartDMARead")]
    #[track_caller]
    pub fn to_main(address: u32, buffer: DmaBuf) -> Transfer {
        Transfer::new(Direction::ToMain, address, buffer)
    }

    #[track_caller]
    fn new(direction: Direction, address: u32, buffer: DmaBuf) -> Transfer {
        assert!(address.is_multiple_of(32), "unaligned audio memory address");
        Transfer {
            direction,
            address,
            buffer,
            priority: Priority::Low,
            owner: 0,
        }
    }

    /// Sets the priority, which is low at first.
    pub fn priority(self, priority: Priority) -> Transfer {
        Transfer { priority, ..self }
    }

    /// Sets a number for [`cancel_owner`]. It is zero at first.
    pub fn owner(self, owner: u32) -> Transfer {
        Transfer { owner, ..self }
    }

    fn start(self, done: Done) -> Ticket {
        self.buffer.flush();
        let transfer = logic::Transfer {
            direction: self.direction,
            memory: self.buffer.physical(),
            aram: self.address,
            len: self.buffer.padded().len() as u32,
        };
        with_state(|s| {
            let id = s.queue.push(transfer, self.priority, self.owner);
            s.jobs.push(Job {
                id,
                direction: self.direction,
                buffer: self.buffer,
                done,
            });
            pump(s);
            Ticket(id)
        })
    }

    /// Starts the transfer and sleeps until it ends. Returns `None` when it was
    /// canceled.
    #[doc(alias = "ARQ_PostRequest")]
    #[track_caller]
    pub fn wait(self) -> Option<DmaBuf> {
        kernel::assert_can_block();
        if self.buffer.is_empty() {
            return Some(self.buffer);
        }
        let waiter = Arc::new(Waiter {
            queue: WaitQueue::new(),
            answer: IrqCell::new(None),
        });
        self.start(Done::Thread(waiter.clone()));
        waiter.queue.wait_for(|| waiter.answer.with(Option::take))
    }

    /// Starts the transfer. An interrupt handler calls `done` at its end, unless it
    /// is canceled.
    ///
    /// # Panics
    ///
    /// Panics when the buffer is empty.
    #[doc(alias = "ARQ_PostRequestAsync")]
    #[doc(alias = "ARQCallback")]
    #[doc(alias = "ARCallback")]
    #[doc(alias = "AR_RegisterCallback")]
    #[track_caller]
    pub fn then(self, done: impl FnOnce(DmaBuf) + Send + 'static) -> Ticket {
        assert!(!self.buffer.is_empty(), "empty transfer");
        self.start(Done::Call(Box::new(done)))
    }
}

/// Names a transfer that was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u32);

impl Ticket {
    /// How far the transfer is.
    pub fn state(self) -> State {
        STATE.with(|s| s.queue.state(self.0))
    }

    /// Stops the transfer, after which its function is not called. Returns `false`
    /// when it is too late for that.
    #[doc(alias = "ARQ_RemoveRequest")]
    pub fn cancel(self) -> bool {
        cancel(self.0)
    }
}

fn cancel(id: u32) -> bool {
    let (canceled, job) = STATE.with(|s| {
        let canceled = s.queue.cancel(id);
        let job = (canceled == Canceled::Now).then(|| s.take_job(id));
        (canceled, job.flatten())
    });
    if let Some(job) = job {
        job.finish(true);
    }
    canceled != Canceled::No
}

fn cancel_waiting(owner: Option<u32>) -> usize {
    let ids = STATE.with(|s| s.queue.waiting(owner));
    ids.into_iter().filter(|&id| cancel(id)).count()
}

/// Stops the transfers of one owner. Returns how many that were.
#[doc(alias = "ARQ_RemoveOwnerRequest")]
pub fn cancel_owner(owner: u32) -> usize {
    cancel_waiting(Some(owner))
}

/// Stops all transfers that are not in their last piece.
#[doc(alias = "ARQ_FlushQueue")]
pub fn cancel_all() {
    cancel_waiting(None);
}

/// Whether the hardware is moving data.
#[doc(alias = "AR_GetDMAStatus")]
pub fn is_busy() -> bool {
    dsp::is_dma_busy()
}

/// Largest piece of a transfer with low priority.
#[doc(alias = "ARQ_GetChunkSize")]
pub fn chunk_size() -> u32 {
    STATE.with(|s| s.queue.chunk_size())
}

/// Sets the largest piece of a transfer with low priority, rounded up to 32
/// bytes.
#[doc(alias = "ARQ_SetChunkSize")]
pub fn set_chunk_size(size: u32) {
    STATE.with(|s| s.queue.set_chunk_size(size));
}

/// Copies data to audio memory. The rest of the last 32 bytes becomes zero.
#[track_caller]
pub fn write(address: u32, data: &[u8]) {
    Transfer::to_aram(address, DmaBuf::copy_of(data)).wait();
}

/// Copies data from audio memory.
#[track_caller]
pub fn read(address: u32, data: &mut [u8]) {
    if let Some(buf) = Transfer::to_main(address, DmaBuf::zeroed(data.len())).wait() {
        data.copy_from_slice(&buf);
    }
}

/// Part of the audio memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// All memory in the console.
    #[doc(alias = "AR_ARAMINTALL")]
    Internal,
    /// Memory in the console without the part of the system.
    #[doc(alias = "AR_ARAMINTUSER")]
    User,
    /// Memory in the expansion slot.
    #[doc(alias = "AR_ARAMEXPANSION")]
    Expansion,
}

/// Fills a part of the audio memory with zero bytes.
#[doc(alias = "AR_Clear")]
#[track_caller]
pub fn clear(area: Area) {
    let (start, end) = match area {
        Area::Internal => (0, INTERNAL_SIZE),
        Area::User => (BASE, INTERNAL_SIZE),
        Area::Expansion => (INTERNAL_SIZE, size()),
    };
    let mut zeros = DmaBuf::zeroed(0x4000);
    for address in (start..end).step_by(zeros.len()) {
        match Transfer::to_aram(address, zeros).wait() {
            Some(buf) => zeros = buf,
            None => return,
        }
    }
}

fn with_blocks<R>(f: impl FnOnce(&mut Stack) -> R) -> R {
    with_state(|s| f(s.blocks.as_mut().expect("audio memory is ready")))
}

/// Takes memory, rounded up to 32 bytes. Returns its address, or `None` when not
/// enough is left.
#[doc(alias = "AR_Alloc")]
pub fn alloc(len: u32) -> Option<u32> {
    with_blocks(|b| b.push(len))
}

/// Gives back the memory of the last [`alloc`]. Returns its size.
#[doc(alias = "AR_Free")]
pub fn free() -> Option<u32> {
    with_blocks(Stack::pop)
}

/// Files that are loaded one after another into a part of the audio memory, with
/// a block of zeros at the start.
#[doc(alias = "ARQM_Init")]
#[derive(Debug)]
pub struct Loader {
    blocks: Stack,
    zeros: u32,
}

impl Loader {
    /// Uses `len` bytes at `base`. Returns `None` when that is not enough for the
    /// zeros.
    #[track_caller]
    pub fn new(base: u32, len: u32) -> Option<Loader> {
        let mut loader = Loader {
            blocks: Stack::new(base, len),
            zeros: base,
        };
        loader.zeros = loader.push(&[0; 256])?;
        Some(loader)
    }

    /// Copies data to the end of the used memory. Returns its address, or `None`
    /// when it does not fit or is empty.
    #[doc(alias = "ARQM_PushData")]
    #[track_caller]
    pub fn push(&mut self, data: &[u8]) -> Option<u32> {
        if data.is_empty() {
            return None;
        }
        let address = self.blocks.push(u32::try_from(data.len()).ok()?)?;
        let moved = Transfer::to_aram(address, DmaBuf::copy_of(data))
            .priority(Priority::High)
            .wait();
        if moved.is_none() {
            self.blocks.pop();
        }
        moved.map(|_| address)
    }

    /// Gives the memory of the last file back. The zeros stay.
    #[doc(alias = "ARQM_Pop")]
    pub fn pop(&mut self) {
        if self.blocks.len() > 1 {
            self.blocks.pop();
        }
    }

    /// Address of 256 zero bytes.
    #[doc(alias = "ARQM_GetZeroBuffer")]
    pub fn zeros(&self) -> u32 {
        self.zeros
    }

    /// Address for the next file.
    #[doc(alias = "ARQM_GetStackPointer")]
    pub fn top(&self) -> u32 {
        self.blocks.top()
    }

    /// Bytes that are left.
    #[doc(alias = "ARQM_GetFreeSize")]
    pub fn free_len(&self) -> u32 {
        self.blocks.free_len()
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    use super::*;

    #[test]
    fn transfers_move_through_the_queue() {
        // The probe cannot run without hardware.
        STATE.with(|s| s.expansion = Some(0));
        static DONE: AtomicUsize = AtomicUsize::new(0);
        let start = |len| {
            Transfer::to_aram(0x12_3440, DmaBuf::zeroed(len)).then(move |buf| {
                assert_eq!(buf.len(), len);
                DONE.fetch_add(len, Relaxed);
            })
        };
        let long = start(0x1800);
        assert_eq!(long.state(), State::Running);
        assert_eq!((ARAM_HIGH.read(), ARAM_LOW.read()), (0x12, 0x3440));
        assert_eq!((LENGTH_HIGH.read(), LENGTH_LOW.read()), (0, 0x1000));
        let short = start(40);
        let never = start(32);
        assert_eq!(short.state(), State::Waiting);
        assert!(never.cancel() && !never.cancel());
        on_interrupt(Irq::DspAram);
        assert_eq!((ARAM_HIGH.read(), ARAM_LOW.read()), (0x12, 0x4440));
        assert_eq!(LENGTH_LOW.read(), 0x800);
        on_interrupt(Irq::DspAram);
        assert_eq!(DONE.load(Relaxed), 0x1800);
        assert_eq!(LENGTH_LOW.read(), 64);
        on_interrupt(Irq::DspAram);
        assert_eq!(DONE.load(Relaxed), 0x1800 + 40);
        assert_eq!(short.state(), State::Finished);

        let start = |owner| {
            Transfer::to_main(0, DmaBuf::zeroed(0x2000))
                .owner(owner)
                .then(|_| panic!("canceled"))
        };
        let (a, b) = (start(1), start(2));
        assert_eq!(LENGTH_HIGH.read(), 0x8000);
        assert_eq!(cancel_owner(2), 1);
        assert_eq!(b.state(), State::Finished);
        cancel_all();
        assert_eq!(a.state(), State::Running);
        on_interrupt(Irq::DspAram);
        assert_eq!(a.state(), State::Finished);
        assert_eq!(STATE.with(|s| s.jobs.len()), 0);

        set_chunk_size(0x100);
        reset();
        assert!(!is_ready());
        assert_eq!(chunk_size(), CHUNK_SIZE);
    }
}
