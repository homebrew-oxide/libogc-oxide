// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! Client for files on Windows and Samba servers.
//!
//! It speaks SMB 1 with the dialect "NT LM 0.12", which servers of today only
//! accept when that is turned on in their settings. Passwords are never sent, but
//! anyone who listens can guess them from the login (NTLM v1). Use it in networks
//! that you trust.
//!
//! [`Client`] works on top of a [`Network`], and [`Share`] makes a file system of it.
//! With the feature `ogc` the client uses the sockets of the system library, and
//! `mount` gives a share a name for its module `fs`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod client;
mod des;
mod error;
mod md4;
mod message;
mod netbios;
mod network;
mod ntlm;
mod session;
mod share;
#[cfg(feature = "ogc")]
mod sockets;

pub use client::{Client, File, Login, Search};
pub use error::{Error, Status};
pub use network::{Network, Stream};
pub use session::{Access, Attributes, DiskSpace, Entry, FileTime, OpenMode, Sharing};
pub use share::{Share, ShareFile};
#[cfg(feature = "ogc")]
pub use sockets::*;
