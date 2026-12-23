// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! Internet checksum.

use core::net::Ipv4Addr;

/// Checksum over several pieces of data. All but the last need an even length.
#[derive(Clone, Copy, Debug, Default)]
pub struct Checksum(u32);

impl Checksum {
    pub const fn new() -> Self {
        Self(0)
    }

    pub fn data(self, data: &[u8]) -> Self {
        // The sum of a packet of 64 KiB still fits.
        let (words, rest) = data.as_chunks();
        let sum: u32 = words
            .iter()
            .map(|word| u32::from(u16::from_be_bytes(*word)))
            .sum();
        let last = rest.first().map_or(0, |byte| u32::from(*byte) << 8);
        self.sum(sum).sum(last)
    }

    /// Adds the pseudo header that TCP and UDP checksums include.
    pub fn pseudo_header(
        self,
        source: Ipv4Addr,
        destination: Ipv4Addr,
        protocol: u8,
        len: u16,
    ) -> Self {
        self.data(&source.octets())
            .data(&destination.octets())
            .sum(protocol.into())
            .sum(len.into())
    }

    const fn sum(self, value: u32) -> Self {
        let sum = self.0 + (value & 0xffff) + (value >> 16);
        let sum = (sum & 0xffff) + (sum >> 16);
        Self((sum & 0xffff) + (sum >> 16))
    }

    /// The checksum. Data that includes its own valid checksum gives 0.
    pub const fn finish(self) -> u16 {
        !(self.0 as u16)
    }
}

/// Checksum of one piece of data.
#[doc(alias = "inet_chksum")]
#[doc(alias = "inet_chksum_pbuf")]
pub fn checksum(data: &[u8]) -> u16 {
    Checksum::new().data(data).finish()
}

/// Checksum of a TCP or UDP packet with its pseudo header.
#[doc(alias = "inet_chksum_pseudo")]
pub fn transport_checksum(
    data: &[u8],
    source: Ipv4Addr,
    destination: Ipv4Addr,
    protocol: u8,
) -> u16 {
    Checksum::new()
        .pseudo_header(source, destination, protocol, data.len() as u16)
        .data(data)
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_example_of_rfc_1071() {
        let data = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(checksum(&data), !0xddf2);
    }

    #[test]
    fn data_with_its_checksum_gives_zero() {
        let mut header = [
            0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11, 0, 0, 0xc0, 0xa8, 0x00,
            0x01, 0xc0, 0xa8, 0x00, 0xc7,
        ];
        let sum = checksum(&header);
        assert_eq!(sum, 0xb861);
        header[10..12].copy_from_slice(&sum.to_be_bytes());
        assert_eq!(checksum(&header), 0);
    }

    #[test]
    fn pads_an_odd_byte_and_carries() {
        assert_eq!(checksum(&[0xff]), !0xff00);
        assert_eq!(checksum(&[0xff, 0xff, 0x00, 0x01]), !0x0001);
        assert_eq!(checksum(&[]), 0xffff);
        assert_eq!(checksum(&[0xff; 0xffff]), 0x00ff);
        assert_eq!(Checksum::new().data(&[0xff; 2]).data(&[0, 1]).finish(), !1);
    }
}
