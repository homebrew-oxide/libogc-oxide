// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Hector Martin (marcan)

//! Settings of the Wii menu.

use alloc::string::String;
use alloc::vec::Vec;

use ogc_core::sysconf::{self, SysConf, Text};
use ogc_hw::interrupt::IrqCell;

pub use ogc_core::sysconf::{
    Area, AspectRatio, Language, LedMode, PadDevice, PadDevices, PadGuest, PadGuests, Region,
    SensorBar, ShutdownMode, SoundMode, ValueType, Video,
};

use crate::ipc::{self, Error, Mode, Result};

/// Error codes of this module.
pub mod error {
    use super::Error;

    /// A file is damaged.
    #[doc(alias = "CONF_EBADFILE")]
    pub const BAD_FILE: Error = Error(-0x6001);
    #[doc(alias = "CONF_ENOENT")]
    pub const NOT_FOUND: Error = Error(-0x6002);
    #[doc(alias = "CONF_ETOOBIG")]
    pub const TOO_BIG: Error = Error(-0x6003);
    /// The settings could not be read at the start.
    #[doc(alias = "CONF_ENOTINIT")]
    pub const NOT_INITIALIZED: Error = Error(-0x6004);
    #[doc(alias = "CONF_ENOTIMPL")]
    pub const NOT_IMPLEMENTED: Error = Error(-0x6005);
    /// The value does not have the size or range that this setting needs.
    #[doc(alias = "CONF_EBADVALUE")]
    pub const BAD_VALUE: Error = Error(-0x6006);
    #[doc(alias = "CONF_ENOMEM")]
    pub const NO_MEMORY: Error = Error(-0x6007);
}

impl From<sysconf::Error> for Error {
    fn from(error: sysconf::Error) -> Error {
        match error {
            sysconf::Error::BadFile => error::BAD_FILE,
            sysconf::Error::NotFound => error::NOT_FOUND,
            sysconf::Error::UnknownType => error::NOT_IMPLEMENTED,
            sysconf::Error::BadValue => error::BAD_VALUE,
        }
    }
}

const SETTINGS: &str = "/shared2/sys/SYSCONF";
const TEXT: &str = "/title/00000001/00000002/data/setting.txt";

struct Files {
    settings: SysConf,
    text: Text,
    is_changed: bool,
}

static FILES: IrqCell<Option<Files>> = IrqCell::new(None);

fn load(path: &str, size: usize) -> Result<Vec<u8>> {
    let file = ipc::open(path, Mode::Read)?;
    let data = file.read_request(size).wait()?;
    if data.len() != size {
        return Err(error::BAD_FILE);
    }
    Ok(data.to_vec())
}

/// Reads the settings, once.
#[doc(alias = "CONF_Init")]
pub fn init() -> Result<()> {
    if FILES.with(|f| f.is_some()) {
        return Ok(());
    }
    let settings = load(SETTINGS, sysconf::FILE_SIZE)?;
    let text = load(TEXT, sysconf::TEXT_SIZE)?;
    let files = Files {
        settings: SysConf::parse(settings)?,
        text: Text::parse(text)?,
        is_changed: false,
    };
    FILES.with(|f| *f = Some(files));
    Ok(())
}

fn with<R>(f: impl FnOnce(&mut Files) -> core::result::Result<R, sysconf::Error>) -> Result<R> {
    FILES.with(|files| Ok(f(files.as_mut().ok_or(error::NOT_INITIALIZED)?)?))
}

fn byte(name: &str) -> Result<u8> {
    with(|f| f.settings.byte(name))
}

fn mode<T>(name: &str, decode: fn(u8) -> core::result::Result<T, sysconf::Error>) -> Result<T> {
    Ok(decode(byte(name)?)?)
}

/// Writes changed settings to the console.
#[doc(alias = "CONF_SaveChanges")]
#[doc(alias = "__CONF_WriteBuffer")]
pub fn save() -> Result<()> {
    let changed = with(|f| Ok(f.is_changed.then(|| f.settings.as_bytes().to_vec())))?;
    let Some(data) = changed else {
        return Ok(());
    };
    let file = ipc::open(SETTINGS, Mode::Write)?;
    if file.write(&data)? as usize != data.len() {
        return Err(error::BAD_FILE);
    }
    with(|f| {
        f.is_changed = false;
        Ok(())
    })
}

/// Size of a value in bytes.
#[doc(alias = "CONF_GetLength")]
pub fn len(name: &str) -> Result<usize> {
    with(|f| f.settings.get(name).map(<[u8]>::len))
}

/// Type of a value.
#[doc(alias = "CONF_GetType")]
pub fn value_type(name: &str) -> Result<ValueType> {
    with(|f| f.settings.value_type(name))
}

/// Bytes of any value. Numbers are big endian.
#[doc(alias = "CONF_Get")]
pub fn get(name: &str) -> Result<Vec<u8>> {
    with(|f| f.settings.get(name).map(<[u8]>::to_vec))
}

/// Replaces any value with one of the same size, until [`save`].
#[doc(alias = "CONF_Set")]
pub fn set(name: &str, value: &[u8]) -> Result<()> {
    with(|f| {
        f.settings.set(name, value)?;
        f.is_changed = true;
        Ok(())
    })
}

/// What the power button does.
#[doc(alias = "CONF_GetShutdownMode")]
pub fn shutdown_mode() -> Result<ShutdownMode> {
    with(|f| f.settings.shutdown_mode())
}

/// Light while the console is idle.
#[doc(alias = "CONF_GetIdleLedMode")]
pub fn idle_led_mode() -> Result<LedMode> {
    with(|f| f.settings.idle_led_mode())
}

/// Whether the user wants 480p.
#[doc(alias = "CONF_GetProgressiveScan")]
pub fn progressive_scan() -> Result<bool> {
    byte("IPL.PGS").map(|v| v != 0)
}

/// Whether a PAL console shows 60 Hz.
#[doc(alias = "CONF_GetEuRGB60")]
pub fn eurgb60() -> Result<bool> {
    byte("IPL.E60").map(|v| v != 0)
}

/// Sensitivity of the remote's camera, from 1 to 5.
#[doc(alias = "CONF_GetIRSensitivity")]
pub fn ir_sensitivity() -> Result<u32> {
    with(|f| f.settings.long("BT.SENS"))
}

#[doc(alias = "CONF_GetSensorBarPosition")]
pub fn sensor_bar() -> Result<SensorBar> {
    mode("BT.BAR", SensorBar::from_byte)
}

/// Volume of the remote's speaker, up to 127.
#[doc(alias = "CONF_GetPadSpeakerVolume")]
pub fn pad_speaker_volume() -> Result<u8> {
    byte("BT.SPKV")
}

/// Whether remotes may rumble.
#[doc(alias = "CONF_GetPadMotorMode")]
pub fn pad_motor() -> Result<bool> {
    byte("BT.MOT").map(|v| v != 0)
}

#[doc(alias = "CONF_GetSoundMode")]
pub fn sound_mode() -> Result<SoundMode> {
    mode("IPL.SND", SoundMode::from_byte)
}

#[doc(alias = "CONF_GetLanguage")]
pub fn language() -> Result<Language> {
    mode("IPL.LNG", Language::from_byte)
}

/// Seconds to add to the real time clock.
#[doc(alias = "CONF_GetCounterBias")]
pub fn counter_bias() -> Result<u32> {
    with(|f| f.settings.long("IPL.CB"))
}

/// Whether the screen gets darker after some time without input.
#[doc(alias = "CONF_GetScreenSaverMode")]
pub fn screen_saver() -> Result<bool> {
    byte("IPL.SSV").map(|v| v != 0)
}

/// Pixels to move the picture to the right.
#[doc(alias = "CONF_GetDisplayOffsetH")]
pub fn display_offset() -> Result<i8> {
    byte("IPL.DH").map(|v| v as i8)
}

/// Remotes that the console knows.
#[doc(alias = "CONF_GetPadDevices")]
pub fn pad_devices() -> Result<PadDevices> {
    with(|f| f.settings.pad_devices())
}

/// Replaces the remotes that the console knows, until [`save`].
#[doc(alias = "CONF_SetPadDevices")]
pub fn set_pad_devices(devices: &PadDevices) -> Result<()> {
    with(|f| {
        f.settings.set_pad_devices(devices)?;
        f.is_changed = true;
        Ok(())
    })
}

/// Remotes that are connected for this session only.
#[doc(alias = "CONF_GetPadGuestDevices")]
pub fn pad_guests() -> Result<PadGuests> {
    with(|f| f.settings.pad_guests())
}

/// Replaces the remotes that are connected for this session only, until [`save`].
/// The default value removes them all.
#[doc(alias = "CONF_SetPadGuestDevices")]
pub fn set_pad_guests(guests: &PadGuests) -> Result<()> {
    with(|f| {
        f.settings.set_pad_guests(guests)?;
        f.is_changed = true;
        Ok(())
    })
}

/// Name of the console.
#[doc(alias = "CONF_GetNickName")]
pub fn nickname() -> Result<String> {
    with(|f| f.settings.nickname())
}

#[doc(alias = "CONF_GetAspectRatio")]
pub fn aspect_ratio() -> Result<AspectRatio> {
    mode("IPL.AR", AspectRatio::from_byte)
}

/// Whether the user accepted the terms for network services.
#[doc(alias = "CONF_GetEULA")]
pub fn eula() -> Result<bool> {
    byte("IPL.EULA").map(|v| v != 0)
}

/// Digits that unlock the parental controls.
#[doc(alias = "CONF_GetParentalPassword")]
pub fn parental_password() -> Result<[u8; 4]> {
    with(|f| f.settings.parental_password())
}

/// Answer to the secret question of the parental controls, as stored.
#[doc(alias = "CONF_GetParentalAnswer")]
pub fn parental_answer() -> Result<[u8; 32]> {
    with(|f| f.settings.parental_answer())
}

/// Flags of the network connection in standby.
#[doc(alias = "CONF_GetWiiConnect24")]
pub fn wiiconnect24() -> Result<u32> {
    with(|f| f.settings.long("NET.WCFG"))
}

#[doc(alias = "CONF_GetRegion")]
pub fn region() -> Result<Region> {
    with(|f| f.text.region())
}

#[doc(alias = "CONF_GetArea")]
pub fn area() -> Result<Area> {
    with(|f| f.text.area())
}

#[doc(alias = "CONF_GetVideo")]
pub fn video() -> Result<Video> {
    with(|f| f.text.video())
}

/// Value of a line in the settings that the factory made, such as `MODEL`.
#[doc(alias = "__CONF_GetTxt")]
pub fn factory_text(name: &str) -> Result<String> {
    with(|f| f.text.get(name).map(String::from))
}
