// SPDX-License-Identifier: BSD-3-Clause AND Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Sven Peter

//! The card slot of the Wii.

use core::sync::atomic::AtomicBool;
use core::time::Duration;

use ogc::disc::{DeviceType, Disc, Features};
use ogc::hw::cache;
use ogc::ipc::{self, Device, DmaBuf, Mode};
use ogc::thread;

use crate::registers::from_host;
use crate::{Addressing, Claim, Csd, Error, SECTOR_SIZE, sector_address};

const PATH: &str = "/dev/sdio/slot0";

/// Commands of the service.
mod service {
    pub const WRITE_HOST_REGISTER: u32 = 1;
    pub const READ_HOST_REGISTER: u32 = 2;
    pub const RESET_CARD: u32 = 4;
    pub const SET_CLOCK: u32 = 6;
    pub const SEND_COMMAND: u32 = 7;
    pub const STATUS: u32 = 11;
}

/// Registers of the host controller.
mod host {
    pub const CONTROL: u32 = 0x28;
    pub const POWER: u32 = 0x29;
    pub const CLOCK: u32 = 0x2c;
    pub const TIMEOUT: u32 = 0x2e;
    pub const RESET: u32 = 0x2f;
    pub const INTERRUPT_STATUS: u32 = 0x34;
    pub const INTERRUPT_SIGNAL: u32 = 0x38;

    pub const CONTROL_4_BIT: u32 = 0x02;
    pub const CONTROL_HIGH_SPEED: u32 = 0x04;
    pub const INTERRUPTS: u32 = 0x013f_00c3;
    pub const RESET_ALL: u32 = 7;
    pub const DEFAULT_TIMEOUT: u32 = 0x0e;
}

/// Commands of the card.
mod number {
    pub const RESET: u32 = 0;
    pub const SEND_ALL_CID: u32 = 2;
    pub const SEND_ADDRESS: u32 = 3;
    pub const SWITCH_FUNCTION: u32 = 6;
    pub const SELECT: u32 = 7;
    pub const CHECK_VOLTAGE: u32 = 8;
    pub const SEND_CSD: u32 = 9;
    pub const SET_BLOCK_LEN: u32 = 16;
    pub const READ: u32 = 18;
    pub const WRITE: u32 = 25;
    pub const APPLICATION: u32 = 55;

    /// These follow [`APPLICATION`].
    pub mod application {
        pub const SET_BUS_WIDTH: u32 = 6;
        pub const START: u32 = 41;
    }
}

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug)]
    struct Status: u32 {
        const INSERTED = 0x1;
        const INITIALIZED = 0x1_0000;
        const HIGH_CAPACITY = 0x10_0000;
    }
}

#[derive(Clone, Copy)]
enum Kind {
    NoData = 0,
    Read = 1,
    Transfer = 3,
}

#[derive(Clone, Copy)]
enum Answer {
    None = 0,
    R1 = 1,
    R1Busy = 2,
    R2 = 3,
    R3 = 4,
    R5 = 6,
    R6 = 7,
}

struct Command {
    number: u32,
    kind: Kind,
    answer: Answer,
    argument: u32,
}

impl Command {
    const SIZE: usize = 36;

    /// Message for the service, with blocks of data at an address if there are any.
    #[doc(alias = "_sdiorequest")]
    fn encode(&self, address: u32, blocks: u32, block_len: u32) -> [u8; Self::SIZE] {
        let words = [
            self.number,
            self.kind as u32,
            self.answer as u32,
            self.argument,
            blocks,
            block_len,
            address,
            u32::from(address != 0),
            0,
        ];
        let mut message = [0; Self::SIZE];
        for (bytes, word) in message.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *bytes = word.to_be_bytes();
        }
        message
    }
}

fn decode<const N: usize>(bytes: &[u8]) -> [u32; N] {
    let (words, _) = bytes.as_chunks::<4>();
    core::array::from_fn(|i| u32::from_be_bytes(words[i]))
}

/// Status of the functions of a card. The service hangs when a transfer of this
/// kind crosses a boundary of 4096 bytes, so the buffer is aligned to its size.
#[repr(align(64))]
struct Functions([u8; 64]);

/// Bytes that a transfer with an unaligned buffer moves at a time.
const COPY_LEN: usize = 4096;

const PAUSE: Duration = Duration::from_millis(10);
const ATTEMPTS: u32 = 10;

static IN_USE: AtomicBool = AtomicBool::new(false);

/// The card in the slot of the Wii.
#[doc(alias = "__io_wiisd")]
pub struct SdSlot {
    /// Only empty after the service failed to open the slot again.
    device: Option<Device>,
    /// Address of the card on the bus, in the upper half.
    address: u32,
    is_high_capacity: bool,
    csd: Csd,
    copy: DmaBuf,
    _claim: Claim,
}

impl From<ipc::Error> for Error {
    fn from(error: ipc::Error) -> Self {
        Error::Service(error)
    }
}

impl SdSlot {
    /// Starts the card in the slot.
    pub fn open() -> Result<Self, Error> {
        let claim = Claim::take(&IN_USE)?;
        let mut slot = SdSlot {
            device: Some(open()?),
            address: 0,
            is_high_capacity: false,
            csd: Csd::default(),
            copy: ipc::buffer(COPY_LEN),
            _claim: claim,
        };
        slot.start()?;
        Ok(slot)
    }

    /// Properties of the card.
    pub fn csd(&self) -> Csd {
        self.csd
    }

    /// What the card counts in addresses.
    pub fn addressing(&self) -> Addressing {
        if self.is_high_capacity {
            Addressing::Sector
        } else {
            Addressing::Byte
        }
    }

    fn device(&self) -> Result<&Device, Error> {
        self.device.as_ref().ok_or(Error::NoCard)
    }

    fn ioctl(&self, command: u32, input: &[u32], output: &mut [u8]) -> Result<(), Error> {
        let mut bytes = [0; 24];
        for (bytes, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(input) {
            *bytes = word.to_be_bytes();
        }
        // SAFETY: only `SEND_COMMAND` takes an address, and `send` does that.
        #[allow(unsafe_code)]
        unsafe {
            self.device()?
                .ioctl(command, &bytes[..size_of_val(input)], output)?
        };
        Ok(())
    }

    /// Sends a command without data.
    #[doc(alias = "__sdio_sendcommand")]
    fn command(
        &self,
        number: u32,
        kind: Kind,
        answer: Answer,
        argument: u32,
    ) -> Result<[u32; 4], Error> {
        let command = Command {
            number,
            kind,
            answer,
            argument,
        };
        let message = command.encode(0, 0, 0);
        let mut output = [0; 16];
        // The service only handles cards with high capacity in vectored commands.
        // SAFETY: the message has no address.
        #[allow(unsafe_code)]
        unsafe {
            if self.is_high_capacity {
                let inputs = [&message[..], &[]];
                self.device()?
                    .ioctlv(service::SEND_COMMAND, &inputs, &mut [&mut output])?
            } else {
                self.device()?
                    .ioctl(service::SEND_COMMAND, &message, &mut output)?
            }
        };
        Ok(decode(&output))
    }

    /// Sends a command that moves blocks between the card and a buffer. Whoever
    /// receives data has to drop the buffer from the cache afterwards.
    #[doc(alias = "__sdio_sendcommandimpl")]
    fn transfer(&self, command: Command, data: &[u8], block_len: usize) -> Result<(), Error> {
        // Copies of the buffer would have another address.
        assert!(data.as_ptr().addr().is_multiple_of(cache::LINE));
        let address = data.as_ptr().addr() as u32;
        let blocks = (data.len() / block_len) as u32;
        let message = command.encode(address, blocks, block_len as u32);
        let mut output = [0; 16];
        // SAFETY: the message has the address and the size of the buffer, which is
        // borrowed until the service is done.
        #[allow(unsafe_code)]
        unsafe {
            let inputs = [&message[..], data];
            self.device()?
                .ioctlv(service::SEND_COMMAND, &inputs, &mut [&mut output])?
        };
        Ok(())
    }

    #[doc(alias = "__sdio_getstatus")]
    fn status(&self) -> Result<Status, Error> {
        let mut status = [0; 4];
        self.ioctl(service::STATUS, &[], &mut status)?;
        Ok(Status::from_bits_retain(u32::from_be_bytes(status)))
    }

    #[doc(alias = "__sdio_resetcard")]
    fn reset_card(&mut self) -> Result<(), Error> {
        self.address = 0;
        let mut status = [0; 4];
        self.ioctl(service::RESET_CARD, &[], &mut status)?;
        self.address = u32::from_be_bytes(status) & 0xffff_0000;
        Ok(())
    }

    #[doc(alias = "__sdio_gethcr")]
    fn host_register(&self, register: u32, len: u32) -> Result<u32, Error> {
        let mut value = [0; 4];
        let query = [register, 0, 0, len, 0, 0];
        self.ioctl(service::READ_HOST_REGISTER, &query, &mut value)?;
        Ok(u32::from_be_bytes(value))
    }

    #[doc(alias = "__sdio_sethcr")]
    fn set_host_register(&self, register: u32, len: u32, value: u32) -> Result<(), Error> {
        let query = [register, 0, 0, len, value, 0];
        self.ioctl(service::WRITE_HOST_REGISTER, &query, &mut [])
    }

    #[doc(alias = "__sdio_waithcr")]
    fn wait_for_host(
        &self,
        register: u32,
        len: u32,
        is_done: impl Fn(u32) -> bool,
    ) -> Result<(), Error> {
        for _ in 0..ATTEMPTS {
            if is_done(self.host_register(register, len)?) {
                return Ok(());
            }
            thread::sleep(PAUSE);
        }
        Err(Error::Timeout)
    }

    #[doc(alias = "__sdio_setbuswidth")]
    fn set_host_control(&self, flag: u32) -> Result<(), Error> {
        let control = self.host_register(host::CONTROL, 1)? & 0xff;
        self.set_host_register(host::CONTROL, 1, control | flag)
    }

    fn reset_host(&self) -> Result<(), Error> {
        self.set_host_register(host::RESET, 1, host::RESET_ALL)?;
        self.wait_for_host(host::RESET, 1, |v| v & host::RESET_ALL == 0)
    }

    /// Selects the card for some commands.
    #[doc(alias = "__sd0_select")]
    #[doc(alias = "__sd0_deselect")]
    fn with_card<R>(
        &mut self,
        commands: impl FnOnce(&mut Self) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let select = |slot: &Self, address| {
            slot.command(number::SELECT, Kind::Transfer, Answer::R1Busy, address)
        };
        select(self, self.address)?;
        let result = commands(self);
        // The result of the commands matters more.
        let _ = select(self, 0);
        result
    }

    #[doc(alias = "__sd0_initio")]
    fn start(&mut self) -> Result<(), Error> {
        // The status tells whether this worked.
        let _ = self.reset_card();
        let status = self.status()?;
        if !status.contains(Status::INSERTED) {
            return Err(Error::NoCard);
        }
        if status.contains(Status::INITIALIZED) {
            self.is_high_capacity = status.contains(Status::HIGH_CAPACITY);
        } else if let Err(error) = self.start_refused_card() {
            let _ = self.reset_host();
            return Err(error);
        }

        let csd = self.command(number::SEND_CSD, Kind::Transfer, Answer::R2, self.address)?;
        self.csd = Csd(from_host(csd));
        self.with_card(Self::configure)
    }

    /// Starts a card that the service does not accept by itself.
    fn start_refused_card(&mut self) -> Result<(), Error> {
        // The service cleans up when it opens the slot again.
        self.device = None;
        self.device = Some(open()?);
        self.reset_host()?;
        for register in [host::INTERRUPT_STATUS, host::INTERRUPT_SIGNAL] {
            let _ = self.set_host_register(register, 4, host::INTERRUPTS);
        }

        self.is_high_capacity = true;
        self.set_host_register(host::POWER, 1, 0xe)?;
        self.set_host_register(host::POWER, 1, 0xf)?;

        self.set_host_register(host::CLOCK, 2, 0)?;
        self.set_host_register(host::CLOCK, 2, 0x101)?;
        self.wait_for_host(host::CLOCK, 2, |v| v & 2 != 0)?;
        self.set_host_register(host::CLOCK, 2, 0x107)?;
        self.set_host_register(host::TIMEOUT, 1, host::DEFAULT_TIMEOUT)?;

        self.command(number::RESET, Kind::NoData, Answer::None, 0)?;
        let [voltage, ..] = self.command(number::CHECK_VOLTAGE, Kind::NoData, Answer::R6, 0x1aa)?;
        if voltage & 0xff != 0xaa {
            return Err(Error::NoCard);
        }
        self.is_high_capacity = self.wait_until_started()? & 1 << 30 != 0;

        self.command(number::SEND_ALL_CID, Kind::NoData, Answer::R2, self.address)?;
        let [address, ..] = self.command(number::SEND_ADDRESS, Kind::NoData, Answer::R5, 0)?;
        self.address = address & 0xffff_0000;
        Ok(())
    }

    /// Waits for the card and returns its operating conditions.
    fn wait_until_started(&self) -> Result<u32, Error> {
        for _ in 0..ATTEMPTS {
            self.command(number::APPLICATION, Kind::Transfer, Answer::R1, 0)?;
            let start = number::application::START;
            let [conditions, ..] = self.command(start, Kind::NoData, Answer::R3, 0x4030_0000)?;
            if conditions & 1 << 31 != 0 {
                return Ok(conditions);
            }
            thread::sleep(PAUSE);
        }
        Err(Error::Timeout)
    }

    /// Sets the selected card up for fast transfers.
    fn configure(&mut self) -> Result<(), Error> {
        let len = SECTOR_SIZE as u32;
        self.command(number::SET_BLOCK_LEN, Kind::Transfer, Answer::R1, len)?;

        self.command(
            number::APPLICATION,
            Kind::Transfer,
            Answer::R1,
            self.address,
        )?;
        let width = number::application::SET_BUS_WIDTH;
        self.command(width, Kind::Transfer, Answer::R1, 2)?;
        self.set_host_control(host::CONTROL_4_BIT)?;

        let has_functions = self.csd.command_classes() & 1 << 10 != 0;
        let is_fast = has_functions && self.switch_to_high_speed()?;
        // Divider of the clock, as a power of two.
        self.ioctl(service::SET_CLOCK, &[u32::from(!is_fast)], &mut [])
    }

    fn switch_to_high_speed(&self) -> Result<bool, Error> {
        let supported = self.switch_function(0x00ff_fff0)?.0[13] & 2 != 0;
        if !supported || self.switch_function(0x80ff_fff1)?.0[16] & 0xf != 1 {
            return Ok(false);
        }
        self.set_host_control(host::CONTROL_HIGH_SPEED)?;
        Ok(true)
    }

    fn switch_function(&self, argument: u32) -> Result<Functions, Error> {
        let mut functions = Functions([0; 64]);
        let command = Command {
            number: number::SWITCH_FUNCTION,
            kind: Kind::Read,
            answer: Answer::R1,
            argument,
        };
        self.transfer(command, &functions.0, functions.0.len())?;
        cache::invalidate(&mut functions.0);
        Ok(functions)
    }

    fn sectors(&self, number: u32, sector: u32) -> Result<Command, Error> {
        Ok(Command {
            number,
            kind: Kind::Transfer,
            answer: Answer::R1,
            argument: sector_address(sector, self.addressing())?,
        })
    }

    fn read(&mut self, sector: u32, data: &mut [u8]) -> Result<(), Error> {
        let command = self.sectors(number::READ, sector)?;
        self.transfer(command, data, SECTOR_SIZE)?;
        cache::invalidate(data);
        Ok(())
    }
}

fn open() -> Result<Device, Error> {
    Ok(ipc::open(PATH, Mode::Read)?)
}

/// Sector numbers and lengths of the pieces that go through a copy.
fn pieces(sector: u32, len: usize) -> impl Iterator<Item = (u32, core::ops::Range<usize>)> {
    (0..len).step_by(COPY_LEN).map(move |start| {
        let sector = sector.wrapping_add((start / SECTOR_SIZE) as u32);
        (sector, start..len.min(start + COPY_LEN))
    })
}

impl Disc for SdSlot {
    type Error = Error;

    fn device_type(&self) -> DeviceType {
        DeviceType::WII_SD
    }

    fn features(&self) -> Features {
        Features::READ | Features::WRITE | Features::WII_SD
    }

    fn sector_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn is_inserted(&mut self) -> bool {
        self.status().is_ok_and(|s| s.contains(Status::INSERTED))
    }

    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Error> {
        assert!(buffer.len().is_multiple_of(SECTOR_SIZE));
        if buffer.is_empty() {
            return Ok(());
        }
        self.with_card(|slot| {
            if buffer.as_ptr().addr().is_multiple_of(cache::LINE) {
                return slot.read(sector, buffer);
            }
            for (sector, range) in pieces(sector, buffer.len()) {
                let command = slot.sectors(number::READ, sector)?;
                slot.transfer(command, &slot.copy[..range.len()], SECTOR_SIZE)?;
                slot.copy.invalidate();
                buffer[range.clone()].copy_from_slice(&slot.copy[..range.len()]);
            }
            Ok(())
        })
    }

    fn write_sectors(&mut self, sector: u32, buffer: &[u8]) -> Result<(), Error> {
        assert!(buffer.len().is_multiple_of(SECTOR_SIZE));
        if buffer.is_empty() {
            return Ok(());
        }
        self.with_card(|slot| {
            if buffer.as_ptr().addr().is_multiple_of(cache::LINE) {
                let command = slot.sectors(number::WRITE, sector)?;
                return slot.transfer(command, buffer, SECTOR_SIZE);
            }
            for (sector, range) in pieces(sector, buffer.len()) {
                let len = range.len();
                slot.copy[..len].copy_from_slice(&buffer[range]);
                let command = slot.sectors(number::WRITE, sector)?;
                slot.transfer(command, &slot.copy[..len], SECTOR_SIZE)?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    #[test]
    fn commands_are_nine_words() {
        let command = Command {
            number: number::READ,
            kind: Kind::Transfer,
            answer: Answer::R1,
            argument: 0x1234,
        };
        let words = decode::<9>(&command.encode(0x8000_1000, 8, 512));
        assert_eq!(words, [18, 3, 1, 0x1234, 8, 512, 0x8000_1000, 1, 0]);
        let words = decode::<9>(&command.encode(0, 0, 0));
        assert_eq!(words, [18, 3, 1, 0x1234, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn unaligned_buffers_move_in_pieces() {
        let pieces: Vec<_> = pieces(100, 9 * SECTOR_SIZE).collect();
        assert_eq!(pieces, [(100, 0..4096), (108, 4096..4608)]);
    }
}
