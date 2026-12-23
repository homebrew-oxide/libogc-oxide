// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! Version of the system program on the I/O processor.

use core::time::Duration;

use ogc_hw::lowmem::IOS_VERSION;

use crate::ipc::{self, Error, Result};
use crate::{es, stm, time};

/// Error codes of this module.
pub mod error {
    use super::Error;

    #[doc(alias = "IOS_EINVAL")]
    pub const INVALID: Error = Error(-0x3004);
    #[doc(alias = "IOS_EBADVERSION")]
    pub const BAD_VERSION: Error = Error(-0x3100);
    #[doc(alias = "IOS_ETOOMANYVIEWS")]
    pub const TOO_MANY_VIEWS: Error = Error(-0x3101);
    /// The console started another version than the one that was asked for.
    #[doc(alias = "IOS_EMISMATCH")]
    pub const MISMATCH: Error = Error(-0x3102);
}

/// Versions that programs can use.
#[doc(alias = "IOS_MIN_VERSION")]
#[doc(alias = "IOS_MAX_VERSION")]
const VERSIONS: core::ops::RangeInclusive<u32> = 28..=61;
/// Version with USB 2.0, which programs prefer.
const BEST: u32 = 58;

/// Title of a version.
fn title(version: u32) -> u64 {
    1 << 32 | u64::from(version)
}

/// Connects to the system at the start of the program.
#[cfg(target_arch = "powerpc")]
pub(crate) fn init() {
    ipc::init();
    // The program that ran before may have left files open.
    for fd in 0..32 {
        let _ = ipc::Fd::from_raw(fd).close();
    }
    let _ = init_subsystems();
    stm::set_event_handler(Some(crate::system::buttons::on_event));
    // Settings that are missing have defaults wherever they are used.
    let _ = crate::conf::init();
    crate::wiilaunch::init();
}

#[doc(alias = "__IOS_InitializeSubsystems")]
fn init_subsystems() -> Result<()> {
    let es = es::init();
    es.and(stm::init())
}

/// Closes the services that the library keeps open.
#[doc(alias = "__IOS_ShutdownSubsystems")]
pub(crate) fn shut_down_subsystems() {
    stm::close();
    es::close();
}

/// Version of the running system program.
#[doc(alias = "IOS_GetVersion")]
pub fn version() -> Result<u32> {
    match IOS_VERSION.read_uncached() >> 16 {
        version @ 1..=0xff => Ok(version),
        _ => Err(error::BAD_VERSION),
    }
}

/// Revision of the running system program, as major and minor number.
#[doc(alias = "IOS_GetRevision")]
#[doc(alias = "IOS_GetRevisionMajor")]
#[doc(alias = "IOS_GetRevisionMinor")]
pub fn revision() -> Result<(u8, u8)> {
    match IOS_VERSION.read_uncached() as u16 {
        0 => Err(error::BAD_VERSION),
        revision => Ok(((revision >> 8) as u8, revision as u8)),
    }
}

/// Newest installed version that programs can use. Version 58 comes first.
#[doc(alias = "IOS_GetPreferredVersion")]
pub fn preferred_version() -> Result<u32> {
    let is_usable = |version: u32| {
        // Placeholders have an empty signature.
        es::stored_tmd(title(version))
            .is_ok_and(|tmd| tmd.len() <= 4096 && tmd[4..12].iter().any(|&b| b != 0))
    };
    es::titles()?
        .into_iter()
        .filter(|title| title >> 32 == 1 && VERSIONS.contains(&(*title as u32)))
        .map(|title| title as u32)
        .filter(|&version| is_usable(version))
        .max_by_key(|&version| (version == BEST, version))
        .ok_or(error::BAD_VERSION)
}

/// Starts another version of the system program. All open services and files are
/// closed.
#[doc(alias = "IOS_ReloadIOS")]
pub fn reload(version: u32) -> Result<()> {
    shut_down_subsystems();
    let launched = es::init().and_then(|()| launch(version));
    if launched.is_err() {
        es::close();
    }
    launched.and(init_subsystems())
}

#[doc(alias = "__IOS_LaunchNewIOS")]
fn launch(version: u32) -> Result<()> {
    if !(3..=0xff).contains(&version) {
        return Err(error::BAD_VERSION);
    }
    let views = es::ticket_views(title(version))?;
    if views.len() > 4 {
        return Err(error::TOO_MANY_VIEWS);
    }
    let view = views.first().ok_or(error::BAD_VERSION)?;

    IOS_VERSION.write_uncached(0);
    es::launch_in_background(title(version), view)?;
    ipc::pause();
    while IOS_VERSION.read_uncached() >> 16 == 0 {
        time::busy_wait(Duration::from_millis(1));
    }
    // The services start after the version appears. The control register still
    // has its old value for a moment. Other code can run before all are ready.
    for _ in 0..=400 {
        time::busy_wait(Duration::from_millis(1));
        if ipc::is_ready() {
            break;
        }
    }
    ipc::resume();
    if self::version() != Ok(version) {
        return Err(error::MISMATCH);
    }
    Ok(())
}
