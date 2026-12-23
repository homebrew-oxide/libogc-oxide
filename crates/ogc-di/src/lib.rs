// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Team Twiizers (Erant, marcan), rodries, emukidid

//! The disc drive of the Wii.
//!
//! `DiscDrive` reads sectors of DVDs, for file systems. `Drive` has all commands,
//! also the ones for partitions of games. Both need the feature `wii` and a
//! program that runs with access to the hardware, which the loader decides.

#![no_std]
#![deny(unsafe_code)]

#[cfg(feature = "wii")]
mod drive;
mod message;

#[cfg(feature = "wii")]
pub use drive::{DiscDrive, Drive, Error, State};
pub use message::{DriveId, command};

/// Bytes per sector.
pub const SECTOR_SIZE: usize = 2048;
