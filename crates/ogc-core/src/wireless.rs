// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2025-2026 B. Abdelali (Abdelali221)
// SPDX-FileCopyrightText: Copyright (C) 2008 Dolphin Emulator Project

//! Messages of the wireless driver of the Wii.

/// Most bytes in the name of a network.
#[doc(alias = "SSID_LENGTH")]
pub const MAX_NAME: usize = 32;

const SCAN_SIZE: usize = 0x4e;
const ACCESS_POINT_SIZE: usize = 62;

/// Bit in [`AccessPoint::capabilities`] of networks with encryption.
#[doc(alias = "CAPAB_SECURED_FLAG")]
pub const SECURED: u16 = 0x10;

/// Numbers of the elements that access points send.
pub mod element {
    #[doc(alias = "IEID_SSID")]
    pub const NAME: u8 = 0x00;
    #[doc(alias = "IEID_SECURITY")]
    pub const SECURITY: u8 = 0x30;
    #[doc(alias = "IEID_VENDORSPECIFIC")]
    pub const VENDOR: u8 = 0xdd;
}

/// Strength of a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Signal {
    #[doc(alias = "WD_SIGNAL_WEAK")]
    Weak = 0,
    #[doc(alias = "WD_SIGNAL_FAIR")]
    Fair = 1,
    #[doc(alias = "WD_SIGNAL_NORMAL")]
    Normal = 2,
    #[doc(alias = "WD_SIGNAL_STRONG")]
    Strong = 3,
}

/// State of the driver.
#[doc(alias = "WDInfo")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub mac: [u8; 6],
    /// Channels that can be used, one bit each.
    pub channels: u16,
    /// Channels that can be used with handheld consoles, one bit each.
    pub handheld_channels: u16,
    pub country: [u8; 4],
    pub channel: u8,
    pub is_initialized: bool,
    /// Text with a zero at the end.
    pub version: [u8; 80],
}

impl Info {
    pub const SIZE: usize = 144;

    pub fn parse(data: &[u8; Self::SIZE]) -> Self {
        let half = |at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
        Self {
            mac: core::array::from_fn(|i| data[i]),
            channels: half(6),
            handheld_channels: half(8),
            country: core::array::from_fn(|i| data[10 + i]),
            channel: data[14],
            is_initialized: data[15] != 0,
            version: core::array::from_fn(|i| data[16 + i]),
        }
    }
}

/// What a scan looks for.
#[doc(alias = "ScanParameters")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scan<'a> {
    /// Channels to scan, one bit each.
    pub channels: u16,
    /// Milliseconds per channel.
    pub channel_time: u16,
    /// Address of the access point, or all ones for any.
    #[doc(alias = "BSSID_LENGTH")]
    pub address: [u8; 6],
    /// Kind of scan. Zero is the usual one.
    pub kind: u16,
    /// Name of the network of up to [`MAX_NAME`] bytes, or empty for any.
    pub name: &'a [u8],
}

impl Default for Scan<'_> {
    #[doc(alias = "WD_SetDefaultScanParameters")]
    fn default() -> Self {
        Self {
            channels: 0xfffe,
            channel_time: 100,
            address: [0xff; 6],
            kind: 0,
            name: &[],
        }
    }
}

impl Scan<'_> {
    pub const SIZE: usize = SCAN_SIZE;

    /// Encodes the message. Returns `None` when the name is too long.
    ///
    /// The driver has a mask for the name behind it, which stays zero.
    pub fn encode(&self) -> Option<[u8; SCAN_SIZE]> {
        if self.name.len() > MAX_NAME {
            return None;
        }
        let mut out = [0; SCAN_SIZE];
        out[..2].copy_from_slice(&self.channels.to_be_bytes());
        out[2..4].copy_from_slice(&self.channel_time.to_be_bytes());
        out[4..10].copy_from_slice(&self.address);
        out[10..12].copy_from_slice(&self.kind.to_be_bytes());
        out[12..14].copy_from_slice(&(self.name.len() as u16).to_be_bytes());
        out[14..][..self.name.len()].copy_from_slice(self.name);
        Some(out)
    }
}

/// Description of an access point.
#[doc(alias = "BSSDescriptor")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessPoint<'a> {
    /// Length as the driver states it.
    pub len: u16,
    /// Strength of the signal. See [`signal`](Self::signal).
    pub rssi: u16,
    pub address: [u8; 6],
    pub name: &'a [u8],
    /// Bits such as [`SECURED`].
    pub capabilities: u16,
    pub basic_rates: u16,
    pub supported_rates: u16,
    pub beacon_period: u16,
    pub dtim_period: u16,
    pub channel: u16,
    pub contention_free_period: u16,
    pub contention_free_max_duration: u16,
    elements: &'a [u8],
}

impl<'a> AccessPoint<'a> {
    /// Size without the elements.
    pub const SIZE: usize = ACCESS_POINT_SIZE;

    /// Decodes the description at the start of `data`. Elements that do not fit are
    /// left out.
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        let (head, rest) = data.split_first_chunk::<ACCESS_POINT_SIZE>()?;
        let half = |at: usize| u16::from_be_bytes([head[at], head[at + 1]]);
        let elements = usize::from(half(60)).min(rest.len());
        Some(Self {
            len: half(0),
            rssi: half(2),
            address: core::array::from_fn(|i| head[4 + i]),
            name: &data[12..][..usize::from(half(10)).min(MAX_NAME)],
            capabilities: half(44),
            basic_rates: half(46),
            supported_rates: half(48),
            beacon_period: half(50),
            dtim_period: half(52),
            channel: half(54),
            contention_free_period: half(56),
            contention_free_max_duration: half(58),
            elements: &rest[..elements],
        })
    }

    /// Strength of the signal in steps.
    #[doc(alias = "WD_GetRadioLevel")]
    pub fn signal(&self) -> Signal {
        match self.rssi {
            0xc4.. => Signal::Strong,
            0xb5.. => Signal::Normal,
            0xab.. => Signal::Fair,
            _ => Signal::Weak,
        }
    }

    /// Numbers and contents of the elements. An empty element ends the list.
    #[doc(alias = "WD_GetNumberOfIEs")]
    #[doc(alias = "IE_hdr")]
    pub fn elements(&self) -> impl Iterator<Item = (u8, &'a [u8])> + use<'a> {
        let mut rest = self.elements;
        core::iter::from_fn(move || {
            let [id, len @ (1..), tail @ ..] = rest else {
                return None;
            };
            let (content, after) = tail.split_at_checked(usize::from(*len))?;
            rest = after;
            Some((*id, content))
        })
    }

    /// Contents of the first element with this number.
    #[doc(alias = "WD_GetIE")]
    #[doc(alias = "WD_GetIELength")]
    pub fn element(&self, id: u8) -> Option<&'a [u8]> {
        self.elements()
            .find_map(|(other, content)| (other == id).then_some(content))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    #[test]
    fn scans_have_a_name() {
        let scan = Scan {
            name: b"a network with 24 bytes!",
            ..Scan::default()
        };
        let bytes = scan.encode().unwrap();
        let head = [
            0xff, 0xfe, 0, 100, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 24,
        ];
        assert_eq!(bytes[..14], head);
        assert_eq!(bytes[14..38], *scan.name);
        assert_eq!(bytes[38..], [0; 40]);
        let long = Scan {
            name: &[0; 33],
            ..Scan::default()
        };
        assert_eq!(long.encode(), None);
    }

    #[test]
    fn access_points_list_their_elements() {
        let mut data: Vec<u8> = Vec::new();
        for half in [50, 0xb5] {
            data.extend(u16::to_be_bytes(half));
        }
        data.extend([1, 2, 3, 4, 5, 6, 0, 3]);
        data.extend(b"abc");
        data.extend([0; 29]);
        for half in [0x11, 2, 3, 100, 1, 11, 4, 5, 12] {
            data.extend(u16::to_be_bytes(half));
        }
        data.extend([0, 3, b'a', b'b', b'c', 0x30, 2, 7, 8, 9, 0, 0xdd]);
        let point = AccessPoint::parse(&data).unwrap();
        assert_eq!(point.name, b"abc");
        assert_eq!(point.address, [1, 2, 3, 4, 5, 6]);
        assert_eq!(point.signal(), Signal::Normal);
        assert_ne!(point.capabilities & SECURED, 0);
        assert_eq!((point.channel, point.beacon_period), (11, 100));
        assert_eq!(point.elements().count(), 2);
        assert_eq!(point.element(element::SECURITY), Some(&[7, 8][..]));
        assert_eq!(point.element(element::NAME), Some(&b"abc"[..]));
        assert_eq!(point.element(9), None);
        // The last element is cut off.
        let short = AccessPoint::parse(&data[..68]).unwrap();
        assert_eq!(short.elements().count(), 1);
        assert_eq!(AccessPoint::parse(&data[..61]), None);
    }

    #[test]
    fn info_has_the_version() {
        let mut data = [0; Info::SIZE];
        data[..16].copy_from_slice(&[1, 2, 3, 4, 5, 6, 0xf, 0xfe, 0, 2, 0, 0, b'E', b'U', 6, 1]);
        data[16..20].copy_from_slice(b"1.0\0");
        let info = Info::parse(&data);
        assert_eq!((info.channels, info.handheld_channels), (0xffe, 2));
        assert_eq!((info.channel, info.is_initialized), (6, true));
        assert_eq!(info.version[..4], *b"1.0\0");
    }
}
