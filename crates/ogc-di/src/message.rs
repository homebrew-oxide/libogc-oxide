// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Team Twiizers (Erant, marcan)

//! Messages for the drive service.

/// Numbers of the commands.
pub mod command {
    #[doc(alias = "DVD_IDENTIFY")]
    pub const IDENTIFY: u8 = 0x12;
    #[doc(alias = "DVD_READ_DISCID")]
    pub const READ_DISC_ID: u8 = 0x70;
    #[doc(alias = "DVD_LOW_READ")]
    pub const READ_PARTITION: u8 = 0x71;
    #[doc(alias = "DVD_WAITFORCOVERCLOSE")]
    pub const WAIT_FOR_COVER_CLOSE: u8 = 0x79;
    #[doc(alias = "DVD_READ_PHYSICAL")]
    pub const READ_PHYSICAL: u8 = 0x80;
    #[doc(alias = "DVD_READ_COPYRIGHT")]
    pub const READ_COPYRIGHT: u8 = 0x81;
    #[doc(alias = "DVD_READ_DISCKEY")]
    pub const READ_DISC_KEY: u8 = 0x82;
    #[doc(alias = "DVD_GETCOVER")]
    pub const GET_COVER: u8 = 0x88;
    #[doc(alias = "DVD_RESET")]
    pub const RESET: u8 = 0x8a;
    #[doc(alias = "DVD_OPEN_PARTITION")]
    pub const OPEN_PARTITION: u8 = 0x8b;
    #[doc(alias = "DVD_CLOSE_PARTITION")]
    pub const CLOSE_PARTITION: u8 = 0x8c;
    #[doc(alias = "DVD_READ_UNENCRYPTED")]
    pub const READ_UNENCRYPTED: u8 = 0x8d;
    #[doc(alias = "DVD_REPORTKEY")]
    pub const REPORT_KEY: u8 = 0xa4;
    #[doc(alias = "DVD_READ")]
    pub const READ: u8 = 0xd0;
    #[doc(alias = "DVD_READ_CONFIG")]
    pub const READ_CONFIG: u8 = 0xd1;
    #[doc(alias = "DVD_READ_BCA")]
    pub const READ_BCA: u8 = 0xda;
    #[doc(alias = "DVD_GET_ERROR")]
    pub const GET_ERROR: u8 = 0xe0;
    #[doc(alias = "DVD_SET_MOTOR")]
    pub const SET_MOTOR: u8 = 0xe3;
}

/// Version of a drive.
#[doc(alias = "DI_DriveID")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriveId {
    pub revision: u16,
    pub device: u16,
    /// Release date as a binary coded decimal, such as `0x2008_0714`.
    pub release_date: u32,
}

impl DriveId {
    pub fn parse(data: &[u8; 8]) -> Self {
        let [a, b, c, d, date @ ..] = *data;
        Self {
            revision: u16::from_be_bytes([a, b]),
            device: u16::from_be_bytes([c, d]),
            release_date: u32::from_be_bytes(date),
        }
    }

    /// Whether the drive can read DVDs. Newer drives refuse them.
    #[doc(alias = "DI_CheckDVDSupport")]
    pub fn reads_dvds(&self) -> bool {
        self.release_date <= 0x2008_0714
    }
}

/// Size of a message for the service.
#[cfg(any(feature = "wii", test))]
pub(crate) const MESSAGE_SIZE: usize = 32;

/// Encodes a command with up to seven arguments.
#[cfg(any(feature = "wii", test))]
pub(crate) fn encode(command: u8, arguments: &[u32]) -> [u8; MESSAGE_SIZE] {
    let words = core::iter::once(u32::from(command) << 24).chain(arguments.iter().copied());
    let mut message = [0; MESSAGE_SIZE];
    for (bytes, word) in message.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *bytes = word.to_be_bytes();
    }
    message
}

/// Sectors in the cache.
#[cfg(any(feature = "wii", test))]
pub(crate) const CACHE_SECTORS: usize = 26;

/// Position of some sectors in a cache that starts at `first`.
#[cfg(any(feature = "wii", test))]
pub(crate) fn position_in_cache(first: Option<u32>, sector: u32, count: usize) -> Option<usize> {
    let position = sector.checked_sub(first?)? as usize;
    (position + count <= CACHE_SECTORS).then_some(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_start_with_their_number() {
        let message = encode(command::READ, &[0, 0, 5, 0x1_0000]);
        let mut expected = [0; 32];
        expected[0] = 0xd0;
        expected[15] = 5;
        expected[17] = 1;
        assert_eq!(message, expected);
    }

    #[test]
    fn old_drives_read_dvds() {
        let id = DriveId::parse(&[0, 2, 0, 4, 0x20, 0x08, 0x07, 0x14]);
        assert_eq!((id.revision, id.device), (2, 4));
        assert!(id.reads_dvds());
        let id = DriveId::parse(&[0, 2, 0, 4, 0x20, 0x08, 0x07, 0x15]);
        assert!(!id.reads_dvds());
    }

    #[test]
    fn cache_knows_its_sectors() {
        assert_eq!(position_in_cache(None, 0, 1), None);
        assert_eq!(position_in_cache(Some(100), 100, 26), Some(0));
        assert_eq!(position_in_cache(Some(100), 125, 1), Some(25));
        assert_eq!(position_in_cache(Some(100), 125, 2), None);
        assert_eq!(position_in_cache(Some(100), 99, 1), None);
    }
}
