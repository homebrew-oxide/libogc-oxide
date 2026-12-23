// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use core::net::Ipv4Addr;

use crate::checksum::checksum;
use crate::ip::Envelope;
use crate::stack::Net;
use crate::wire::{IcmpHeader, Ipv4Header, Unreachable, protocol};
use crate::{Discard, InterfaceId, Layer, Packet};

impl Net {
    /// Answers pings. Other messages are only counted.
    pub fn icmp_input(
        &mut self,
        id: InterfaceId,
        ip: &Ipv4Header,
        packet: Packet,
    ) -> Result<(), Discard> {
        self.stats.icmp.received += 1;
        self.answer_ping(id, ip, packet)
            .inspect_err(|reason| self.stats.icmp.count_discard(*reason))
    }

    fn answer_ping(
        &mut self,
        id: InterfaceId,
        ip: &Ipv4Header,
        mut packet: Packet,
    ) -> Result<(), Discard> {
        packet.pull(ip.header_len)?;
        let header = IcmpHeader::parse(&packet)?;
        if header.kind != IcmpHeader::ECHO {
            return Err(Discard::Unsupported);
        }
        if self.is_for_many(id, ip.destination) {
            return Err(Discard::NotForUs);
        }
        if checksum(&packet) != 0 {
            return Err(Discard::Checksum);
        }
        packet[0] = IcmpHeader::ECHO_REPLY;
        packet[2..4].fill(0);
        let sum = checksum(&packet);
        packet[2..4].copy_from_slice(&sum.to_be_bytes());
        self.stats.icmp.sent += 1;
        let envelope = Envelope {
            source: ip.destination,
            destination: ip.source,
            protocol: protocol::ICMP,
            ttl: ip.ttl,
            tos: 0,
        };
        self.ip_output_on(id, packet, envelope)
            .map_err(|_| Discard::NoMemory)
    }

    /// Whether an address stands for more than one host.
    pub fn is_for_many(&self, id: InterfaceId, address: Ipv4Addr) -> bool {
        address.is_multicast()
            || self
                .interface(id)
                .is_some_and(|interface| interface.is_broadcast(address))
    }

    /// Tells the sender that nothing here takes its packet. `packet` starts with
    /// the IP header.
    #[doc(alias = "icmp_dest_unreach")]
    pub fn icmp_unreachable(
        &mut self,
        id: InterfaceId,
        ip: &Ipv4Header,
        packet: &[u8],
        reason: Unreachable,
    ) {
        if self.is_for_many(id, ip.destination) || ip.source.is_unspecified() {
            return;
        }
        let quoted = &packet[..packet.len().min(ip.header_len + 8)];
        let mut message = Packet::from_slice(Layer::Transport, quoted);
        let header = IcmpHeader {
            kind: IcmpHeader::UNREACHABLE,
            code: reason as u8,
            checksum: 0,
            rest: 0,
        };
        message
            .push_header(IcmpHeader::LEN)
            .copy_from_slice(&header.to_bytes());
        let sum = checksum(&message);
        message[2..4].copy_from_slice(&sum.to_be_bytes());
        self.stats.icmp.sent += 1;
        let envelope = Envelope {
            source: Ipv4Addr::UNSPECIFIED,
            destination: ip.source,
            protocol: protocol::ICMP,
            ttl: self.config.ttl,
            tos: 0,
        };
        // The message is a courtesy. The sender has to cope without it.
        let _ = self.ip_output(message, envelope);
    }
}
