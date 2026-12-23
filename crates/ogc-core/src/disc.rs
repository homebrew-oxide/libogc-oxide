// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! The common interface of storage devices.
//!
//! File system code works on any [`Disc`]. Opening a driver starts the device and
//! dropping the driver shuts it down.

bitflags::bitflags! {
    /// What a device can do and where it is connected.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Features: u32 {
        /// Sectors can be read.
        #[doc(alias = "FEATURE_MEDIUM_CANREAD")]
        const READ = 0x001;
        /// Sectors can be written.
        #[doc(alias = "FEATURE_MEDIUM_CANWRITE")]
        const WRITE = 0x002;
        /// Sits in memory card slot A.
        #[doc(alias = "FEATURE_GAMECUBE_SLOTA")]
        const SLOT_A = 0x010;
        /// Sits in memory card slot B.
        #[doc(alias = "FEATURE_GAMECUBE_SLOTB")]
        const SLOT_B = 0x020;
        /// The disc drive of the GameCube.
        #[doc(alias = "FEATURE_GAMECUBE_DVD")]
        const GAMECUBE_DVD = 0x040;
        /// Sits in serial port 2.
        #[doc(alias = "FEATURE_GAMECUBE_PORT2")]
        const PORT_2 = 0x080;
        /// The SD card slot of the Wii.
        #[doc(alias = "FEATURE_WII_SD")]
        const WII_SD = 0x100;
        /// USB storage on the Wii.
        #[doc(alias = "FEATURE_WII_USB")]
        const WII_USB = 0x200;
        /// The disc drive of the Wii.
        #[doc(alias = "FEATURE_WII_DVD")]
        const WII_DVD = 0x400;
    }
}

/// The kind of a storage device, a four letter code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceType(pub [u8; 4]);

impl DeviceType {
    /// SD card in a memory card slot or serial port 2.
    #[doc(alias = "DEVICE_TYPE_GC_SD")]
    pub const GAMECUBE_SD: Self = Self(*b"GCSD");
    /// The disc drive of the GameCube.
    #[doc(alias = "DEVICE_TYPE_GAMECUBE_DVD")]
    pub const GAMECUBE_DVD: Self = Self(*b"GDVD");
    /// The SD card slot of the Wii.
    #[doc(alias = "DEVICE_TYPE_WII_SD")]
    pub const WII_SD: Self = Self(*b"WISD");
    /// USB storage on the Wii.
    #[doc(alias = "DEVICE_TYPE_WII_USB")]
    pub const WII_USB: Self = Self(*b"WUSB");
    /// The disc drive of the Wii.
    #[doc(alias = "DEVICE_TYPE_WII_DVD")]
    pub const WII_DVD: Self = Self(*b"WDVD");
}

/// A storage device that is read and written in whole sectors.
#[doc(alias = "DISC_INTERFACE")]
#[doc(alias = "DISC_INTERFACE_STRUCT")]
pub trait Disc {
    /// Why a transfer failed.
    type Error: core::fmt::Debug;

    /// The kind of the device.
    fn device_type(&self) -> DeviceType;

    /// What the device can do.
    fn features(&self) -> Features;

    /// Bytes per sector.
    fn sector_size(&self) -> usize;

    /// Whether a medium is present and usable.
    #[doc(alias = "FN_MEDIUM_ISINSERTED")]
    fn is_inserted(&mut self) -> bool;

    /// Reads consecutive sectors.
    ///
    /// # Panics
    ///
    /// When the buffer is not a whole number of sectors.
    #[doc(alias = "FN_MEDIUM_READSECTORS")]
    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Self::Error>;

    /// Writes consecutive sectors.
    ///
    /// # Panics
    ///
    /// When the buffer is not a whole number of sectors.
    #[doc(alias = "FN_MEDIUM_WRITESECTORS")]
    fn write_sectors(&mut self, sector: u32, buffer: &[u8]) -> Result<(), Self::Error>;

    /// Clears an error state that a failed transfer left behind.
    #[doc(alias = "FN_MEDIUM_CLEARSTATUS")]
    fn clear_status(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}
