// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use alloc::collections::VecDeque;
use core::net::{Ipv4Addr, SocketAddrV4};

use crate::checksum::Checksum;
use crate::dhcp;
use crate::ip::{Envelope, Settings};
use crate::stack::{Net, Stack};
use crate::wire::{Ipv4Header, UdpHeader, Unreachable, protocol};
use crate::{Discard, Error, InterfaceId, Layer, Packet};

bitflags::bitflags! {
    /// How a UDP port treats its datagrams.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct UdpFlags: u8 {
        /// Datagrams go out without a checksum.
        #[doc(alias = "UDP_FLAGS_NOCHKSUM")]
        const NO_CHECKSUM = 0x01;
        /// Datagrams use UDP-Lite, whose checksum may cover only a part.
        #[doc(alias = "UDP_FLAGS_UDPLITE")]
        const LITE = 0x02;
        #[doc(alias = "UDP_FLAGS_CONNECTED")]
        const CONNECTED = 0x04;
    }
}

/// Handle of a UDP port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UdpId(pub(crate) u32);

pub(crate) const UNSPECIFIED: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0);

#[doc(alias = "udp_pcb")]
#[derive(Debug)]
pub(crate) struct UdpPcb {
    pub settings: Settings,
    pub local: SocketAddrV4,
    pub remote: SocketAddrV4,
    pub flags: UdpFlags,
    /// Bytes with the header that a UDP-Lite checksum covers, or 0 for all.
    checksum_len: u16,
    pub received: VecDeque<(Packet, SocketAddrV4)>,
}

/// Checksum of a datagram over its first `covered` bytes.
fn udp_checksum(
    datagram: &[u8],
    covered: usize,
    source: Ipv4Addr,
    destination: Ipv4Addr,
    protocol: u8,
) -> u16 {
    Checksum::new()
        .pseudo_header(source, destination, protocol, datagram.len() as u16)
        .data(&datagram[..covered])
        .finish()
}

impl Net {
    /// Sends a datagram over a given interface.
    pub fn udp_output(
        &mut self,
        id: InterfaceId,
        data: &[u8],
        source: SocketAddrV4,
        destination: SocketAddrV4,
        settings: &Settings,
        coverage: Coverage,
    ) -> Result<(), Error> {
        let len = u16::try_from(data.len() + UdpHeader::LEN).map_err(|_| Error::InvalidValue)?;
        let interface = self.interface(id).ok_or(Error::NoRoute)?;
        let source_ip = if source.ip().is_unspecified() {
            interface.addresses.ip
        } else {
            *source.ip()
        };
        let (protocol, header_len, covered) = match coverage {
            Coverage::None | Coverage::All => (protocol::UDP, len, len),
            Coverage::Lite(0) => (protocol::UDP_LITE, 0, len),
            Coverage::Lite(covered) => {
                let covered = covered.clamp(UdpHeader::LEN as u16, len);
                (protocol::UDP_LITE, covered, covered)
            }
        };
        let mut packet = Packet::from_slice(Layer::Transport, data);
        let header = UdpHeader {
            source: source.port(),
            destination: destination.port(),
            len: header_len,
            checksum: 0,
        };
        packet
            .push_header(UdpHeader::LEN)
            .copy_from_slice(&header.to_bytes());
        if coverage != Coverage::None {
            let ip = *destination.ip();
            let sum = match udp_checksum(&packet, covered.into(), source_ip, ip, protocol) {
                // 0 means that there is no checksum.
                0 => 0xffff,
                sum => sum,
            };
            packet[6..8].copy_from_slice(&sum.to_be_bytes());
        }
        self.stats.udp.sent += 1;
        let envelope = Envelope {
            source: source_ip,
            destination: *destination.ip(),
            protocol,
            ttl: settings.ttl,
            tos: settings.tos,
        };
        self.ip_output_on(id, packet, envelope)
    }
}

/// Part of a datagram that the checksum covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Coverage {
    None,
    All,
    Lite(u16),
}

/// Checks a datagram and removes its header.
fn parse(ip: &Ipv4Header, packet: &Packet) -> Result<(UdpHeader, Packet), Discard> {
    let mut packet = packet.clone();
    packet.pull(ip.header_len)?;
    let header = UdpHeader::parse(&packet)?;
    let len = usize::from(header.len);
    let lite = ip.protocol == protocol::UDP_LITE;
    let covered = if lite && len == 0 { packet.len() } else { len };
    if covered < UdpHeader::LEN {
        return Err(Discard::Malformed);
    }
    if covered > packet.len() {
        return Err(Discard::Truncated);
    }
    if !lite {
        packet.truncate(len);
    }
    if (lite || header.checksum != 0)
        && udp_checksum(&packet, covered, ip.source, ip.destination, ip.protocol) != 0
    {
        return Err(Discard::Checksum);
    }
    packet.pull(UdpHeader::LEN)?;
    Ok((header, packet))
}

impl Stack {
    #[doc(alias = "UDP_LOCAL_PORT_RANGE_START")]
    const FIRST_UDP_PORT: u16 = 4096;
    #[doc(alias = "UDP_LOCAL_PORT_RANGE_END")]
    const LAST_UDP_PORT: u16 = 0x7ffe;

    pub(crate) fn udp_input(
        &mut self,
        id: InterfaceId,
        ip: &Ipv4Header,
        packet: Packet,
    ) -> Result<(), Discard> {
        self.net.stats.udp.received += 1;
        self.udp_deliver(id, ip, packet)
            .inspect_err(|reason| self.net.stats.udp.count_discard(*reason))
    }

    fn udp_deliver(
        &mut self,
        id: InterfaceId,
        ip: &Ipv4Header,
        packet: Packet,
    ) -> Result<(), Discard> {
        let (header, data) = parse(ip, &packet)?;
        if header.destination == dhcp::CLIENT_PORT
            && self.net.interface(id).is_some_and(|i| i.dhcp.is_some())
        {
            if header.source != dhcp::SERVER_PORT {
                return Err(Discard::Unsupported);
            }
            return self.dhcp_input(id, &data);
        }

        let has_room = self.waiting_datagrams() < self.net.config.received_datagrams;
        let source = SocketAddrV4::new(ip.source, header.source);
        let matches = self.udp.iter_mut().rev().filter(|(_, pcb)| {
            pcb.local.port() == header.destination
                && (pcb.local.ip().is_unspecified() || *pcb.local.ip() == ip.destination)
        });
        let mut unconnected = None;
        let mut connected = None;
        for (_, pcb) in matches {
            if !pcb.flags.contains(UdpFlags::CONNECTED) {
                unconnected = unconnected.or(Some(pcb));
            } else if pcb.remote.port() == source.port()
                && (pcb.remote.ip().is_unspecified() || pcb.remote.ip() == source.ip())
            {
                connected = Some(pcb);
                break;
            }
        }
        if let Some(pcb) = connected.or(unconnected) {
            if !has_room {
                return Err(Discard::NoMemory);
            }
            pcb.received.push_back((data, source));
            return Ok(());
        }
        let ours = self.net.interface(id).map(|i| i.addresses.ip) == Some(ip.destination);
        if ours {
            self.net
                .icmp_unreachable(id, ip, &packet, Unreachable::Port);
        }
        Err(Discard::Unsupported)
    }

    pub(crate) fn waiting_datagrams(&self) -> usize {
        let udp = self.udp.iter().map(|(_, pcb)| pcb.received.len());
        let raw = self.raw.iter().map(|(_, pcb)| pcb.received.len());
        udp.chain(raw).sum()
    }

    /// Creates a UDP port. It has no number yet.
    #[doc(alias = "udp_new")]
    pub fn udp_open(&mut self) -> Result<UdpId, Error> {
        let pcb = UdpPcb {
            settings: Settings::new(self.net.config.ttl),
            local: UNSPECIFIED,
            remote: UNSPECIFIED,
            flags: UdpFlags::empty(),
            checksum_len: 0,
            received: VecDeque::new(),
        };
        self.udp.insert(pcb).map(UdpId).ok_or(Error::OutOfMemory)
    }

    #[doc(alias = "udp_remove")]
    pub fn udp_close(&mut self, id: UdpId) {
        self.udp.remove(id.0);
    }

    fn udp_pcb(&mut self, id: UdpId) -> Result<&mut UdpPcb, Error> {
        self.udp.get_mut(id.0).ok_or(Error::InvalidArgument)
    }

    /// Sets the own address. Port 0 picks a free port. Several ports may have the
    /// same number, and the newest one gets the datagrams.
    pub fn udp_bind(&mut self, id: UdpId, mut address: SocketAddrV4) -> Result<(), Error> {
        if address.port() == 0 {
            let port = (Self::FIRST_UDP_PORT..=Self::LAST_UDP_PORT)
                .find(|port| !self.udp.iter().any(|(_, pcb)| pcb.local.port() == *port));
            address.set_port(port.ok_or(Error::AddressInUse)?);
        }
        self.udp_pcb(id)?.local = address;
        Ok(())
    }

    /// Sets the address for [`udp_send`](Self::udp_send). Datagrams from other
    /// addresses are no longer received.
    pub fn udp_connect(&mut self, id: UdpId, address: SocketAddrV4) -> Result<(), Error> {
        self.udp_ensure_port(id)?;
        let pcb = self.udp_pcb(id)?;
        pcb.remote = address;
        pcb.flags |= UdpFlags::CONNECTED;
        Ok(())
    }

    /// Undoes [`udp_connect`](Self::udp_connect).
    pub fn udp_disconnect(&mut self, id: UdpId) -> Result<(), Error> {
        let pcb = self.udp_pcb(id)?;
        pcb.remote = UNSPECIFIED;
        pcb.flags -= UdpFlags::CONNECTED;
        Ok(())
    }

    /// Sets the flags. [`UdpFlags::CONNECTED`] keeps its value.
    #[doc(alias = "udp_setflags")]
    #[doc(alias = "NETCONN_UDPNOCHKSUM")]
    #[doc(alias = "NETCONN_UDPLITE")]
    pub fn udp_set_flags(&mut self, id: UdpId, flags: UdpFlags) -> Result<(), Error> {
        let pcb = self.udp_pcb(id)?;
        pcb.flags = (pcb.flags & UdpFlags::CONNECTED) | (flags - UdpFlags::CONNECTED);
        Ok(())
    }

    pub fn udp_flags(&self, id: UdpId) -> Option<UdpFlags> {
        self.udp.get(id.0).map(|pcb| pcb.flags)
    }

    /// Sets how much of a UDP-Lite datagram the checksum covers. It counts from the
    /// start of the 8 byte header, and 0 stands for everything.
    pub fn udp_set_checksum_len(&mut self, id: UdpId, len: u16) -> Result<(), Error> {
        self.udp_pcb(id)?.checksum_len = len;
        Ok(())
    }

    fn udp_ensure_port(&mut self, id: UdpId) -> Result<(), Error> {
        let local = self.udp_pcb(id)?.local;
        if local.port() == 0 {
            self.udp_bind(id, local)?;
        }
        Ok(())
    }

    /// Sends a datagram to the address of [`udp_connect`](Self::udp_connect).
    pub fn udp_send(&mut self, id: UdpId, data: &[u8]) -> Result<(), Error> {
        let pcb = self.udp_pcb(id)?;
        if !pcb.flags.contains(UdpFlags::CONNECTED) {
            return Err(Error::NotConnected);
        }
        let remote = pcb.remote;
        self.udp_send_to(id, data, remote)
    }

    #[doc(alias = "udp_sendto")]
    pub fn udp_send_to(
        &mut self,
        id: UdpId,
        data: &[u8],
        destination: SocketAddrV4,
    ) -> Result<(), Error> {
        self.udp_ensure_port(id)?;
        let pcb = self.udp.get(id.0).ok_or(Error::InvalidArgument)?;
        let coverage = if pcb.flags.contains(UdpFlags::LITE) {
            Coverage::Lite(pcb.checksum_len)
        } else if pcb.flags.contains(UdpFlags::NO_CHECKSUM) {
            Coverage::None
        } else {
            Coverage::All
        };
        let Some(interface) = self.net.route(*destination.ip()) else {
            self.net.stats.udp.routing_errors += 1;
            return Err(Error::NoRoute);
        };
        let interface = interface.id;
        self.net.udp_output(
            interface,
            data,
            pcb.local,
            destination,
            &pcb.settings,
            coverage,
        )
    }

    /// Takes the next datagram and the address of its sender.
    #[doc(alias = "udp_recv")]
    pub fn udp_receive(&mut self, id: UdpId) -> Option<(Packet, SocketAddrV4)> {
        self.udp.get_mut(id.0)?.received.pop_front()
    }
}
