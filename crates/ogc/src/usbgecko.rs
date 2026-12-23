// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! USB Gecko, a serial adapter for the memory card slots with some flash memory.

use core::time::Duration;

use crate::exi::{self, Bus, Channel, Device, Speed};
use crate::time::busy_wait;

const RECEIVE: u16 = 0xa000;
const SEND: u16 = 0xb000;
const CAN_SEND: u16 = 0xc000;
const CAN_RECEIVE: u16 = 0xd000;
const IDENTIFY: u16 = 0x9000;

/// Size of the flash memory.
pub const FLASH_SIZE: u32 = 0x8_0000;

/// The flash memory did not take or return a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashError;

impl core::fmt::Display for FlashError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the flash memory of the adapter failed")
    }
}

impl core::error::Error for FlashError {}

/// Adapter in one of the slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gecko(Channel);

/// The bus while a transfer uses it.
struct Link(Bus);

impl Link {
    #[doc(alias = "__send_command")]
    fn command(&mut self, command: u16) -> Option<u16> {
        let mut device = self.0.select(Speed::Mhz32)?;
        let mut data = command.to_be_bytes();
        device.exchange(&mut data);
        Some(u16::from_be_bytes(data))
    }

    #[doc(alias = "__usb_sendbyte")]
    fn send(&mut self, byte: u8) -> bool {
        self.command(SEND | u16::from(byte) << 4)
            .is_some_and(|r| r & 0x0400 != 0)
    }

    #[doc(alias = "__usb_recvbyte")]
    fn receive(&mut self) -> Option<u8> {
        self.command(RECEIVE)
            .filter(|r| r & 0x0800 != 0)
            .map(|r| r as u8)
    }

    #[doc(alias = "__usb_checksend")]
    #[doc(alias = "__usb_checkrecv")]
    fn is_ready(&mut self, query: u16) -> bool {
        self.command(query).is_some_and(|r| r & 0x0400 != 0)
    }

    #[doc(alias = "__flashwritecommand")]
    fn flash_command(&mut self, address: u32, value: u8) -> Result<(), FlashError> {
        if address >= FLASH_SIZE {
            return Err(FlashError);
        }
        let command = 0xe000_0000 | address << 9 | u32::from(value) << 1;
        let mut device = self.0.select(Speed::Mhz16).ok_or(FlashError)?;
        device.command(command);
        device.command(command);
        Ok(())
    }

    #[doc(alias = "__flashreadcommand")]
    fn flash_read(&mut self, address: u32) -> Result<u8, FlashError> {
        if address >= FLASH_SIZE {
            return Err(FlashError);
        }
        let mut device = self.0.select(Speed::Mhz16).ok_or(FlashError)?;
        device.command(0xf000_0000 | address << 9);
        Ok((device.read_word() >> 23) as u8)
    }

    fn flash_unlock(&mut self, command: u8) -> Result<(), FlashError> {
        self.flash_command(0x5555, 0xaa)?;
        self.flash_command(0x2aaa, 0x55)?;
        self.flash_command(0x5555, command)
    }
}

impl Gecko {
    /// Finds the adapter in a slot.
    #[doc(alias = "usb_isgeckoalive")]
    pub fn new(slot: Channel) -> Option<Gecko> {
        if exi::device_id(slot, Device::Zero)? != 0 {
            return None;
        }
        let gecko = Gecko(slot);
        gecko
            .link()
            .command(IDENTIFY)
            .filter(|r| r & 0x0470 != 0)
            .map(|_| gecko)
    }

    fn link(self) -> Link {
        Link(exi::lock(self.0, Device::Zero))
    }

    /// Sends bytes until the adapter takes no more, and returns their number.
    #[doc(alias = "usb_sendbuffer")]
    #[doc(alias = "usb_sendbuffer_ex")]
    pub fn send(self, data: &[u8]) -> usize {
        let mut link = self.link();
        data.iter().take_while(|byte| link.send(**byte)).count()
    }

    /// Sends bytes and waits while the adapter is busy. Gives up after `tries`
    /// checks, if there is a limit. Returns the number of bytes that were sent.
    #[doc(alias = "usb_sendbuffer_safe")]
    #[doc(alias = "usb_sendbuffer_safe_ex")]
    pub fn send_all(self, data: &[u8], tries: Option<usize>) -> usize {
        send_waiting(&mut self.link(), data, tries)
    }

    /// Same as [`send_all`](Self::send_all) for interrupt handlers. Sends nothing
    /// when the bus is in use.
    pub fn try_send_all(self, data: &[u8], tries: Option<usize>) -> usize {
        let bus = exi::try_lock(self.0, Device::Zero);
        bus.map_or(0, |bus| send_waiting(&mut Link(bus), data, tries))
    }

    /// Receives the bytes that are there, up to the size of the buffer.
    #[doc(alias = "usb_recvbuffer")]
    #[doc(alias = "usb_recvbuffer_ex")]
    pub fn receive(self, data: &mut [u8]) -> usize {
        let mut link = self.link();
        let mut len = 0;
        for byte in data {
            let Some(received) = link.receive() else {
                break;
            };
            *byte = received;
            len += 1;
        }
        len
    }

    /// Fills the buffer and waits for data. Gives up after `tries` checks, if
    /// there is a limit. Returns the number of received bytes.
    #[doc(alias = "usb_recvbuffer_safe")]
    #[doc(alias = "usb_recvbuffer_safe_ex")]
    pub fn receive_all(self, data: &mut [u8], tries: Option<usize>) -> usize {
        let mut link = self.link();
        let mut len = 0;
        for _ in 0..tries.unwrap_or(usize::MAX) {
            if len == data.len() {
                break;
            }
            if link.is_ready(CAN_RECEIVE) {
                let Some(received) = link.receive() else {
                    break;
                };
                data[len] = received;
                len += 1;
            }
        }
        len
    }

    /// Drops all received data.
    #[doc(alias = "usb_flush")]
    pub fn clear(self) {
        let mut link = self.link();
        while link.receive().is_some() {}
    }

    /// Reads from the flash memory.
    #[doc(alias = "usb_flashread")]
    pub fn read_flash(self, offset: u32, data: &mut [u8]) -> Result<(), FlashError> {
        let mut link = self.link();
        for (address, byte) in (offset..).zip(data) {
            *byte = link.flash_read(address)?;
        }
        Ok(())
    }

    /// Writes to erased flash memory.
    #[doc(alias = "usb_flashwrite")]
    pub fn write_flash(self, offset: u32, data: &[u8]) -> Result<(), FlashError> {
        let mut link = self.link();
        for (address, byte) in (offset..).zip(data) {
            link.flash_unlock(0xa0)?;
            link.flash_command(address, *byte)?;
            busy_wait(Duration::from_micros(20));
            if link.flash_read(address)? != *byte {
                return Err(FlashError);
            }
        }
        Ok(())
    }

    /// Whether the adapter has a flash chip of the known type.
    #[doc(alias = "usb_flashverify")]
    pub fn has_flash(self) -> bool {
        let mut link = self.link();
        let mut check = || {
            link.flash_unlock(0x90)?;
            let id = [link.flash_read(0)?, link.flash_read(1)?];
            link.flash_unlock(0xf0)?;
            Ok::<_, FlashError>(id == [0xbf, 0xd7])
        };
        check().unwrap_or(false)
    }
}

fn send_waiting(link: &mut Link, data: &[u8], tries: Option<usize>) -> usize {
    let mut sent = 0;
    for _ in 0..tries.unwrap_or(usize::MAX) {
        if sent == data.len() {
            break;
        }
        if link.is_ready(CAN_SEND) {
            if !link.send(data[sent]) {
                break;
            }
            sent += 1;
        }
    }
    sent
}
