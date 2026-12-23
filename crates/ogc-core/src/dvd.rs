// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)
// SPDX-FileCopyrightText: Copyright (C) 2005 The GameCube Linux Team
// SPDX-FileCopyrightText: Copyright (C) 2005 Albert Herranz

//! Commands of the GameCube disc drive and the recovery from its errors.
//!
//! [`Drive::execute`] carries a [`Request`] out on anything that implements
//! [`Hardware`]. It repeats commands, waits for the user to close the cover and
//! continues when the same disc is back.

use alloc::collections::VecDeque;

/// Size of the identification at the start of a disc.
pub const ID_SIZE: usize = 0x20;
/// Size of the description of a drive.
pub const INFO_SIZE: usize = 0x20;
/// Largest piece of a read. Requests can be canceled between two pieces.
pub const CHUNK_SIZE: u32 = 0x8_0000;
/// End of the largest disc that a drive can read, in bytes.
pub const DISC_END: u64 = 8_511_160_320;

/// Error codes of the drive, the low 24 bits of a [`Status`].
pub mod error {
    #[doc(alias = "DVD_ERROR_NO_ERROR")]
    pub const NONE: u32 = 0x00_0000;
    #[doc(alias = "DVD_ERROR_MOTOR_STOPPED")]
    pub const MOTOR_STOPPED: u32 = 0x02_0400;
    #[doc(alias = "DVD_ERROR_DISK_ID_NOT_READ")]
    pub const ID_NOT_READ: u32 = 0x02_0401;
    #[doc(alias = "DVD_ERROR_MEDIUM_NOT_PRESENT")]
    pub const NO_MEDIUM: u32 = 0x02_3a00;
    #[doc(alias = "DVD_ERROR_SEEK_INCOMPLETE")]
    pub const SEEK_INCOMPLETE: u32 = 0x03_0200;
    #[doc(alias = "DVD_ERROR_UNRECOVERABLE_READ")]
    pub const UNRECOVERABLE_READ: u32 = 0x03_1100;
    #[doc(alias = "DVD_ERROR_TRANSFER_PROTOCOL")]
    pub const TRANSFER_PROTOCOL: u32 = 0x04_0800;
    #[doc(alias = "DVD_ERROR_INVALID_COMMAND")]
    pub const INVALID_COMMAND: u32 = 0x05_2000;
    #[doc(alias = "DVD_ERROR_AUDIOBUFFER_NOTSET")]
    pub const NO_AUDIO_BUFFER: u32 = 0x05_2001;
    #[doc(alias = "DVD_ERROR_BLOCK_OUT_OF_RANGE")]
    pub const OUT_OF_RANGE: u32 = 0x05_2100;
    #[doc(alias = "DVD_ERROR_INVALID_FIELD")]
    pub const INVALID_FIELD: u32 = 0x05_2400;
    #[doc(alias = "DVD_ERROR_INVALID_AUDIO_CMD")]
    pub const INVALID_AUDIO_COMMAND: u32 = 0x05_2401;
    #[doc(alias = "DVD_ERROR_INVALID_CONF_PERIOD")]
    pub const INVALID_CONFIGURATION_PERIOD: u32 = 0x05_2402;
    #[doc(alias = "DVD_ERROR_END_OF_USER_AREA")]
    pub const END_OF_USER_AREA: u32 = 0x05_6300;
    #[doc(alias = "DVD_ERROR_MEDIUM_CHANGED")]
    pub const MEDIUM_CHANGED: u32 = 0x06_2800;
    #[doc(alias = "DVD_ERROR_MEDIUM_CHANGE_REQ")]
    pub const MEDIUM_CHANGE_REQUESTED: u32 = 0x0b_5a01;
}

/// Stands for an error that has no code from the drive.
const INTERNAL_ERROR: u32 = 0x0123_4567;
/// Stands for a drive that did not answer.
const TIMEOUT: u32 = 0x0123_4568;

/// Condition of the drive in the top byte of a [`Status`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    #[doc(alias = "DVD_STATUS_READY")]
    Ready,
    #[doc(alias = "DVD_STATUS_COVER_OPENED")]
    CoverOpened,
    #[doc(alias = "DVD_STATUS_DISK_CHANGE")]
    DiscChanged,
    #[doc(alias = "DVD_STATUS_NO_DISK")]
    NoDisc,
    #[doc(alias = "DVD_STATUS_MOTOR_STOP")]
    MotorStopped,
    #[doc(alias = "DVD_STATUS_DISK_ID_NOT_READ")]
    IdNotRead,
    Other(u8),
}

/// What the drive says about its last command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status(pub u32);

impl Status {
    /// Condition of the drive.
    #[doc(alias = "DVD_STATUS")]
    pub fn condition(self) -> Condition {
        match (self.0 >> 24) as u8 {
            0 => Condition::Ready,
            1 => Condition::CoverOpened,
            2 => Condition::DiscChanged,
            3 => Condition::NoDisc,
            4 => Condition::MotorStopped,
            5 => Condition::IdNotRead,
            other => Condition::Other(other),
        }
    }

    /// One of the codes in [`error`].
    #[doc(alias = "DVD_ERROR")]
    pub fn error(self) -> u32 {
        self.0 & 0xff_ffff
    }

    /// Whether the same command can work the next time.
    #[doc(alias = "dvd_may_retry")]
    pub fn may_retry(self) -> bool {
        matches!(self.condition(), Condition::Ready | Condition::IdNotRead)
    }

    /// The byte that the console keeps in its settings for this error.
    pub fn short_code(self) -> u8 {
        const CODES: [u32; 17] = [
            error::NONE,
            error::NO_MEDIUM,
            error::MEDIUM_CHANGED,
            error::SEEK_INCOMPLETE,
            error::UNRECOVERABLE_READ,
            error::INVALID_COMMAND,
            error::NO_AUDIO_BUFFER,
            error::OUT_OF_RANGE,
            error::INVALID_FIELD,
            error::INVALID_AUDIO_COMMAND,
            error::INVALID_CONFIGURATION_PERIOD,
            error::MEDIUM_CHANGE_REQUESTED,
            error::END_OF_USER_AREA,
            error::ID_NOT_READ,
            error::MOTOR_STOPPED,
            error::TRANSFER_PROTOCOL,
            0x10_0007,
        ];
        match self.0 {
            INTERNAL_ERROR => return 255,
            TIMEOUT => return 254,
            _ => {}
        }
        let code = self.error();
        let number = match CODES.iter().position(|&known| known == code) {
            Some(number) => number as u8,
            None if (0x10_0000..=0x10_0008).contains(&code) => 17,
            None => 29,
        };
        number + ((self.0 >> 24) as u8).min(6) * 30
    }
}

/// Which way the drive is started again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// Starts the program of the drive from the beginning.
    #[doc(alias = "DVD_RESETHARD")]
    Hard,
    /// Starts the program of the drive again and spins the disc up.
    #[doc(alias = "DVD_RESETSOFT")]
    Soft,
    /// Only gets the interface ready.
    #[doc(alias = "DVD_RESETNONE")]
    Interface,
}

bitflags::bitflags! {
    /// How to control the motor. Without any flag the disc stops.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Motor: u32 {
        /// Spins the disc up.
        #[doc(alias = "DVD_SPINMOTOR_UP")]
        const UP = 0x0100;
        /// Makes the drive accept the disc.
        #[doc(alias = "DVD_SPINMOTOR_ACCEPT")]
        const ACCEPT = 0x4000;
        /// Makes the drive check the disc.
        #[doc(alias = "DVD_SPINMOTOR_CHECKDISK")]
        const CHECK_DISC = 0x8000;
    }
}

/// What the drive should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Finds out what the drive and disc can do and makes them ready.
    Mount,
    /// Reads the identification of the disc.
    ReadId,
    /// Reads data.
    Read {
        /// Start on the disc, a multiple of four.
        offset: u64,
        /// Number of bytes, a multiple of 32.
        len: u32,
        /// Whether to continue after the user opened and closed the cover. If not,
        /// this ends with [`Error::CoverClosed`].
        resumes: bool,
    },
    /// Moves the lens.
    Seek { offset: u64 },
    /// Asks for the description of the drive.
    Inquiry,
    /// Asks for the current [`Status`].
    Status,
    /// Stops playing audio from the disc at the end of the track.
    StopStreamAtEnd,
    /// Decides whether the drive has a buffer for audio, which is `size` blocks
    /// large, up to 15. Zero stands for the usual size.
    ConfigureAudio { is_on: bool, size: u32 },
    /// Spins the disc up.
    SpinUp,
    /// Controls the motor. Needs an [`Unlock`].
    Motor(Motor),
    /// Moves the start of the disc for later reads. Needs an [`Unlock`].
    SetOffset(u64),
    /// Starts the drive again.
    Reset(Reset),
}

impl Request {
    /// Bytes that this moves to main memory.
    fn len(&self) -> u32 {
        match *self {
            Self::Read { len, .. } => len,
            Self::ReadId => ID_SIZE as u32,
            Self::Inquiry => INFO_SIZE as u32,
            _ => 0,
        }
    }
}

/// Why a request failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The drive reported an error that repeating does not solve, or did not
    /// answer. Everything but a new mount fails from then on.
    #[doc(alias = "DVD_ERROR_FATAL")]
    Fatal,
    /// The request was canceled.
    #[doc(alias = "DVD_ERROR_CANCELED")]
    Canceled,
    /// The cover was open in between.
    #[doc(alias = "DVD_ERROR_COVER_CLOSED")]
    CoverClosed,
    /// Another disc is in the drive now.
    DiscChanged,
    /// The request needs an [`Unlock`].
    Locked,
    /// The offset lies outside of the disc or is not a multiple of four.
    InvalidOffset,
    /// Discs cannot be written.
    ReadOnly,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Fatal => "fatal drive error",
            Self::Canceled => "canceled",
            Self::CoverClosed => "cover was open",
            Self::DiscChanged => "another disc was inserted",
            Self::Locked => "drive is locked",
            Self::InvalidOffset => "invalid disc offset",
            Self::ReadOnly => "discs are read only",
        })
    }
}

impl core::error::Error for Error {}

/// What the drive is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Everything fails until the next mount.
    #[doc(alias = "DVD_STATE_FATAL_ERROR")]
    FatalError,
    /// There is nothing to do.
    #[doc(alias = "DVD_STATE_END")]
    End,
    /// Working on a request.
    #[doc(alias = "DVD_STATE_BUSY")]
    #[doc(alias = "DVD_STATE_COVER_CLOSED")]
    Busy,
    /// Behind other requests in the queue.
    #[doc(alias = "DVD_STATE_WAITING")]
    Waiting,
    /// Waits for the user to insert a disc.
    #[doc(alias = "DVD_STATE_NO_DISK")]
    NoDisc,
    /// Waits for the user to close the cover.
    #[doc(alias = "DVD_STATE_COVER_OPEN")]
    CoverOpen,
    /// Does not start requests.
    Paused,
    /// The disc cannot be read. Waits for the user to open and close the cover.
    #[doc(alias = "DVD_STATE_RETRY")]
    Retry,
}

/// What gives access to the maintenance functions of a drive.
///
/// They let a drive accept discs without the marks of a console maker. This
/// library does not contain these codes, so the program has to bring them.
#[derive(Clone, Copy, Debug)]
pub struct Unlock {
    /// Two commands that the drive wants to see first.
    pub commands: [[u8; 12]; 2],
    /// Returns the program extension for a drive, by its [`Info::release_date`].
    pub extension: fn(release_date: u32) -> Option<&'static [u8]>,
}

/// Where the drive puts the data of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The buffer of the request, from this offset.
    Request(u32),
    /// Memory for [`Hardware::take_id`].
    Id,
    /// Memory for [`Hardware::take_info`].
    Info,
}

/// One command for the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// Contents of the command registers.
    pub words: [u32; 3],
    /// Where to put data, and how many bytes.
    pub transfer: Option<(Target, u32)>,
    /// Marks a command that is followed by a second one with data in it.
    pub has_payload: bool,
}

impl Command {
    const fn new(words: [u32; 3]) -> Command {
        Command {
            words,
            transfer: None,
            has_payload: false,
        }
    }

    const fn read_data(words: [u32; 3], target: Target, len: u32) -> Command {
        Command {
            words,
            transfer: Some((target, len)),
            has_payload: false,
        }
    }

    fn from_bytes(bytes: &[u8]) -> Command {
        let mut packet = [0; 12];
        packet[..bytes.len()].copy_from_slice(bytes);
        let (words, _) = packet.as_chunks::<4>();
        Command::new([0, 1, 2].map(|index| u32::from_be_bytes(words[index])))
    }

    fn inquiry(target: Target) -> Command {
        Command::read_data([0x1200_0000, 0, INFO_SIZE as u32], target, INFO_SIZE as u32)
    }

    fn read_id(target: Target) -> Command {
        Command::read_data([0xa800_0040, 0, ID_SIZE as u32], target, ID_SIZE as u32)
    }

    fn read(offset: u64, len: u32, target: Target) -> Command {
        Command::read_data([0xa800_0000, (offset >> 2) as u32, len], target, len)
    }

    fn seek(offset: u64) -> Command {
        Command::new([0xab00_0000, (offset >> 2) as u32, 0])
    }

    const REQUEST_ERROR: Command = Command::new([0xe000_0000, 0, 0]);
    const STOP_STREAM_AT_END: Command = Command::new([0xe100_0000, 0, 0]);
    const STOP_MOTOR: Command = Command::new([0xe300_0000, 0, 0]);

    fn configure_audio(is_on: bool, size: u32) -> Command {
        let size = if size == 0 { 0x0a } else { size & 0x0f };
        let value = if is_on { 0x1_0000 | size } else { 0 };
        Command::new([0xe400_0000 | value, 0, 0])
    }

    fn set_offset(offset: u64) -> Command {
        Command::new([0x3200_0000, (offset >> 2) as u32, 0])
    }

    fn enable_extensions(is_on: bool) -> Command {
        Command::new([0x5500_0000 | u32::from(is_on) << 16, 0, 0])
    }

    fn set_status(status: u32) -> Command {
        Command::new([0xee00_0000 | status & 0xff_ffff, 0, 0])
    }

    fn write_memory(address: u32, len: u32) -> Command {
        Command {
            has_payload: true,
            ..Command::new([0xfe01_0100, address, len << 16])
        }
    }

    fn motor(motor: Motor) -> Command {
        Command::new([0xfe11_0000 | motor.bits() & 0xff00, 0, 0])
    }

    fn call(address: u32) -> Command {
        Command::new([0xfe12_0000, address, u32::from_be_bytes(*b"func")])
    }
}

/// How a command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The drive finished. This many bytes did not arrive.
    Done { missing: u32 },
    /// The drive reports an error. This many bytes did not arrive.
    Failed { missing: u32 },
    /// The drive did not answer in time.
    TimedOut,
}

/// Description of a drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(alias = "dvddrvinfo")]
#[doc(alias = "_dvddrvinfo")]
pub struct Info {
    #[doc(alias = "rev_level")]
    pub revision: u16,
    #[doc(alias = "dev_code")]
    pub device_code: u16,
    /// Date of the program in the drive, in decimal digits.
    #[doc(alias = "rel_date")]
    pub release_date: u32,
}

impl Info {
    /// Reads the answer of the drive.
    pub fn parse(data: &[u8; INFO_SIZE]) -> Info {
        Info {
            revision: u16::from_be_bytes([data[0], data[1]]),
            device_code: u16::from_be_bytes([data[2], data[3]]),
            release_date: u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
        }
    }
}

/// The connection to a drive.
pub trait Hardware {
    /// Sends a command and waits for its end.
    fn run(&mut self, command: Command) -> Outcome;
    /// The value that the last command returned.
    fn value(&mut self) -> u32;
    /// The data of the last command with [`Target::Id`].
    fn take_id(&mut self) -> [u8; ID_SIZE];
    /// The data of the last command with [`Target::Info`].
    fn take_info(&mut self) -> [u8; INFO_SIZE];
    /// Starts the drive again, and waits for it after a hard reset.
    fn reset(&mut self, reset: Reset);
    /// Waits until the user closes the cover. Returns `false` when the request was
    /// canceled in the meantime.
    fn wait_for_cover(&mut self) -> bool;
    /// Whether to give up on the request. This clears the mark.
    fn take_cancel(&mut self) -> bool;
    /// Tells what the drive is doing.
    fn show(&mut self, state: State);
    /// Keeps the last serious error in the settings of the console.
    fn store_error(&mut self, code: u8);
    /// Identification of the disc that programs use.
    fn disc_id(&mut self) -> [u8; ID_SIZE];
    /// Changes the identification of the disc that programs use.
    fn set_disc_id(&mut self, id: &[u8; ID_SIZE]);
}

/// Address of a program extension in the drive.
const EXTENSION_ADDRESS: u32 = 0x40_d000;

/// Something to do for a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Send the command of the request.
    Run,
    /// Ask for the reason of a failure.
    Examine,
    /// Reset a drive that does not answer.
    TimedOut,
    /// Stop the motor and wait for the user to take a look at the disc.
    Retry,
    /// Wait until the user closes the cover.
    Wait(State),
    /// Get the disc ready after the user closed the cover.
    CoverClosed,
    /// Read the identification of the inserted disc.
    ReadId,
}

/// Which way to deal with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    /// The disc is not there or not the same.
    Medium,
    Fatal,
    /// Repeat the command if the drive allows it.
    Retry,
    /// Repeat the last step.
    Repeat,
}

/// What is known about a drive.
#[derive(Clone, Debug)]
pub struct Drive {
    unlock: Option<Unlock>,
    info: Option<Info>,
    is_fatal: bool,
    /// Where to continue after a canceled request.
    resume: Option<Step>,
    /// What [`Category::Repeat`] repeats.
    last_step: Step,
    last_error: u32,
    failures: u32,
    was_checked: bool,
    /// The disc can be read without more work.
    is_readable: bool,
    was_reset: bool,
    is_extended: bool,
    has_extensions: bool,
}

impl Default for Drive {
    fn default() -> Self {
        Self::new()
    }
}

impl Drive {
    pub const fn new() -> Drive {
        Drive {
            unlock: None,
            info: None,
            is_fatal: false,
            resume: None,
            last_step: Step::Run,
            last_error: 0,
            failures: 0,
            was_checked: false,
            is_readable: false,
            was_reset: false,
            is_extended: false,
            has_extensions: true,
        }
    }

    /// Sets what gives access to maintenance functions.
    pub fn set_unlock(&mut self, unlock: Option<Unlock>) {
        self.unlock = unlock;
    }

    /// Description of the drive, if something asked for it already.
    pub fn info(&self) -> Option<Info> {
        self.info
    }

    /// Whether all requests fail until the next mount.
    pub fn is_fatal(&self) -> bool {
        self.is_fatal
    }

    /// Carries a request out. The result is the number of bytes for requests that
    /// move data, the status for [`Request::Status`], and zero for others.
    pub fn execute(&mut self, hw: &mut impl Hardware, request: &Request) -> Result<u32, Error> {
        match *request {
            Request::Mount => return self.mount(hw),
            Request::Reset(reset) => {
                self.reset(hw, reset);
                return Ok(0);
            }
            // The answer matters most when the drive has a problem.
            Request::Status => {
                return match hw.run(Command::REQUEST_ERROR) {
                    Outcome::Done { .. } => Ok(hw.value()),
                    _ => Err(Error::Fatal),
                };
            }
            Request::Read { len: 0, .. } => return Ok(0),
            Request::Motor(_) | Request::SetOffset(_) if self.unlock.is_none() => {
                return Err(Error::Locked);
            }
            _ => {}
        }
        if self.is_fatal {
            return Err(Error::Fatal);
        }
        if *request == Request::SpinUp {
            self.reset(hw, Reset::Interface);
        }
        let mut transferred = 0;
        let mut step = self.resume.take().unwrap_or(Step::Run);
        loop {
            hw.show(State::Busy);
            step = match step {
                Step::Run => {
                    self.last_step = Step::Run;
                    match self.run(hw, request, &mut transferred)? {
                        Some(step) => step,
                        None => return Ok(transferred),
                    }
                }
                Step::Examine => self.examine(hw, request)?,
                Step::TimedOut => {
                    hw.store_error(Status(TIMEOUT).short_code());
                    self.reset(hw, Reset::Soft);
                    self.is_fatal = true;
                    return Err(Error::Fatal);
                }
                Step::Retry => match hw.run(Command::STOP_MOTOR) {
                    Outcome::Done { .. } => {
                        self.failures = 0;
                        self.check_cancel(hw, Some(Step::Wait(State::Retry)))?;
                        Step::Wait(State::Retry)
                    }
                    Outcome::Failed { .. } => return Err(self.fail(hw, INTERNAL_ERROR)),
                    Outcome::TimedOut => Step::TimedOut,
                },
                Step::Wait(state) => {
                    hw.show(state);
                    if !hw.wait_for_cover() {
                        self.resume = Some(step);
                        return Err(Error::Canceled);
                    }
                    Step::CoverClosed
                }
                Step::CoverClosed => self.cover_closed(hw, request)?,
                Step::ReadId => match hw.run(Command::read_id(Target::Id)) {
                    Outcome::Done { .. } => {
                        self.failures = 0;
                        if hw.take_id() != hw.disc_id() {
                            return Err(Error::DiscChanged);
                        }
                        Step::Run
                    }
                    Outcome::Failed { .. } => Step::Examine,
                    Outcome::TimedOut => Step::TimedOut,
                },
            };
        }
    }

    fn mount(&mut self, hw: &mut impl Hardware) -> Result<u32, Error> {
        self.is_fatal = false;
        self.resume = None;
        self.reset(hw, Reset::Hard);
        loop {
            let result = match self.execute(hw, &Request::SpinUp) {
                Ok(_) if self.is_readable => Ok(0),
                Ok(_) => self.execute(hw, &Request::ReadId),
                Err(error) => Err(error),
            };
            match result {
                Ok(_) => {
                    let id = hw.take_id();
                    hw.set_disc_id(&id);
                    return Ok(0);
                }
                Err(Error::CoverClosed) => {}
                Err(error) => return Err(error),
            }
        }
    }

    fn reset(&mut self, hw: &mut impl Hardware, reset: Reset) {
        self.is_extended = false;
        self.is_readable = false;
        self.was_reset = reset != Reset::Interface;
        self.failures = 0;
        hw.reset(reset);
    }

    fn fail(&mut self, hw: &mut impl Hardware, error: u32) -> Error {
        hw.store_error(Status(error).short_code());
        hw.run(Command::STOP_MOTOR);
        self.is_fatal = true;
        Error::Fatal
    }

    fn check_cancel(&mut self, hw: &mut impl Hardware, resume: Option<Step>) -> Result<(), Error> {
        if hw.take_cancel() {
            self.resume = resume;
            return Err(Error::Canceled);
        }
        Ok(())
    }

    /// Sends the command of a request. Returns the next step, or `None` at the end.
    fn run(
        &mut self,
        hw: &mut impl Hardware,
        request: &Request,
        transferred: &mut u32,
    ) -> Result<Option<Step>, Error> {
        let len = request.len();
        let mut piece = len;
        let command = match *request {
            Request::Read { offset, len, .. } => {
                piece = (len - *transferred).min(CHUNK_SIZE);
                let start = offset + u64::from(*transferred);
                Command::read(start, piece, Target::Request(*transferred))
            }
            Request::ReadId => {
                *transferred = 0;
                Command::read_id(Target::Id)
            }
            Request::Inquiry => {
                *transferred = 0;
                Command::inquiry(Target::Info)
            }
            Request::Seek { offset } => Command::seek(offset),
            Request::StopStreamAtEnd => Command::STOP_STREAM_AT_END,
            Request::ConfigureAudio { is_on, size } => Command::configure_audio(is_on, size),
            Request::Motor(motor) => match self.open(hw) {
                Ok(()) => Command::motor(motor),
                Err(step) => return Ok(Some(step)),
            },
            Request::SetOffset(offset) => match self.open(hw) {
                Ok(()) => Command::set_offset(offset),
                Err(step) => return Ok(Some(step)),
            },
            Request::SpinUp => {
                self.last_error = 0;
                self.has_extensions = true;
                return match self.spin_up(hw) {
                    Ok(Outcome::Done { .. }) => {
                        self.failures = 0;
                        self.check_cancel(hw, None)?;
                        Ok(None)
                    }
                    Ok(Outcome::Failed { .. }) => Ok(Some(Step::Examine)),
                    Ok(Outcome::TimedOut) => Ok(Some(Step::TimedOut)),
                    Err(step) => Ok(Some(step)),
                };
            }
            Request::Mount | Request::Status | Request::Reset(_) => {
                unreachable!("handled by the caller")
            }
        };
        let (is_done, missing) = match hw.run(command) {
            Outcome::Done { missing } => (true, missing),
            Outcome::Failed { missing } => (false, missing),
            Outcome::TimedOut => return Ok(Some(Step::TimedOut)),
        };
        *transferred += piece - missing.min(piece);
        if is_done {
            self.failures = 0;
            self.check_cancel(hw, None)?;
            let is_complete = *transferred == len;
            if is_complete && *request == Request::Inquiry {
                self.info = Some(Info::parse(&hw.take_info()));
            }
            return Ok((!is_complete).then_some(Step::Run));
        }
        if *request == Request::Inquiry {
            return Err(self.fail(hw, INTERNAL_ERROR));
        }
        if len != 0 && *transferred == len {
            self.check_cancel(hw, None)?;
            return Ok(None);
        }
        Ok(Some(Step::Examine))
    }

    fn categorize(&mut self, status: Status, request: &Request) -> Category {
        let error = status.error();
        if status.0 == error::MOTOR_STOPPED {
            self.last_error = error;
            return Category::Fatal;
        }
        if matches!(
            error,
            error::MEDIUM_CHANGED | error::NO_MEDIUM | error::MEDIUM_CHANGE_REQUESTED | 0x04_3100
        ) {
            return Category::Medium;
        }
        self.failures += 1;
        let is_same = core::mem::replace(&mut self.last_error, error) == error;
        if self.failures == 2 {
            return if is_same {
                Category::Fatal
            } else {
                Category::Retry
            };
        }
        if error != error::UNRECOVERABLE_READ && *request != Request::ReadId {
            Category::Repeat
        } else {
            Category::Retry
        }
    }

    fn examine(&mut self, hw: &mut impl Hardware, request: &Request) -> Result<Step, Error> {
        match hw.run(Command::REQUEST_ERROR) {
            Outcome::Done { .. } => {}
            Outcome::Failed { .. } => return Err(self.fail(hw, INTERNAL_ERROR)),
            Outcome::TimedOut => return Ok(Step::TimedOut),
        }
        let status = Status(hw.value());
        match self.categorize(status, request) {
            Category::Fatal => Err(self.fail(hw, status.0)),
            Category::Retry => {
                self.check_cancel(hw, None)?;
                if !status.may_retry() {
                    hw.store_error(status.short_code());
                    return Ok(Step::Retry);
                }
                if *request != Request::ReadId {
                    return Ok(Step::Run);
                }
                // A disc without the usual identification may work without the
                // extensions.
                self.last_error = 0;
                self.has_extensions = false;
                match self.spin_up(hw) {
                    Ok(Outcome::Done { .. }) => Ok(Step::Run),
                    Ok(Outcome::Failed { .. }) => Err(self.fail(hw, INTERNAL_ERROR)),
                    Ok(Outcome::TimedOut) => Ok(Step::TimedOut),
                    Err(step) => Ok(step),
                }
            }
            Category::Repeat => {
                self.check_cancel(hw, None)?;
                Ok(self.last_step)
            }
            Category::Medium => {
                let step = match status.condition() {
                    Condition::CoverOpened => Step::Wait(State::CoverOpen),
                    Condition::DiscChanged => Step::CoverClosed,
                    Condition::NoDisc => Step::Wait(State::NoDisc),
                    _ => return Err(self.fail(hw, INTERNAL_ERROR)),
                };
                self.check_cancel(hw, Some(step))?;
                Ok(step)
            }
        }
    }

    fn cover_closed(&mut self, hw: &mut impl Hardware, request: &Request) -> Result<Step, Error> {
        if matches!(
            request,
            Request::ReadId
                | Request::Read { resumes: false, .. }
                | Request::ConfigureAudio { .. }
                | Request::SpinUp
        ) {
            return Err(Error::CoverClosed);
        }
        self.has_extensions = true;
        if self.unlock.is_none() {
            // Nothing else makes the drive look at the new disc.
            self.reset(hw, Reset::Hard);
        }
        match self.spin_up(hw) {
            // The next command tells what is wrong, if anything is.
            Ok(_) => {
                self.last_step = Step::ReadId;
                Ok(Step::ReadId)
            }
            Err(step) => Ok(step),
        }
    }

    /// Makes the maintenance functions available.
    fn open(&mut self, hw: &mut impl Hardware) -> Result<(), Step> {
        let Some(unlock) = self.unlock else {
            return Ok(());
        };
        // Only the answer to the second command counts.
        hw.run(Command::from_bytes(&unlock.commands[0]));
        expect(hw.run(Command::from_bytes(&unlock.commands[1])))
    }

    /// Makes the drive accept the disc. Returns how the last command ended, or
    /// the next step when an earlier one failed.
    fn spin_up(&mut self, hw: &mut impl Hardware) -> Result<Outcome, Step> {
        const DONE: Outcome = Outcome::Done { missing: 0 };

        if !self.was_checked {
            self.is_readable = loop {
                match hw.run(Command::read_id(Target::Id)) {
                    Outcome::Done { missing: 0 } => break true,
                    Outcome::Done { .. } => {}
                    _ => break false,
                }
            };
            self.was_checked = true;
        }
        if self.is_readable {
            return Ok(DONE);
        }
        if !self.is_extended {
            if !self.was_reset {
                self.reset(hw, Reset::Hard);
            }
            if self.unlock.is_none() || !self.extend(hw)? {
                return Ok(DONE);
            }
        }
        self.open(hw)?;
        expect(hw.run(Command::enable_extensions(self.has_extensions)))?;
        let started = hw.run(Command::motor(Motor::ACCEPT | Motor::UP));
        expect(started)?;
        if self.last_error != 0 {
            return Ok(started);
        }
        Ok(hw.run(Command::set_status(0x06_0300)))
    }

    /// Adds the program extension to the drive. Returns `false` when there is none
    /// for this drive.
    fn extend(&mut self, hw: &mut impl Hardware) -> Result<bool, Step> {
        expect(hw.run(Command::inquiry(Target::Info)))?;
        let info = Info::parse(&hw.take_info());
        self.info = Some(info);
        self.open(hw)?;
        let Some(code) = self
            .unlock
            .and_then(|unlock| (unlock.extension)(info.release_date))
        else {
            return Ok(false);
        };
        for (address, piece) in (EXTENSION_ADDRESS..).step_by(12).zip(code.chunks(12)) {
            hw.run(Command::write_memory(address, piece.len() as u32));
            hw.run(Command::from_bytes(piece));
        }
        self.is_extended = true;
        expect(hw.run(Command::call(EXTENSION_ADDRESS)))?;
        Ok(true)
    }
}

fn expect(outcome: Outcome) -> Result<(), Step> {
    match outcome {
        Outcome::Done { .. } => Ok(()),
        Outcome::Failed { .. } => Err(Step::Examine),
        Outcome::TimedOut => Err(Step::TimedOut),
    }
}

/// How urgent a request is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Highest,
    High,
    #[default]
    Normal,
    Low,
}

/// Requests that wait for the drive, by priority and then by age.
#[derive(Debug)]
pub struct Queue<T> {
    levels: [VecDeque<T>; 4],
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Queue<T> {
    pub const fn new() -> Queue<T> {
        Queue {
            levels: [const { VecDeque::new() }; 4],
        }
    }

    /// Adds a request behind others of the same priority.
    pub fn push(&mut self, priority: Priority, item: T) {
        self.levels[priority as usize].push_back(item);
    }

    /// Takes the next request.
    pub fn pop(&mut self) -> Option<T> {
        self.levels.iter_mut().find_map(VecDeque::pop_front)
    }

    /// Whether any request matches.
    pub fn contains(&self, mut matches: impl FnMut(&T) -> bool) -> bool {
        self.levels.iter().flatten().any(&mut matches)
    }

    /// Takes the first request that matches.
    pub fn remove(&mut self, mut matches: impl FnMut(&T) -> bool) -> Option<T> {
        self.levels.iter_mut().find_map(|level| {
            let at = level.iter().position(&mut matches)?;
            level.remove(at)
        })
    }
}

#[cfg(test)]
#[path = "dvd_tests.rs"]
mod tests;
