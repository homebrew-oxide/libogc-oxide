// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Sven Peter (svpe)
// SPDX-FileCopyrightText: Copyright (C) 2009-2010 tueidj, rodries, Tantric

//! Protocol of USB storage devices that use bulk transfers.

use core::time::Duration;

/// Subclass and protocol of storage interfaces.
pub mod interface {
    /// Interface class for storage.
    #[doc(alias = "USB_CLASS_MASS_STORAGE")]
    pub const CLASS: u8 = 0x08;
    #[doc(alias = "MASS_STORAGE_RBC_COMMANDS")]
    pub const RBC_COMMANDS: u8 = 0x01;
    #[doc(alias = "MASS_STORAGE_ATA_COMMANDS")]
    pub const ATA_COMMANDS: u8 = 0x02;
    #[doc(alias = "MASS_STORAGE_QIC_COMMANDS")]
    pub const QIC_COMMANDS: u8 = 0x03;
    #[doc(alias = "MASS_STORAGE_UFI_COMMANDS")]
    pub const UFI_COMMANDS: u8 = 0x04;
    #[doc(alias = "MASS_STORAGE_SFF8070_COMMANDS")]
    pub const SFF8070_COMMANDS: u8 = 0x05;
    #[doc(alias = "MASS_STORAGE_SCSI_COMMANDS")]
    pub const SCSI_COMMANDS: u8 = 0x06;
    #[doc(alias = "MASS_STORAGE_BULK_ONLY")]
    pub const BULK_ONLY: u8 = 0x50;
}

/// Numbers of commands.
mod scsi {
    pub const TEST_UNIT_READY: u8 = 0x00;
    pub const REQUEST_SENSE: u8 = 0x03;
    pub const INQUIRY: u8 = 0x12;
    pub const START_STOP: u8 = 0x1b;
    pub const READ_CAPACITY: u8 = 0x25;
    pub const READ: u8 = 0x28;
    pub const WRITE: u8 = 0x2a;
}

/// Why an access to a storage device failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The device has no interface for bulk storage.
    #[doc(alias = "USBSTORAGE_ENOINTERFACE")]
    NoInterface,
    /// The medium or the device is broken.
    #[doc(alias = "USBSTORAGE_ESENSE")]
    Broken,
    /// The device took only a part of the command.
    #[doc(alias = "USBSTORAGE_ESHORTWRITE")]
    ShortWrite,
    /// The device sent only a part of the status.
    #[doc(alias = "USBSTORAGE_ESHORTREAD")]
    ShortRead,
    /// The device sent something other than the status.
    #[doc(alias = "USBSTORAGE_ESIGNATURE")]
    Signature,
    /// The status belongs to another command.
    #[doc(alias = "USBSTORAGE_ETAG")]
    Tag,
    /// The command failed.
    #[doc(alias = "USBSTORAGE_ESTATUS")]
    Status(u8),
    /// The device moved less data than it should.
    #[doc(alias = "USBSTORAGE_EDATARESIDUE")]
    Residue,
    /// The device did not answer in time.
    #[doc(alias = "USBSTORAGE_ETIMEDOUT")]
    TimedOut,
    /// The device is not ready, for example because it has no medium.
    #[doc(alias = "USBSTORAGE_EINIT")]
    NotReady,
    /// The unit has no usable medium.
    #[doc(alias = "INVALID_LUN")]
    NoMedium,
    /// The device has no such unit, or the unit was not mounted.
    InvalidUnit,
    /// The command is empty or longer than 16 bytes.
    InvalidCommand,
    /// Error code of the USB service.
    Service(i32),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Error::NoInterface => "the USB device is no storage device",
            Error::Broken => "the USB storage device is broken",
            Error::ShortWrite | Error::ShortRead | Error::Signature | Error::Tag => {
                "the USB storage device breaks the protocol"
            }
            Error::Status(_) => "the USB storage device refused a command",
            Error::Residue => "the USB storage device moved too little data",
            Error::TimedOut => "the USB storage device did not answer",
            Error::NotReady => "the USB storage device is not ready",
            Error::NoMedium => "the USB storage device has no medium",
            Error::InvalidUnit => "the USB storage device has no such unit",
            Error::InvalidCommand => "the command has an invalid length",
            Error::Service(code) => return write!(f, "USB service error {code}"),
        })
    }
}

impl core::error::Error for Error {}

/// Bulk endpoints of a device.
pub trait Pipe {
    /// Sends bytes and returns how many the device took.
    fn send(&mut self, data: &[u8], timeout: Duration) -> Result<usize, Error>;
    /// Receives bytes and returns how many there were.
    fn receive(&mut self, data: &mut [u8], timeout: Duration) -> Result<usize, Error>;
    /// Makes the device ready for a new command after an error.
    fn reset(&mut self) -> Result<(), Error>;
}

/// Data that belongs to a command.
#[derive(Debug)]
pub enum Data<'a> {
    None,
    /// The device sends this much.
    #[doc(alias = "B_RAW_DEVICE_DATA_IN")]
    In(&'a mut [u8]),
    /// The device receives this.
    Out(&'a [u8]),
}

impl Data<'_> {
    fn len(&self) -> usize {
        match self {
            Data::None => 0,
            Data::In(data) => data.len(),
            Data::Out(data) => data.len(),
        }
    }
}

/// Size of a medium.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacity {
    /// Bytes per sector.
    pub sector_size: u32,
    /// Number of the last sector.
    pub last_sector: u32,
}

/// What [`Transport::move_medium`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// Stops the motor.
    Stop = 0,
    /// Starts the motor.
    Start = 1,
    /// Opens the tray.
    Eject = 2,
    /// Closes the tray.
    Load = 3,
}

const COMMAND_SIZE: usize = 31;
const COMMAND_SIGNATURE: u32 = 0x4342_5355;
const STATUS_SIZE: usize = 13;
const STATUS_SIGNATURE: u32 = 0x5342_5355;
const FIRST_TAG: u32 = 0x0bad_c0de;

/// How often a command is sent before it fails.
const ATTEMPTS: u32 = 4;
const TIMEOUT: Duration = Duration::from_secs(2);
/// Time for a sleeping drive to start.
const WAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Longest transfer with the old USB service.
pub const MAX_TRANSFER_OLD: usize = 4096;
/// Longest transfer with version 5 of the USB service and a fast device.
pub const MAX_TRANSFER: usize = 16 * 1024;

/// Sends commands to the units of a device.
pub struct Transport<P> {
    pub pipe: P,
    tag: u32,
    max_transfer: usize,
    timeout: Duration,
}

impl<P: Pipe> Transport<P> {
    /// `max_transfer` is the longest transfer that the pipe allows.
    pub fn new(pipe: P, max_transfer: usize) -> Self {
        Self {
            pipe,
            tag: FIRST_TAG,
            max_transfer,
            timeout: TIMEOUT,
        }
    }

    /// Gives the drive more or less time, for commands after a long pause.
    pub fn expect_sleeping(&mut self, is_sleeping: bool) {
        self.timeout = if is_sleeping { WAKE_TIMEOUT } else { TIMEOUT };
    }

    #[doc(alias = "__send_cbw")]
    fn send_command(&mut self, unit: u8, command: &[u8], data: &Data<'_>) -> Result<(), Error> {
        self.tag = self.tag.wrapping_add(1);
        let mut message = [0; COMMAND_SIZE];
        message[..4].copy_from_slice(&COMMAND_SIGNATURE.to_le_bytes());
        message[4..8].copy_from_slice(&self.tag.to_le_bytes());
        message[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        message[12] = if matches!(data, Data::Out(_)) {
            0
        } else {
            0x80
        };
        message[13] = unit;
        message[14] = match command.len() {
            1..=6 => 6,
            7..=10 => 10,
            len @ 11..=16 => len as u8,
            _ => return Err(Error::InvalidCommand),
        };
        message[15..][..command.len()].copy_from_slice(command);
        if self.pipe.send(&message, self.timeout)? != message.len() {
            return Err(Error::ShortWrite);
        }
        Ok(())
    }

    #[doc(alias = "__read_csw")]
    fn read_status(&mut self, timeout: Duration) -> Result<u8, Error> {
        let mut message = [0; STATUS_SIZE];
        if self.pipe.receive(&mut message, timeout)? != message.len() {
            return Err(Error::ShortRead);
        }
        let word = |at: usize| u32::from_le_bytes(core::array::from_fn(|i| message[at + i]));
        if word(0) != STATUS_SIGNATURE {
            return Err(Error::Signature);
        }
        if word(4) != self.tag {
            return Err(Error::Tag);
        }
        Ok(message[12])
    }

    fn move_data(&mut self, data: &mut Data<'_>) -> Result<(), Error> {
        let (max, timeout) = (self.max_transfer, self.timeout);
        let check = |moved, len| match moved {
            Ok(moved) if moved == len => Ok(()),
            Err(Error::TimedOut) => Err(Error::TimedOut),
            _ => Err(Error::Residue),
        };
        match data {
            Data::None => Ok(()),
            Data::In(data) => data
                .chunks_mut(max)
                .try_for_each(|chunk| check(self.pipe.receive(chunk, timeout), chunk.len())),
            Data::Out(data) => data
                .chunks(max)
                .try_for_each(|chunk| check(self.pipe.send(chunk, timeout), chunk.len())),
        }
    }

    /// Sends a command until it goes through and returns its status, which is zero
    /// on success. There is no other attempt when the device does not answer.
    #[doc(alias = "__cycle")]
    #[doc(alias = "USBStorage_ioctl")]
    #[doc(alias = "B_RAW_DEVICE_COMMAND")]
    #[doc(alias = "raw_device_command")]
    pub fn execute(&mut self, unit: u8, command: &[u8], mut data: Data<'_>) -> Result<u8, Error> {
        let mut attempt = 1;
        loop {
            let result = self
                .send_command(unit, command, &data)
                .and_then(|()| self.move_data(&mut data))
                .and_then(|()| self.read_status(self.timeout));
            let error = match result {
                Err(error) if error != Error::InvalidCommand => error,
                _ => return result,
            };
            let reset = self.pipe.reset();
            if error == Error::TimedOut || reset == Err(Error::TimedOut) {
                return Err(Error::TimedOut);
            }
            if attempt == ATTEMPTS {
                return Err(error);
            }
            attempt += 1;
        }
    }

    /// Asks a unit whether it is ready, which also clears its last error.
    #[doc(alias = "__usbstorage_clearerrors")]
    pub fn clear_errors(&mut self, unit: u8) -> Result<(), Error> {
        let command = [scsi::TEST_UNIT_READY];
        if self.execute(unit, &command, Data::None)? == 0 {
            return Ok(());
        }
        let mut sense = [0; 18];
        let command = [scsi::REQUEST_SENSE, unit << 5, 0, 0, sense.len() as u8, 0];
        self.execute(unit, &command, Data::In(&mut sense))?;
        match sense[2] & 0xf {
            2 => Err(Error::NotReady),
            3 | 4 => Err(Error::Broken),
            _ => Ok(()),
        }
    }

    /// Reads the kind of a unit. Zero is a disk, and 5 and 7 are optical drives.
    #[doc(alias = "USBStorage_Inquiry")]
    pub fn kind(&mut self, unit: u8) -> Result<u8, Error> {
        let mut response = [0; 36];
        let command = [scsi::INQUIRY, unit << 5, 0, 0, response.len() as u8, 0];
        self.execute(unit, &command, Data::In(&mut response))
            .or_else(|_| self.execute(unit, &command, Data::In(&mut response)))?;
        Ok(response[0] & 31)
    }

    /// Reads the size of the medium.
    #[doc(alias = "USBStorage_ReadCapacity")]
    pub fn capacity(&mut self, unit: u8) -> Result<Capacity, Error> {
        let mut response = [0; 8];
        let mut command = [0; 10];
        command[..2].copy_from_slice(&[scsi::READ_CAPACITY, unit << 5]);
        self.execute(unit, &command, Data::In(&mut response))?;
        let [last_sector, sector_size] =
            [0, 4].map(|at| u32::from_be_bytes(core::array::from_fn(|i| response[at + i])));
        Ok(Capacity {
            sector_size,
            last_sector,
        })
    }

    /// Makes a unit ready for use and returns the size of its medium.
    #[doc(alias = "USBStorage_MountLUN")]
    pub fn mount(&mut self, unit: u8) -> Result<Capacity, Error> {
        if self.clear_errors(unit).is_err() {
            let _ = self.pipe.reset();
            let _ = self.clear_errors(unit);
        }
        // Some devices want to be asked before they work.
        let _ = self.kind(unit);
        let capacity = self.capacity(unit)?;
        if capacity.sector_size < 512 || capacity.last_sector == 0 {
            return Err(Error::NoMedium);
        }
        Ok(capacity)
    }

    /// Moves the medium of a unit. With `wait` this returns when the medium is
    /// ready, for which the drive has ten seconds.
    #[doc(alias = "USBStorage_StartStop")]
    pub fn move_medium(&mut self, unit: u8, motion: Motion, wait: bool) -> Result<(), Error> {
        let command = [
            scsi::START_STOP,
            unit << 5 | u8::from(!wait),
            0,
            0,
            motion as u8,
            0,
        ];
        self.send_command(unit, &command, &Data::None)?;
        match self.read_status(if wait { WAKE_TIMEOUT } else { TIMEOUT })? {
            0 => Ok(()),
            status => Err(Error::Status(status)),
        }
    }

    /// Reads whole sectors.
    pub fn read(
        &mut self,
        unit: u8,
        sector: u32,
        sector_size: usize,
        data: &mut [u8],
    ) -> Result<(), Error> {
        for (n, chunk) in data.chunks_mut(sector_size * MAX_SECTORS).enumerate() {
            let sector = sector.wrapping_add((n * MAX_SECTORS) as u32);
            let command = sector_command(scsi::READ, unit, sector, chunk.len() / sector_size);
            check(self.execute(unit, &command, Data::In(chunk))?)?;
        }
        Ok(())
    }

    /// Writes whole sectors.
    pub fn write(
        &mut self,
        unit: u8,
        sector: u32,
        sector_size: usize,
        data: &[u8],
    ) -> Result<(), Error> {
        for (n, chunk) in data.chunks(sector_size * MAX_SECTORS).enumerate() {
            let sector = sector.wrapping_add((n * MAX_SECTORS) as u32);
            let command = sector_command(scsi::WRITE, unit, sector, chunk.len() / sector_size);
            check(self.execute(unit, &command, Data::Out(chunk))?)?;
        }
        Ok(())
    }
}

/// Most sectors that a command can move.
const MAX_SECTORS: usize = u16::MAX as usize;

fn sector_command(number: u8, unit: u8, sector: u32, count: usize) -> [u8; 10] {
    let [a, b, c, d] = sector.to_be_bytes();
    let [high, low] = (count as u16).to_be_bytes();
    [number, unit << 5, a, b, c, d, 0, high, low, 0]
}

fn check(status: u8) -> Result<(), Error> {
    match status {
        0 => Ok(()),
        status => Err(Error::Status(status)),
    }
}

#[cfg(test)]
#[path = "mass_storage_tests.rs"]
mod tests;
