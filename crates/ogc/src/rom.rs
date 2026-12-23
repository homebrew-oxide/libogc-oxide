// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! The chip that holds the clock, the settings of the GameCube and the fonts.

use alloc::vec;
use core::time::Duration;

use ogc_core::rom_font::{Encoding, RomFont};
use ogc_core::sram::{SRAM_SIZE, Sram};
use ogc_hw::cache;
use ogc_hw::interrupt::IrqCell;

use crate::exi::{self, Bus, Channel, Device, Speed};
use crate::time::{self, CLOCK};
use crate::video;

const CLOCK_READ: u32 = 0x2000_0000;
const SRAM_READ: u32 = 0x2000_0100;
const SRAM_WRITE: u32 = 0xa000_0100;

static SETTINGS: IrqCell<Sram> = IrqCell::new(Sram::new([0; SRAM_SIZE]));

fn lock() -> Bus {
    exi::lock(Channel::Zero, Device::One)
}

/// Reads from the boot ROM.
#[doc(alias = "__SYS_ReadROM")]
pub fn read_rom(mut offset: u32, mut data: &mut [u8]) {
    const PAGE: usize = 1024;
    while !data.is_empty() {
        let len = (PAGE - offset as usize % PAGE).min(data.len());
        let (part, rest) = data.split_at_mut(len);
        let mut bus = lock();
        let mut rom = bus.select(Speed::Mhz32).expect("nothing else uses the bus");
        rom.command(offset << 6);
        rom.read(part);
        offset += len as u32;
        data = rest;
    }
}

/// Encoding of the built-in font of this console.
#[doc(alias = "SYS_GetFontEncoding")]
pub fn font_encoding() -> Encoding {
    if video::is_japanese() {
        Encoding::Sjis
    } else {
        Encoding::Ansi
    }
}

/// Loads the font that is built into the console. An emulator may have none.
#[doc(alias = "SYS_InitFont")]
#[doc(alias = "__SYS_LoadFont")]
pub fn load_font() -> Option<RomFont> {
    let (offset, len) = font_encoding().rom_range();
    let mut data = vec![0; len];
    read_rom(offset, &mut data);
    let font = RomFont::unpack(&data)?;
    cache::store_slice(font.image());
    Some(font)
}

/// Reads the counter of the clock chip in seconds.
#[doc(alias = "__SYS_GetRTC")]
#[doc(alias = "__getrtc")]
pub fn clock_counter() -> Option<u32> {
    let read = || {
        let mut bus = lock();
        let mut chip = bus.select(Speed::Mhz8)?;
        chip.command(CLOCK_READ);
        Some(chip.read_word())
    };
    // The counter may change while it is read.
    for _ in 0..16 {
        let value = read()?;
        if read()? == value {
            return Some(value);
        }
    }
    None
}

/// Sets the time base to the time of the clock chip.
#[doc(alias = "__SYS_SetBootTime")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn set_boot_time() {
    let Some(counter) = clock_counter() else {
        return;
    };
    #[cfg(feature = "wii")]
    let bias = crate::conf::counter_bias().unwrap_or(0);
    #[cfg(not(feature = "wii"))]
    let bias = settings().counter_bias();
    let seconds = Duration::from_secs(counter.wrapping_add(bias).into());
    time::set_clock(CLOCK.duration_to_ticks(seconds));
    exi::reset_probe();
}

/// Settings that the console keeps while it is off. The Wii only uses them for
/// GameCube games.
#[doc(alias = "__SYS_LockSram")]
#[doc(alias = "__SYS_LockSramEx")]
pub fn settings() -> Sram {
    SETTINGS.with(|s| s.clone())
}

/// Changes the settings and saves them. Returns whether they are saved already.
/// If the bus is in use, that happens when it is released.
#[doc(alias = "__SYS_UnlockSram")]
#[doc(alias = "__SYS_UnlockSramEx")]
pub fn update_settings(change: impl FnOnce(&mut Sram)) -> bool {
    SETTINGS.with(change);
    save()
}

/// Whether all changes to the settings are saved.
#[doc(alias = "__SYS_SyncSram")]
pub fn settings_saved() -> bool {
    SETTINGS.with(|s| s.unsaved().is_none())
}

#[doc(alias = "__sram_write")]
fn save() -> bool {
    if settings_saved() {
        return true;
    }
    let bus = exi::try_lock_or_notify(Channel::Zero, Device::One, |_, _| {
        save();
    });
    let Some(mut bus) = bus else { return false };
    let Some(mut chip) = bus.select(Speed::Mhz8) else {
        return false;
    };
    let mut data = [0; SRAM_SIZE];
    let range = SETTINGS.with(|s| {
        let (offset, bytes) = s.unsaved()?;
        data[offset..offset + bytes.len()].copy_from_slice(bytes);
        let range = offset..offset + bytes.len();
        s.mark_saved();
        Some(range)
    });
    let Some(range) = range else { return true };
    chip.command(SRAM_WRITE + ((range.start as u32) << 6));
    // Single words, because this may run in a handler, which cannot wait for DMA.
    for word in data[range].chunks(4) {
        chip.write(word);
    }
    true
}

/// Reads the settings from the chip.
#[doc(alias = "__sram_init")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn init() {
    let mut data = [0; SRAM_SIZE];
    {
        let mut bus = lock();
        let Some(mut chip) = bus.select(Speed::Mhz8) else {
            return;
        };
        chip.command(SRAM_READ);
        chip.read(&mut data);
    }
    SETTINGS.with(|s| *s = Sram::new(data));
    // Replaces an invalid mode with the default.
    update_settings(|s| s.set_gbs_mode(s.gbs_mode()));
}
