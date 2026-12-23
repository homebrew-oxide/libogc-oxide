// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Hector Martin (marcan)

//! Starts other titles and returns to the Wii menu.

use alloc::format;
use alloc::vec::Vec;

use ogc_core::bootinfo::{BootInfo, ReturnTo, SYSTEM_MENU, StateFlags};
use ogc_hw::interrupt::IrqCell;

use crate::es;
use crate::ipc::{self, Error, Mode, Result};

/// Error codes of this module.
pub mod error {
    use super::Error;

    #[doc(alias = "WII_ENOTINIT")]
    pub const NOT_INITIALIZED: Error = Error(-0x9001);
    #[doc(alias = "WII_EINTERNAL")]
    pub const INTERNAL: Error = Error(-0x9002);
    #[doc(alias = "WII_ECHECKSUM")]
    pub const CHECKSUM: Error = Error(-0x9003);
    /// The title is not installed.
    #[doc(alias = "WII_EINSTALL")]
    pub const NOT_INSTALLED: Error = Error(-0x9004);
    #[doc(alias = "WII_E2BIG")]
    pub const TOO_MANY_ARGS: Error = Error(-0x9005);
}

/// Pages for [`return_to_settings_page`].
pub mod settings_page {
    #[doc(alias = "SETTINGS_CALENDAR")]
    pub const CALENDAR: &str = "Calendar/Calendar_index.html";
    #[doc(alias = "SETTINGS_DISPLAY")]
    pub const DISPLAY: &str = "Display/Display_index.html";
    #[doc(alias = "SETTINGS_SOUND")]
    pub const SOUND: &str = "Sound/Sound_index.html";
    #[doc(alias = "SETTINGS_PARENTAL")]
    pub const PARENTAL: &str = "Parental_Control/Parental_Control_index.html";
    #[doc(alias = "SETTINGS_INTERNET")]
    pub const INTERNET: &str = "Internet/Internet_index.html";
    #[doc(alias = "SETTINGS_WC24")]
    pub const WIICONNECT24: &str = "WiiConnect24/Wiiconnect24_index.html";
    #[doc(alias = "SETTINGS_UPDATE")]
    pub const UPDATE: &str = "Update/Update_index.html";
}

const BOOT_INFO: &str = "/shared2/sys/NANDBOOTINFO";
const STATE: &str = "/title/00000001/00000002/data/state.dat";

/// State of the menu as this program found it.
static FLAGS: IrqCell<Option<StateFlags>> = IrqCell::new(None);

fn read(path: &str, size: usize) -> Result<Vec<u8>> {
    let data = ipc::open(path, Mode::Read)?.read_request(size).wait()?;
    Ok(data.to_vec())
}

fn write(path: &str, data: &[u8]) -> Result<()> {
    let written = ipc::open(path, Mode::ReadWrite).and_then(|file| file.write(data));
    if written != Ok(data.len() as u32) {
        return Err(error::INTERNAL);
    }
    Ok(())
}

/// Reads the state of the menu. Damaged files count as empty.
#[doc(alias = "WII_Initialize")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn init() {
    let flags = read(STATE, StateFlags::SIZE)
        .ok()
        .and_then(|bytes| StateFlags::parse(&bytes))
        .unwrap_or_default();
    FLAGS.with(|f| *f = Some(flags));
}

/// Information that the program before this one left for the next title.
pub fn boot_info() -> Result<BootInfo> {
    let bytes = read(BOOT_INFO, BootInfo::SIZE).map_err(|_| error::INTERNAL)?;
    BootInfo::parse(&bytes).ok_or(error::CHECKSUM)
}

fn set_return(to: ReturnTo) -> Result<()> {
    let flags = FLAGS.with(|f| {
        let flags = f.as_mut().ok_or(error::NOT_INITIALIZED)?;
        flags.set_return(to);
        Ok::<_, Error>(flags.clone())
    })?;
    // The menu only shows its first page when this does not work.
    let _ = write(STATE, flags.as_bytes());
    Ok(())
}

fn new_boot_info(title: u64) -> BootInfo {
    BootInfo::new(title, es::title_id().unwrap_or(SYSTEM_MENU))
}

fn start(title: u64, info: &BootInfo) -> Result<()> {
    let views = es::ticket_views(title)?;
    if views.len() > 4 {
        return Err(error::INTERNAL);
    }
    let view = views.first().ok_or(error::INTERNAL)?;
    crate::network::stop_wiiconnect24();
    let _ = write(BOOT_INFO, info.as_bytes());
    crate::video::set_black(true);
    crate::video::flush();
    es::launch(title, view)?;
    Err(error::INTERNAL)
}

/// Starts a title in place of this program. It only returns when that fails.
#[doc(alias = "WII_LaunchTitle")]
pub fn launch(title: u64) -> Result<()> {
    if FLAGS.with(|f| f.is_none()) {
        return Err(error::NOT_INITIALIZED);
    }
    start(title, &new_boot_info(title))
}

/// Same as [`launch`] with arguments for the title.
#[doc(alias = "WII_LaunchTitleWithArgs")]
pub fn launch_with_args(title: u64, launch_code: u32, args: &[&str]) -> Result<()> {
    let name = format!("{title:016x}");
    let args: Vec<&str> = core::iter::once(&*name)
        .chain(args.iter().copied())
        .collect();
    let mut info = new_boot_info(title);
    info.set_launch_code(launch_code);
    info.set_args(&args).map_err(|_| error::TOO_MANY_ARGS)?;
    set_return(ReturnTo::Args)?;
    start(title, &info)
}

/// Returns to the menu. It only returns when that fails.
#[doc(alias = "WII_ReturnToMenu")]
pub fn return_to_menu() -> Result<()> {
    set_return(ReturnTo::Menu)?;
    launch(SYSTEM_MENU)
}

/// Opens the settings of the menu. It only returns when that fails.
#[doc(alias = "WII_ReturnToSettings")]
pub fn return_to_settings() -> Result<()> {
    set_return(ReturnTo::Settings)?;
    launch(SYSTEM_MENU)
}

/// Opens a [page](settings_page) of the settings. It only returns when that
/// fails.
#[doc(alias = "WII_ReturnToSettingsPage")]
pub fn return_to_settings_page(page: &str) -> Result<()> {
    launch_with_args(SYSTEM_MENU, 1, &[page])
}

/// Opens an address in the Internet Channel. It only returns when that fails.
#[doc(alias = "WII_OpenURL")]
pub fn open_url(url: &str) -> Result<()> {
    let browser = es::titles()
        .map_err(|_| error::INTERNAL)?
        .into_iter()
        // The last letter is the region.
        .find(|title| title & !0xff == 0x1_0001_4841_4400)
        .ok_or(error::NOT_INSTALLED)?;
    es::stored_tmd_size(browser).map_err(|_| error::NOT_INSTALLED)?;
    launch_with_args(browser, 0, &[url])
}
