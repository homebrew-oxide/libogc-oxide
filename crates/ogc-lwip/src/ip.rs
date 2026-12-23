// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science
// SPDX-FileCopyrightText: Copyright (c) 2002-2003 Jani Monoses

use alloc::vec::Vec;
use core::net::Ipv4Addr;

use crate::dhcp;
use crate::interface::Medium;
use crate::stack::{Net, Stack};
use crate::wire::{Ipv4Header, UdpHeader, Unreachable, protocol};
use crate::{Discard, Error, Interface, InterfaceId, Layer, Packet};

bitflags::bitflags! {
    /// Options of a connection, a port or a raw handle.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct SocketOptions: u16 {
        #[doc(alias = "SOF_DEBUG")]
        #[doc(alias = "SO_DEBUG")]
        const DEBUG = 0x0001;
        /// The connection listens.
        #[doc(alias = "SOF_ACCEPTCONN")]
        #[doc(alias = "SO_ACCEPTCONN")]
        const LISTENS = 0x0002;
        #[doc(alias = "SOF_REUSEADDR")]
        #[doc(alias = "SO_REUSEADDR")]
        const REUSE_ADDRESS = 0x0004;
        /// Idle connections are checked, and end when the peer is gone.
        #[doc(alias = "SOF_KEEPALIVE")]
        #[doc(alias = "SO_KEEPALIVE")]
        const KEEP_ALIVE = 0x0008;
        #[doc(alias = "SOF_DONTROUTE")]
        #[doc(alias = "SO_DONTROUTE")]
        const DONT_ROUTE = 0x0010;
        #[doc(alias = "SOF_BROADCAST")]
        #[doc(alias = "SO_BROADCAST")]
        const BROADCAST = 0x0020;
        #[doc(alias = "SOF_USELOOPBACK")]
        #[doc(alias = "SO_USELOOPBACK")]
        const USE_LOOPBACK = 0x0040;
        #[doc(alias = "SOF_LINGER")]
        #[doc(alias = "SO_LINGER")]
        const LINGER = 0x0080;
        #[doc(alias = "SOF_OOBINLINE")]
        #[doc(alias = "SO_OOBINLINE")]
        const OUT_OF_BAND_INLINE = 0x0100;
        #[doc(alias = "SOF_REUSEPORT")]
        #[doc(alias = "SO_REUSEPORT")]
        const REUSE_PORT = 0x0200;
    }
}

/// Values for the type of service of IP packets.
pub mod type_of_service {
    #[doc(alias = "IPTOS_TOS_MASK")]
    pub const MASK: u8 = 0x1e;
    #[doc(alias = "IPTOS_LOWDELAY")]
    pub const LOW_DELAY: u8 = 0x10;
    #[doc(alias = "IPTOS_THROUGHPUT")]
    pub const THROUGHPUT: u8 = 0x08;
    #[doc(alias = "IPTOS_RELIABILITY")]
    pub const RELIABILITY: u8 = 0x04;
    #[doc(alias = "IPTOS_LOWCOST")]
    #[doc(alias = "IPTOS_MINCOST")]
    pub const LOW_COST: u8 = 0x02;
    #[doc(alias = "IPTOS_PREC_MASK")]
    pub const PRECEDENCE_MASK: u8 = 0xe0;
    #[doc(alias = "IPTOS_PREC_NETCONTROL")]
    pub const NETWORK_CONTROL: u8 = 0xe0;
    #[doc(alias = "IPTOS_PREC_INTERNETCONTROL")]
    pub const INTERNETWORK_CONTROL: u8 = 0xc0;
    #[doc(alias = "IPTOS_PREC_CRITIC_ECP")]
    pub const CRITIC_ECP: u8 = 0xa0;
    #[doc(alias = "IPTOS_PREC_FLASHOVERRIDE")]
    pub const FLASH_OVERRIDE: u8 = 0x80;
    #[doc(alias = "IPTOS_PREC_FLASH")]
    pub const FLASH: u8 = 0x60;
    #[doc(alias = "IPTOS_PREC_IMMEDIATE")]
    pub const IMMEDIATE: u8 = 0x40;
    #[doc(alias = "IPTOS_PREC_PRIORITY")]
    pub const PRIORITY: u8 = 0x20;
    #[doc(alias = "IPTOS_PREC_ROUTINE")]
    pub const ROUTINE: u8 = 0x00;
}

/// Settings that every kind of control block has.
#[doc(alias = "IP_PCB")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    pub options: SocketOptions,
    pub ttl: u8,
    pub tos: u8,
}

impl Settings {
    pub fn new(ttl: u8) -> Self {
        Self {
            options: SocketOptions::empty(),
            ttl,
            tos: 0,
        }
    }
}

/// What the IP header of an outgoing packet says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Envelope {
    /// The address of the interface replaces an unspecified one.
    pub source: Ipv4Addr,
    pub destination: Ipv4Addr,
    pub protocol: u8,
    pub ttl: u8,
    pub tos: u8,
}

/// The one datagram whose fragments are being collected.
#[derive(Debug, Default)]
pub(crate) struct Reassembly {
    header: Option<Ipv4Header>,
    data: Vec<u8>,
    /// One bit for every 8 bytes of `data`.
    blocks: [u32; Self::BUFFER_LEN.div_ceil(8 * 32)],
    len: Option<usize>,
    seconds_left: u8,
}

impl Reassembly {
    #[doc(alias = "IP_REASS_BUFSIZE")]
    const BUFFER_LEN: usize = 5760;
    /// Seconds that the fragments of a datagram may take.
    #[doc(alias = "IP_REASS_MAXAGE")]
    const MAX_AGE: u8 = 30;

    pub fn is_active(&self) -> bool {
        self.header.is_some()
    }

    pub fn tick(&mut self) {
        self.seconds_left = self.seconds_left.saturating_sub(1);
        if self.seconds_left == 0 {
            *self = Self::default();
        }
    }

    /// Adds a fragment. Returns the datagram when it is complete.
    #[doc(alias = "ip_reass")]
    fn add(&mut self, header: &Ipv4Header, packet: &[u8]) -> Result<Option<Packet>, Discard> {
        let fragment = &packet[header.header_len..];
        if fragment.is_empty() || header.more_fragments && !fragment.len().is_multiple_of(8) {
            return Err(Discard::Malformed);
        }
        let first = *self.header.get_or_insert_with(|| {
            self.seconds_left = Self::MAX_AGE;
            self.data.resize(Self::BUFFER_LEN, 0);
            *header
        });
        let key = |h: &Ipv4Header| (h.source, h.destination, h.protocol, h.id);
        if key(&first) != key(header) {
            return Err(Discard::NoMemory);
        }
        let start = header.fragment_offset;
        let end = start + fragment.len();
        if end > Self::BUFFER_LEN {
            *self = Self::default();
            return Err(Discard::NoMemory);
        }
        self.data[start..end].copy_from_slice(fragment);
        for block in start / 8..end.div_ceil(8) {
            self.blocks[block / 32] |= 1 << (block % 32);
        }
        if !header.more_fragments {
            self.len = Some(end);
        }
        let Some(len) = self.len else {
            return Ok(None);
        };
        if (0..len.div_ceil(8)).any(|block| self.blocks[block / 32] & 1 << (block % 32) == 0) {
            return Ok(None);
        }
        let mut datagram = Packet::from_slice(Layer::Ip, &self.data[..len]);
        let header = Ipv4Header {
            header_len: Ipv4Header::LEN,
            total_len: Ipv4Header::LEN + len,
            more_fragments: false,
            fragment_offset: 0,
            ..first
        };
        datagram
            .push_header(Ipv4Header::LEN)
            .copy_from_slice(&header.to_bytes());
        *self = Self::default();
        Ok(Some(datagram))
    }
}

impl Net {
    /// Interface for packets to an address: one in the same network, or the
    /// default one.
    #[doc(alias = "ip_route")]
    pub fn route(&self, destination: Ipv4Addr) -> Option<&Interface> {
        self.interfaces
            .iter()
            .rev()
            .filter(|interface| !interface.addresses.ip.is_unspecified())
            .find(|interface| interface.is_in_network(destination))
            .or_else(|| self.interface(self.default_interface?))
            .filter(|interface| interface.is_up())
    }

    pub fn ip_output(&mut self, packet: Packet, envelope: Envelope) -> Result<(), Error> {
        let Some(id) = self.route(envelope.destination).map(Interface::id) else {
            self.stats.ip.routing_errors += 1;
            return Err(Error::NoRoute);
        };
        self.ip_output_on(id, packet, envelope)
    }

    /// Sends a packet over a given interface.
    #[doc(alias = "ip_output_if")]
    pub fn ip_output_on(
        &mut self,
        id: InterfaceId,
        mut packet: Packet,
        envelope: Envelope,
    ) -> Result<(), Error> {
        let interface = self.interface(id).ok_or(Error::NoRoute)?;
        let mtu = interface.mtu;
        let source = if envelope.source.is_unspecified() {
            interface.addresses.ip
        } else {
            envelope.source
        };
        let total_len = Ipv4Header::LEN + packet.len();
        if total_len > usize::from(u16::MAX) {
            self.stats.ip.other_errors += 1;
            return Err(Error::InvalidValue);
        }
        let header = Ipv4Header {
            header_len: Ipv4Header::LEN,
            tos: envelope.tos,
            total_len,
            id: self.next_ip_id,
            dont_fragment: true,
            more_fragments: false,
            fragment_offset: 0,
            ttl: envelope.ttl,
            protocol: envelope.protocol,
            source,
            destination: envelope.destination,
        };
        self.next_ip_id = self.next_ip_id.wrapping_add(1);
        if mtu != 0 && total_len > mtu {
            return self.send_fragments(id, mtu, header, &packet);
        }
        packet
            .push_header(Ipv4Header::LEN)
            .copy_from_slice(&header.to_bytes());
        self.stats.ip.sent += 1;
        self.link_output(id, envelope.destination, packet)
    }

    #[doc(alias = "ip_frag")]
    fn send_fragments(
        &mut self,
        id: InterfaceId,
        mtu: usize,
        header: Ipv4Header,
        data: &[u8],
    ) -> Result<(), Error> {
        let fragment_len = (mtu - Ipv4Header::LEN) / 8 * 8;
        for (i, fragment) in data.chunks(fragment_len).enumerate() {
            let offset = i * fragment_len;
            let header = Ipv4Header {
                total_len: Ipv4Header::LEN + fragment.len(),
                dont_fragment: false,
                more_fragments: offset + fragment.len() < data.len(),
                fragment_offset: offset,
                ..header
            };
            let mut packet = Packet::from_slice(Layer::Ip, fragment);
            packet
                .push_header(Ipv4Header::LEN)
                .copy_from_slice(&header.to_bytes());
            self.link_output(id, header.destination, packet)?;
            self.stats.fragments.sent += 1;
        }
        Ok(())
    }

    #[doc(alias = "loopif_output")]
    fn link_output(
        &mut self,
        id: InterfaceId,
        destination: Ipv4Addr,
        packet: Packet,
    ) -> Result<(), Error> {
        let interface = self.interface(id).ok_or(Error::NoRoute)?;
        if let Medium::Ethernet(_) = interface.medium {
            return self.arp_output(id, destination, packet);
        }
        if self.loopback.len() >= self.config.outgoing_frames {
            self.stats.link.dropped += 1;
            return Err(Error::OutOfMemory);
        }
        self.loopback.push_back((id, packet));
        Ok(())
    }
}

impl Stack {
    pub(crate) fn ip_input(&mut self, id: InterfaceId, packet: Packet) -> Result<(), Discard> {
        self.net.stats.ip.received += 1;
        let (header, packet) = self.ip_accept(id, packet).inspect_err(|reason| {
            self.net.stats.ip.count_discard(*reason);
        })?;
        let Some((header, packet)) = self.reassemble(header, packet)? else {
            return Ok(());
        };
        if self.raw_input(&header, &packet) {
            return Ok(());
        }
        match header.protocol {
            protocol::UDP | protocol::UDP_LITE => self.udp_input(id, &header, packet),
            protocol::TCP => self.tcp_input(id, &header, packet),
            protocol::ICMP => self.net.icmp_input(id, &header, packet),
            _ => {
                self.net
                    .icmp_unreachable(id, &header, &packet, Unreachable::Protocol);
                self.net.stats.ip.count_discard(Discard::Unsupported);
                Err(Discard::Unsupported)
            }
        }
    }

    /// Checks the header, and that the packet is for this host.
    fn ip_accept(
        &self,
        id: InterfaceId,
        mut packet: Packet,
    ) -> Result<(Ipv4Header, Packet), Discard> {
        let header = Ipv4Header::parse(&packet)?;
        packet.truncate(header.total_len);
        let interface = self.net.interface(id).ok_or(Discard::NotForUs)?;
        let from_ethernet = interface.medium != Medium::Loopback;
        if from_ethernet && (header.source.is_loopback() || header.destination.is_loopback()) {
            return Err(Discard::Malformed);
        }
        // Answers to such a source would go to many hosts.
        if header.source.is_multicast()
            || !header.source.is_unspecified() && interface.is_broadcast(header.source)
        {
            return Err(Discard::Malformed);
        }
        let to_us = self.net.interfaces.iter().any(|interface| {
            interface.is_up()
                && !interface.addresses.ip.is_unspecified()
                && (header.destination == interface.addresses.ip
                    || interface.is_broadcast(header.destination))
        });
        // An offer goes to the address that the interface does not have yet.
        let to_dhcp = || {
            interface.dhcp.is_some()
                && header.protocol == protocol::UDP
                && header.fragment_offset == 0
                && UdpHeader::parse(&packet[header.header_len..])
                    .is_ok_and(|udp| udp.destination == dhcp::CLIENT_PORT)
        };
        if to_us || to_dhcp() {
            Ok((header, packet))
        } else {
            Err(Discard::NotForUs)
        }
    }

    fn reassemble(
        &mut self,
        header: Ipv4Header,
        packet: Packet,
    ) -> Result<Option<(Ipv4Header, Packet)>, Discard> {
        if !header.more_fragments && header.fragment_offset == 0 {
            return Ok(Some((header, packet)));
        }
        let stats = &mut self.net.stats.fragments;
        stats.received += 1;
        let datagram = self
            .net
            .reassembly
            .add(&header, &packet)
            .inspect_err(|reason| stats.count_discard(*reason))?;
        Ok(datagram.map(|datagram| {
            stats.forwarded += 1;
            let header = Ipv4Header {
                header_len: Ipv4Header::LEN,
                total_len: datagram.len(),
                more_fragments: false,
                fragment_offset: 0,
                ..header
            };
            (header, datagram)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    fn fragment(offset: usize, more: bool, data: &[u8]) -> (Ipv4Header, Vec<u8>) {
        let header = Ipv4Header {
            header_len: 20,
            tos: 0,
            total_len: 20 + data.len(),
            id: 7,
            dont_fragment: false,
            more_fragments: more,
            fragment_offset: offset,
            ttl: 64,
            protocol: protocol::UDP,
            source: Ipv4Addr::new(10, 0, 0, 1),
            destination: Ipv4Addr::new(10, 0, 0, 2),
        };
        let mut packet = header.to_bytes().to_vec();
        packet.extend_from_slice(data);
        (header, packet)
    }

    fn add(
        reassembly: &mut Reassembly,
        offset: usize,
        more: bool,
        data: &[u8],
    ) -> Result<Option<Packet>, Discard> {
        let (header, packet) = fragment(offset, more, data);
        reassembly.add(&header, &packet)
    }

    #[test]
    fn puts_fragments_together_in_any_order() {
        let data: Vec<u8> = (0..100).collect();
        let pieces = [(0, 40), (40, 80), (80, 100)];
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [2, 0, 1]] {
            let mut reassembly = Reassembly::default();
            for (i, piece) in order.into_iter().enumerate() {
                let (start, end) = pieces[piece];
                let result = add(&mut reassembly, start, end != 100, &data[start..end]);
                let datagram = result.unwrap();
                assert_eq!(datagram.is_some(), i == 2, "{order:?}");
                if let Some(datagram) = datagram {
                    let header = Ipv4Header::parse(&datagram).unwrap();
                    assert_eq!((header.total_len, header.id), (120, 7));
                    assert_eq!(datagram[20..], data);
                }
            }
            assert!(!reassembly.is_active());
        }
    }

    #[test]
    fn a_missing_block_near_the_end_is_noticed() {
        let mut reassembly = Reassembly::default();
        assert_eq!(add(&mut reassembly, 0, true, &[1; 64]), Ok(None));
        assert_eq!(add(&mut reassembly, 72, false, &[1; 5]), Ok(None));
        assert!(add(&mut reassembly, 64, true, &[1; 8]).unwrap().is_some());
    }

    #[test]
    fn rejects_bad_fragments() {
        let mut reassembly = Reassembly::default();
        assert_eq!(
            add(&mut reassembly, 0, true, &[1; 7]),
            Err(Discard::Malformed)
        );
        assert_eq!(add(&mut reassembly, 0, true, &[]), Err(Discard::Malformed));
        assert_eq!(add(&mut reassembly, 0, true, &[1; 8]), Ok(None));
        assert_eq!(
            add(&mut reassembly, 5760, false, &[1]),
            Err(Discard::NoMemory)
        );
        assert!(!reassembly.is_active());
        assert_eq!(
            add(&mut reassembly, 0x1fff * 8, true, &[1; 1480]),
            Err(Discard::NoMemory)
        );
    }

    #[test]
    fn collects_one_datagram_and_gives_up_after_a_while() {
        let mut reassembly = Reassembly::default();
        assert_eq!(add(&mut reassembly, 0, true, &vec![1; 1480]), Ok(None));
        let (mut header, packet) = fragment(1480, false, &[2; 10]);
        header.id = 8;
        assert_eq!(reassembly.add(&header, &packet), Err(Discard::NoMemory));
        for _ in 0..29 {
            reassembly.tick();
        }
        assert!(reassembly.is_active());
        reassembly.tick();
        assert!(!reassembly.is_active());
    }
}
