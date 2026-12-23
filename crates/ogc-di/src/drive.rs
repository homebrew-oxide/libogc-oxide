// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Team Twiizers (Erant, marcan), rodries, emukidid

//! Access to the drive.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::time::Duration;

use ogc::disc::{DeviceType, Disc, Features};
use ogc::hw::cache;
use ogc::hw::dma::is_dma_safe;
use ogc::hw::mem::physical_address;
use ogc::hw::mmio::{Block, Reg};
use ogc::ipc::{self, Device, DmaBuf, Input, Mode};
use ogc::{thread, time};

use crate::message::{CACHE_SECTORS, MESSAGE_SIZE, encode, position_in_cache};
use crate::{DriveId, SECTOR_SIZE, command};

// SAFETY: transfers only write to buffers that are borrowed until their end, and
// only one `Drive` exists at a time.
#[allow(unsafe_code)]
const REGS: Block = unsafe { Block::new(0x0d80_6000) };
const STATUS: Reg<u32> = REGS.word(0);
const COVER: Reg<u32> = REGS.word(4);
const COMMAND: Reg<u32> = REGS.word(8);
const OFFSET: Reg<u32> = REGS.word(0xc);
const SIZE: Reg<u32> = REGS.word(0x10);
const ADDRESS: Reg<u32> = REGS.word(0x14);
const LENGTH: Reg<u32> = REGS.word(0x18);
const CONTROL: Reg<u32> = REGS.word(0x1c);

/// Clears old errors and turns the interrupts on.
const STATUS_START: u32 = 0x2e;
const STATUS_ERROR: u32 = 0x04;

// SAFETY: this register only tells which hardware the program can access.
#[allow(unsafe_code)]
const ACCESS: Block = unsafe { Block::new(0x0d80_0064) };

/// How often the service gets a chance.
#[doc(alias = "LIBDI_MAX_RETRIES")]
const ATTEMPTS: u32 = 16;

/// Time for a disc to start.
const MOUNT_TIMEOUT: Duration = Duration::from_secs(15);

/// Most sectors that the drive moves at a time.
const MAX_SECTORS: usize = 0x4000;

/// Bit of the cover register while a disc is in the drive.
#[doc(alias = "DVD_COVER_DISC_INSERTED")]
const DISC_INSERTED: u32 = 0x02;

/// Why a command failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The program has no access to the hardware.
    NoAccess,
    /// There already is a [`Drive`].
    InUse,
    /// There is no disc, or it was not mounted.
    NoDisc,
    /// The disc did not start in time.
    Timeout,
    /// The drive reports an error. [`Drive::error`] has the details.
    Drive,
    /// Another result of the service for the drive.
    Other(u32),
    /// The service failed.
    Service(ipc::Error),
    /// Discs cannot be written.
    ReadOnly,
}

impl From<ipc::Error> for Error {
    fn from(error: ipc::Error) -> Self {
        Error::Service(error)
    }
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::NoAccess => f.write_str("the program has no access to the disc drive"),
            Error::InUse => f.write_str("the disc drive is in use"),
            Error::NoDisc => f.write_str("there is no disc"),
            Error::Timeout => f.write_str("the disc did not start"),
            Error::Drive => f.write_str("the disc drive reports an error"),
            Error::Other(code) => write!(f, "disc drive service result {code}"),
            Error::Service(error) => error.fmt(f),
            Error::ReadOnly => f.write_str("discs cannot be written"),
        }
    }
}

impl core::error::Error for Error {}

fn check(result: u32) -> Result<(), Error> {
    match result {
        0 | 1 => Ok(()),
        2 => Err(Error::Drive),
        code => Err(Error::Other(code)),
    }
}

/// What is known about the disc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No disc was mounted.
    #[doc(alias = "DVD_NO_DISC")]
    #[doc(alias = "DVD_INIT")]
    NoDisc,
    /// The disc did not start.
    #[doc(alias = "DVD_UNKNOWN")]
    Failed,
    /// The disc can be read.
    #[doc(alias = "DVD_READY")]
    Ready,
}

/// Command that reads sectors. Which one works depends on the disc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadCommand {
    #[doc(alias = "DVD_D0")]
    Dvd,
    #[doc(alias = "DVD_A8")]
    Game,
}

struct Cache {
    first: Option<u32>,
    data: DmaBuf,
}

static IN_USE: AtomicBool = AtomicBool::new(false);

struct Claim;

impl Drop for Claim {
    fn drop(&mut self) {
        IN_USE.store(false, Relaxed);
    }
}

/// Connection to the drive.
///
/// Dropping it leaves the motor on. Stop it with [`stop_motor`](Self::stop_motor).
#[doc(alias = "di_fd")]
pub struct Drive {
    device: Device,
    state: State,
    read_command: Option<ReadCommand>,
    cache: Option<Cache>,
    _claim: Claim,
}

impl Drive {
    /// Connects to the drive.
    #[doc(alias = "DI_Init")]
    #[doc(alias = "DI_Close")]
    pub fn open() -> Result<Drive, Error> {
        if ACCESS.word(0).read() != u32::MAX {
            return Err(Error::NoAccess);
        }
        if IN_USE.swap(true, Relaxed) {
            return Err(Error::InUse);
        }
        let claim = Claim;
        let mut drive = Drive {
            device: ipc::open("/dev/di", Mode::Write)?,
            state: State::NoDisc,
            read_command: None,
            cache: None,
            _claim: claim,
        };
        drive.use_cache(true);
        Ok(drive)
    }

    /// Turns the cache for [`read_sectors`](Self::read_sectors) on or off. It is on
    /// at the start.
    #[doc(alias = "DI_UseCache")]
    pub fn use_cache(&mut self, on: bool) {
        self.cache = on.then(|| Cache {
            first: None,
            data: DmaBuf::zeroed(CACHE_SECTORS * SECTOR_SIZE),
        });
    }

    fn command(&mut self, number: u8, arguments: &[u32], output: &mut [u8]) -> Result<(), Error> {
        let message = encode(number, arguments);
        // SAFETY: the commands only access their buffers.
        #[allow(unsafe_code)]
        let result = unsafe { self.device.ioctl(number.into(), &message, output)? };
        check(result)
    }

    /// Sends a command until it works.
    fn repeat(&mut self, number: u8, arguments: &[u32], output: &mut [u8]) -> Result<(), Error> {
        for _ in 1..ATTEMPTS {
            if self.command(number, arguments, output).is_ok() {
                return Ok(());
            }
        }
        self.command(number, arguments, output)
    }

    /// Sends a command that answers with a few words.
    fn query<const N: usize>(&mut self, number: u8, arguments: &[u32]) -> Result<[u8; N], Error> {
        let mut answer = [0; 32];
        self.command(number, arguments, &mut answer)?;
        Ok(core::array::from_fn(|i| answer[i]))
    }

    fn query_word(&mut self, number: u8, arguments: &[u32]) -> Result<u32, Error> {
        self.query(number, arguments).map(u32::from_be_bytes)
    }

    /// Starts the disc in the drive. This takes up to 15 seconds.
    #[doc(alias = "DI_Mount")]
    #[doc(alias = "DI_SetInitCallback")]
    pub fn mount(&mut self) -> Result<(), Error> {
        self.state = State::NoDisc;
        self.read_command = None;
        if let Some(cache) = &mut self.cache {
            cache.first = None;
        }
        if !self.has_disc()? {
            return Err(Error::NoDisc);
        }
        self.state = State::Failed;
        let start = time::ticks();
        for (number, arguments) in [(command::RESET, &[1][..]), (command::IDENTIFY, &[])] {
            let mut result = self.start_step(number, arguments, start);
            for _ in 0..ATTEMPTS {
                if matches!(result, Ok(()) | Err(Error::Timeout)) {
                    break;
                }
                result = self.start_step(number, arguments, start);
            }
            result?;
        }
        // The service wants this command, but the disc can be read without an answer.
        if self.start_step(command::READ_DISC_ID, &[], start) == Err(Error::Timeout) {
            return Err(Error::Timeout);
        }
        self.state = State::Ready;
        Ok(())
    }

    #[doc(alias = "_cover_callback")]
    fn start_step(&mut self, number: u8, arguments: &[u32], start: u64) -> Result<(), Error> {
        let timeout = MOUNT_TIMEOUT
            .checked_sub(time::between(start, time::ticks()))
            .ok_or(Error::Timeout)?;
        let message = ipc::buffer_of(&encode(number, arguments));
        // SAFETY: the commands only access their buffers.
        #[allow(unsafe_code)]
        let request = unsafe {
            self.device
                .ioctl_request(number.into(), message, ipc::buffer(MESSAGE_SIZE))
        };
        check(
            request
                .wait_timeout(timeout)
                .ok_or(Error::Timeout)??
                .result?,
        )
    }

    /// What is known about the disc.
    #[doc(alias = "DI_GetStatus")]
    pub fn state(&self) -> State {
        self.state
    }

    /// Reads the version of the drive.
    #[doc(alias = "DI_Identify")]
    pub fn identify(&mut self) -> Result<DriveId, Error> {
        let id = self.query(command::IDENTIFY, &[])?;
        Ok(DriveId::parse(&id))
    }

    /// Reads the last error of the drive.
    #[doc(alias = "DI_GetError")]
    pub fn error(&mut self) -> Result<u32, Error> {
        self.query_word(command::GET_ERROR, &[])
    }

    /// Resets the drive.
    #[doc(alias = "DI_Reset")]
    pub fn reset(&mut self) -> Result<(), Error> {
        self.query::<0>(command::RESET, &[1]).map(drop)
    }

    /// Reads the register that describes the cover.
    #[doc(alias = "DI_GetCoverRegister")]
    pub fn cover_register(&mut self) -> Result<u32, Error> {
        self.query_word(command::GET_COVER, &[])
    }

    /// Whether a disc is in the drive.
    pub fn has_disc(&mut self) -> Result<bool, Error> {
        Ok(self.cover_register()? & DISC_INSERTED != 0)
    }

    /// Reads the first bytes of a game disc, which identify the game.
    #[doc(alias = "DI_ReadDiscID")]
    pub fn disc_id(&mut self) -> Result<[u8; 8], Error> {
        self.query(command::READ_DISC_ID, &[])
    }

    #[doc(alias = "_DI_SetMotor")]
    fn set_motor(&mut self, arguments: &[u32]) -> Result<(), Error> {
        self.query::<0>(command::SET_MOTOR, arguments).map(drop)
    }

    /// Stops the motor.
    #[doc(alias = "DI_StopMotor")]
    pub fn stop_motor(&mut self) -> Result<(), Error> {
        self.set_motor(&[0, 0])
    }

    /// Ejects the disc. The drive needs a [`reset`](Self::reset) after that.
    #[doc(alias = "DI_Eject")]
    pub fn eject(&mut self) -> Result<(), Error> {
        self.set_motor(&[1, 0])
    }

    /// Turns the drive off until the next reset, for which the console has to
    /// restart. The drive does not even eject the disc in the meantime.
    #[doc(alias = "DI_KillDrive")]
    pub fn turn_off(&mut self) -> Result<(), Error> {
        self.set_motor(&[0, 1])
    }

    /// Reads whole sectors of a mounted disc.
    ///
    /// Short reads fill a cache. Longer ones avoid a copy when the buffer is made of
    /// whole cache lines.
    ///
    /// # Panics
    ///
    /// When the buffer is not a whole number of sectors.
    #[doc(alias = "DI_ReadDVD")]
    pub fn read_sectors(&mut self, sector: u32, data: &mut [u8]) -> Result<(), Error> {
        assert!(data.len().is_multiple_of(SECTOR_SIZE));
        if self.state != State::Ready {
            return Err(Error::NoDisc);
        }
        if data.is_empty() || self.read_cached(sector, data) {
            return Ok(());
        }
        let is_direct = is_dma_safe(data);
        let step = if is_direct {
            MAX_SECTORS
        } else {
            CACHE_SECTORS
        };
        for (n, chunk) in data.chunks_mut(step * SECTOR_SIZE).enumerate() {
            let sector = sector.wrapping_add((n * step) as u32);
            if is_direct {
                self.read_direct(sector, chunk)?;
            } else {
                let mut copy = DmaBuf::zeroed(chunk.len());
                self.read_direct(sector, &mut copy)?;
                chunk.copy_from_slice(&copy);
            }
        }
        Ok(())
    }

    /// Reads a few sectors with the cache. Returns `false` when it cannot help, such
    /// as near the end of the disc, where there is not enough to fill it.
    #[doc(alias = "ReadBlockFromCache")]
    fn read_cached(&mut self, sector: u32, data: &mut [u8]) -> bool {
        let count = data.len() / SECTOR_SIZE;
        // The cache is taken out for the time that the drive writes to it.
        let Some(mut cache) = self.cache.take_if(|_| count <= CACHE_SECTORS) else {
            return false;
        };
        let mut position = position_in_cache(cache.first, sector, count);
        if position.is_none() {
            let is_filled = self.read_direct(sector, &mut cache.data).is_ok();
            cache.first = is_filled.then_some(sector);
            position = is_filled.then_some(0);
        }
        if let Some(position) = position {
            data.copy_from_slice(&cache.data[position * SECTOR_SIZE..][..data.len()]);
        }
        self.cache = Some(cache);
        position.is_some()
    }

    /// Reads with the command that works for the disc.
    #[doc(alias = "_DI_ReadDVD_Check")]
    fn read_direct(&mut self, sector: u32, data: &mut [u8]) -> Result<(), Error> {
        if let Some(command) = self.read_command {
            return transfer(command, sector, data);
        }
        let mut result = Err(Error::Drive);
        for command in [ReadCommand::Dvd, ReadCommand::Game] {
            result = transfer(command, sector, data);
            if result.is_ok() {
                self.read_command = Some(command);
                break;
            }
        }
        result
    }

    /// Reads whole sectors through the service. An interrupt handler calls `done`
    /// with the buffer.
    ///
    /// # Panics
    ///
    /// When the buffer is not a whole number of sectors.
    #[doc(alias = "DI_ReadDVDAsync")]
    pub fn read_sectors_then(
        &mut self,
        sector: u32,
        data: DmaBuf,
        done: impl FnOnce(Result<DmaBuf, Error>) + Send + 'static,
    ) {
        assert!(data.len().is_multiple_of(SECTOR_SIZE));
        if self.state != State::Ready {
            return done(Err(Error::NoDisc));
        }
        let count = (data.len() / SECTOR_SIZE) as u32;
        let (number, message) = match self.read_command {
            Some(ReadCommand::Game) => {
                let number = command::READ_UNENCRYPTED;
                (number, encode(number, &[data.len() as u32, sector << 9]))
            }
            _ => (command::READ, encode(command::READ, &[0, 0, count, sector])),
        };
        // SAFETY: the commands only access their buffers.
        #[allow(unsafe_code)]
        let request = unsafe {
            self.device
                .ioctl_request(number.into(), ipc::buffer_of(&message), data)
        };
        request.then(|reply| {
            done(reply.map_err(Error::from).and_then(|mut reply| {
                check(reply.result?)?;
                Ok(reply.outputs.remove(0))
            }));
        });
    }

    /// Reads bytes of the open partition. The offset counts words.
    #[doc(alias = "DI_Read")]
    pub fn read_partition(&mut self, offset: u32, data: &mut [u8]) -> Result<(), Error> {
        let arguments = [data.len() as u32, offset];
        self.command(command::READ_PARTITION, &arguments, data)
    }

    /// Reads bytes outside of the partitions. The offset counts words.
    #[doc(alias = "DI_UnencryptedRead")]
    pub fn read_unencrypted(&mut self, offset: u32, data: &mut [u8]) -> Result<(), Error> {
        let arguments = [data.len() as u32, offset];
        self.repeat(command::READ_UNENCRYPTED, &arguments, data)
    }

    /// Opens the partition at an offset in words and returns the metadata of its
    /// title.
    #[doc(alias = "DI_OpenPartition")]
    pub fn open_partition(&mut self, offset: u32) -> Result<DmaBuf, Error> {
        let message = encode(command::OPEN_PARTITION, &[offset]);
        // The service reads the ticket and the certificates from the disc.
        let inputs = [
            Input::Data(&message),
            Input::Missing(0x2a4),
            Input::Missing(0),
        ];
        let mut metadata = ipc::buffer(0x49e4);
        let mut answer = [0; 32];
        // SAFETY: the command only accesses its buffers.
        #[allow(unsafe_code)]
        let result = unsafe {
            self.device.ioctlv_with(
                command::OPEN_PARTITION.into(),
                &inputs,
                &mut [&mut metadata, &mut answer],
            )?
        };
        check(result)?;
        Ok(metadata)
    }

    /// Closes the open partition.
    #[doc(alias = "DI_ClosePartition")]
    pub fn close_partition(&mut self) -> Result<(), Error> {
        self.query::<0>(command::CLOSE_PARTITION, &[]).map(drop)
    }

    /// Reads the configuration of the drive for DVDs.
    #[doc(alias = "DI_ReadDVDConfig")]
    pub fn dvd_config(&mut self) -> Result<u32, Error> {
        self.query_word(command::READ_CONFIG, &[0, 0, 0])
    }

    /// Changes the configuration of the drive for DVDs and returns it.
    #[doc(alias = "DI_ReadDVDConfig")]
    pub fn set_dvd_config(&mut self, config: u32) -> Result<u32, Error> {
        self.query_word(command::READ_CONFIG, &[1, 0, config])
    }

    /// Reads the copyright information of a video DVD.
    #[doc(alias = "DI_ReadDVDCopyright")]
    pub fn dvd_copyright(&mut self) -> Result<u32, Error> {
        self.query_word(command::READ_COPYRIGHT, &[0])
    }

    /// Reads the block with the key of a video DVD.
    #[doc(alias = "DI_ReadDVDDiscKey")]
    pub fn dvd_disc_key(&mut self, key: &mut [u8; SECTOR_SIZE]) -> Result<(), Error> {
        self.repeat(command::READ_DISC_KEY, &[0], key)
    }

    /// Reads the block that describes the layers of a DVD.
    #[doc(alias = "DI_ReadDVDPhysical")]
    pub fn dvd_physical(&mut self, layers: &mut [u8; SECTOR_SIZE]) -> Result<(), Error> {
        self.repeat(command::READ_PHYSICAL, &[0], layers)
    }

    /// Reads the data in the burst cutting area.
    #[doc(alias = "DI_Read_BCA")]
    pub fn burst_cutting_area(&mut self) -> Result<[u8; 64], Error> {
        let mut data = [0; 64];
        self.command(command::READ_BCA, &[], &mut data)?;
        Ok(data)
    }

    /// Takes a step of the authentication for video DVDs.
    #[doc(alias = "DI_ReportKey")]
    pub fn report_key(&mut self, kind: u8, sector: u32) -> Result<[u8; 32], Error> {
        self.query(command::REPORT_KEY, &[kind.into(), sector])
    }
}

/// Lets the drive write sectors to a buffer.
#[doc(alias = "_DI_ReadDVD")]
#[doc(alias = "_DI_ReadDVD_A8")]
#[doc(alias = "_DI_ReadDVD_D0")]
fn transfer(command: ReadCommand, sector: u32, data: &mut [u8]) -> Result<(), Error> {
    let count = (data.len() / SECTOR_SIZE) as u32;
    let len = data.len() as u32;
    cache::invalidate(data);
    STATUS.write(STATUS_START);
    COVER.write(0);
    let (number, offset, size) = match command {
        ReadCommand::Dvd => (0xd000_0000, sector, count),
        ReadCommand::Game => (0xa800_0000, sector << 9, len),
    };
    COMMAND.write(number);
    OFFSET.write(offset);
    SIZE.write(size);
    ADDRESS.write(physical_address(data.as_ptr()));
    LENGTH.write(len);
    CONTROL.write(3);
    while CONTROL.read() & 1 != 0 {
        thread::yield_now();
    }
    // The processor may have loaded some of the old data in the meantime.
    cache::invalidate(data);
    if STATUS.read() & STATUS_ERROR != 0 {
        return Err(Error::Drive);
    }
    Ok(())
}

/// The disc in the drive as a storage device. Dropping it stops the motor.
#[doc(alias = "__io_wiidvd")]
pub struct DiscDrive(Drive);

impl DiscDrive {
    /// Connects to the drive and starts the disc.
    pub fn open() -> Result<DiscDrive, Error> {
        let mut drive = DiscDrive(Drive::open()?);
        drive.0.mount()?;
        Ok(drive)
    }

    /// Access to the other commands.
    pub fn drive(&mut self) -> &mut Drive {
        &mut self.0
    }
}

impl Drop for DiscDrive {
    fn drop(&mut self) {
        let _ = self.0.stop_motor();
    }
}

impl Disc for DiscDrive {
    type Error = Error;

    fn device_type(&self) -> DeviceType {
        DeviceType::WII_DVD
    }

    fn features(&self) -> Features {
        Features::READ | Features::WII_DVD
    }

    fn sector_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn is_inserted(&mut self) -> bool {
        self.0.has_disc() == Ok(true)
    }

    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Error> {
        self.0.read_sectors(sector, buffer)
    }

    /// Always fails.
    fn write_sectors(&mut self, _: u32, _: &[u8]) -> Result<(), Error> {
        Err(Error::ReadOnly)
    }
}
