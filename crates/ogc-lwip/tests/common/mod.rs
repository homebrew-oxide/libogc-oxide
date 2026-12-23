// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! Two hosts on one cable, with a clock that the test moves.

#![allow(dead_code)]

use core::net::{Ipv4Addr, SocketAddrV4};
use core::time::Duration;

use ogc_lwip::addr::MacAddress;
use ogc_lwip::wire::{EthernetHeader, Ipv4Header, TcpHeader, protocol};
use ogc_lwip::{Addresses, Config, InterfaceId, Packet, Stack, TcpId};

pub const A: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
pub const B: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 2);
pub const MASK: Ipv4Addr = Ipv4Addr::new(255, 255, 255, 0);

pub fn address(ip: Ipv4Addr, port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(ip, port)
}

/// Same numbers in every run.
pub fn random(mut seed: u32) -> impl FnMut() -> u32 + Send {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    }
}

pub fn mac(number: u8) -> MacAddress {
    MacAddress([0, 9, 0xbf, 0, 0, number])
}

pub fn host(config: Config, number: u8) -> (Stack, InterfaceId) {
    let mut stack = Stack::new(config, random(u32::from(number) * 0x1234_5679));
    let id = stack.add_ethernet(mac(number));
    stack.set_default_interface(id);
    stack.set_addresses(
        id,
        Addresses {
            ip: Ipv4Addr::new(192, 168, 1, number),
            netmask: MASK,
            gateway: Ipv4Addr::new(192, 168, 1, 254),
        },
    );
    stack.set_up(id, true);
    (stack, id)
}

type Loss = Box<dyn FnMut(bool, &[u8]) -> bool>;

pub struct Cable {
    pub a: Stack,
    pub b: Stack,
    pub id_a: InterfaceId,
    pub id_b: InterfaceId,
    pub now: Duration,
    /// All frames that were sent, with whether `a` sent them.
    pub log: Vec<(bool, Vec<u8>)>,
    /// Decides whether a frame gets lost. Knows whether `a` sent it.
    pub lose: Loss,
}

impl Cable {
    pub const STEP: Duration = Duration::from_millis(10);

    pub fn new() -> Self {
        Self::with_config(Config::DEFAULT)
    }

    pub fn with_config(config: Config) -> Self {
        let (a, id_a) = host(config, 1);
        let (b, id_b) = host(config, 2);
        Self {
            a,
            b,
            id_a,
            id_b,
            now: Duration::ZERO,
            log: Vec::new(),
            lose: Box::new(|_, _| false),
        }
    }

    /// Lets 10 ms pass. Frames arrive one step after they were sent.
    pub fn step(&mut self) {
        self.now += Self::STEP;
        let from_a: Vec<Packet> = std::iter::from_fn(|| self.a.next_frame(self.id_a)).collect();
        let from_b: Vec<Packet> = std::iter::from_fn(|| self.b.next_frame(self.id_b)).collect();
        for (is_from_a, frames) in [(true, from_a), (false, from_b)] {
            for frame in frames {
                self.log.push((is_from_a, frame.to_vec()));
                if (self.lose)(is_from_a, &frame) {
                    continue;
                }
                let _ = if is_from_a {
                    self.b.receive(self.id_b, frame)
                } else {
                    self.a.receive(self.id_a, frame)
                };
            }
        }
        self.a.poll(self.now);
        self.b.poll(self.now);
    }

    pub fn run(&mut self, time: Duration) {
        let end = self.now + time;
        while self.now < end {
            self.step();
        }
    }

    /// Runs until `done` returns true. Fails after `limit`.
    pub fn run_until(&mut self, limit: Duration, mut done: impl FnMut(&mut Self) -> bool) {
        let end = self.now + limit;
        while !done(self) {
            assert!(self.now < end, "nothing happened in {limit:?}");
            self.step();
        }
    }

    /// Connects `a` to port 80 of `b`.
    pub fn connect(&mut self) -> (TcpId, TcpId) {
        let id = self.b.tcp_open().unwrap();
        self.b.tcp_bind(id, address(B, 80)).unwrap();
        let listener = self.b.tcp_listen(id, 4).unwrap();
        let a = self.a.tcp_open().unwrap();
        self.a.tcp_connect(a, address(B, 80)).unwrap();
        let mut b = None;
        self.run_until(Duration::from_secs(10), |cable| {
            b = b.or_else(|| cable.b.tcp_accept(listener));
            b.is_some()
        });
        (a, b.unwrap())
    }
}

/// Header and data of a TCP segment in a frame.
pub fn segment(frame: &[u8]) -> Option<(TcpHeader, &[u8])> {
    let ethernet = EthernetHeader::parse(frame).ok()?;
    if ethernet.kind != EthernetHeader::IPV4 {
        return None;
    }
    let packet = &frame[EthernetHeader::LEN..];
    let ip = Ipv4Header::parse(packet).ok()?;
    if ip.protocol != protocol::TCP {
        return None;
    }
    let segment = &packet[ip.header_len..ip.total_len];
    let (header, len) = TcpHeader::parse(segment).ok()?;
    Some((header, &segment[len..]))
}

pub fn read_all(stack: &mut Stack, id: TcpId, into: &mut Vec<u8>) {
    let mut buffer = [0; 700];
    while let Ok(len @ 1..) = stack.tcp_read(id, &mut buffer) {
        into.extend_from_slice(&buffer[..len]);
    }
}
