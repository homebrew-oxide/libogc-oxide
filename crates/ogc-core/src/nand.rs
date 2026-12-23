// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! Structures of the file system in the flash memory of the Wii.

use alloc::string::String;
use alloc::vec::Vec;

use crate::ipc::MAX_PATH;

/// Size of a name in a directory list, including the zero at its end.
pub const NAME_SIZE: usize = 13;

/// What a class of users may do with a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Permission {
    #[default]
    None = 0,
    Read = 1,
    Write = 2,
    ReadWrite = 3,
}

impl Permission {
    fn from_bits(bits: u8) -> Permission {
        match bits & 3 {
            0 => Permission::None,
            1 => Permission::Read,
            2 => Permission::Write,
            _ => Permission::ReadWrite,
        }
    }
}

/// Owner and permissions of a file or directory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attributes {
    /// Number of the owner, which each title has.
    pub owner_id: u32,
    /// Maker of the title.
    pub group_id: u16,
    pub owner: Permission,
    pub group: Permission,
    pub other: Permission,
    pub flags: u8,
}

impl Attributes {
    /// Size of the encoded structure.
    pub const SIZE: usize = 76;

    /// Encodes the attributes for a path without a zero byte that is shorter
    /// than [`MAX_PATH`].
    pub fn encode(&self, path: &str) -> [u8; Self::SIZE] {
        let mut out = [0; Self::SIZE];
        out[..4].copy_from_slice(&self.owner_id.to_be_bytes());
        out[4..6].copy_from_slice(&self.group_id.to_be_bytes());
        out[6..6 + path.len()].copy_from_slice(path.as_bytes());
        let permissions = [self.owner as u8, self.group as u8, self.other as u8];
        out[6 + MAX_PATH..][..3].copy_from_slice(&permissions);
        out[73] = self.flags;
        out
    }

    /// Decodes the answer of the service.
    pub fn decode(bytes: &[u8; Self::SIZE]) -> Attributes {
        Attributes {
            owner_id: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            group_id: u16::from_be_bytes([bytes[4], bytes[5]]),
            owner: Permission::from_bits(bytes[70]),
            group: Permission::from_bits(bytes[71]),
            other: Permission::from_bits(bytes[72]),
            flags: bytes[73],
        }
    }
}

/// Use of the whole flash memory, in clusters of 16 KB and in files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Size of a cluster in bytes.
    pub cluster_size: u32,
    pub free_clusters: u32,
    pub used_clusters: u32,
    pub bad_clusters: u32,
    pub reserved_clusters: u32,
    pub free_files: u32,
    pub used_files: u32,
}

impl Stats {
    /// Size of the encoded structure.
    pub const SIZE: usize = 28;

    /// Decodes the answer of the service.
    pub fn decode(bytes: &[u8; Self::SIZE]) -> Stats {
        let word = |i: usize| {
            u32::from_be_bytes([
                bytes[4 * i],
                bytes[4 * i + 1],
                bytes[4 * i + 2],
                bytes[4 * i + 3],
            ])
        };
        Stats {
            cluster_size: word(0),
            free_clusters: word(1),
            used_clusters: word(2),
            bad_clusters: word(3),
            reserved_clusters: word(4),
            free_files: word(5),
            used_files: word(6),
        }
    }
}

/// Splits a directory list, in which a zero byte ends each name.
pub fn split_names(list: &[u8], count: usize) -> Vec<String> {
    list.split(|&c| c == 0)
        .take(count)
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_round_trip() {
        let attributes = Attributes {
            owner_id: 0x1000,
            group_id: 0x3031,
            owner: Permission::ReadWrite,
            group: Permission::Read,
            other: Permission::None,
            flags: 4,
        };
        let bytes = attributes.encode("/tmp/a");
        assert_eq!(bytes[..6], [0, 0, 0x10, 0, 0x30, 0x31]);
        assert_eq!(bytes[6..13], *b"/tmp/a\0");
        assert_eq!(bytes[70..], [3, 1, 0, 4, 0, 0]);
        assert_eq!(Attributes::decode(&bytes), attributes);
    }

    #[test]
    fn answers_are_decoded() {
        let mut bytes = [0; Stats::SIZE];
        bytes[2] = 0x40;
        bytes[27] = 9;
        let stats = Stats::decode(&bytes);
        assert_eq!((stats.cluster_size, stats.used_files), (0x4000, 9));
        assert_eq!(split_names(b"title\0tmp\0\0\0", 2), ["title", "tmp"]);
        assert_eq!(split_names(b"", 0), [""; 0]);
    }
}
