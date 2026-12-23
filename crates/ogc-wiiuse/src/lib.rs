// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

//! Wii Remotes, their extensions and the Balance Board.
//!
//! [`Remote`] speaks the protocol of one remote and does no input or output of
//! its own. [`wpad`] joins up to six of them with the Bluetooth stack from
//! [`ogc_bt`] and remembers which remotes belong to the console.
//!
//! Reports come from the air. Broken ones are dropped with an [`Error`].

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod buttons;
mod dynamics;
mod error;
mod expansion;
mod ir;
pub mod protocol;
mod remote;
pub mod speaker;
pub mod wpad;

pub use buttons::{Buttons, ClassicButtons, GuitarButtons, Keys, NunchukButtons};
pub use dynamics::{Calibration, Joystick, Orientation, Point, Vector};
pub use error::Error;
pub use expansion::{
    BalanceBoard, Classic, ClassicKind, Corners, Expansion, ExpansionKind, Guitar, MotionPlus,
    Nunchuk, TouchBar,
};
pub use ir::{Aspect, Dot, Ir, SensorBar, SensorBarPosition};
pub use remote::{Contents, Event, Leds, OPTIONS, Options, Remote, ReportData, State};

/// Version of wiiuse that the crate stems from.
#[doc(alias("WIIUSE_VERSION", "wiiuse_version"))]
pub const VERSION: &str = "0.12";
