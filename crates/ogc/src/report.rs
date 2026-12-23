// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2023 Dave Murphy (WinterMute)

//! Messages for the developer. Emulators show them in their log, and development
//! consoles send them through a serial port.

use core::fmt::{self, Write};

use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

use crate::exi::{self, Channel, Device, Speed};

// SAFETY: the driver only reads from this device.
#[allow(unsafe_code)]
const DI: Block = unsafe { Block::new(mem::IO_DI) };
const DI_CONFIG: Reg<u32> = DI.word(0x24);

const UART_WRITE: u32 = 0xa001_0000;

/// Whether something receives the messages. Retail consoles have the clock at
/// the address of the serial port, so nothing may be sent there.
fn has_uart() -> bool {
    let config = DI_CONFIG.read() & 0xff;
    if cfg!(feature = "wii") {
        config == 0x01
    } else {
        config != 0xff
    }
}

/// Collects text and translates line ends to carriage returns.
struct Uart<'a> {
    device: exi::Selected<'a>,
    buffer: [u8; 64],
    len: usize,
    last: u8,
}

impl Uart<'_> {
    fn flush(&mut self) {
        // Single words, because DMA would have to wait.
        for word in self.buffer[..self.len].chunks(4) {
            self.device.write(word);
        }
        self.len = 0;
    }

    fn put(&mut self, byte: u8) {
        if self.len == self.buffer.len() {
            self.flush();
        }
        self.buffer[self.len] = byte;
        self.len += 1;
    }
}

impl Write for Uart<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            match (self.last, byte) {
                (b'\r', b'\n') => {}
                (_, b'\n') => self.put(b'\r'),
                _ => self.put(byte),
            }
            self.last = byte;
        }
        Ok(())
    }
}

/// Sends a message. Use the [`report!`](crate::report!) macro for formatting.
///
/// The message is lost when the bus is in use while an interrupt is handled.
#[doc(alias = "SYS_Report")]
#[doc(alias = "SYS_STDIO_Report")]
#[doc(alias = "kprintf")]
#[doc(alias = "__uart_write")]
pub fn report(message: fmt::Arguments<'_>) {
    if !has_uart() {
        return;
    }
    let bus = if ogc_hw::interrupt::in_exception() {
        exi::try_lock(Channel::Zero, Device::One)
    } else {
        Some(exi::lock(Channel::Zero, Device::One))
    };
    let Some(mut bus) = bus else { return };
    let Some(mut device) = bus.select(Speed::Mhz8) else {
        return;
    };
    device.command(UART_WRITE);
    let mut uart = Uart {
        device,
        buffer: [0; 64],
        len: 0,
        last: 0,
    };
    // Formatting only fails when an argument reports an error of its own.
    let _ = uart.write_fmt(message);
    uart.flush();
}

/// Sends a formatted message to the log of an emulator or a development console.
#[macro_export]
macro_rules! report {
    ($($arg:tt)*) => {
        $crate::report::report(::core::format_args!($($arg)*))
    };
}

/// Same as [`report!`] with a line end.
#[macro_export]
macro_rules! reportln {
    () => {
        $crate::report!("\n")
    };
    ($($arg:tt)*) => {
        $crate::report!("{}\n", ::core::format_args!($($arg)*))
    };
}
