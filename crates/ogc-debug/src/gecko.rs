// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::{Connection, Disconnected};

/// Slot that the debugger uses when the program does not choose one.
#[doc(alias = "GDBSTUB_DEF_CHANNEL")]
pub const DEFAULT_CHANNEL: usize = 0;

/// Access to a USB Gecko.
pub trait GeckoPort {
    /// Selects device 0 of the slot at 32 MHz and exchanges 16 bits, the highest
    /// first. Returns `None` when the bus is not available.
    fn exchange(&mut self, command: u16) -> Option<u16>;
}

const IDENTIFY: u16 = 0x9000;
const RECEIVE: u16 = 0xa000;
const SEND: u16 = 0xb000;
const CAN_SEND: u16 = 0xc000;
const CAN_RECEIVE: u16 = 0xd000;

const IDENTITY: u16 = 0x0470;
const RECEIVED: u16 = 0x0800;
/// Set in the answers to the other commands.
const DONE: u16 = 0x0400;

/// Connection through a USB Gecko.
#[doc(alias = "GDBSTUB_DEVICE_USB")]
#[derive(Debug)]
pub struct GeckoConnection<P>(P);

impl<P: GeckoPort> GeckoConnection<P> {
    /// Drops what the adapter has received so far.
    #[doc(alias = "usb_init")]
    pub fn new(port: P) -> Self {
        let mut connection = Self(port);
        if connection.open().is_ok() {
            while connection.ask(RECEIVE, RECEIVED).is_ok_and(|r| r.is_some()) {}
        }
        connection
    }

    /// Returns the answer if it has one of the bits in `mask`.
    fn ask(&mut self, command: u16, mask: u16) -> Result<Option<u16>, Disconnected> {
        let answer = self.0.exchange(command).ok_or(Disconnected)?;
        Ok(Some(answer).filter(|answer| answer & mask != 0))
    }
}

impl<P: GeckoPort> Connection for GeckoConnection<P> {
    fn open(&mut self) -> Result<(), Disconnected> {
        self.ask(IDENTIFY, IDENTITY)?.map(drop).ok_or(Disconnected)
    }

    fn read(&mut self) -> Result<u8, Disconnected> {
        loop {
            if self.ask(CAN_RECEIVE, DONE)?.is_some()
                && let Some(answer) = self.ask(RECEIVE, RECEIVED)?
            {
                return Ok(answer as u8);
            }
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Disconnected> {
        for byte in data {
            let command = SEND | u16::from(*byte) << 4;
            while self.ask(CAN_SEND, DONE)?.is_none() || self.ask(command, DONE)?.is_none() {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::VecDeque;
    use alloc::vec::Vec;

    use super::*;

    #[derive(Default)]
    struct Adapter {
        received: VecDeque<u8>,
        sent: Vec<u8>,
        exchanges: usize,
        is_gone: bool,
    }

    impl GeckoPort for &mut Adapter {
        fn exchange(&mut self, command: u16) -> Option<u16> {
            self.exchanges += 1;
            // Every other question finds the adapter busy.
            let ready = if self.exchanges.is_multiple_of(2) {
                DONE
            } else {
                0
            };
            let answer = match command & 0xf000 {
                IDENTIFY => 0x0470,
                RECEIVE => self
                    .received
                    .pop_front()
                    .map_or(0, |byte| RECEIVED | u16::from(byte)),
                SEND if ready != 0 => {
                    self.sent.push((command >> 4) as u8);
                    DONE
                }
                CAN_SEND | CAN_RECEIVE => DONE,
                _ => 0,
            };
            (!self.is_gone).then_some(answer)
        }
    }

    #[test]
    fn bytes_arrive_in_order() {
        let mut adapter = Adapter::default();
        adapter.received.extend(b"old");
        let mut connection = GeckoConnection::new(&mut adapter);
        connection.0.received.extend(b"\xffnew");
        assert_eq!(connection.open(), Ok(()));
        for byte in b"\xffnew" {
            assert_eq!(connection.read(), Ok(*byte));
        }
        connection.write(b"$OK#9a\xff").unwrap();
        assert_eq!(adapter.sent, b"$OK#9a\xff");
    }

    #[test]
    fn a_missing_adapter_is_an_error() {
        let mut adapter = Adapter {
            is_gone: true,
            ..Adapter::default()
        };
        let mut connection = GeckoConnection::new(&mut adapter);
        assert_eq!(connection.open(), Err(Disconnected));
        assert_eq!(connection.read(), Err(Disconnected));
        assert_eq!(connection.write(b"x"), Err(Disconnected));
    }
}
