// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

mod common;

use std::net::Ipv4Addr;
use std::time::Duration;

use common::{B, Cable, MASK, address, mac};
use ogc_lwip::dhcp::{DhcpState, message, option};
use ogc_lwip::{Addresses, Error, InterfaceFlags, UdpId};

const SECOND: Duration = Duration::from_secs(1);
const OFFERED: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 77);

struct Server {
    port: UdpId,
    lease: u32,
    refuse: bool,
    /// Types of the messages that the client sent.
    log: Vec<u8>,
}

impl Server {
    /// Replaces the address of `a` by a DHCP client, and serves it from `b`.
    fn new(cable: &mut Cable) -> Self {
        let id = cable.id_a;
        cable.a.set_addresses(id, Addresses::NONE);
        cable.a.set_up(id, false);
        let port = cable.b.udp_open().unwrap();
        let any = address(Ipv4Addr::UNSPECIFIED, 67);
        cable.b.udp_bind(port, any).unwrap();
        Self {
            port,
            lease: 3600,
            refuse: false,
            log: Vec::new(),
        }
    }

    fn serve(&mut self, cable: &mut Cable) {
        while let Some((request, source)) = cable.b.udp_receive(self.port) {
            assert_eq!(source.port(), 68);
            assert_eq!(request[28..34], mac(1).0);
            assert_eq!(request[240..242], [option::MESSAGE_TYPE, 1]);
            let kind = request[242];
            self.log.push(kind);
            let answer = match kind {
                message::DISCOVER => message::OFFER,
                message::REQUEST if self.refuse => message::NAK,
                message::REQUEST => message::ACK,
                _ => continue,
            };
            let mut reply = request[..240].to_vec();
            reply[0] = message::BOOT_REPLY;
            reply[16..20].copy_from_slice(&OFFERED.octets());
            let lease = self.lease.to_be_bytes();
            for (kind, value) in [
                (option::MESSAGE_TYPE, &[answer][..]),
                (option::SERVER_ID, &B.octets()),
                (option::LEASE_TIME, &lease),
                (option::SUBNET_MASK, &MASK.octets()),
                (option::ROUTER, &B.octets()),
            ] {
                reply.extend_from_slice(&[kind, value.len() as u8]);
                reply.extend_from_slice(value);
            }
            reply.push(option::END);
            let everyone = address(Ipv4Addr::BROADCAST, 68);
            cable.b.udp_send_to(self.port, &reply, everyone).unwrap();
        }
    }

    fn run(&mut self, cable: &mut Cable, time: Duration) {
        let end = cable.now + time;
        while cable.now < end {
            cable.step();
            self.serve(cable);
        }
    }
}

fn state(cable: &Cable) -> DhcpState {
    let interface = cable.a.interface(cable.id_a).unwrap();
    interface.dhcp().unwrap().state()
}

#[test]
fn gets_and_renews_an_address() {
    let mut cable = Cable::new();
    let mut server = Server::new(&mut cable);
    cable.a.dhcp_start(cable.id_a).unwrap();
    server.run(&mut cable, 2 * SECOND);
    assert_eq!(state(&cable), DhcpState::Bound);
    assert_eq!(server.log, [message::DISCOVER, message::REQUEST]);
    let interface = cable.a.interface(cable.id_a).unwrap();
    assert!(interface.is_up());
    assert!(interface.flags().contains(InterfaceFlags::DHCP));
    let addresses = Addresses {
        ip: OFFERED,
        netmask: MASK,
        gateway: B,
    };
    assert_eq!(interface.addresses(), addresses);

    server.run(&mut cable, 1801 * SECOND);
    assert_eq!(state(&cable), DhcpState::Bound);
    assert_eq!(server.log[2..], [message::REQUEST]);

    cable.a.dhcp_release(cable.id_a).unwrap();
    server.run(&mut cable, 20 * SECOND);
    assert_eq!(server.log[3..], [message::RELEASE]);
    let interface = cable.a.interface(cable.id_a).unwrap();
    assert!(!interface.is_up());
    assert_eq!(interface.addresses(), Addresses::NONE);
}

#[test]
fn declines_an_address_that_another_host_has() {
    let mut cable = Cable::new();
    let mut server = Server::new(&mut cable);
    // The server's own address is the easiest one that is taken.
    let id = cable.id_b;
    let mut addresses = cable.b.interface(id).unwrap().addresses();
    addresses.ip = OFFERED;
    cable.b.set_addresses(id, addresses);
    cable.a.dhcp_start(cable.id_a).unwrap();
    server.run(&mut cable, 5 * SECOND);
    assert_eq!(state(&cable), DhcpState::BackingOff);
    let expected = [message::DISCOVER, message::REQUEST, message::DECLINE];
    assert_eq!(server.log, expected);
    server.run(&mut cable, 10 * SECOND);
    assert_eq!(server.log[3..5], [message::DISCOVER, message::REQUEST]);
}

#[test]
fn starts_again_after_a_refusal() {
    let mut cable = Cable::new();
    let mut server = Server::new(&mut cable);
    server.refuse = true;
    cable.a.dhcp_start(cable.id_a).unwrap();
    server.run(&mut cable, 2 * SECOND);
    assert_eq!(state(&cable), DhcpState::BackingOff);
    server.refuse = false;
    server.run(&mut cable, 11 * SECOND);
    assert_eq!(state(&cable), DhcpState::Bound);
}

#[test]
fn asks_every_server_when_its_own_is_gone() {
    let mut cable = Cable::new();
    let mut server = Server::new(&mut cable);
    server.lease = 800;
    cable.a.dhcp_start(cable.id_a).unwrap();
    server.run(&mut cable, 2 * SECOND);
    assert_eq!(state(&cable), DhcpState::Bound);
    cable.lose = Box::new(|_, _| true);
    server.run(&mut cable, 450 * SECOND);
    assert_eq!(state(&cable), DhcpState::Renewing);
    server.run(&mut cable, 252 * SECOND);
    assert_eq!(state(&cable), DhcpState::Rebinding);
    // The address stays until the lease is over.
    server.run(&mut cable, 90 * SECOND);
    assert_eq!(state(&cable), DhcpState::Rebinding);
    assert!(cable.a.interface(cable.id_a).unwrap().is_up());
    server.run(&mut cable, 20 * SECOND);
    assert_eq!(state(&cable), DhcpState::Selecting);
    assert!(!cable.a.interface(cable.id_a).unwrap().is_up());
    cable.lose = Box::new(|_, _| false);
    server.run(&mut cable, 15 * SECOND);
    assert_eq!(state(&cable), DhcpState::Bound);
}

#[test]
fn informs_about_a_fixed_address() {
    let mut cable = Cable::new();
    let port = cable.b.udp_open().unwrap();
    let any = address(Ipv4Addr::UNSPECIFIED, 67);
    cable.b.udp_bind(port, any).unwrap();
    cable.a.dhcp_inform(cable.id_a).unwrap();
    cable.step();
    let (request, source) = cable.b.udp_receive(port).unwrap();
    assert_eq!(request[240..243], [53, 1, message::INFORM]);
    assert_eq!(request[12..16], common::A.octets());
    assert_eq!(*source.ip(), common::A);
    assert!(cable.a.interface(cable.id_a).unwrap().dhcp().is_none());
    let result = cable.a.dhcp_renew(cable.id_a);
    assert_eq!(result, Err(Error::InvalidArgument));
}
