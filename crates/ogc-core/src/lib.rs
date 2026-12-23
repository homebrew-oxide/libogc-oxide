// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)
// SPDX-FileCopyrightText: Copyright fincs, devkitPro
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Hector Martin (marcan)

//! Hardware independent logic of the GameCube and Wii system library.
//!
//! Everything here works on plain values and slices: scheduling decisions, timing
//! tables, file system structures, command encodings and message layouts. The
//! `ogc` crate connects it to the hardware.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod aram;
pub mod audio;
pub mod bootinfo;
pub mod card;
pub mod clock;
pub mod color;
pub mod console;
pub mod disc;
pub mod dsp;
pub mod dvd;
mod font;
pub mod ipc;
pub mod mass_storage;
pub mod mouse;
pub mod nand;
pub mod net;
pub mod noise;
pub mod pad;
pub mod rnc;
pub mod rom_font;
pub mod sched;
pub mod si;
pub mod sram;
pub mod sysconf;
pub mod timer;
pub mod title;
pub mod usb;
pub mod video;
pub mod wireless;
pub mod yay0;
