// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Address types and parsing.

use core::fmt;
use core::net::Ipv4Addr;

/// Hardware address of an Ethernet interface.
#[doc(alias = "eth_addr")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MacAddress(pub [u8; 6]);

impl MacAddress {
    pub const BROADCAST: Self = Self([0xff; 6]);

    /// Address that a multicast group maps to.
    pub const fn multicast(group: Ipv4Addr) -> Self {
        let [_, b, c, d] = group.octets();
        Self([0x01, 0x00, 0x5e, b & 0x7f, c, d])
    }
}

impl fmt::Display for MacAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0;
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

/// Whether two addresses are in the same network.
#[doc(alias = "ip_addr_netcmp")]
pub const fn same_network(a: Ipv4Addr, b: Ipv4Addr, mask: Ipv4Addr) -> bool {
    a.to_bits() & mask.to_bits() == b.to_bits() & mask.to_bits()
}

/// Parses an address in any of the classic notations: one to four parts, each
/// decimal, octal with a leading `0`, or hexadecimal with a leading `0x`. The
/// last part fills the remaining bytes. Text after white space is ignored.
#[doc(alias = "inet_addr")]
#[doc(alias = "inet_aton")]
pub fn parse_ipv4(text: &str) -> Option<Ipv4Addr> {
    let text = text
        .split(|c: char| c.is_ascii_whitespace() || c == '\x0b')
        .next()?;
    let mut parts = [0u32; 4];
    let mut count = 0;
    for part in text.split('.') {
        *parts.get_mut(count)? = parse_part(part)?;
        count += 1;
    }
    let last = parts[count - 1];
    let mut value = 0u32;
    for (i, part) in parts[..count - 1].iter().enumerate() {
        value |= u32::from(u8::try_from(*part).ok()?) << (24 - 8 * i);
    }
    let room = u32::MAX >> (8 * (count - 1));
    (last <= room).then(|| Ipv4Addr::from_bits(value | last))
}

fn parse_part(part: &str) -> Option<u32> {
    let (digits, radix) = match part.as_bytes() {
        [b'0', b'x' | b'X', ..] => (&part[2..], 16),
        [b'0', _, ..] => (&part[1..], 8),
        _ => (part, 10),
    };
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::ToString;

    #[test]
    fn parses_classic_notations() {
        let ip = Ipv4Addr::new;
        for (text, expected) in [
            ("192.168.1.10", ip(192, 168, 1, 10)),
            ("0xc0.0250.1.0xA", ip(192, 168, 1, 10)),
            ("10.1", ip(10, 0, 0, 1)),
            ("10.1.258", ip(10, 1, 1, 2)),
            ("2130706433", ip(127, 0, 0, 1)),
            ("0", ip(0, 0, 0, 0)),
            ("255.255.255.255", ip(255, 255, 255, 255)),
            ("1.2.3.4 rest", ip(1, 2, 3, 4)),
        ] {
            assert_eq!(parse_ipv4(text), Some(expected), "{text}");
        }
    }

    #[test]
    fn rejects_bad_addresses() {
        for text in [
            "",
            " ",
            ".",
            "1.",
            "1..2",
            "1.2.3.4.5",
            "256.1.1.1",
            "1.2.3.256",
            "1.2.65536",
            "1.16777216",
            "4294967296",
            "0x",
            "08",
            "a.b.c.d",
            "+1.2.3.4",
            "1.2.3.4x",
            "0xg",
        ] {
            assert_eq!(parse_ipv4(text), None, "{text}");
        }
    }

    #[test]
    fn maps_multicast_groups() {
        let mac = MacAddress::multicast(Ipv4Addr::new(224, 129, 2, 3));
        assert_eq!(mac.to_string(), "01:00:5e:01:02:03");
    }
}
