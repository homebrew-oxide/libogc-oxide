// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Settings that the GameCube keeps in battery backed memory.

/// Size of the settings in bytes.
pub const SRAM_SIZE: usize = 64;

/// Language of the system menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Language {
    #[doc(alias = "SYS_LANG_ENGLISH")]
    English = 0,
    #[doc(alias = "SYS_LANG_GERMAN")]
    German = 1,
    #[doc(alias = "SYS_LANG_FRENCH")]
    French = 2,
    #[doc(alias = "SYS_LANG_SPANISH")]
    Spanish = 3,
    #[doc(alias = "SYS_LANG_ITALIAN")]
    Italian = 4,
    #[doc(alias = "SYS_LANG_DUTCH")]
    Dutch = 5,
}

/// Television standard the console was set up for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum VideoMode {
    #[doc(alias = "SYS_VIDEO_NTSC")]
    Ntsc = 0,
    #[doc(alias = "SYS_VIDEO_PAL")]
    Pal = 1,
    #[doc(alias = "SYS_VIDEO_MPAL")]
    Mpal = 2,
}

/// Speaker setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SoundMode {
    #[doc(alias = "SYS_SOUND_MONO")]
    Mono = 0,
    #[doc(alias = "SYS_SOUND_STEREO")]
    Stereo = 1,
}

const VIDEO_MODE_BITS: u8 = 0x03;
const SOUND_MODE_BIT: u8 = 0x04;
const BOOT_MENU_BIT: u8 = 0x40;
const PROGRESSIVE_BIT: u8 = 0x80;
const EURGB60_BIT: u8 = 0x40;

const CHECKSUM: usize = 0;
const COUNTER_BIAS: usize = 12;
const DISPLAY_OFFSET: usize = 16;
const NTD: usize = 17;
const LANGUAGE: usize = 18;
const FLAGS: usize = 19;
const FLASH_ID: usize = 20;
const WIRELESS_PAD: usize = 48;
const DRIVE_ERROR: usize = 56;
const FLASH_ID_CHECKSUM: usize = 58;
const GBS: usize = 60;

/// The settings as they are stored.
///
/// Setters remember the first byte that has to be written back.
#[doc(alias = "syssram")]
#[doc(alias = "_syssram")]
#[doc(alias = "syssramex")]
#[doc(alias = "_syssramex")]
#[doc(alias = "_sramcntrl")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sram {
    bytes: [u8; SRAM_SIZE],
    dirty: usize,
}

impl Sram {
    /// Wraps settings that were read from the device.
    pub const fn new(bytes: [u8; SRAM_SIZE]) -> Sram {
        Sram {
            bytes,
            dirty: SRAM_SIZE,
        }
    }

    /// Offset and bytes that differ from the device, if any.
    pub fn unsaved(&self) -> Option<(usize, &[u8])> {
        (self.dirty < SRAM_SIZE).then(|| (self.dirty, &self.bytes[self.dirty..]))
    }

    /// Declares that the device has the current contents.
    pub fn mark_saved(&mut self) {
        self.dirty = SRAM_SIZE;
    }

    fn u16(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    fn set(&mut self, at: usize, value: &[u8]) {
        let range = at..at + value.len();
        if self.bytes[range.clone()] == *value {
            return;
        }
        self.bytes[range].copy_from_slice(value);
        if at < FLASH_ID {
            if self.bytes[FLAGS] & VIDEO_MODE_BITS == 3 {
                self.bytes[FLAGS] &= !VIDEO_MODE_BITS;
            }
            let words = (COUNTER_BIAS..FLASH_ID).step_by(2).map(|at| self.u16(at));
            let (sum, inverse) = words.fold((0u16, 0u16), |(sum, inverse), word| {
                (sum.wrapping_add(word), inverse.wrapping_add(!word))
            });
            self.bytes[CHECKSUM..CHECKSUM + 2].copy_from_slice(&sum.to_be_bytes());
            self.bytes[CHECKSUM + 2..CHECKSUM + 4].copy_from_slice(&inverse.to_be_bytes());
            self.dirty = 0;
        } else {
            self.dirty = self.dirty.min(FLASH_ID);
        }
    }

    fn set_flag(&mut self, at: usize, mask: u8, value: u8) {
        self.set(at, &[self.bytes[at] & !mask | value & mask]);
    }

    /// Seconds to add to the real time clock.
    #[doc(alias = "SYS_GetCounterBias")]
    pub fn counter_bias(&self) -> u32 {
        u32::from(self.u16(COUNTER_BIAS)) << 16 | u32::from(self.u16(COUNTER_BIAS + 2))
    }

    /// Sets the offset of the real time clock.
    #[doc(alias = "SYS_SetCounterBias")]
    pub fn set_counter_bias(&mut self, bias: u32) {
        self.set(COUNTER_BIAS, &bias.to_be_bytes());
    }

    /// Horizontal position of the picture in pixels.
    #[doc(alias = "SYS_GetDisplayOffsetH")]
    pub fn display_offset(&self) -> i8 {
        self.bytes[DISPLAY_OFFSET] as i8
    }

    /// Sets the horizontal position of the picture.
    #[doc(alias = "SYS_SetDisplayOffsetH")]
    pub fn set_display_offset(&mut self, offset: i8) {
        self.set(DISPLAY_OFFSET, &[offset as u8]);
    }

    /// Whether a PAL console shows 60 Hz pictures.
    #[doc(alias = "SYS_GetEuRGB60")]
    pub fn eurgb60(&self) -> bool {
        self.bytes[NTD] & EURGB60_BIT != 0
    }

    /// Turns 60 Hz pictures on or off.
    #[doc(alias = "SYS_SetEuRGB60")]
    pub fn set_eurgb60(&mut self, on: bool) {
        self.set_flag(NTD, EURGB60_BIT, if on { !0 } else { 0 });
    }

    /// Language, or `None` for a value that no console sets.
    #[doc(alias = "SYS_GetLanguage")]
    pub fn language(&self) -> Option<Language> {
        Some(match self.bytes[LANGUAGE] {
            0 => Language::English,
            1 => Language::German,
            2 => Language::French,
            3 => Language::Spanish,
            4 => Language::Italian,
            5 => Language::Dutch,
            _ => return None,
        })
    }

    /// Sets the language.
    #[doc(alias = "SYS_SetLanguage")]
    pub fn set_language(&mut self, language: Language) {
        self.set(LANGUAGE, &[language as u8]);
    }

    /// Whether games may use progressive scan.
    #[doc(alias = "SYS_GetProgressiveScan")]
    pub fn progressive_scan(&self) -> bool {
        self.bytes[FLAGS] & PROGRESSIVE_BIT != 0
    }

    /// Allows or forbids progressive scan.
    #[doc(alias = "SYS_SetProgressiveScan")]
    pub fn set_progressive_scan(&mut self, on: bool) {
        self.set_flag(FLAGS, PROGRESSIVE_BIT, if on { !0 } else { 0 });
    }

    /// Speaker setup.
    #[doc(alias = "SYS_GetSoundMode")]
    pub fn sound_mode(&self) -> SoundMode {
        if self.bytes[FLAGS] & SOUND_MODE_BIT != 0 {
            SoundMode::Stereo
        } else {
            SoundMode::Mono
        }
    }

    /// Changes the speaker setup.
    #[doc(alias = "SYS_SetSoundMode")]
    pub fn set_sound_mode(&mut self, mode: SoundMode) {
        self.set_flag(
            FLAGS,
            SOUND_MODE_BIT,
            if mode == SoundMode::Stereo { !0 } else { 0 },
        );
    }

    /// Television standard.
    #[doc(alias = "SYS_GetVideoMode")]
    pub fn video_mode(&self) -> VideoMode {
        match self.bytes[FLAGS] & VIDEO_MODE_BITS {
            1 => VideoMode::Pal,
            2 => VideoMode::Mpal,
            _ => VideoMode::Ntsc,
        }
    }

    /// Changes the television standard.
    #[doc(alias = "SYS_SetVideoMode")]
    pub fn set_video_mode(&mut self, mode: VideoMode) {
        self.set_flag(FLAGS, VIDEO_MODE_BITS, mode as u8);
    }

    /// Makes the console show its menu after the next reset.
    pub fn set_boot_to_menu(&mut self) {
        self.set_flag(FLAGS, BOOT_MENU_BIT, !0);
    }

    /// Identifier of the wireless controller that was last used on a port.
    #[doc(alias = "SYS_GetWirelessID")]
    pub fn wireless_id(&self, port: usize) -> u16 {
        self.u16(WIRELESS_PAD + 2 * (port & 3))
    }

    /// Remembers a wireless controller.
    #[doc(alias = "SYS_SetWirelessID")]
    pub fn set_wireless_id(&mut self, port: usize, id: u16) {
        self.set(WIRELESS_PAD + 2 * (port & 3), &id.to_be_bytes());
    }

    /// Settings of the Game Boy Player disc.
    #[doc(alias = "SYS_GetGBSMode")]
    pub fn gbs_mode(&self) -> u16 {
        self.u16(GBS)
    }

    /// Changes the settings of the Game Boy Player disc. Values out of range
    /// become zero.
    #[doc(alias = "SYS_SetGBSMode")]
    pub fn set_gbs_mode(&mut self, mode: u16) {
        let valid = mode >> 10 & 0x1f < 20 && mode >> 6 & 3 != 3 && mode & 0x3f < 60;
        self.set(GBS, &(if valid { mode } else { 0 }).to_be_bytes());
    }

    /// Unlock code of the memory card in a slot, or `None` if its checksum does
    /// not match.
    pub fn flash_id(&self, slot: usize) -> Option<[u8; 12]> {
        let slot = slot & 1;
        let id: [u8; 12] = core::array::from_fn(|i| self.bytes[FLASH_ID + 12 * slot + i]);
        (self.bytes[FLASH_ID_CHECKSUM + slot] == flash_id_checksum(&id)).then_some(id)
    }

    /// Remembers the unlock code of a memory card.
    pub fn set_flash_id(&mut self, slot: usize, id: &[u8; 12]) {
        let slot = slot & 1;
        self.set(FLASH_ID + 12 * slot, id);
        self.set(FLASH_ID_CHECKSUM + slot, &[flash_id_checksum(id)]);
    }

    /// Last serious error of the disc drive, see
    /// [`Status::short_code`](crate::dvd::Status::short_code).
    #[doc(alias = "dvderr_code")]
    pub fn drive_error(&self) -> u8 {
        self.bytes[DRIVE_ERROR]
    }

    /// Remembers an error of the disc drive.
    pub fn set_drive_error(&mut self, code: u8) {
        self.set(DRIVE_ERROR, &[code]);
    }
}

fn flash_id_checksum(id: &[u8; 12]) -> u8 {
    !id.iter().fold(0u8, |sum, b| sum.wrapping_add(*b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setters_update_the_checksum() {
        let mut sram = Sram::new([0; SRAM_SIZE]);
        assert_eq!(sram.unsaved(), None);
        sram.set_counter_bias(0x1234_5678);
        sram.set_display_offset(-2);
        sram.set_language(Language::French);
        sram.set_progressive_scan(true);
        sram.set_sound_mode(SoundMode::Stereo);
        let (offset, bytes) = sram.unsaved().unwrap();
        assert_eq!(offset, 0);
        let sum = 0x1234u16
            .wrapping_add(0x5678)
            .wrapping_add(0xfe00)
            .wrapping_add(0x0284);
        assert_eq!(bytes[..2], sum.to_be_bytes());
        assert_eq!(sram.counter_bias(), 0x1234_5678);
        assert_eq!(sram.display_offset(), -2);
        assert_eq!(sram.language(), Some(Language::French));
    }

    #[test]
    fn invalid_video_mode_becomes_ntsc() {
        let mut bytes = [0; SRAM_SIZE];
        bytes[FLAGS] = 3;
        let mut sram = Sram::new(bytes);
        sram.set_eurgb60(true);
        assert_eq!(sram.bytes[FLAGS], 0);
        assert!(sram.eurgb60());
    }

    #[test]
    fn extended_settings() {
        let mut sram = Sram::new([0; SRAM_SIZE]);
        sram.set_wireless_id(2, 0x8123);
        assert_eq!(sram.unsaved().unwrap().0, 20);
        assert_eq!(sram.bytes[52..54], [0x81, 0x23]);
        sram.set_gbs_mode(20 << 10);
        assert_eq!(sram.gbs_mode(), 0);
        sram.set_gbs_mode(19 << 10 | 2 << 6 | 59);
        assert_eq!(sram.gbs_mode(), 19 << 10 | 2 << 6 | 59);
        assert_eq!(sram.flash_id(1), None);
        sram.set_flash_id(1, &[7; 12]);
        assert_eq!(sram.flash_id(1), Some([7; 12]));
        sram.mark_saved();
        sram.set_wireless_id(2, 0x8123);
        assert_eq!(sram.unsaved(), None);
    }
}
