// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), emu_kidid

//! Protocol of cards on a serial bus.

use core::time::Duration;

use crate::{Cid, Csd, Error, SECTOR_SIZE, crc, sector_address};

bitflags::bitflags! {
    /// First byte of the answer to a command.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Response: u8 {
        /// The card is starting.
        #[doc(alias = "MMC_ERROR_IDLE")]
        const IDLE = 0x01;
        /// Erasing was interrupted.
        #[doc(alias = "MMC_ERROR_ERASE_RES")]
        const ERASE_RESET = 0x02;
        /// The card does not know the command.
        #[doc(alias = "MMC_ERROR_ILL")]
        const ILLEGAL_COMMAND = 0x04;
        /// The checksum of the command was wrong.
        #[doc(alias = "MMC_ERROR_CRC")]
        const CHECKSUM = 0x08;
        /// Commands for erasing came in the wrong order.
        #[doc(alias = "MMC_ERROR_ERASE_SEQ")]
        const ERASE_SEQUENCE = 0x10;
        /// The address is not that of a block.
        #[doc(alias = "MMC_ERROR_ADDRESS")]
        const ADDRESS = 0x20;
        /// The argument is out of range.
        #[doc(alias = "MMC_ERROR_PARAM")]
        const PARAMETER = 0x40;
    }
}

const FATAL: Response = Response::PARAMETER
    .union(Response::ADDRESS)
    .union(Response::CHECKSUM)
    .union(Response::ILLEGAL_COMMAND);

/// What an address in a command counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(alias = "card_addressing_type_t")]
pub enum Addressing {
    /// Sectors, on cards with high capacity.
    #[doc(alias = "CARD_IO_SECTOR_ADDRESSING")]
    Sector = 0,
    /// Bytes.
    #[doc(alias = "CARD_IO_BYTE_ADDRESSING")]
    Byte = 1,
}

mod number {
    pub const RESET: u8 = 0;
    pub const START_OLD_CARD: u8 = 1;
    pub const CHECK_VOLTAGE: u8 = 8;
    pub const READ_CSD: u8 = 9;
    pub const READ_CID: u8 = 10;
    pub const STOP: u8 = 12;
    pub const STATUS: u8 = 13;
    pub const SET_BLOCK_LEN: u8 = 16;
    pub const READ: u8 = 18;
    pub const WRITE: u8 = 25;
    pub const APPLICATION: u8 = 55;
    pub const READ_CONDITIONS: u8 = 58;

    /// These follow [`APPLICATION`].
    pub mod application {
        pub const STATUS: u8 = 13;
        pub const ANNOUNCE_WRITE: u8 = 23;
        pub const START: u8 = 41;
    }
}

/// Bytes that start or end blocks of data.
mod token {
    pub const READ: u8 = 0xfe;
    pub const WRITE: u8 = 0xfc;
    pub const WRITE_END: u8 = 0xfd;
}

/// Longest time that a card can be busy.
const TIMEOUT: Duration = Duration::from_millis(1500);

/// A selected card.
pub trait Wire {
    /// Receives bytes and sends only ones.
    fn read(&mut self, data: &mut [u8]);
    fn write(&mut self, data: &[u8]);
    fn now(&self) -> Duration;
}

/// The bus that a card is connected to. It is free for others between calls.
pub trait Port {
    fn select<R>(
        &mut self,
        transfer: impl FnOnce(&mut dyn Wire) -> Result<R, Error>,
    ) -> Result<R, Error>;
    /// Runs the clock for some bytes while no card is selected.
    fn idle(&mut self, bytes: usize) -> Result<(), Error>;
    fn now(&self) -> Duration;
}

fn read_byte(wire: &mut dyn Wire) -> u8 {
    let mut byte = [0];
    wire.read(&mut byte);
    byte[0]
}

/// Reads bytes until one fits.
#[doc(alias = "__card_checktimeout")]
fn wait(wire: &mut dyn Wire, is_done: impl Fn(u8) -> bool) -> Result<u8, Error> {
    let start = wire.now();
    loop {
        // Checking the time first gives the card a last chance when this thread
        // did not run for long.
        let is_late = wire.now().saturating_sub(start) > TIMEOUT;
        let byte = read_byte(wire);
        if is_done(byte) {
            return Ok(byte);
        }
        if is_late {
            return Err(Error::Timeout);
        }
    }
}

fn is_response(byte: u8) -> bool {
    byte & 0x80 == 0
}

/// A card on a [`Port`].
pub struct Card<P> {
    pub port: P,
    addressing: Addressing,
    block_len: usize,
    is_starting: bool,
}

impl<P: Port> Card<P> {
    pub fn new(port: P) -> Self {
        Card {
            port,
            addressing: Addressing::Byte,
            block_len: 0,
            is_starting: false,
        }
    }

    pub fn addressing(&self) -> Addressing {
        self.addressing
    }

    #[doc(alias = "__card_writecmd")]
    #[doc(alias = "__card_writecmd0")]
    fn send(&mut self, number: u8, argument: u32) -> Result<(), Error> {
        let [a, b, c, d] = argument.to_be_bytes();
        let mut command = [0x40 | number, a, b, c, d, 0];
        command[5] = crc::command(&command[..5]);
        self.port.select(|wire| {
            if number != number::RESET {
                wire.read(&mut [0; 10]);
            }
            wire.write(&command);
            Ok(())
        })
    }

    #[doc(alias = "__card_readresponse")]
    fn response<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.port.select(|wire| {
            let mut response = [0; N];
            let mut bytes = (0..16).map(|_| read_byte(wire));
            response[0] = bytes.find(|b| is_response(*b)).ok_or(Error::Timeout)?;
            wire.read(&mut response[1..]);
            Ok(response)
        })
    }

    #[doc(alias = "__check_response")]
    fn check(&self, response: u8) -> Result<Response, Error> {
        let response = Response::from_bits_truncate(response);
        // Old cards refuse new commands while they start, which is fine.
        let is_idle = self.is_starting && response.contains(Response::IDLE);
        if response.intersects(FATAL) && !is_idle {
            return Err(Error::Refused(response));
        }
        Ok(response)
    }

    /// Sends a command and checks the first byte of the answer.
    fn command<const N: usize>(&mut self, number: u8, argument: u32) -> Result<[u8; N], Error> {
        self.send(number, argument)?;
        let response = self.response()?;
        self.check(response[0])?;
        Ok(response)
    }

    #[doc(alias = "__card_sendappcmd")]
    fn application_command(&mut self) -> Result<(), Error> {
        self.command::<1>(number::APPLICATION, 0).map(drop)
    }

    /// Reads the answer with two bytes of status.
    #[doc(alias = "__card_response2")]
    fn check_status(&mut self) -> Result<(), Error> {
        let status: [u8; 2] = self.response()?;
        if status[0] & 0x7c != 0 || status[1] & 0x9e != 0 {
            return Err(Error::Status(status));
        }
        Ok(())
    }

    #[doc(alias = "__card_dataread")]
    fn read_data(&mut self, data: &mut [u8]) -> Result<(), Error> {
        let expected = self.port.select(|wire| {
            wait(wire, |byte| byte == token::READ)?;
            wire.read(data);
            let mut checksum = [0; 2];
            wire.read(&mut checksum);
            Ok(u16::from_be_bytes(checksum))
        })?;
        if crc::data(data) == expected {
            Ok(())
        } else {
            Err(Error::Checksum)
        }
    }

    #[doc(alias = "__card_multidatawrite")]
    #[doc(alias = "__card_dataresponse")]
    fn write_data(&mut self, data: &[u8]) -> Result<(), Error> {
        let checksum = crc::data(data).to_be_bytes();
        self.port.select(|wire| {
            wire.write(&[token::WRITE]);
            wire.write(data);
            wire.write(&checksum);
            Ok(())
        })?;
        let answer = self.port.select(|wire| {
            let answer = wait(wire, |byte| byte & 0x10 == 0)?;
            wait(wire, |byte| byte != 0)?;
            Ok(answer)
        })?;
        match answer >> 1 & 7 {
            5 => Err(Error::Checksum),
            6 => Err(Error::Write),
            _ => Ok(()),
        }
    }

    /// Ends a transfer of several blocks.
    #[doc(alias = "__card_stopresponse")]
    #[doc(alias = "__card_stopreadresponse")]
    fn stop(&mut self) -> Result<(), Error> {
        self.send(number::STOP, 0)?;
        let response = self.port.select(|wire| {
            // The first byte still belongs to the data.
            read_byte(wire);
            let response = wait(wire, is_response)?;
            wait(wire, |byte| byte == 0xff)?;
            Ok(response)
        })?;
        self.check(response).map(drop)
    }

    #[doc(alias = "__card_multiwritestop")]
    fn end_write(&mut self) -> Result<(), Error> {
        self.port.select(|wire| {
            wire.write(&[token::WRITE_END]);
            wire.read(&mut [0; 3]);
            wait(wire, |byte| byte != 0).map(drop)
        })
    }

    #[doc(alias = "__card_setblocklen")]
    fn set_block_len(&mut self, len: usize) -> Result<(), Error> {
        let len = len.min(SECTOR_SIZE);
        if self.block_len != len {
            self.command::<1>(number::SET_BLOCK_LEN, len as u32)?;
            self.block_len = len;
        }
        Ok(())
    }

    /// Resets the card and finds out what it is.
    pub fn start(&mut self) -> Result<(), Error> {
        self.is_starting = true;
        self.addressing = Addressing::Byte;
        self.block_len = 0;

        self.port.idle(20 * 128)?;
        self.command::<1>(number::RESET, 0)?;
        let [_, _, _, voltage, pattern] = self.command(number::CHECK_VOLTAGE, 0x1aa)?;
        let is_new = (voltage, pattern) == (1, 0xaa);
        self.wait_until_started(is_new)?;
        let csd = self.csd()?;
        self.cid()?;
        if is_new {
            let [_, conditions, ..] = self.command::<5>(number::READ_CONDITIONS, 0)?;
            if conditions & 0x40 != 0 {
                self.addressing = Addressing::Sector;
            }
        }
        self.set_block_len(1 << csd.write_block_len())?;
        self.status()?;
        self.is_starting = false;
        Ok(())
    }

    #[doc(alias = "__card_sendopcond")]
    fn wait_until_started(&mut self, is_new: bool) -> Result<(), Error> {
        let start = self.port.now();
        loop {
            let is_late = self.port.now().saturating_sub(start) > TIMEOUT;
            let [response] = if is_new {
                // The answer to the next command tells whether this one worked.
                let _ = self.application_command();
                self.command(number::application::START, 1 << 30)?
            } else {
                self.command(number::START_OLD_CARD, 0)?
            };
            if !Response::from_bits_truncate(response).contains(Response::IDLE) {
                return Ok(());
            }
            if is_late {
                return Err(Error::Timeout);
            }
        }
    }

    #[doc(alias = "__card_readcsd")]
    pub fn csd(&mut self) -> Result<Csd, Error> {
        self.read_register(number::READ_CSD).map(Csd)
    }

    #[doc(alias = "__card_readcid")]
    pub fn cid(&mut self) -> Result<Cid, Error> {
        self.read_register(number::READ_CID).map(Cid)
    }

    fn read_register(&mut self, number: u8) -> Result<[u8; 16], Error> {
        self.command::<1>(number, 0)?;
        let mut register = [0; 16];
        self.read_data(&mut register)?;
        Ok(register)
    }

    #[doc(alias = "__card_sd_status")]
    pub fn status(&mut self) -> Result<[u8; 64], Error> {
        self.set_block_len(64)?;
        self.application_command()?;
        self.send(number::application::STATUS, 0)?;
        self.check_status()?;
        let mut status = [0; 64];
        self.read_data(&mut status)?;
        Ok(status)
    }

    /// Reads whole sectors.
    pub fn read(&mut self, sector: u32, data: &mut [u8]) -> Result<(), Error> {
        let address = sector_address(sector, self.addressing)?;
        self.set_block_len(SECTOR_SIZE)?;
        self.command::<1>(number::READ, address)?;
        for block in data.as_chunks_mut::<SECTOR_SIZE>().0 {
            if let Err(error) = self.read_data(block) {
                let _ = self.stop();
                return Err(error);
            }
        }
        self.stop()
    }

    /// Writes whole sectors.
    pub fn write(&mut self, sector: u32, data: &[u8]) -> Result<(), Error> {
        let address = sector_address(sector, self.addressing)?;
        self.set_block_len(SECTOR_SIZE)?;
        self.application_command()?;
        let count = (data.len() / SECTOR_SIZE) as u32;
        self.command::<1>(number::application::ANNOUNCE_WRITE, count)?;
        self.command::<1>(number::WRITE, address)?;
        for block in data.as_chunks::<SECTOR_SIZE>().0 {
            if let Err(error) = self.write_data(block) {
                let _ = self.stop();
                return Err(error);
            }
        }
        self.end_write()?;
        self.send(number::STATUS, 0)?;
        self.check_status()
    }
}

#[cfg(test)]
#[path = "spi_tests.rs"]
mod tests;
