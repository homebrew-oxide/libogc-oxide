// SPDX-License-Identifier: BSD-3-Clause AND Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Sven Peter

//! SD cards.
//!
//! [`SdGecko`] is a card in an adapter for the memory card slots or serial
//! port 2. With the feature `wii`, `SdSlot` is the card slot of the console. Both
//! implement [`Disc`](ogc::disc::Disc).

#![no_std]
#![deny(unsafe_code)]

mod crc;
mod gecko;
mod registers;
#[cfg(feature = "wii")]
mod slot;
mod spi;

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub use gecko::SdGecko;
pub use registers::{Cid, Csd};
#[cfg(feature = "wii")]
pub use slot::SdSlot;
pub use spi::{Addressing, Response};

/// Bytes per sector.
#[doc(alias = "PAGE_SIZE512")]
pub const SECTOR_SIZE: usize = 512;

/// Why a card does not work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The slot is empty, or something other than an SD card is in it.
    #[doc(alias = "CARDIO_ERROR_NOCARD")]
    #[doc(alias = "CARDIO_ERROR_WRONGDEVICE")]
    NoCard,
    /// Another driver uses the slot.
    #[doc(alias = "CARDIO_ERROR_BUSY")]
    InUse,
    /// The card did not answer in time.
    #[doc(alias = "CARDIO_ERROR_IOTIMEOUT")]
    Timeout,
    /// The data was damaged on its way.
    Checksum,
    /// The card could not write the data.
    Write,
    /// The card refused a command.
    #[doc(alias = "CARDIO_ERROR_INTERNAL")]
    Refused(Response),
    /// The card reported a problem in its status.
    #[doc(alias = "CARDIO_ERROR_FATALERROR")]
    Status([u8; 2]),
    /// The card cannot address the sector.
    #[doc(alias = "CARDIO_ERROR_INVALIDPARAM")]
    OutOfRange,
    /// The service for the card slot reported an error.
    #[cfg(feature = "wii")]
    Service(ogc::ipc::Error),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::NoCard => f.write_str("there is no SD card"),
            Error::InUse => f.write_str("the card slot is in use"),
            Error::Timeout => f.write_str("the SD card did not answer"),
            Error::Checksum => f.write_str("the data was damaged on its way"),
            Error::Write => f.write_str("the SD card could not write"),
            Error::Refused(_) => f.write_str("the SD card refused a command"),
            Error::Status(_) => f.write_str("the SD card reported a problem"),
            Error::OutOfRange => f.write_str("the sector is not on the SD card"),
            #[cfg(feature = "wii")]
            Error::Service(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for Error {}

/// Address of a sector in a command.
fn sector_address(sector: u32, addressing: Addressing) -> Result<u32, Error> {
    match addressing {
        Addressing::Sector => Ok(sector),
        Addressing::Byte => sector
            .checked_mul(SECTOR_SIZE as u32)
            .ok_or(Error::OutOfRange),
    }
}

/// Lets only one driver use a slot at a time.
struct Claim(&'static AtomicBool);

impl Claim {
    fn take(taken: &'static AtomicBool) -> Result<Claim, Error> {
        if taken.swap(true, Relaxed) {
            Err(Error::InUse)
        } else {
            Ok(Claim(taken))
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.0.store(false, Relaxed);
    }
}
