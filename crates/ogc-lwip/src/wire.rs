// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! Packet headers.
//!
//! Reading a header checks every length and offset against the packet.

use core::net::Ipv4Addr;
use core::ops::{Add, Sub};

use crate::Discard;
use crate::addr::MacAddress;
use crate::checksum::checksum;

fn u16_at(data: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

fn u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn ip_at(data: &[u8], offset: usize) -> Ipv4Addr {
    Ipv4Addr::from_bits(u32_at(data, offset))
}

fn mac_at(data: &[u8], offset: usize) -> MacAddress {
    let mut mac = [0; 6];
    mac.copy_from_slice(&data[offset..offset + 6]);
    MacAddress(mac)
}

fn header<const N: usize>(data: &[u8]) -> Result<&[u8; N], Discard> {
    data.first_chunk().ok_or(Discard::Truncated)
}

/// Ethernet frame header.
#[doc(alias = "eth_hdr")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EthernetHeader {
    pub destination: MacAddress,
    pub source: MacAddress,
    pub kind: u16,
}

impl EthernetHeader {
    pub const LEN: usize = 14;
    #[doc(alias = "ETHTYPE_ARP")]
    pub const ARP: u16 = 0x0806;
    #[doc(alias = "ETHTYPE_IP")]
    pub const IPV4: u16 = 0x0800;

    pub fn parse(frame: &[u8]) -> Result<Self, Discard> {
        let data = header::<{ Self::LEN }>(frame)?;
        Ok(Self {
            destination: mac_at(data, 0),
            source: mac_at(data, 6),
            kind: u16_at(data, 12),
        })
    }

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut data = [0; Self::LEN];
        data[..6].copy_from_slice(&self.destination.0);
        data[6..12].copy_from_slice(&self.source.0);
        data[12..].copy_from_slice(&self.kind.to_be_bytes());
        data
    }
}

/// ARP message for Ethernet and IPv4.
#[doc(alias = "etharp_hdr")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpMessage {
    pub operation: u16,
    pub sender_mac: MacAddress,
    pub sender_ip: Ipv4Addr,
    pub target_mac: MacAddress,
    pub target_ip: Ipv4Addr,
}

impl ArpMessage {
    pub const LEN: usize = 28;
    #[doc(alias = "ARP_REQUEST")]
    pub const REQUEST: u16 = 1;
    #[doc(alias = "ARP_REPLY")]
    pub const REPLY: u16 = 2;
    /// Ethernet, IPv4, and the lengths of their addresses.
    const TYPES: [u8; 6] = [0, 1, 8, 0, 6, 4];

    pub fn parse(message: &[u8]) -> Result<Self, Discard> {
        let data = header::<{ Self::LEN }>(message)?;
        if data[..6] != Self::TYPES {
            return Err(Discard::Unsupported);
        }
        Ok(Self {
            operation: u16_at(data, 6),
            sender_mac: mac_at(data, 8),
            sender_ip: ip_at(data, 14),
            target_mac: mac_at(data, 18),
            target_ip: ip_at(data, 24),
        })
    }

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut data = [0; Self::LEN];
        data[..6].copy_from_slice(&Self::TYPES);
        data[6..8].copy_from_slice(&self.operation.to_be_bytes());
        data[8..14].copy_from_slice(&self.sender_mac.0);
        data[14..18].copy_from_slice(&self.sender_ip.octets());
        data[18..24].copy_from_slice(&self.target_mac.0);
        data[24..].copy_from_slice(&self.target_ip.octets());
        data
    }
}

/// Numbers of the protocols above IP.
pub mod protocol {
    #[doc(alias = "IP_PROTO_ICMP")]
    pub const ICMP: u8 = 1;
    #[doc(alias = "IP_PROTO_TCP")]
    #[doc(alias = "IPPROTO_TCP")]
    pub const TCP: u8 = 6;
    #[doc(alias = "IP_PROTO_UDP")]
    #[doc(alias = "IPPROTO_UDP")]
    pub const UDP: u8 = 17;
    #[doc(alias = "IP_PROTO_UDPLITE")]
    pub const UDP_LITE: u8 = 170;
}

/// IPv4 header. The packet's own options are skipped.
#[doc(alias = "ip_hdr")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ipv4Header {
    /// Length of the header with options.
    #[doc(alias = "IPH_HL")]
    pub header_len: usize,
    #[doc(alias = "IPH_TOS")]
    pub tos: u8,
    /// Length of the header and the data.
    #[doc(alias = "IPH_LEN")]
    #[doc(alias = "IPH_LEN_SET")]
    pub total_len: usize,
    #[doc(alias = "IPH_ID")]
    #[doc(alias = "IPH_ID_SET")]
    pub id: u16,
    #[doc(alias = "IP_DF")]
    pub dont_fragment: bool,
    #[doc(alias = "IP_MF")]
    pub more_fragments: bool,
    /// Position of a fragment in its datagram, in bytes.
    #[doc(alias = "IPH_OFFSET")]
    #[doc(alias = "IPH_OFFSET_SET")]
    pub fragment_offset: usize,
    #[doc(alias = "IPH_TTL")]
    #[doc(alias = "IPH_TTL_SET")]
    pub ttl: u8,
    #[doc(alias = "IPH_PROTO")]
    #[doc(alias = "IPH_PROTO_SET")]
    pub protocol: u8,
    pub source: Ipv4Addr,
    pub destination: Ipv4Addr,
}

impl Ipv4Header {
    /// Length of a header without options.
    #[doc(alias = "IP_HLEN")]
    pub const LEN: usize = 20;
    const DONT_FRAGMENT: u16 = 0x4000;
    const MORE_FRAGMENTS: u16 = 0x2000;
    #[doc(alias = "IP_OFFMASK")]
    const OFFSET: u16 = 0x1fff;

    pub fn parse(packet: &[u8]) -> Result<Self, Discard> {
        let data = header::<{ Self::LEN }>(packet)?;
        if data[0] >> 4 != 4 {
            return Err(Discard::Unsupported);
        }
        let header_len = usize::from(data[0] & 0xf) * 4;
        if header_len < Self::LEN {
            return Err(Discard::Malformed);
        }
        let options = packet.get(..header_len).ok_or(Discard::Truncated)?;
        if checksum(options) != 0 {
            return Err(Discard::Checksum);
        }
        let total_len = usize::from(u16_at(data, 2));
        if total_len < header_len {
            return Err(Discard::Malformed);
        }
        if total_len > packet.len() {
            return Err(Discard::Truncated);
        }
        let fragment = u16_at(data, 6);
        Ok(Self {
            header_len,
            tos: data[1],
            total_len,
            id: u16_at(data, 4),
            dont_fragment: fragment & Self::DONT_FRAGMENT != 0,
            more_fragments: fragment & Self::MORE_FRAGMENTS != 0,
            fragment_offset: usize::from(fragment & Self::OFFSET) * 8,
            ttl: data[8],
            protocol: data[9],
            source: ip_at(data, 12),
            destination: ip_at(data, 16),
        })
    }

    /// The header without options, with its checksum.
    #[doc(alias = "IPH_VHLTOS_SET")]
    #[doc(alias = "IPH_CHKSUM_SET")]
    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut data = [0; Self::LEN];
        data[0] = 4 << 4 | (Self::LEN / 4) as u8;
        data[1] = self.tos;
        data[2..4].copy_from_slice(&(self.total_len as u16).to_be_bytes());
        data[4..6].copy_from_slice(&self.id.to_be_bytes());
        let mut fragment = (self.fragment_offset / 8) as u16 & Self::OFFSET;
        if self.dont_fragment {
            fragment |= Self::DONT_FRAGMENT;
        }
        if self.more_fragments {
            fragment |= Self::MORE_FRAGMENTS;
        }
        data[6..8].copy_from_slice(&fragment.to_be_bytes());
        data[8] = self.ttl;
        data[9] = self.protocol;
        data[12..16].copy_from_slice(&self.source.octets());
        data[16..].copy_from_slice(&self.destination.octets());
        let sum = checksum(&data);
        data[10..12].copy_from_slice(&sum.to_be_bytes());
        data
    }
}

/// Header of the ICMP messages that the stack handles.
#[doc(alias = "icmp_echo_hdr")]
#[doc(alias = "icmp_dur_hdr")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IcmpHeader {
    #[doc(alias = "ICMPH_TYPE")]
    #[doc(alias = "ICMPH_TYPE_SET")]
    pub kind: u8,
    #[doc(alias = "ICMPH_CODE")]
    #[doc(alias = "ICMPH_CODE_SET")]
    pub code: u8,
    pub checksum: u16,
    /// Identifier and sequence number of an echo, 0 in error messages.
    pub rest: u32,
}

impl IcmpHeader {
    pub const LEN: usize = 8;
    #[doc(alias = "ICMP_ER")]
    pub const ECHO_REPLY: u8 = 0;
    #[doc(alias = "ICMP_DUR")]
    pub const UNREACHABLE: u8 = 3;
    #[doc(alias = "ICMP_SQ")]
    pub const SOURCE_QUENCH: u8 = 4;
    #[doc(alias = "ICMP_RD")]
    pub const REDIRECT: u8 = 5;
    #[doc(alias = "ICMP_ECHO")]
    pub const ECHO: u8 = 8;
    #[doc(alias = "ICMP_TE")]
    pub const TIME_EXCEEDED: u8 = 11;
    #[doc(alias = "ICMP_PP")]
    pub const PARAMETER_PROBLEM: u8 = 12;
    #[doc(alias = "ICMP_TS")]
    pub const TIMESTAMP: u8 = 13;
    #[doc(alias = "ICMP_TSR")]
    pub const TIMESTAMP_REPLY: u8 = 14;
    #[doc(alias = "ICMP_IRQ")]
    pub const INFORMATION: u8 = 15;
    #[doc(alias = "ICMP_IR")]
    pub const INFORMATION_REPLY: u8 = 16;

    pub fn parse(message: &[u8]) -> Result<Self, Discard> {
        let data = header::<{ Self::LEN }>(message)?;
        Ok(Self {
            kind: data[0],
            code: data[1],
            checksum: u16_at(data, 2),
            rest: u32_at(data, 4),
        })
    }

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut data = [0; Self::LEN];
        data[0] = self.kind;
        data[1] = self.code;
        data[2..4].copy_from_slice(&self.checksum.to_be_bytes());
        data[4..].copy_from_slice(&self.rest.to_be_bytes());
        data
    }
}

/// Reason in an ICMP message about an unreachable destination.
#[doc(alias = "icmp_dur_type")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Unreachable {
    #[doc(alias = "ICMP_DUR_NET")]
    Network = 0,
    #[doc(alias = "ICMP_DUR_HOST")]
    Host = 1,
    #[doc(alias = "ICMP_DUR_PROTO")]
    Protocol = 2,
    #[doc(alias = "ICMP_DUR_PORT")]
    Port = 3,
    #[doc(alias = "ICMP_DUR_FRAG")]
    FragmentationNeeded = 4,
    #[doc(alias = "ICMP_DUR_SR")]
    SourceRouteFailed = 5,
}

/// UDP header.
#[doc(alias = "udp_hdr")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UdpHeader {
    pub source: u16,
    pub destination: u16,
    /// Length of the header and the data. For UDP-Lite, the part of them that the
    /// checksum covers, or 0 for all.
    pub len: u16,
    pub checksum: u16,
}

impl UdpHeader {
    #[doc(alias = "UDP_HLEN")]
    pub const LEN: usize = 8;

    pub fn parse(datagram: &[u8]) -> Result<Self, Discard> {
        let data = header::<{ Self::LEN }>(datagram)?;
        Ok(Self {
            source: u16_at(data, 0),
            destination: u16_at(data, 2),
            len: u16_at(data, 4),
            checksum: u16_at(data, 6),
        })
    }

    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let mut data = [0; Self::LEN];
        data[..2].copy_from_slice(&self.source.to_be_bytes());
        data[2..4].copy_from_slice(&self.destination.to_be_bytes());
        data[4..6].copy_from_slice(&self.len.to_be_bytes());
        data[6..].copy_from_slice(&self.checksum.to_be_bytes());
        data
    }
}

bitflags::bitflags! {
    /// Flags of a TCP segment.
    #[doc(alias = "TCP_FLAGS")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TcpFlags: u8 {
        #[doc(alias = "TCP_FIN")]
        const FIN = 0x01;
        #[doc(alias = "TCP_SYN")]
        const SYN = 0x02;
        #[doc(alias = "TCP_RST")]
        const RST = 0x04;
        #[doc(alias = "TCP_PSH")]
        const PSH = 0x08;
        #[doc(alias = "TCP_ACK")]
        const ACK = 0x10;
        #[doc(alias = "TCP_URG")]
        const URG = 0x20;
        #[doc(alias = "TCP_ECE")]
        const ECE = 0x40;
        #[doc(alias = "TCP_CWR")]
        const CWR = 0x80;
    }
}

/// Position in a TCP stream. It wraps around.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seq(pub u32);

impl Seq {
    #[doc(alias = "TCP_SEQ_LT")]
    pub const fn is_before(self, other: Self) -> bool {
        (self.0.wrapping_sub(other.0) as i32) < 0
    }

    #[doc(alias = "TCP_SEQ_GT")]
    pub const fn is_after(self, other: Self) -> bool {
        other.is_before(self)
    }

    /// Whether the position is in a range that includes both ends.
    #[doc(alias = "TCP_SEQ_BETWEEN")]
    pub const fn is_between(self, first: Self, last: Self) -> bool {
        !self.is_before(first) && !self.is_after(last)
    }
}

impl Add<u32> for Seq {
    type Output = Self;

    fn add(self, count: u32) -> Self {
        Self(self.0.wrapping_add(count))
    }
}

impl Sub<u32> for Seq {
    type Output = Self;

    fn sub(self, count: u32) -> Self {
        Self(self.0.wrapping_sub(count))
    }
}

impl Sub for Seq {
    type Output = u32;

    fn sub(self, other: Self) -> u32 {
        self.0.wrapping_sub(other.0)
    }
}

/// TCP header.
#[doc(alias = "tcp_hdr")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcpHeader {
    pub source: u16,
    pub destination: u16,
    pub seq: Seq,
    pub ack: Seq,
    #[doc(alias = "TCPH_FLAGS")]
    #[doc(alias = "TCPH_FLAGS_SET")]
    #[doc(alias = "TCPH_SET_FLAG")]
    #[doc(alias = "TCPH_UNSET_FLAG")]
    pub flags: TcpFlags,
    pub window: u16,
    /// Largest segment that the sender accepts, if it says so.
    pub mss: Option<u16>,
}

impl TcpHeader {
    /// Length of a header without options.
    #[doc(alias = "TCP_HLEN")]
    pub const LEN: usize = 20;
    const MSS_LEN: usize = 4;

    /// Reads the header, and returns it with its length.
    #[doc(alias = "TCPH_HDRLEN")]
    #[doc(alias = "TCPH_OFFSET")]
    pub fn parse(segment: &[u8]) -> Result<(Self, usize), Discard> {
        let data = header::<{ Self::LEN }>(segment)?;
        let len = usize::from(data[12] >> 4) * 4;
        if len < Self::LEN {
            return Err(Discard::Malformed);
        }
        let options = segment.get(Self::LEN..len).ok_or(Discard::Truncated)?;
        let header = Self {
            source: u16_at(data, 0),
            destination: u16_at(data, 2),
            seq: Seq(u32_at(data, 4)),
            ack: Seq(u32_at(data, 8)),
            flags: TcpFlags::from_bits_truncate(data[13]),
            window: u16_at(data, 14),
            mss: parse_mss(options),
        };
        Ok((header, len))
    }

    /// Length of the header that [`write`](Self::write) produces.
    pub const fn header_len(&self) -> usize {
        Self::LEN + if self.mss.is_some() { Self::MSS_LEN } else { 0 }
    }

    /// Writes the header without its checksum into a buffer of [`header_len`](Self::header_len)
    /// bytes.
    #[doc(alias = "TCPH_HDRLEN_SET")]
    #[doc(alias = "TCPH_OFFSET_SET")]
    pub fn write(&self, data: &mut [u8]) {
        data[..2].copy_from_slice(&self.source.to_be_bytes());
        data[2..4].copy_from_slice(&self.destination.to_be_bytes());
        data[4..8].copy_from_slice(&self.seq.0.to_be_bytes());
        data[8..12].copy_from_slice(&self.ack.0.to_be_bytes());
        data[12] = (self.header_len() / 4) as u8 * 16;
        data[13] = self.flags.bits();
        data[14..16].copy_from_slice(&self.window.to_be_bytes());
        data[16..20].fill(0);
        if let Some(mss) = self.mss {
            let [high, low] = mss.to_be_bytes();
            data[20..24].copy_from_slice(&[2, 4, high, low]);
        }
    }
}

fn parse_mss(mut options: &[u8]) -> Option<u16> {
    loop {
        match *options {
            [2, 4, high, low, ..] => return Some(u16::from_be_bytes([high, low])),
            [1, ref rest @ ..] => options = rest,
            // The length includes the two bytes of kind and length.
            [kind, len, ..] if kind != 0 && len >= 2 => options = options.get(len.into()..)?,
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    #[test]
    fn ethernet_and_arp_round_trip() {
        let ethernet = EthernetHeader {
            destination: MacAddress([1, 2, 3, 4, 5, 6]),
            source: MacAddress([7, 8, 9, 10, 11, 12]),
            kind: EthernetHeader::ARP,
        };
        assert_eq!(EthernetHeader::parse(&ethernet.to_bytes()), Ok(ethernet));
        let arp = ArpMessage {
            operation: ArpMessage::REQUEST,
            sender_mac: ethernet.source,
            sender_ip: Ipv4Addr::new(10, 0, 0, 1),
            target_mac: MacAddress::default(),
            target_ip: Ipv4Addr::new(10, 0, 0, 2),
        };
        let bytes = arp.to_bytes();
        assert_eq!(ArpMessage::parse(&bytes), Ok(arp));
        for len in 0..bytes.len() {
            assert_eq!(ArpMessage::parse(&bytes[..len]), Err(Discard::Truncated));
        }
        let mut other = bytes;
        other[4] = 200;
        assert_eq!(ArpMessage::parse(&other), Err(Discard::Unsupported));
    }

    fn ipv4() -> Ipv4Header {
        Ipv4Header {
            header_len: 20,
            tos: 0x10,
            total_len: 60,
            id: 0x1234,
            dont_fragment: false,
            more_fragments: true,
            fragment_offset: 1480,
            ttl: 64,
            protocol: protocol::TCP,
            source: Ipv4Addr::new(172, 16, 10, 99),
            destination: Ipv4Addr::new(172, 16, 10, 12),
        }
    }

    fn with_checksum(mut bytes: Vec<u8>, len: usize) -> Vec<u8> {
        bytes[10..12].fill(0);
        let sum = checksum(&bytes[..len]);
        bytes[10..12].copy_from_slice(&sum.to_be_bytes());
        bytes
    }

    #[test]
    fn ipv4_round_trips() {
        let header = ipv4();
        let mut packet = header.to_bytes().to_vec();
        assert_eq!(
            packet[..10],
            [0x45, 0x10, 0, 60, 0x12, 0x34, 0x20, 185, 64, 6]
        );
        packet.resize(64, 0);
        assert_eq!(Ipv4Header::parse(&packet), Ok(header));
    }

    #[test]
    fn ipv4_checks_every_length() {
        let mut packet = ipv4().to_bytes().to_vec();
        packet.resize(60, 0);
        for len in 0..60 {
            assert_eq!(
                Ipv4Header::parse(&packet[..len]),
                Err(Discard::Truncated),
                "{len}"
            );
        }
        let change = |offset: usize, value: u8, len: usize| {
            let mut bad = packet.clone();
            bad[offset] = value;
            Ipv4Header::parse(&with_checksum(bad, len))
        };
        assert_eq!(change(0, 0x65, 20), Err(Discard::Unsupported));
        assert_eq!(change(0, 0x44, 20), Err(Discard::Malformed));
        assert_eq!(change(3, 19, 20), Err(Discard::Malformed));
        assert_eq!(change(3, 61, 20), Err(Discard::Truncated));
        assert_eq!(change(0, 0x46, 24).map(|h| h.header_len), Ok(24));
        packet[8] ^= 1;
        assert_eq!(Ipv4Header::parse(&packet), Err(Discard::Checksum));
    }

    fn tcp(options: &[u8]) -> Vec<u8> {
        let header = TcpHeader {
            source: 4097,
            destination: 80,
            seq: Seq(0x0102_0304),
            ack: Seq(0x0506_0708),
            flags: TcpFlags::ACK | TcpFlags::PSH,
            window: 1460,
            mss: None,
        };
        let mut data = std::vec![0; header.header_len()];
        header.write(&mut data);
        data.extend_from_slice(options);
        data[12] = (data.len() / 4) as u8 * 16;
        data
    }

    #[test]
    fn tcp_round_trips() {
        let header = TcpHeader {
            source: 1,
            destination: 2,
            seq: Seq(3),
            ack: Seq(4),
            flags: TcpFlags::SYN,
            window: 5,
            mss: Some(1460),
        };
        let mut data = std::vec![0xff; header.header_len()];
        header.write(&mut data);
        assert_eq!(data[20..], [2, 4, 5, 0xb4]);
        assert_eq!(TcpHeader::parse(&data), Ok((header, 24)));
        for len in 0..24 {
            assert_eq!(TcpHeader::parse(&data[..len]), Err(Discard::Truncated));
        }
    }

    #[test]
    fn tcp_rejects_bad_header_lengths() {
        let mut data = tcp(&[]);
        data[12] = 4 << 4;
        assert_eq!(TcpHeader::parse(&data), Err(Discard::Malformed));
        data[12] = 15 << 4;
        assert_eq!(TcpHeader::parse(&data), Err(Discard::Truncated));
    }

    #[test]
    fn tcp_options_never_run_past_the_header() {
        let mss = |options: &[u8]| TcpHeader::parse(&tcp(options)).unwrap().0.mss;
        assert_eq!(mss(&[1, 1, 3, 3, 0, 2, 4, 1, 0, 0, 0, 0]), Some(256));
        assert_eq!(mss(&[1, 3, 3, 0, 2, 4, 1, 0]), Some(256));
        assert_eq!(mss(&[0, 0, 2, 4, 1, 0, 0, 0]), None);
        assert_eq!(mss(&[1, 1, 2, 4]), None);
        assert_eq!(mss(&[5, 0, 2, 4]), None);
        assert_eq!(mss(&[5, 1, 2, 4]), None);
        assert_eq!(mss(&[5, 255, 2, 4]), None);
        assert_eq!(mss(&[1, 1, 1, 5]), None);
    }

    #[test]
    fn sequence_numbers_wrap() {
        let near_end = Seq(u32::MAX - 1);
        assert!(near_end.is_before(near_end + 5));
        assert!((near_end + 5).is_after(near_end));
        assert_eq!((near_end + 5) - near_end, 5);
        assert!((near_end + 1).is_between(near_end, near_end + 5));
        assert!(!(near_end - 1).is_between(near_end, near_end + 5));
    }
}
