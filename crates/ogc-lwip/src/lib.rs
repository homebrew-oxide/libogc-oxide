// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! TCP/IP stack for the GameCube with its broadband adapter driver.
//!
//! [`Stack`] holds the whole state of the network: interfaces, the ARP table,
//! connections and sockets. It never touches hardware and never waits. Frames go
//! in with [`Stack::receive`], come out of [`Stack::next_frame`], and
//! [`Stack::poll`] runs the timers.
//!
//! [`Sockets`] adds calls that wait. It needs a [`Shared`] stack, which is either
//! [`Local`] for programs with a single thread, or something that locks the stack
//! and lets another thread serve the adapter.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod addr;
mod arp;
pub mod bba;
pub mod blocking;
pub mod checksum;
mod config;
pub mod dhcp;
mod error;
mod icmp;
mod interface;
mod ip;
mod packet;
mod platform;
mod raw;
pub mod socket;
mod stack;
pub mod stats;
mod table;
pub mod tcp;
mod udp;
pub mod wire;

pub use blocking::Sockets;
pub use config::Config;
pub use error::{Discard, Error};
pub use interface::{Addresses, Interface, InterfaceFlags, InterfaceId};
pub use packet::{Layer, Packet};
pub use platform::{Clock, Link, Local, Random, Shared, Sleep, flush, pump};
pub use raw::RawId;
pub use socket::Socket;
pub use stack::Stack;
pub use tcp::{ListenerId, TcpId};
pub use udp::{UdpFlags, UdpId};
