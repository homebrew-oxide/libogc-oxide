// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2025-2026 B. Abdelali (Abdelali221)

//! The wireless driver, to look for access points.
//!
//! [`crate::network`] uses the driver as well. [`Lock`] keeps it away.

use core::time::Duration;

pub use ogc_core::wireless::{AccessPoint, Info, MAX_NAME, SECURED, Scan, Signal, element};

use crate::ipc::{self, Device, DmaBuf, Error, Mode, Result};
use crate::thread;

/// Commands of the driver.
#[doc(alias = "WDIOCTLV")]
pub mod command {
    #[doc(alias = "IOCTLV_WD_INVALID")]
    pub const INVALID: u32 = 0x1000;
    #[doc(alias = "IOCTLV_WD_GET_MODE")]
    pub const GET_MODE: u32 = 0x1001;
    #[doc(alias = "IOCTLV_WD_SET_LINKSTATE")]
    pub const SET_LINK_STATE: u32 = 0x1002;
    #[doc(alias = "IOCTLV_WD_GET_LINKSTATE")]
    pub const GET_LINK_STATE: u32 = 0x1003;
    #[doc(alias = "IOCTLV_WD_SET_CONFIG")]
    pub const SET_CONFIG: u32 = 0x1004;
    #[doc(alias = "IOCTLV_WD_GET_CONFIG")]
    pub const GET_CONFIG: u32 = 0x1005;
    #[doc(alias = "IOCTLV_WD_CHANGE_BEACON")]
    pub const CHANGE_BEACON: u32 = 0x1006;
    #[doc(alias = "IOCTLV_WD_DISASSOC")]
    pub const DISASSOCIATE: u32 = 0x1007;
    #[doc(alias = "IOCTLV_WD_MP_SEND_FRAME")]
    pub const MP_SEND_FRAME: u32 = 0x1008;
    #[doc(alias = "IOCTLV_WD_SEND_FRAME")]
    pub const SEND_FRAME: u32 = 0x1009;
    #[doc(alias = "IOCTLV_WD_SCAN")]
    pub const SCAN: u32 = 0x100a;
    #[doc(alias = "IOCTLV_WD_MEASURE_CHANNEL")]
    pub const MEASURE_CHANNEL: u32 = 0x100b;
    #[doc(alias = "IOCTLV_WD_CALL_WL")]
    pub const CALL_WL: u32 = 0x100c;
    #[doc(alias = "IOCTLV_WD_GET_LASTERROR")]
    pub const GET_LAST_ERROR: u32 = 0x100d;
    #[doc(alias = "IOCTLV_WD_GET_INFO")]
    pub const GET_INFO: u32 = 0x100e;
    #[doc(alias = "IOCTLV_WD_CHANGE_GAMEINFO")]
    pub const CHANGE_GAME_INFO: u32 = 0x100f;
    #[doc(alias = "IOCTLV_WD_CHANGE_VTSF")]
    pub const CHANGE_VTSF: u32 = 0x1010;
    #[doc(alias = "IOCTLV_WD_RECV_FRAME")]
    pub const RECEIVE_FRAME: u32 = 0x8000;
    #[doc(alias = "IOCTLV_WD_RECV_NOTIFICATION")]
    pub const RECEIVE_NOTIFICATION: u32 = 0x8001;
}

/// What the driver is used for.
#[doc(alias = "MODES")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Usage {
    #[doc(alias = "Unintialized")]
    None = 0,
    /// Talks to handheld consoles.
    #[doc(alias = "DSCommunications")]
    Handhelds = 1,
    #[doc(alias = "NA0")]
    Unknown2 = 2,
    /// Looks for access points.
    #[doc(alias = "AOSSAPScan")]
    Scan = 3,
    #[doc(alias = "NA1")]
    Unknown4 = 4,
    #[doc(alias = "NA2")]
    Unknown5 = 5,
    #[doc(alias = "NA3")]
    Unknown6 = 6,
}

/// Keeps other users away from the driver.
#[must_use = "the driver is unlocked when this is dropped"]
#[derive(Debug)]
pub struct Lock {
    id: [u8; 4],
}

fn manager() -> Result<Device> {
    ipc::open("/dev/net/ncd/manage", Mode::None)
}

impl Lock {
    /// Locks the driver.
    #[doc(alias = "NCD_LockWirelessDriver")]
    pub fn take() -> Result<Lock> {
        let mut answer = [0; 0x20];
        // SAFETY: the command only accesses its buffer.
        #[allow(unsafe_code)]
        unsafe {
            manager()?.ioctlv(1, &[], &mut [&mut answer])?
        };
        Ok(Lock {
            id: core::array::from_fn(|i| answer[i]),
        })
    }

    #[doc(alias = "NCD_UnlockWirelessDriver")]
    fn release(&self) -> Result<u32> {
        let mut message = [0; 0x20];
        message[..4].copy_from_slice(&self.id);
        let mut answer = self.id;
        // SAFETY: the command only accesses its buffers.
        #[allow(unsafe_code)]
        unsafe {
            manager()?.ioctlv(2, &[&message], &mut [&mut answer])
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

/// Connection to the driver.
#[derive(Debug)]
pub struct Wireless(Device);

impl Wireless {
    /// Connects to the driver. Dropping the result disconnects.
    #[doc(alias = "WD_Init")]
    #[doc(alias = "WD_Deinit")]
    pub fn open(usage: Usage) -> Result<Wireless> {
        ipc::open_with("/dev/net/wd/command", 0x1_0000 | usage as u32)
            .wait()
            .map(Wireless)
    }

    /// Reads the state of the driver.
    pub fn info(&self) -> Result<Info> {
        let mut info = [0; Info::SIZE];
        // SAFETY: the command only accesses its buffer.
        #[allow(unsafe_code)]
        unsafe {
            self.0.ioctlv(command::GET_INFO, &[], &mut [&mut info])?
        };
        Ok(Info::parse(&info))
    }

    /// Looks for access points and returns up to `len` bytes of what the driver
    /// found. Each access point can be decoded with [`AccessPoint::parse`].
    #[doc(alias = "WD_Scan")]
    pub fn scan(&self, scan: &Scan<'_>, len: u16) -> Result<DmaBuf> {
        let message = scan.encode().ok_or(Error::INVALID)?;
        let mut found = ipc::buffer(len.into());
        // SAFETY: the command only accesses its buffers.
        #[allow(unsafe_code)]
        unsafe {
            self.0
                .ioctlv(command::SCAN, &[&message], &mut [&mut found])?
        };
        thread::sleep(Duration::from_millis(100));
        Ok(found)
    }
}

/// Reads the state of the driver while no one else uses it.
#[doc(alias = "WD_GetInfo")]
pub fn info() -> Result<Info> {
    let _lock = Lock::take()?;
    Wireless::open(Usage::Scan)?.info()
}

/// Same as [`Wireless::scan`] while no one else uses the driver.
#[doc(alias = "WD_ScanOnce")]
pub fn scan(scan: &Scan<'_>, len: u16) -> Result<DmaBuf> {
    let _lock = Lock::take()?;
    Wireless::open(Usage::Scan)?.scan(scan, len)
}
