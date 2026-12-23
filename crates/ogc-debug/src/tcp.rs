// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::net::{Ipv4Addr, SocketAddrV4};
use core::time::Duration;

use ogc_lwip::{
    Addresses, Clock, Config, Error, InterfaceId, Link, ListenerId, Random, Stack, TcpId, pump,
};

use crate::{Connection, Disconnected};

/// Port that the debugger connects to when the program does not choose one.
#[doc(alias = "GDBSTUB_DEF_TCPPORT")]
pub const DEFAULT_PORT: u16 = 2828;

const CONFIG: Config = Config {
    tcp_connections: 4,
    tcp_listeners: 1,
    tcp_segments: 32,
    tcp_mss: 1460,
    tcp_window: 4 * 1460,
    tcp_send_buffer: 4 * 1460,
    udp_ports: 0,
    raw_handles: 0,
    sockets: 0,
    received_datagrams: 0,
    arp_entries: 8,
    arp_max_age: 120,
    ..Config::DEFAULT
};

/// Connection through the network.
///
/// The debugger has a network stack of its own, because the one of the program
/// stands still in an exception handler. So the program cannot use the adapter.
///
/// The stack uses the global allocator. A program that stops inside of the
/// allocator can therefore not be debugged this way.
#[doc(alias = "GDBSTUB_DEVICE_TCP")]
#[derive(Debug)]
pub struct TcpConnection<L, C> {
    stack: Stack,
    interface: InterfaceId,
    link: L,
    listener: ListenerId,
    debugger: Option<TcpId>,
    clock: C,
    /// Time of the last look at the clock.
    seen: Duration,
    /// Time of the stack. It stands still while the program runs, or connections
    /// would time out.
    time: Duration,
}

impl<L: Link, C: Clock> TcpConnection<L, C> {
    /// Waits for debuggers on a port. The addresses have to be fixed ones.
    #[doc(alias = "tcpip_init")]
    pub fn new(
        link: L,
        clock: C,
        random: impl Random + Send + 'static,
        addresses: Addresses,
        port: u16,
    ) -> Result<Self, Error> {
        let mut stack = Stack::new(CONFIG, random);
        let interface = stack.add_ethernet(link.mac());
        stack.set_default_interface(interface);
        stack.set_addresses(interface, addresses);
        stack.set_up(interface, true);
        let id = stack.tcp_open()?;
        stack.tcp_bind(id, SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port))?;
        let listener = stack.tcp_listen(id, 1)?;
        Ok(Self {
            stack,
            interface,
            link,
            listener,
            debugger: None,
            seen: clock.now(),
            clock,
            time: Duration::ZERO,
        })
    }

    #[doc(alias = "__tcpip_poll")]
    fn poll(&mut self) {
        let now = self.clock.now();
        self.time += now.saturating_sub(self.seen);
        self.seen = now;
        pump(&mut self.stack, self.interface, &mut self.link, self.time);
    }

    /// Runs `action` until it does something other than wait.
    fn wait<T>(
        &mut self,
        mut action: impl FnMut(&mut Stack, TcpId) -> Result<T, Error>,
    ) -> Result<T, Disconnected> {
        let id = self.debugger.ok_or(Disconnected)?;
        loop {
            match action(&mut self.stack, id) {
                Err(Error::WouldBlock) => self.poll(),
                result => return result.map_err(|_| Disconnected),
            }
        }
    }
}

impl<L: Link, C: Clock> Connection for TcpConnection<L, C> {
    #[doc(alias = "tcpip_accept")]
    #[doc(alias = "tcpip_starttimer")]
    fn open(&mut self) -> Result<(), Disconnected> {
        self.seen = self.clock.now();
        while self.debugger.is_none() {
            self.poll();
            self.debugger = self.stack.tcp_accept(self.listener);
        }
        Ok(())
    }

    #[doc(alias = "tcpip_read")]
    fn read(&mut self) -> Result<u8, Disconnected> {
        let mut byte = [0];
        match self.wait(|stack, id| stack.tcp_read(id, &mut byte))? {
            0 => Err(Disconnected),
            _ => Ok(byte[0]),
        }
    }

    #[doc(alias = "tcpip_write")]
    fn write(&mut self, mut data: &[u8]) -> Result<(), Disconnected> {
        while !data.is_empty() {
            let len = self.wait(|stack, id| stack.tcp_write(id, data))?;
            data = &data[len..];
        }
        self.poll();
        Ok(())
    }

    /// Sends what is left, so that the debugger sees the answer.
    #[doc(alias = "tcpip_stoptimer")]
    fn pause(&mut self) {
        self.poll();
    }

    #[doc(alias = "tcpip_close")]
    fn close(&mut self) {
        if let Some(id) = self.debugger.take() {
            self.stack.tcp_close(id);
            self.poll();
        }
    }
}
