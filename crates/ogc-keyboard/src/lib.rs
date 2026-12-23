// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008, 2009 DAVY Guillaume, Brian Johnson, dhewg

//! USB keyboards and key maps for the Wii.
//!
//! [`Keyboard`] turns the reports of a keyboard into events with the symbols of
//! a [`Layout`]. The feature `wii` adds `Keyboards`, which finds the keyboard of
//! the console and reads its reports.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod compose;
#[cfg(feature = "wii")]
mod console;
mod keyboard;
mod layout;
mod maps;
mod report;
mod symbol;

#[cfg(feature = "wii")]
pub use console::Keyboards;
pub use keyboard::{Event, Key, Keyboard, Leds, Modifiers};
pub use layout::{Encoding, KeySymbols, Layout, Variant};
pub use report::{KeyboardInterface, REPORT_LEN};
pub use symbol::{Group, Symbol};
