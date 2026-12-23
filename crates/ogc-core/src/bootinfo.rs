// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Hector Martin (marcan)

//! Files that tell the Wii menu and other titles how they were started.

use alloc::vec;
use alloc::vec::Vec;

/// Title of the Wii menu.
pub const SYSTEM_MENU: u64 = 0x1_0000_0002;

/// Size of the area for arguments.
const ARGS_SIZE: usize = 0x1000;

fn checksum(bytes: &[u8]) -> u32 {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .skip(1)
        .fold(0, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w)))
}

fn is_valid(bytes: &[u8]) -> bool {
    bytes[..4] == checksum(bytes).to_be_bytes()
}

fn seal(bytes: &mut [u8]) {
    let sum = checksum(bytes);
    bytes[..4].copy_from_slice(&sum.to_be_bytes());
}

/// Page that the menu shows when a program returns to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ReturnTo {
    #[doc(alias = "RETURN_TO_MENU")]
    Menu = 0,
    #[doc(alias = "RETURN_TO_SETTINGS")]
    Settings = 1,
    /// The arguments in the [`BootInfo`] name the page.
    #[doc(alias = "RETURN_TO_ARGS")]
    Args = 2,
}

/// What the console did last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StateKind {
    #[doc(alias = "TYPE_RETURN")]
    Return = 3,
    #[doc(alias = "TYPE_NANDBOOT")]
    NandBoot = 4,
    #[doc(alias = "TYPE_SHUTDOWNSYSTEM")]
    ShutDown = 5,
}

/// Contents of the file `state.dat` of the menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateFlags([u8; Self::SIZE]);

impl StateFlags {
    /// Size of the file.
    pub const SIZE: usize = 32;

    /// Checks the contents of the file. `None` means that they are damaged.
    pub fn parse(bytes: &[u8]) -> Option<StateFlags> {
        let flags = StateFlags(bytes.try_into().ok()?);
        is_valid(bytes).then_some(flags)
    }

    /// Makes the menu show a page.
    pub fn set_return(&mut self, to: ReturnTo) {
        self.0[5] = StateKind::Return as u8;
        self.0[7] = to as u8;
        seal(&mut self.0);
    }

    /// Contents for the file.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// The arguments do not fit in the boot information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArgsTooLong;

/// Contents of the file `NANDBOOTINFO`, which describes how a title starts.
#[doc(alias = "NANDBootInfo")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootInfo(Vec<u8>);

impl BootInfo {
    /// Size of the file.
    pub const SIZE: usize = 32 + ARGS_SIZE;

    /// Information for the start of `title` by the title `launcher`.
    pub fn new(title: u64, launcher: u64) -> BootInfo {
        let mut bytes = vec![0; Self::SIZE];
        bytes[10] = 0x81;
        bytes[11] = if title == SYSTEM_MENU { 4 } else { 2 };
        bytes[24..32].copy_from_slice(&launcher.to_be_bytes());
        seal(&mut bytes);
        BootInfo(bytes)
    }

    /// Checks the contents of the file. `None` means that they are damaged.
    pub fn parse(bytes: &[u8]) -> Option<BootInfo> {
        (bytes.len() == Self::SIZE && is_valid(bytes)).then(|| BootInfo(bytes.to_vec()))
    }

    /// Number that tells the started title what to do.
    pub fn set_launch_code(&mut self, code: u32) {
        self.0[12..16].copy_from_slice(&code.to_be_bytes());
        seal(&mut self.0);
    }

    /// Stores the arguments, the first of which is the name of the title.
    #[doc(alias = "__WII_SetArgs")]
    pub fn set_args(&mut self, args: &[&str]) -> Result<(), ArgsTooLong> {
        let text: usize = args.iter().map(|arg| arg.len() + 1).sum();
        let total = text.next_multiple_of(4) + 4 * args.len() + 8;
        if total > ARGS_SIZE {
            return Err(ArgsTooLong);
        }
        // Offsets count from the start of the arguments, plus their size.
        let offset = |at: usize| ((ARGS_SIZE + at) as u32).to_be_bytes();
        self.0[4..8].copy_from_slice(&offset(ARGS_SIZE - total));
        let area = &mut self.0[32..];
        area.fill(0);
        let mut at = ARGS_SIZE - text;
        let (table, _) = area[ARGS_SIZE - total..].split_at_mut(4 * args.len() + 4);
        table[..4].copy_from_slice(&(args.len() as u32).to_be_bytes());
        for (entry, arg) in table[4..].as_chunks_mut::<4>().0.iter_mut().zip(args) {
            entry.copy_from_slice(&offset(at));
            at += arg.len() + 1;
        }
        let mut rest = &mut area[ARGS_SIZE - text..];
        for arg in args {
            rest[..arg.len()].copy_from_slice(arg.as_bytes());
            rest = &mut rest[arg.len() + 1..];
        }
        seal(&mut self.0);
        Ok(())
    }

    /// Contents for the file.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_flags_carry_a_checksum() {
        let mut flags = StateFlags::default();
        flags.set_return(ReturnTo::Settings);
        assert_eq!(flags.as_bytes()[..8], [0, 3, 0, 1, 0, 3, 0, 1]);
        assert_eq!(StateFlags::parse(flags.as_bytes()), Some(flags.clone()));
        let mut damaged = flags.0;
        damaged[20] ^= 1;
        assert_eq!(StateFlags::parse(&damaged), None);
        assert_eq!(StateFlags::parse(&[0; 31]), None);
    }

    #[test]
    fn arguments_fill_the_end_of_the_area() {
        let mut info = BootInfo::new(SYSTEM_MENU, 0x1_0001_4841_5858);
        assert_eq!(info.0[10..12], [0x81, 4]);
        info.set_launch_code(1);
        info.set_args(&["ab", "cde"]).unwrap();
        // Text takes 7 bytes, so the table starts 8 + 8 + 8 bytes before the end.
        assert_eq!(info.0[4..8], [0, 0, 0x1f, 0xe8]);
        let end = &info.0[BootInfo::SIZE - 24..];
        assert_eq!(end[..4], [0, 0, 0, 2]);
        assert_eq!(end[4..8], [0, 0, 0x1f, 0xf9]);
        assert_eq!(end[8..12], [0, 0, 0x1f, 0xfc]);
        assert_eq!(&end[12..], b"\0\0\0\0\0ab\0cde\0");
        assert_eq!(BootInfo::parse(info.as_bytes()), Some(info.clone()));
        assert_eq!(BootInfo::new(5, 0).0[11], 2);
        let long = "x".repeat(ARGS_SIZE - 12);
        assert_eq!(info.set_args(&[&long]), Err(ArgsTooLong));
        assert_eq!(info.set_args(&[&long[1..]]), Ok(()));
    }
}
