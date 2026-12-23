// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Hector Martin (marcan)

//! Settings of the Wii menu, in the files `SYSCONF` and `setting.txt`.

use alloc::string::String;
use alloc::vec::Vec;

/// Size of the file `SYSCONF`.
#[doc(alias = "CONF_FILE_SIZE")]
pub const FILE_SIZE: usize = 0x4000;
/// Size of the file `setting.txt`.
#[doc(alias = "CONF_TXT_FILE_SIZE")]
pub const TEXT_SIZE: usize = 0x100;

/// Why a setting is not available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file is damaged.
    #[doc(alias = "CONF_EBADFILE")]
    BadFile,
    #[doc(alias = "CONF_ENOENT")]
    NotFound,
    /// The value has an unknown type.
    #[doc(alias = "CONF_ENOTIMPL")]
    UnknownType,
    /// The value does not have the size or range that this setting needs.
    #[doc(alias = "CONF_EBADVALUE")]
    BadValue,
}

/// How the file stores a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ValueType {
    #[doc(alias = "CONF_BIGARRAY")]
    BigArray = 1,
    #[doc(alias = "CONF_SMALLARRAY")]
    SmallArray = 2,
    #[doc(alias = "CONF_BYTE")]
    Byte = 3,
    #[doc(alias = "CONF_SHORT")]
    Short = 4,
    #[doc(alias = "CONF_LONG")]
    Long = 5,
    #[doc(alias = "CONF_BOOL")]
    Bool = 7,
}

/// Contents of the file `SYSCONF`.
#[derive(Clone)]
pub struct SysConf(Vec<u8>);

impl SysConf {
    /// Checks the file.
    pub fn parse(file: Vec<u8>) -> Result<SysConf, Error> {
        if file.len() != FILE_SIZE || !file.starts_with(b"SCv0") {
            return Err(Error::BadFile);
        }
        Ok(SysConf(file))
    }

    /// Contents for the file.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Position after the name of a value, and its type.
    #[doc(alias = "__CONF_Find")]
    fn find(&self, name: &str) -> Result<(usize, u8), Error> {
        let half = |at: usize| {
            Some(usize::from(u16::from_be_bytes([
                *self.0.get(at)?,
                *self.0.get(at + 1)?,
            ])))
        };
        let count = half(4).ok_or(Error::BadFile)?;
        (0..count)
            .map_while(|i| half(6 + 2 * i))
            .find_map(|offset| {
                let head = *self.0.get(offset)?;
                let len = usize::from(head & 0xf) + 1;
                let found = self.0.get(offset + 1..offset + 1 + len)? == name.as_bytes();
                found.then_some((offset + 1 + len, head >> 5))
            })
            .ok_or(Error::NotFound)
    }

    fn range(&self, name: &str) -> Result<core::ops::Range<usize>, Error> {
        let (at, kind) = self.find(name)?;
        let byte = |i: usize| {
            self.0
                .get(at + i)
                .copied()
                .map(usize::from)
                .ok_or(Error::BadFile)
        };
        let (start, len) = match kind {
            1 => (at + 2, (byte(0)? << 8 | byte(1)?) + 1),
            2 => (at + 1, byte(0)? + 1),
            3 | 7 => (at, 1),
            4 => (at, 2),
            5 => (at, 4),
            _ => return Err(Error::UnknownType),
        };
        if start + len > self.0.len() {
            return Err(Error::BadFile);
        }
        Ok(start..start + len)
    }

    /// Type of a value.
    #[doc(alias = "CONF_GetType")]
    pub fn value_type(&self, name: &str) -> Result<ValueType, Error> {
        Ok(match self.find(name)?.1 {
            1 => ValueType::BigArray,
            2 => ValueType::SmallArray,
            3 => ValueType::Byte,
            4 => ValueType::Short,
            5 => ValueType::Long,
            7 => ValueType::Bool,
            _ => return Err(Error::UnknownType),
        })
    }

    /// Bytes of a value. Numbers are big endian.
    #[doc(alias = "CONF_Get")]
    #[doc(alias = "CONF_GetLength")]
    pub fn get(&self, name: &str) -> Result<&[u8], Error> {
        Ok(&self.0[self.range(name)?])
    }

    /// Replaces a value with one of the same size.
    #[doc(alias = "CONF_Set")]
    pub fn set(&mut self, name: &str, value: &[u8]) -> Result<(), Error> {
        let range = self.range(name)?;
        if range.len() != value.len() {
            return Err(Error::BadValue);
        }
        self.0[range].copy_from_slice(value);
        Ok(())
    }

    fn array<const N: usize>(&self, name: &str) -> Result<[u8; N], Error> {
        self.get(name)?.try_into().map_err(|_| Error::BadValue)
    }

    /// Value of a setting that takes one byte.
    pub fn byte(&self, name: &str) -> Result<u8, Error> {
        self.array::<1>(name).map(|[value]| value)
    }

    /// Value of a setting that takes four bytes.
    pub fn long(&self, name: &str) -> Result<u32, Error> {
        self.array(name).map(u32::from_be_bytes)
    }

    /// What the power button does.
    #[doc(alias = "CONF_GetShutdownMode")]
    pub fn shutdown_mode(&self) -> Result<ShutdownMode, Error> {
        ShutdownMode::from_byte(self.array::<2>("IPL.IDL")?[0])
    }

    /// Light while the console is idle.
    #[doc(alias = "CONF_GetIdleLedMode")]
    pub fn idle_led_mode(&self) -> Result<LedMode, Error> {
        LedMode::from_byte(self.array::<2>("IPL.IDL")?[1])
    }

    /// Name of the console.
    #[doc(alias = "CONF_GetNickName")]
    pub fn nickname(&self) -> Result<String, Error> {
        let bytes: [u8; 0x16] = self.array("IPL.NIK")?;
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes)
            .take(10)
            .take_while(|&unit| unit != 0);
        let name: String = char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        if name.is_empty() {
            return Err(Error::BadValue);
        }
        Ok(name)
    }

    fn parental(&self) -> Result<[u8; 0x4a], Error> {
        self.array("IPL.PC")
    }

    /// Digits that unlock the parental controls.
    #[doc(alias = "CONF_GetParentalPassword")]
    pub fn parental_password(&self) -> Result<[u8; 4], Error> {
        let controls = self.parental()?;
        Ok([controls[3], controls[4], controls[5], controls[6]])
    }

    /// Answer to the secret question of the parental controls, as stored.
    #[doc(alias = "CONF_GetParentalAnswer")]
    pub fn parental_answer(&self) -> Result<[u8; 32], Error> {
        let mut answer = [0; 32];
        answer.copy_from_slice(&self.parental()?[8..40]);
        Ok(answer)
    }

    /// Remotes that the console knows.
    #[doc(alias = "CONF_GetPadDevices")]
    pub fn pad_devices(&self) -> Result<PadDevices, Error> {
        let bytes = self.get("BT.DINF")?;
        PadDevices::parse(bytes.get(..PadDevices::SIZE).ok_or(Error::BadValue)?)
    }

    /// Replaces the remotes that the console knows.
    #[doc(alias = "CONF_SetPadDevices")]
    pub fn set_pad_devices(&mut self, devices: &PadDevices) -> Result<(), Error> {
        if usize::from(devices.registered_count) > PadDevices::MAX_REGISTERED {
            return Err(Error::BadValue);
        }
        self.set("BT.DINF", &devices.encode())
    }

    /// Remotes that are connected for this session only.
    #[doc(alias = "CONF_GetPadGuestDevices")]
    pub fn pad_guests(&self) -> Result<PadGuests, Error> {
        let bytes = self.get("BT.CDIF")?;
        PadGuests::parse(bytes.get(..PadGuests::SIZE).ok_or(Error::BadValue)?)
    }

    /// Replaces the remotes that are connected for this session only.
    #[doc(alias = "CONF_SetPadGuestDevices")]
    pub fn set_pad_guests(&mut self, guests: &PadGuests) -> Result<(), Error> {
        if usize::from(guests.count) > PadDevices::MAX_ACTIVE {
            return Err(Error::BadValue);
        }
        self.set("BT.CDIF", &guests.encode())
    }
}

/// Bluetooth remote.
#[doc(alias = "conf_pad_device")]
#[doc(alias = "_conf_pad_device")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadDevice {
    /// Bluetooth address, most significant byte first.
    pub address: [u8; 6],
    /// Name, filled with zero bytes.
    pub name: [u8; 64],
}

impl Default for PadDevice {
    fn default() -> Self {
        PadDevice {
            address: [0; 6],
            name: [0; 64],
        }
    }
}

impl PadDevice {
    const SIZE: usize = 70;

    fn parse(bytes: &[u8]) -> PadDevice {
        let mut device = PadDevice::default();
        device.address.copy_from_slice(&bytes[..6]);
        device.name.copy_from_slice(&bytes[6..70]);
        device
    }

    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.address);
        out.extend_from_slice(&self.name);
    }
}

/// Remotes that the console knows.
#[doc(alias = "conf_pads")]
#[doc(alias = "_conf_pads")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadDevices {
    /// Number of valid entries in `registered`.
    pub registered_count: u8,
    pub registered: [PadDevice; Self::MAX_REGISTERED],
    /// Remotes that were connected last, by player.
    pub active: [PadDevice; Self::MAX_ACTIVE],
    pub balance_board: PadDevice,
    pub unknown: PadDevice,
}

impl PadDevices {
    #[doc(alias = "CONF_PAD_MAX_REGISTERED")]
    pub const MAX_REGISTERED: usize = 10;
    #[doc(alias = "CONF_PAD_MAX_ACTIVE")]
    pub const MAX_ACTIVE: usize = 4;
    /// Entries for active remotes, the balance board and an unknown device.
    #[doc(alias = "CONF_PAD_ACTIVE_AND_OTHER")]
    pub const ACTIVE_AND_OTHER: usize = Self::MAX_ACTIVE + 2;
    /// All entries.
    #[doc(alias = "CONF_PAD_TOTAL")]
    pub const TOTAL: usize = Self::MAX_REGISTERED + Self::ACTIVE_AND_OTHER;
    const SIZE: usize = 1 + Self::TOTAL * PadDevice::SIZE;

    fn parse(bytes: &[u8]) -> Result<PadDevices, Error> {
        let device = |i: usize| PadDevice::parse(&bytes[1 + i * PadDevice::SIZE..]);
        Ok(PadDevices {
            registered_count: bytes[0],
            registered: core::array::from_fn(device),
            active: core::array::from_fn(|i| device(Self::MAX_REGISTERED + i)),
            balance_board: device(Self::MAX_REGISTERED + Self::MAX_ACTIVE),
            unknown: device(Self::MAX_REGISTERED + Self::MAX_ACTIVE + 1),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::SIZE);
        out.push(self.registered_count);
        let others = [&self.balance_board, &self.unknown];
        for device in self.registered.iter().chain(&self.active).chain(others) {
            device.encode(&mut out);
        }
        out
    }
}

/// Remote that is connected for this session only.
#[doc(alias = "conf_pad_guest_device")]
#[doc(alias = "_conf_pad_guest_device")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadGuest {
    pub device: PadDevice,
    /// Key of the Bluetooth link.
    pub link_key: [u8; 16],
}

/// Remotes that are connected for this session only.
#[doc(alias = "conf_pad_guests")]
#[doc(alias = "_conf_pad_guests")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadGuests {
    /// Number of valid entries in `guests`.
    pub count: u8,
    pub guests: [PadGuest; PadDevices::MAX_ACTIVE],
    pub unknown: [PadGuest; 2],
}

impl PadGuests {
    const SIZE: usize = 1 + 6 * (PadDevice::SIZE + 16);

    fn parse(bytes: &[u8]) -> Result<PadGuests, Error> {
        let guest = |i: usize| {
            let bytes = &bytes[1 + i * (PadDevice::SIZE + 16)..];
            let mut link_key = [0; 16];
            link_key.copy_from_slice(&bytes[PadDevice::SIZE..PadDevice::SIZE + 16]);
            PadGuest {
                device: PadDevice::parse(bytes),
                link_key,
            }
        };
        Ok(PadGuests {
            count: bytes[0],
            guests: core::array::from_fn(guest),
            unknown: core::array::from_fn(|i| guest(PadDevices::MAX_ACTIVE + i)),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::SIZE);
        out.push(self.count);
        for guest in self.guests.iter().chain(&self.unknown) {
            guest.device.encode(&mut out);
            out.extend_from_slice(&guest.link_key);
        }
        out
    }
}

macro_rules! modes {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $code:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum $name { $($(#[$vmeta])* $variant = $code),* }

        impl $name {
            /// Decodes the byte in the file.
            pub fn from_byte(byte: u8) -> Result<$name, Error> {
                Ok(match byte {
                    $($code => $name::$variant,)*
                    _ => return Err(Error::BadValue),
                })
            }
        }
    };
}

modes! {
    /// What the power button does.
    ShutdownMode {
        #[doc(alias = "CONF_SHUTDOWN_STANDBY")]
        Standby = 0,
        /// The console keeps its network connection.
        #[doc(alias = "CONF_SHUTDOWN_IDLE")]
        Idle = 1,
    }
}

modes! {
    /// Light around the disc slot.
    LedMode {
        #[doc(alias = "CONF_LED_OFF")]
        Off = 0,
        #[doc(alias = "CONF_LED_DIM")]
        Dim = 1,
        #[doc(alias = "CONF_LED_BRIGHT")]
        Bright = 2,
    }
}

modes! {
    /// Sound output.
    SoundMode {
        #[doc(alias = "CONF_SOUND_MONO")]
        Mono = 0,
        #[doc(alias = "CONF_SOUND_STEREO")]
        Stereo = 1,
        #[doc(alias = "CONF_SOUND_SURROUND")]
        Surround = 2,
    }
}

modes! {
    /// Language of the menu.
    Language {
        #[doc(alias = "CONF_LANG_JAPANESE")]
        Japanese = 0,
        #[doc(alias = "CONF_LANG_ENGLISH")]
        English = 1,
        #[doc(alias = "CONF_LANG_GERMAN")]
        German = 2,
        #[doc(alias = "CONF_LANG_FRENCH")]
        French = 3,
        #[doc(alias = "CONF_LANG_SPANISH")]
        Spanish = 4,
        #[doc(alias = "CONF_LANG_ITALIAN")]
        Italian = 5,
        #[doc(alias = "CONF_LANG_DUTCH")]
        Dutch = 6,
        #[doc(alias = "CONF_LANG_SIMP_CHINESE")]
        SimplifiedChinese = 7,
        #[doc(alias = "CONF_LANG_TRAD_CHINESE")]
        TraditionalChinese = 8,
        #[doc(alias = "CONF_LANG_KOREAN")]
        Korean = 9,
    }
}

modes! {
    /// Shape of the television.
    AspectRatio {
        #[doc(alias = "CONF_ASPECT_4_3")]
        Normal = 0,
        #[doc(alias = "CONF_ASPECT_16_9")]
        Wide = 1,
    }
}

modes! {
    /// Where the sensor bar is.
    SensorBar {
        #[doc(alias = "CONF_SENSORBAR_BOTTOM")]
        Bottom = 0,
        #[doc(alias = "CONF_SENSORBAR_TOP")]
        Top = 1,
    }
}

macro_rules! codes {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $code:literal $text:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum $name { $($(#[$vmeta])* $variant = $code),* }

        impl $name {
            /// Decodes the text in the file.
            pub fn from_text(text: &str) -> Option<$name> {
                Some(match text {
                    $($text => $name::$variant,)*
                    _ => return None,
                })
            }
        }
    };
}

codes! {
    /// Region of the console.
    Region {
        #[doc(alias = "CONF_REGION_JP")]
        Japan = 0 "JP",
        #[doc(alias = "CONF_REGION_US")]
        America = 1 "US",
        #[doc(alias = "CONF_REGION_EU")]
        Europe = 2 "EU",
        #[doc(alias = "CONF_REGION_KR")]
        Korea = 4 "KR",
        #[doc(alias = "CONF_REGION_CN")]
        China = 5 "CN",
    }
}

codes! {
    /// Market that the console was made for.
    Area {
        #[doc(alias = "CONF_AREA_JPN")]
        Japan = 0 "JPN",
        #[doc(alias = "CONF_AREA_USA")]
        America = 1 "USA",
        #[doc(alias = "CONF_AREA_EUR")]
        Europe = 2 "EUR",
        #[doc(alias = "CONF_AREA_AUS")]
        Australia = 3 "AUS",
        #[doc(alias = "CONF_AREA_BRA")]
        Brazil = 4 "BRA",
        #[doc(alias = "CONF_AREA_TWN")]
        Taiwan = 5 "TWN",
        /// Taiwan, in some consoles.
        #[doc(alias = "CONF_AREA_ROC")]
        Roc = 6 "ROC",
        #[doc(alias = "CONF_AREA_KOR")]
        Korea = 7 "KOR",
        #[doc(alias = "CONF_AREA_HKG")]
        HongKong = 8 "HKG",
        #[doc(alias = "CONF_AREA_ASI")]
        Asia = 9 "ASI",
        #[doc(alias = "CONF_AREA_LTN")]
        LatinAmerica = 10 "LTN",
        #[doc(alias = "CONF_AREA_SAF")]
        SouthAfrica = 11 "SAF",
        #[doc(alias = "CONF_AREA_CHN")]
        China = 12 "CHN",
    }
}

codes! {
    /// Television standard of the console.
    Video {
        #[doc(alias = "CONF_VIDEO_NTSC")]
        Ntsc = 0 "NTSC",
        #[doc(alias = "CONF_VIDEO_PAL")]
        Pal = 1 "PAL",
        #[doc(alias = "CONF_VIDEO_MPAL")]
        Mpal = 2 "MPAL",
    }
}

/// Contents of the file `setting.txt`.
#[derive(Clone)]
pub struct Text(Vec<u8>);

impl Text {
    /// Decodes the file.
    #[doc(alias = "__CONF_DecryptTextBuffer")]
    pub fn parse(mut file: Vec<u8>) -> Result<Text, Error> {
        if file.len() != TEXT_SIZE {
            return Err(Error::BadFile);
        }
        let mut key = 0x73b5_dbfa_u32;
        for byte in &mut file {
            *byte ^= key as u8;
            key = key.rotate_left(1);
        }
        Ok(Text(file))
    }

    /// Value of a line `name=value`.
    #[doc(alias = "__CONF_GetTxt")]
    pub fn get(&self, name: &str) -> Result<&str, Error> {
        self.0
            .split(|&c| c == b'\n' || c == b'\r')
            .find_map(|line| line.strip_prefix(name.as_bytes())?.strip_prefix(b"="))
            .and_then(|value| core::str::from_utf8(value).ok())
            .ok_or(Error::NotFound)
    }

    #[doc(alias = "CONF_GetRegion")]
    pub fn region(&self) -> Result<Region, Error> {
        Region::from_text(self.get("GAME")?).ok_or(Error::BadValue)
    }

    #[doc(alias = "CONF_GetArea")]
    pub fn area(&self) -> Result<Area, Error> {
        Area::from_text(self.get("AREA")?).ok_or(Error::BadValue)
    }

    #[doc(alias = "CONF_GetVideo")]
    pub fn video(&self) -> Result<Video, Error> {
        Video::from_text(self.get("VIDEO")?).ok_or(Error::BadValue)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    /// File with the entries, each as its first byte, name and data.
    fn file(entries: &[(u8, &str, &[u8])]) -> Vec<u8> {
        let mut file = b"SCv0".to_vec();
        file.extend((entries.len() as u16).to_be_bytes());
        let mut offset = 6 + 2 * entries.len();
        let mut data = Vec::new();
        for (kind, name, value) in entries {
            file.extend((offset as u16).to_be_bytes());
            data.push(kind << 5 | (name.len() - 1) as u8);
            data.extend(name.as_bytes());
            data.extend(*value);
            offset = 6 + 2 * entries.len() + data.len();
        }
        file.extend(data);
        file.resize(FILE_SIZE, 0);
        file
    }

    #[test]
    fn values_are_found_by_name() {
        let mut nickname = vec![0x15];
        for c in "Wii\u{e9}".encode_utf16() {
            nickname.extend(c.to_be_bytes());
        }
        nickname.resize(0x17, 0);
        let mut parental = vec![0x49];
        parental.extend((0..0x4a).map(|i| i as u8));
        let mut conf = SysConf::parse(file(&[
            (2, "IPL.IDL", &[1, 1, 2]),
            (5, "IPL.CB", &[0, 1, 2, 3]),
            (7, "IPL.PGS", &[1]),
            (4, "X.S", &[1, 2]),
            (1, "X.BIG", &[0, 2, 7, 8, 9]),
            (6, "X.ODD", &[1]),
            (2, "IPL.NIK", &nickname),
            (2, "IPL.PC", &parental),
        ]))
        .unwrap();
        assert_eq!(conf.shutdown_mode(), Ok(ShutdownMode::Idle));
        assert_eq!(conf.idle_led_mode(), Ok(LedMode::Bright));
        assert_eq!(conf.long("IPL.CB"), Ok(0x0001_0203));
        assert_eq!(conf.byte("IPL.PGS"), Ok(1));
        assert_eq!(conf.get("X.S"), Ok(&[1, 2][..]));
        assert_eq!(conf.get("X.BIG"), Ok(&[7, 8, 9][..]));
        assert_eq!(conf.byte("X.S"), Err(Error::BadValue));
        assert_eq!(conf.get("X.ODD"), Err(Error::UnknownType));
        assert_eq!(conf.get("IPL"), Err(Error::NotFound));
        assert_eq!(conf.value_type("X.BIG"), Ok(ValueType::BigArray));
        assert_eq!(conf.nickname().unwrap(), "Wii\u{e9}");
        assert_eq!(conf.parental_password(), Ok([3, 4, 5, 6]));
        assert_eq!(conf.parental_answer().unwrap()[..3], [8, 9, 10]);
        conf.set("X.S", &[3, 4]).unwrap();
        assert_eq!(conf.get("X.S"), Ok(&[3, 4][..]));
        assert_eq!(conf.set("X.S", &[3]), Err(Error::BadValue));
    }

    #[test]
    fn damaged_files_are_rejected() {
        assert!(matches!(
            SysConf::parse(vec![0; FILE_SIZE]),
            Err(Error::BadFile)
        ));
        let mut bytes = file(&[(1, "A", &[0xff, 0xff])]);
        assert_eq!(
            SysConf::parse(bytes.clone()).unwrap().get("A"),
            Err(Error::BadFile)
        );
        bytes[6..8].copy_from_slice(&[0xff, 0xff]);
        assert_eq!(
            SysConf::parse(bytes).unwrap().get("A"),
            Err(Error::NotFound)
        );
    }

    #[test]
    fn pad_lists_round_trip() {
        let mut value = vec![
            ((PadDevices::SIZE - 1) >> 8) as u8,
            (PadDevices::SIZE - 1) as u8,
        ];
        value.extend((0..PadDevices::SIZE).map(|i| i as u8));
        let mut conf = SysConf::parse(file(&[(1, "BT.DINF", &value)])).unwrap();
        let mut devices = conf.pad_devices().unwrap();
        assert_eq!(devices.registered[0].address, [1, 2, 3, 4, 5, 6]);
        assert_eq!(devices.active[0].address[0], (1 + 10 * 70) as u8);
        assert_eq!(devices.unknown.name[63], (PadDevices::SIZE - 1) as u8);
        assert_eq!(devices.encode(), value[2..]);
        devices.registered_count = 11;
        assert_eq!(conf.set_pad_devices(&devices), Err(Error::BadValue));
        devices.registered_count = 10;
        conf.set_pad_devices(&devices).unwrap();
        assert_eq!(conf.pad_devices(), Ok(devices));

        let guests: Vec<u8> = (0..PadGuests::SIZE).map(|i| i as u8).collect();
        let parsed = PadGuests::parse(&guests).unwrap();
        assert_eq!(parsed.guests[0].link_key[0], 71);
        assert_eq!(parsed.encode(), guests);
    }

    #[test]
    fn text_is_decoded() {
        let mut plain = b"AREA=EUR\r\nMODEL=RVL-001(EUR)\r\nVIDEO=PAL\r\nGAME=EU\r\n".to_vec();
        plain.resize(TEXT_SIZE, 0);
        // Encoding and decoding are the same operation.
        let encoded = Text::parse(plain.clone()).unwrap().0;
        assert_eq!(
            encoded[..4],
            [b'A' ^ 0xfa, b'R' ^ 0xf4, b'E' ^ 0xe9, b'A' ^ 0xd3]
        );
        let text = Text::parse(encoded).unwrap();
        assert_eq!(text.area(), Ok(Area::Europe));
        assert_eq!(text.region(), Ok(Region::Europe));
        assert_eq!(text.video(), Ok(Video::Pal));
        assert_eq!(text.get("MODEL"), Ok("RVL-001(EUR)"));
        assert_eq!(text.get("MODE"), Err(Error::NotFound));
    }
}
