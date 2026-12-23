// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2003 Swedish Institute of Computer Science
// SPDX-FileCopyrightText: Copyright (c) 2003-2004 Leon Woestenberg, Axon Digital Design B.V.

use alloc::vec::Vec;
use core::net::Ipv4Addr;

use crate::addr::MacAddress;
use crate::interface::Medium;
use crate::stack::Net;
use crate::wire::{ArpMessage, EthernetHeader, Ipv4Header};
use crate::{Discard, Error, InterfaceId, Layer, Packet};

#[derive(Debug)]
enum State {
    /// A request is out. One packet waits for the reply.
    Pending(Option<Packet>),
    Stable(MacAddress),
}

#[doc(alias = "etharp_entry")]
#[derive(Debug)]
struct Entry {
    interface: InterfaceId,
    ip: Ipv4Addr,
    state: State,
    age: u8,
}

#[derive(Debug, Default)]
pub(crate) struct ArpTable(Vec<Entry>);

impl ArpTable {
    /// Steps of 5 seconds that a request may stay without a reply.
    #[doc(alias = "ARP_MAXPENDING")]
    const MAX_PENDING: u8 = 2;

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn tick(&mut self, max_age: u8) {
        self.0.retain_mut(|entry| {
            entry.age = entry.age.saturating_add(1);
            entry.age
                < match entry.state {
                    State::Pending(_) => Self::MAX_PENDING,
                    State::Stable(_) => max_age,
                }
        });
    }

    fn position(&self, interface: InterfaceId, ip: Ipv4Addr) -> Option<usize> {
        self.0
            .iter()
            .position(|entry| entry.interface == interface && entry.ip == ip)
    }

    /// Removes the entry that is the least useful: the oldest one with an address,
    /// else the oldest one that waits, best without a packet.
    fn make_room(&mut self) {
        let rank = |entry: &Entry| match entry.state {
            State::Stable(_) => 2,
            State::Pending(None) => 1,
            State::Pending(Some(_)) => 0,
        };
        let oldest = (0..self.0.len()).max_by_key(|i| (rank(&self.0[*i]), self.0[*i].age));
        if let Some(index) = oldest {
            self.0.remove(index);
        }
    }
}

impl Net {
    /// Stores the address of a host, and sends the packet that waited for it.
    /// Replaces another entry of a full table only when `force` is set.
    fn arp_update(&mut self, id: InterfaceId, ip: Ipv4Addr, mac: MacAddress, force: bool) {
        let Some(interface) = self.interface(id) else {
            return;
        };
        let Medium::Ethernet(source) = interface.medium else {
            return;
        };
        if interface.is_broadcast(ip) || ip.is_multicast() {
            return;
        }
        if let Some(index) = self.arp.position(id, ip) {
            let entry = &mut self.arp.0[index];
            entry.age = 0;
            let old = core::mem::replace(&mut entry.state, State::Stable(mac));
            if let State::Pending(Some(packet)) = old {
                // A full queue drops the packet like a full network would.
                let _ = self.send_frame(id, source, mac, EthernetHeader::IPV4, packet);
            }
            return;
        }
        if self.arp.0.len() >= self.config.arp_entries {
            if !force {
                return;
            }
            self.arp.make_room();
        }
        self.arp.0.push(Entry {
            interface: id,
            ip,
            state: State::Stable(mac),
            age: 0,
        });
    }

    /// Learns the address of a host in the own network from its IP packet.
    #[doc(alias = "etharp_ip_input")]
    pub fn arp_learn(&mut self, id: InterfaceId, mac: MacAddress, packet: &[u8]) {
        if let Ok(header) = Ipv4Header::parse(packet)
            && self
                .interface(id)
                .is_some_and(|interface| interface.is_in_network(header.source))
        {
            self.arp_update(id, header.source, mac, false);
        }
    }

    #[doc(alias = "etharp_arp_input")]
    pub fn arp_input(
        &mut self,
        id: InterfaceId,
        mac: MacAddress,
        message: &[u8],
    ) -> Result<(), Discard> {
        let message = ArpMessage::parse(message)?;
        let ip = self
            .interface(id)
            .map_or(Ipv4Addr::UNSPECIFIED, |interface| interface.addresses.ip);
        let for_us = !ip.is_unspecified() && message.target_ip == ip;
        self.arp_update(id, message.sender_ip, message.sender_mac, for_us);
        match message.operation {
            ArpMessage::REQUEST if for_us => {
                let reply = ArpMessage {
                    operation: ArpMessage::REPLY,
                    sender_mac: mac,
                    sender_ip: ip,
                    target_mac: message.sender_mac,
                    target_ip: message.sender_ip,
                };
                self.send_arp(id, message.sender_mac, &reply)
                    .map_err(|_| Discard::NoMemory)
            }
            ArpMessage::REPLY => {
                self.dhcp_arp_reply(id, message.sender_ip);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Asks for the hardware address of a host.
    #[doc(alias = "etharp_request")]
    pub fn arp_request(&mut self, id: InterfaceId, ip: Ipv4Addr) -> Result<(), Error> {
        let interface = self.interface(id).ok_or(Error::Interface)?;
        let request = ArpMessage {
            operation: ArpMessage::REQUEST,
            sender_mac: interface.mac().ok_or(Error::Interface)?,
            sender_ip: interface.addresses.ip,
            target_mac: MacAddress::default(),
            target_ip: ip,
        };
        self.send_arp(id, MacAddress::BROADCAST, &request)
    }

    fn send_arp(
        &mut self,
        id: InterfaceId,
        destination: MacAddress,
        message: &ArpMessage,
    ) -> Result<(), Error> {
        let packet = Packet::from_slice(Layer::Link, &message.to_bytes());
        let source = message.sender_mac;
        self.send_frame(id, source, destination, EthernetHeader::ARP, packet)
    }

    fn send_frame(
        &mut self,
        id: InterfaceId,
        source: MacAddress,
        destination: MacAddress,
        kind: u16,
        mut packet: Packet,
    ) -> Result<(), Error> {
        if self.outgoing.len() >= self.config.outgoing_frames {
            self.stats.link.memory_errors += 1;
            self.stats.link.dropped += 1;
            return Err(Error::OutOfMemory);
        }
        let header = EthernetHeader {
            destination,
            source,
            kind,
        };
        packet
            .push_header(EthernetHeader::LEN)
            .copy_from_slice(&header.to_bytes());
        self.stats.link.sent += 1;
        self.outgoing.push_back((id, packet));
        Ok(())
    }

    /// Sends an IP packet to a host on the interface or to its gateway.
    #[doc(alias = "etharp_output")]
    #[doc(alias = "etharp_query")]
    pub fn arp_output(
        &mut self,
        id: InterfaceId,
        destination: Ipv4Addr,
        packet: Packet,
    ) -> Result<(), Error> {
        let interface = self.interface(id).ok_or(Error::NoRoute)?;
        let source = interface.mac().ok_or(Error::Interface)?;
        let kind = EthernetHeader::IPV4;
        if interface.is_broadcast(destination) {
            return self.send_frame(id, source, MacAddress::BROADCAST, kind, packet);
        }
        if destination.is_multicast() {
            let group = MacAddress::multicast(destination);
            return self.send_frame(id, source, group, kind, packet);
        }
        let next_hop = if interface.is_in_network(destination) {
            destination
        } else {
            interface.addresses.gateway
        };
        if next_hop.is_unspecified() {
            return Err(Error::NoRoute);
        }
        if interface.is_broadcast(next_hop) || next_hop.is_multicast() {
            return Err(Error::InvalidArgument);
        }

        let index = self.arp.position(id, next_hop).unwrap_or_else(|| {
            if self.arp.0.len() >= self.config.arp_entries {
                self.arp.make_room();
            }
            self.arp.0.push(Entry {
                interface: id,
                ip: next_hop,
                state: State::Pending(None),
                age: 0,
            });
            self.arp.0.len() - 1
        });
        match &mut self.arp.0[index].state {
            State::Stable(mac) => {
                let mac = *mac;
                self.stats.link.cache_hits += 1;
                self.send_frame(id, source, mac, kind, packet)
            }
            State::Pending(waiting) => {
                waiting.get_or_insert(packet);
                self.arp_request(id, next_hop)
            }
        }
    }
}
