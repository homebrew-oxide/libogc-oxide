// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

use core::time::Duration;

use crate::Error;

/// Way to reach servers.
pub trait Network {
    type Stream: Stream;

    /// Opens a TCP connection to a server, given by its name or address.
    fn connect(&mut self, server: &str, port: u16, limit: Duration) -> Result<Self::Stream, Error>;
}

/// TCP connection. It ends when it is dropped.
///
/// Failures are reported as [`Error::Network`], also when nothing could be sent or
/// received before the time limit.
pub trait Stream {
    /// Sends some of the data and returns how much.
    fn send(&mut self, data: &[u8], limit: Duration) -> Result<usize, Error>;

    /// Receives some data and returns how much. 0 is the end of the stream.
    fn receive(&mut self, buffer: &mut [u8], limit: Duration) -> Result<usize, Error>;
}
