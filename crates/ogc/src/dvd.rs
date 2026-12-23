// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)
// SPDX-FileCopyrightText: Copyright (C) 2005 The GameCube Linux Team
// SPDX-FileCopyrightText: Copyright (C) 2005 Albert Herranz

//! Disc drive of the GameCube.
//!
//! Functions such as [`read`] describe an [`Operation`]. It either makes the
//! thread sleep until its end or calls a function. A thread of this module works
//! on all operations, the most urgent first.
//!
//! When the user opens the cover, an operation waits and then continues with the
//! same disc. [`state`] tells what the user has to do.
//!
//! Drives only read discs with the marks of a console maker by default. See
//! [`Unlock`] for others.

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::time::Duration;

use ogc_core::disc::{DeviceType, Disc, Features};
use ogc_core::dvd::{
    Command, Condition, Drive, Hardware, ID_SIZE, INFO_SIZE, Outcome, Queue, Request, Status,
    Target,
};
pub use ogc_core::dvd::{DISC_END, Error, Info, Motor, Priority, Reset, State, Unlock, error};
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::lowmem::DISC_ID;
pub use ogc_hw::lowmem::DiscId;
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};
use ogc_hw::spr;

use crate::sync::WaitQueue;
use crate::system::{self, PI};
use crate::thread::{self, Thread};
use crate::time::{self, CLOCK};

/// Bytes per sector of a disc.
pub const SECTOR_SIZE: usize = 0x800;

// SAFETY: these are the registers of the disc interface.
#[allow(unsafe_code)]
const DI: Block = unsafe { Block::new(mem::IO_DI) };
const STATUS: Reg<u32> = DI.word(0);
const COVER: Reg<u32> = DI.word(4);
const COMMAND: [Reg<u32>; 3] = [DI.word(8), DI.word(0xc), DI.word(0x10)];
const ADDRESS: Reg<u32> = DI.word(0x14);
const LENGTH: Reg<u32> = DI.word(0x18);
const CONTROL: Reg<u32> = DI.word(0x1c);
const VALUE: Reg<u32> = DI.word(0x20);
const RESET: Reg<u32> = PI.word(0x24);

const STATUS_DONE: u32 = 1 << 4;
/// Enable bits for errors, finished transfers and breaks. The flag of each is one
/// bit higher.
const STATUS_ENABLE: u32 = 1 << 1 | 1 << 3 | 1 << 5;
const COVER_ENABLE: u32 = 1 << 1;
const COVER_CHANGED: u32 = 1 << 2;
const CONTROL_START: u32 = 1 << 0;
const CONTROL_DMA: u32 = 1 << 1;
const RESET_DRIVE: u32 = 1 << 2;
const RESET_ALWAYS: u32 = 1 << 0;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// Time that a drive needs after a hard reset.
const START_TIME: Duration = Duration::from_millis(1150);

/// Version register of the processor in a GameCube.
const GEKKO: u32 = 0x0008_3214;

/// What the end of a request passes on.
struct Answer {
    value: u32,
    id: DiscId,
    buffer: Option<DmaBuf>,
    info: Option<Info>,
}

type Done = Box<dyn FnOnce(Result<Answer, Error>) + Send>;

struct Job {
    id: u32,
    request: Request,
    buffer: Option<DmaBuf>,
    done: Done,
}

struct Driver {
    thread: Option<Thread>,
    queue: Queue<Job>,
    next_id: u32,
    current: Option<u32>,
    state: State,
    is_fatal: bool,
    is_paused: bool,
    is_canceled: bool,
    is_cover_closed: bool,
    /// Whether the last command worked, once it ended.
    outcome: Option<bool>,
    unlock: Option<Unlock>,
    info: Option<Info>,
}

static DRIVER: IrqCell<Driver> = IrqCell::new(Driver {
    thread: None,
    queue: Queue::new(),
    next_id: 0,
    current: None,
    state: State::End,
    is_fatal: false,
    is_paused: false,
    is_canceled: false,
    is_cover_closed: false,
    outcome: None,
    unlock: None,
    info: None,
});

/// Wakes the thread of this module.
static WAKE: WaitQueue = WaitQueue::new();

/// Starts the thread of this module. Later calls do nothing, and operations do
/// this when needed.
#[doc(alias = "DVD_Init")]
pub fn init() {
    let _guard = interrupt::disable();
    if DRIVER.with(|d| d.thread.is_some()) {
        return;
    }
    reset_interface();
    irq::set_handler(Irq::PiDi, Some(on_interrupt));
    irq::enable(IrqMask::PI_DI);
    let thread = thread::Builder::new()
        .priority(thread::Priority::new(0x10))
        .suspended()
        .spawn(serve)
        .thread();
    DRIVER.with(|d| d.thread = Some(thread));
    thread.resume();
}

fn reset_interface() {
    STATUS.write(STATUS_ENABLE);
    COVER.write(COVER.read());
}

#[doc(alias = "__DVDInterruptHandler")]
fn on_interrupt(_: Irq) {
    let status = STATUS.read();
    let enabled = status & STATUS_ENABLE;
    let events = status & enabled << 1;
    STATUS.write(events | enabled);
    let cover = COVER.read();
    let is_cover_closed = cover & COVER_ENABLE != 0 && cover & COVER_CHANGED != 0;
    COVER.write(cover & COVER_CHANGED);
    DRIVER.with(|d| {
        if events != 0 {
            d.outcome = Some(events & STATUS_DONE != 0);
        }
        d.is_cover_closed |= is_cover_closed;
    });
    WAKE.broadcast();
}

struct Port {
    buffer: Option<DmaBuf>,
    id: DmaBuf,
    info: DmaBuf,
}

impl Port {
    fn target(&self, target: Target, len: u32) -> u32 {
        let (buffer, offset) = match target {
            Target::Request(offset) => (self.buffer.as_ref().expect("no buffer"), offset),
            Target::Id => (&self.id, 0),
            Target::Info => (&self.info, 0),
        };
        assert!(offset as usize + len as usize <= buffer.padded().len());
        buffer.physical() + offset
    }
}

impl Hardware for Port {
    fn run(&mut self, command: Command) -> Outcome {
        COVER.write(COVER.read());
        let (address, len) = match command.transfer {
            Some((target, len)) => (self.target(target, len), len),
            None => (0, 0),
        };
        for (register, word) in COMMAND.into_iter().zip(command.words) {
            register.write(word);
        }
        ADDRESS.write(address);
        LENGTH.write(len);
        DRIVER.with(|d| d.outcome = None);
        let needs_dma = command.transfer.is_some() || command.has_payload;
        CONTROL.write(CONTROL_START | if needs_dma { CONTROL_DMA } else { 0 });

        let _guard = interrupt::disable();
        let end = time::ticks() + CLOCK.duration_to_ticks(COMMAND_TIMEOUT);
        loop {
            if let Some(is_done) = DRIVER.with(|d| d.outcome.take()) {
                let missing = if len == 0 { 0 } else { LENGTH.read() };
                return if is_done {
                    Outcome::Done { missing }
                } else {
                    Outcome::Failed { missing }
                };
            }
            let left = end.saturating_sub(time::ticks());
            if left == 0 {
                return Outcome::TimedOut;
            }
            WAKE.wait_timeout(CLOCK.ticks_to_duration(left));
        }
    }

    fn value(&mut self) -> u32 {
        VALUE.read()
    }

    fn take_id(&mut self) -> [u8; ID_SIZE] {
        self.id.invalidate();
        self.id[..].try_into().expect("buffer has this size")
    }

    fn take_info(&mut self) -> [u8; INFO_SIZE] {
        self.info.invalidate();
        self.info[..].try_into().expect("buffer has this size")
    }

    fn reset(&mut self, reset: Reset) {
        if reset != Reset::Interface {
            COVER.write(COVER_ENABLE);
            let config = RESET.read();
            RESET.write(config & !RESET_DRIVE | RESET_ALWAYS);
            time::busy_wait(Duration::from_micros(12));
            let hard = if reset == Reset::Hard { RESET_DRIVE } else { 0 };
            RESET.write(config | hard | RESET_ALWAYS);
        }
        reset_interface();
        if reset == Reset::Hard {
            thread::sleep(START_TIME);
        }
    }

    fn wait_for_cover(&mut self) -> bool {
        let _guard = interrupt::disable();
        DRIVER.with(|d| d.is_cover_closed = false);
        COVER.write(COVER_ENABLE);
        WAKE.wait_for(|| {
            DRIVER.with(|d| {
                let is_canceled = core::mem::take(&mut d.is_canceled);
                (is_canceled || d.is_cover_closed).then_some(!is_canceled)
            })
        })
    }

    fn take_cancel(&mut self) -> bool {
        DRIVER.with(|d| core::mem::take(&mut d.is_canceled))
    }

    fn show(&mut self, state: State) {
        DRIVER.with(|d| d.state = state);
    }

    fn store_error(&mut self, code: u8) {
        system::update_settings(|settings| settings.set_drive_error(code));
    }

    fn disc_id(&mut self) -> [u8; ID_SIZE] {
        DISC_ID.read().to_bytes()
    }

    fn set_disc_id(&mut self, id: &[u8; ID_SIZE]) {
        DISC_ID.write(DiscId::from_bytes(id));
    }
}

/// Main function of the thread.
fn serve() {
    let mut drive = Drive::new();
    let mut port = Port {
        buffer: None,
        id: DmaBuf::zeroed(ID_SIZE),
        info: DmaBuf::zeroed(INFO_SIZE),
    };
    port.id.flush();
    port.info.flush();
    loop {
        let (job, unlock) = WAKE.wait_for(|| {
            DRIVER.with(|d| {
                let job = if d.is_paused { None } else { d.queue.pop() }?;
                d.current = Some(job.id);
                d.is_canceled = false;
                d.state = State::Busy;
                Some((job, d.unlock))
            })
        });
        drive.set_unlock(unlock);
        port.buffer = job.buffer;
        let result = drive.execute(&mut port, &job.request);
        let mut buffer = port.buffer.take();
        if CONTROL.read() & CONTROL_START != 0 {
            // The interface may still write to memory after a timeout, so the
            // memory cannot be used again.
            core::mem::forget(buffer.take());
        }
        if let Some(buffer) = &mut buffer {
            buffer.invalidate();
        }
        DRIVER.with(|d| {
            d.current = None;
            d.is_fatal = drive.is_fatal();
            d.info = drive.info();
        });
        (job.done)(result.map(|value| Answer {
            value,
            id: DiscId::from_bytes(&port.take_id()),
            buffer,
            info: drive.info(),
        }));
    }
}

/// Something that the drive should do.
///
/// Nothing happens until [`wait`](Self::wait) or [`then`](Self::then).
#[doc(alias = "dvdcmdblk")]
#[doc(alias = "_dvdcmdblk")]
#[must_use = "operations do nothing until they are started"]
pub struct Operation<T> {
    request: Request,
    buffer: Option<DmaBuf>,
    priority: Priority,
    convert: fn(Answer) -> T,
}

impl<T: Send + 'static> Operation<T> {
    fn new(request: Request, priority: Priority, convert: fn(Answer) -> T) -> Self {
        Operation {
            request,
            buffer: None,
            priority,
            convert,
        }
    }

    /// Changes the priority.
    pub fn priority(self, priority: Priority) -> Self {
        Self { priority, ..self }
    }

    /// Starts the operation and sleeps until its end.
    ///
    /// # Panics
    ///
    /// Panics in functions that [`then`](Self::then) calls and in interrupt
    /// handlers.
    #[track_caller]
    pub fn wait(self) -> Result<T, Error> {
        init();
        crate::kernel::assert_can_block();
        assert!(
            DRIVER.with(|d| d.thread) != Some(thread::current()),
            "the thread of the drive cannot wait for itself"
        );
        let result = Arc::new((WaitQueue::new(), IrqCell::new(None)));
        let other = result.clone();
        self.then(move |value| {
            other.1.with(|slot| *slot = Some(value));
            other.0.signal();
        });
        let (queue, slot) = &*result;
        queue.wait_for(|| slot.with(Option::take))
    }

    /// Starts the operation. The thread of the drive calls `done` at its end, and
    /// other operations wait until that returns.
    #[doc(alias = "dvdcbcallback")]
    #[doc(alias = "dvdcallback")]
    pub fn then(self, done: impl FnOnce(Result<T, Error>) + Send + 'static) -> Ticket {
        init();
        let convert = self.convert;
        if let Some(buffer) = &self.buffer {
            buffer.flush();
        }
        let done: Done = Box::new(move |answer| done(answer.map(convert)));
        let id = DRIVER.with(|d| {
            let id = d.next_id;
            d.next_id = id.wrapping_add(1);
            d.queue.push(
                self.priority,
                Job {
                    id,
                    request: self.request,
                    buffer: self.buffer,
                    done,
                },
            );
            id
        });
        WAKE.broadcast();
        Ticket(id)
    }
}

/// Names an operation that was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u32);

impl Ticket {
    /// How far the operation is.
    #[doc(alias = "DVD_GetCmdBlockStatus")]
    pub fn state(self) -> State {
        DRIVER.with(|d| {
            if d.current == Some(self.0) {
                d.state
            } else if d.queue.contains(|job| job.id == self.0) {
                State::Waiting
            } else {
                State::End
            }
        })
    }

    /// Ends the operation with [`Error::Canceled`]. If the drive works on it
    /// already, that happens after the current command.
    pub fn cancel(self) {
        let job = DRIVER.with(|d| {
            d.is_canceled |= d.current == Some(self.0);
            d.queue.remove(|job| job.id == self.0)
        });
        WAKE.broadcast();
        if let Some(job) = job {
            (job.done)(Err(Error::Canceled));
        }
    }
}

/// Ends all operations with [`Error::Canceled`], the current one after its current
/// command.
#[doc(alias = "DVD_CancelAllAsync")]
pub fn cancel_all() {
    DRIVER.with(|d| d.is_canceled |= d.current.is_some());
    WAKE.broadcast();
    while let Some(job) = DRIVER.with(|d| d.queue.pop()) {
        (job.done)(Err(Error::Canceled));
    }
}

/// Starts no more operations after the current one.
#[doc(alias = "DVD_Pause")]
pub fn pause() {
    DRIVER.with(|d| d.is_paused = true);
}

/// Starts operations again after [`pause`].
pub fn resume() {
    DRIVER.with(|d| d.is_paused = false);
    WAKE.broadcast();
}

/// What the drive is doing.
#[doc(alias = "DVD_GetDriveStatus")]
pub fn state() -> State {
    DRIVER.with(|d| match d.current {
        _ if d.is_fatal => State::FatalError,
        Some(_) => d.state,
        None if d.is_paused => State::Paused,
        None => State::End,
    })
}

/// Sets what makes drives read discs without the marks of a console maker, for
/// all later operations.
pub fn set_unlock(unlock: Option<Unlock>) {
    DRIVER.with(|d| d.unlock = unlock);
}

/// Resets the drive and makes the disc in it ready. Without a disc this waits for
/// the user to insert one.
#[doc(alias = "DVD_Mount")]
#[doc(alias = "DVD_MountAsync")]
pub fn mount() -> Operation<DiscId> {
    Operation::new(Request::Mount, Priority::High, |answer| answer.id)
}

/// Resets the drive.
#[doc(alias = "DVD_Reset")]
pub fn reset(reset: Reset) -> Operation<()> {
    Operation::new(Request::Reset(reset), Priority::Highest, |_| ())
}

/// Fills the buffer, rounded up to 32 bytes, with data from `offset` on.
///
/// The offset has to be a multiple of four.
#[doc(alias = "DVD_ReadPrio")]
#[doc(alias = "DVD_ReadAbsAsyncPrio")]
pub fn read(offset: u64, buffer: DmaBuf) -> Result<Operation<DmaBuf>, Error> {
    read_with(offset, buffer, true)
}

/// Same as [`read`], but ends with [`Error::CoverClosed`] instead of continuing
/// after the cover was open.
#[doc(alias = "DVD_ReadAbsAsyncForBS")]
pub fn read_once(offset: u64, buffer: DmaBuf) -> Result<Operation<DmaBuf>, Error> {
    read_with(offset, buffer, false)
}

fn read_with(offset: u64, buffer: DmaBuf, resumes: bool) -> Result<Operation<DmaBuf>, Error> {
    let len = buffer.padded().len() as u32;
    check_offset(offset, len.into())?;
    let request = Request::Read {
        offset,
        len,
        resumes,
    };
    Ok(Operation {
        buffer: Some(buffer),
        ..Operation::new(request, Priority::Normal, |answer| {
            answer.buffer.expect("reads keep their buffer")
        })
    })
}

fn check_offset(offset: u64, len: u64) -> Result<(), Error> {
    let fits = offset.checked_add(len).is_some_and(|end| end <= DISC_END);
    if fits && offset.is_multiple_of(4) {
        Ok(())
    } else {
        Err(Error::InvalidOffset)
    }
}

/// Moves the lens, so that a later read from there starts sooner.
#[doc(alias = "DVD_SeekPrio")]
#[doc(alias = "DVD_SeekAbsAsyncPrio")]
pub fn seek(offset: u64) -> Result<Operation<()>, Error> {
    check_offset(offset, 0)?;
    let request = Request::Seek { offset };
    Ok(Operation::new(request, Priority::Normal, |_| ()))
}

/// Reads the identification of the disc.
#[doc(alias = "DVD_ReadDiskID")]
pub fn read_id() -> Operation<DiscId> {
    Operation::new(Request::ReadId, Priority::Normal, |answer| answer.id)
}

/// Asks for the description of the drive.
#[doc(alias = "DVD_Inquiry")]
#[doc(alias = "DVD_InquiryAsync")]
pub fn inquiry() -> Operation<Info> {
    Operation::new(Request::Inquiry, Priority::Normal, |answer| {
        answer.info.expect("an inquiry sets this")
    })
}

/// Asks for the condition of the drive and its last error.
#[doc(alias = "DVD_LowGetStatus")]
pub fn status() -> Operation<Status> {
    Operation::new(Request::Status, Priority::Highest, |answer| {
        Status(answer.value)
    })
}

/// Stops audio from the disc at the end of its track.
#[doc(alias = "DVD_StopStreamAtEnd")]
#[doc(alias = "DVD_StopStreamAtEndAsync")]
pub fn stop_stream_at_end() -> Operation<()> {
    Operation::new(Request::StopStreamAtEnd, Priority::High, |_| ())
}

/// Decides whether the drive has a buffer for audio, which is `size` blocks large, up
/// to 15. Zero stands for the usual size.
#[doc(alias = "__DVDAudioBufferConfig")]
pub fn configure_audio(is_on: bool, size: u32) -> Operation<()> {
    let request = Request::ConfigureAudio { is_on, size };
    Operation::new(request, Priority::Normal, |_| ())
}

/// Makes the drive accept the disc and spins it up.
#[doc(alias = "DVD_SpinUpDrive")]
#[doc(alias = "DVD_SpinUpDriveAsync")]
pub fn spin_up() -> Operation<()> {
    Operation::new(Request::SpinUp, Priority::High, |_| ())
}

/// Controls the motor. This needs an [`Unlock`].
#[doc(alias = "DVD_ControlDrive")]
#[doc(alias = "DVD_ControlDriveAsync")]
pub fn control(motor: Motor) -> Operation<()> {
    Operation::new(Request::Motor(motor), Priority::High, |_| ())
}

/// Moves the start of the disc for later reads. This needs an [`Unlock`].
#[doc(alias = "DVD_SetGCMOffset")]
#[doc(alias = "DVD_SetGCMOffsetAsync")]
pub fn set_offset(offset: u64) -> Result<Operation<()>, Error> {
    check_offset(offset, 0)?;
    let request = Request::SetOffset(offset);
    Ok(Operation::new(request, Priority::High, |_| ()))
}

/// Identification of the disc that the program came from or mounted.
#[doc(alias = "DVD_GetCurrentDiskID")]
pub fn current_id() -> DiscId {
    DISC_ID.read()
}

/// Description of the drive, if an operation asked for it already.
#[doc(alias = "DVD_GetDriveInfo")]
pub fn drive_info() -> Option<Info> {
    DRIVER.with(|d| d.info)
}

/// The drive as a storage device for file systems.
#[doc(alias = "__io_gcdvd")]
#[derive(Debug)]
pub struct DiscDrive(());

impl DiscDrive {
    /// Makes the disc in the drive ready, see [`mount`].
    pub fn open() -> Result<DiscDrive, Error> {
        if spr::pvr() == GEKKO {
            mount().wait()?;
        } else {
            // The drive of a Wii needs less work.
            reset(Reset::Hard).wait()?;
            DISC_ID.write(read_id().wait()?);
        }
        Ok(DiscDrive(()))
    }
}

impl Disc for DiscDrive {
    type Error = Error;

    fn device_type(&self) -> DeviceType {
        DeviceType::GAMECUBE_DVD
    }

    fn features(&self) -> Features {
        Features::READ | Features::GAMECUBE_DVD
    }

    fn sector_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn is_inserted(&mut self) -> bool {
        // An operation that waits for the user would block the question.
        !matches!(state(), State::NoDisc | State::CoverOpen | State::Retry)
            && status()
                .wait()
                .is_ok_and(|status| status.condition() == Condition::Ready)
    }

    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Error> {
        const PIECE: usize = 0x1_0000;

        assert!(buffer.len().is_multiple_of(SECTOR_SIZE));
        let mut offset = u64::from(sector) * SECTOR_SIZE as u64;
        let mut memory = DmaBuf::zeroed(buffer.len().min(PIECE));
        for piece in buffer.chunks_mut(PIECE) {
            memory.truncate(piece.len());
            memory = read(offset, memory)?.wait()?;
            piece.copy_from_slice(&memory);
            offset += piece.len() as u64;
        }
        Ok(())
    }

    fn write_sectors(&mut self, _: u32, _: &[u8]) -> Result<(), Error> {
        Err(Error::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_have_to_be_on_the_disc() {
        let error = |offset, len| read(offset, DmaBuf::zeroed(len)).err();
        assert_eq!(error(DISC_END - 32, 32), None);
        assert_eq!(error(DISC_END - 32, 33), Some(Error::InvalidOffset));
        assert_eq!(error(u64::MAX - 3, 32), Some(Error::InvalidOffset));
        assert_eq!(error(2, 32), Some(Error::InvalidOffset));
        assert!(seek(0).is_ok());
    }
}
