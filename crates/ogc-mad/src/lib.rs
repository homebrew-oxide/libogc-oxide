// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

//! MPEG audio decoder for layers I, II and III, the last of which is MP3.
//!
//! A [`Stream`] holds the data, a [`Frame`] decodes it piece by piece and a [`Synth`]
//! makes the samples. [`decode`] does the same with a [`Handler`]. The feature `asnd`
//! adds `Player`, which plays a stream on a GameCube, and the feature `wii` does the
//! same on a Wii.
//!
//! ```
//! use ogc_mad::{Error, Frame, GUARD_LEN, Stream, Synth};
//!
//! # let file: Vec<u8> = vec![];
//! let mut stream = Stream::new(file);
//! stream.push(&[0; GUARD_LEN]);
//! let mut frame = Frame::new();
//! let mut synth = Synth::new();
//! loop {
//!     match frame.decode(&mut stream) {
//!         Ok(()) => {
//!             let pcm = synth.render(&frame);
//!             let left = pcm.channel(0).unwrap().iter().map(|sample| sample.to_i16());
//!         }
//!         Err(error) if error.is_recoverable() => {}
//!         Err(_) => break,
//!     }
//! }
//! ```
//!
//! Broken streams lead to errors and never to a panic.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bits;
mod decoder;
mod fixed;
mod frame;
mod header;
mod huffman;
mod imdct;
mod layer12;
mod layer3;
#[cfg(feature = "asnd")]
mod player;
mod stream;
mod synth;
mod timer;

pub use bits::BitReader;
pub use decoder::{Broken, Flow, Handler, decode};
pub use fixed::Fixed;
pub use frame::{Frame, Subbands};
pub use header::{Emphasis, Flags, Header, Layer, Mode};
#[cfg(feature = "asnd")]
pub use player::Player;
pub use stream::{Error, GUARD_LEN, Options, Stream};
pub use synth::{Pcm, Synth};
pub use timer::{TimeCode, Timer, Unit};
