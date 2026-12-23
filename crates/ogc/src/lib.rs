// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! System library for GameCube and Wii homebrew.
//!
//! Programs declare their main function with [`entry!`]. Without the feature
//! `wii` the crate targets the GameCube.
//!
//! On a console the crate provides the global allocator and the panic handler.

#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

#[cfg(feature = "wii")]
pub mod aes;
#[cfg(not(feature = "wii"))]
pub mod aram;
pub mod audio;
#[cfg(not(feature = "wii"))]
pub mod bba;
pub mod card;
#[cfg(feature = "wii")]
pub mod conf;
pub mod console;
pub mod debug;
pub mod dsp;
#[cfg(not(feature = "wii"))]
pub mod dvd;
#[cfg(feature = "wii")]
pub mod es;
pub mod exi;
pub mod fs;
pub mod gx;
pub mod heap;
#[cfg(feature = "wii")]
pub mod ios;
#[cfg(feature = "wii")]
pub mod ipc;
#[cfg(feature = "wii")]
pub mod isfs;
#[allow(unsafe_code)]
mod kernel;
#[cfg(feature = "wii")]
pub mod network;
pub mod pad;
#[cfg(target_arch = "powerpc")]
pub mod panic;
pub mod report;
mod rom;
#[cfg(feature = "wii")]
pub mod sha;
pub mod si;
mod start;
#[cfg(feature = "wii")]
pub mod stm;
pub mod sync;
pub mod system;
pub mod thread;
pub mod time;
#[cfg(feature = "wii")]
pub mod usb;
#[cfg(feature = "wii")]
pub mod usb_mouse;
#[cfg(feature = "wii")]
pub mod usb_storage;
pub mod usbgecko;
pub mod video;
#[cfg(feature = "wii")]
pub mod wiilaunch;
#[cfg(feature = "wii")]
pub mod wireless;

pub use ogc_core::disc;
pub use ogc_core::rnc;
pub use ogc_gu as gu;
pub use ogc_hw as hw;
#[cfg(not(feature = "wii"))]
pub use ogc_lwip as lwip;
pub use ogc_tpl as tpl;
