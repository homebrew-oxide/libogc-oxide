// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Framing of the remote protocol: `$`, text, `#` and two digits of checksum.

use core::fmt;

/// The debugger is not there or no longer there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disconnected;

impl fmt::Display for Disconnected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the debugger is not connected")
    }
}

impl core::error::Error for Disconnected {}

/// Line to the debugger.
///
/// The methods run inside of an exception handler, so they must not wait for
/// interrupts or other threads.
#[doc(alias = "dbginterface")]
pub trait Connection {
    /// Called when the program has stopped. Waits for a debugger where that is
    /// possible.
    fn open(&mut self) -> Result<(), Disconnected>;

    /// Waits for the next byte.
    fn read(&mut self) -> Result<u8, Disconnected>;

    fn write(&mut self, data: &[u8]) -> Result<(), Disconnected>;

    /// Called before the program continues while the debugger stays connected.
    fn pause(&mut self) {}

    /// Called when the debugger has left.
    fn close(&mut self) {}
}

#[doc(alias = "BUFMAX")]
pub(crate) const BUFFER_SIZE: usize = 2048;
/// Longest text of an answer.
pub(crate) const MAX_TEXT: usize = BUFFER_SIZE - 4;

/// Parity bit of old serial lines.
const TEXT_MASK: u8 = 0x7f;

fn read_text(connection: &mut impl Connection) -> Result<u8, Disconnected> {
    connection.read().map(|byte| byte & TEXT_MASK)
}

/// Waits for an intact packet and returns the length of its text.
#[doc(alias = "getpacket")]
pub(crate) fn receive(
    connection: &mut impl Connection,
    text: &mut [u8; BUFFER_SIZE],
) -> Result<usize, Disconnected> {
    'packet: loop {
        while read_text(connection)? != b'$' {}
        let mut len = 0;
        let mut sum = 0u8;
        loop {
            let byte = read_text(connection)?;
            if byte == b'#' {
                break;
            }
            let Some(slot) = text.get_mut(len) else {
                continue 'packet;
            };
            *slot = byte;
            sum = sum.wrapping_add(byte);
            len += 1;
        }
        let digits = [read_text(connection)?, read_text(connection)?].map(digit);
        if digits != [Some(sum >> 4), Some(sum & 0xf)] {
            connection.write(b"-")?;
            continue;
        }
        connection.write(b"+")?;
        // A packet may start with two digits of a sequence number.
        if len > 2 && text[2] == b':' {
            connection.write(&text[..2])?;
            text.copy_within(3..len, 0);
            len -= 3;
        }
        return Ok(len);
    }
}

/// Value of a hexadecimal digit.
pub(crate) fn digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

/// Answer under construction.
#[derive(Debug)]
pub(crate) struct Reply {
    /// Has room for the frame around the text.
    data: [u8; BUFFER_SIZE],
    end: usize,
}

impl Reply {
    pub const fn new() -> Self {
        Self {
            data: [b'$'; BUFFER_SIZE],
            end: 1,
        }
    }

    pub fn clear(&mut self) {
        self.end = 1;
    }

    /// Bytes that still fit.
    pub fn room(&self) -> usize {
        1 + MAX_TEXT - self.end
    }

    pub fn text(&mut self, text: &[u8]) {
        self.data[self.end..self.end + text.len()].copy_from_slice(text);
        self.end += text.len();
    }

    /// Appends the lowest `digits` digits of a value.
    #[doc(alias = "mem2hstr")]
    #[doc(alias = "int2fhstr")]
    #[doc(alias = "thread2fhstr")]
    pub fn hex(&mut self, value: u64, digits: u32) {
        for index in (0..digits).rev() {
            let digit = (value >> (4 * index)) as usize & 0xf;
            self.text(&[b"0123456789abcdef"[digit]]);
        }
    }

    /// Appends a value without leading zeros.
    #[doc(alias = "int2vhstr")]
    #[doc(alias = "thread2vhstr")]
    pub fn number(&mut self, value: u32) {
        self.hex(value.into(), value.checked_ilog2().unwrap_or(0) / 4 + 1);
    }

    /// Sends the answer until the debugger confirms it.
    #[doc(alias = "putpacket")]
    pub fn send(&mut self, connection: &mut impl Connection) -> Result<(), Disconnected> {
        let sum = self.data[1..self.end]
            .iter()
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        let end = self.end;
        self.text(b"#");
        self.hex(sum.into(), 2);
        let frame = &self.data[..self.end];
        self.end = end;
        loop {
            connection.write(frame)?;
            if connection.read()? & TEXT_MASK == b'+' {
                return Ok(());
            }
        }
    }
}
