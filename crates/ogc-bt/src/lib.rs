// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

//! Bluetooth stack for the Wii with support for human interface devices.
//!
//! [`Stack`] holds the whole state and never waits. Packets from the controller
//! go in with [`Stack::handle_event`] and [`Stack::handle_acl`], packets to the
//! controller leave through a [`Transport`], and [`Stack::poll_event`] tells
//! what happened. Drain the events after every packet, because some of them ask
//! for an answer.
//!
//! The feature `wii` adds the transport for the controller in the console.
//!
//! Every packet from the air is untrusted. Broken ones are dropped with an error
//! and leave the stack in a working state.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod address;
mod error;
pub mod hci;
pub mod hidp;
pub mod l2cap;
mod reader;
mod stack;
pub mod transport;
#[cfg(feature = "wii")]
pub mod usb;

pub use address::Address;
pub use error::Error;
pub use stack::{Channel, ConnectionId, Event, FirmwarePatch, Operation, Options, PairMode, Stack};
pub use transport::Transport;
