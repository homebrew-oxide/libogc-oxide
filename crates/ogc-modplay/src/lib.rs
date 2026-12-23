// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2002,2003, Christian Nowak <chnowak@web.de>
// SPDX-FileCopyrightText: Modified by Francisco Muñoz 'Hermes' MAY 2008

//! Player for MOD music with sound effects.
//!
//! [`Module::parse`] reads a file and [`Player`] turns it into samples. The
//! feature `aesnd` adds `Music`, which plays them on a GameCube, and the feature
//! `wii` does the same on a Wii.
//!
//! ```no_run
//! use ogc_modplay::{Clock, Module, Player, SampleRate};
//!
//! # let file: Vec<u8> = vec![];
//! let module = Module::parse(file)?;
//! let mut player = Player::new(module, SampleRate::Hz48000, Clock::Ntsc);
//! let mut samples = [0; 2048];
//! player.render(&mut samples);
//! # Ok::<(), ogc_modplay::ParseError>(())
//! ```

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod module;
#[cfg(feature = "aesnd")]
mod music;
mod player;

pub use module::{Cell, Instrument, LINES, Module, ParseError};
#[cfg(feature = "aesnd")]
pub use music::{Music, NoVoice};
pub use player::{Clock, MAX_VOICES, Player, SampleRate, TooManyVoices, Trigger, TriggerError};
