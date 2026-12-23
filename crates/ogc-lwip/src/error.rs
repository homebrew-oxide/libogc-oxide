// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use core::fmt;

/// Reason why an operation failed.
#[doc(alias = "err_t")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i8)]
pub enum Error {
    #[doc(alias = "ERR_MEM")]
    OutOfMemory = -1,
    #[doc(alias = "ERR_BUF")]
    Buffer = -2,
    #[doc(alias = "ERR_ABRT")]
    Aborted = -3,
    #[doc(alias = "ERR_RST")]
    Reset = -4,
    #[doc(alias = "ERR_CLSD")]
    Closed = -5,
    #[doc(alias = "ERR_CONN")]
    NotConnected = -6,
    #[doc(alias = "ERR_VAL")]
    InvalidValue = -7,
    #[doc(alias = "ERR_ARG")]
    InvalidArgument = -8,
    #[doc(alias = "ERR_RTE")]
    NoRoute = -9,
    #[doc(alias = "ERR_USE")]
    AddressInUse = -10,
    #[doc(alias = "ERR_IF")]
    Interface = -11,
    #[doc(alias = "ERR_ISCONN")]
    AlreadyConnected = -12,
    /// The operation has to wait, but the socket does not allow it.
    WouldBlock = -13,
    /// The connection attempt is still running.
    InProgress = -14,
    /// The handle belongs to a socket that was closed.
    NotASocket = -15,
    /// All sockets are in use.
    TooManySockets = -16,
    /// The socket type does not have this option.
    UnsupportedOption = -17,
    /// No DHCP server offered an address in time.
    NoAddress = -18,
}

impl fmt::Display for Error {
    #[doc(alias = "lwip_strerr")]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OutOfMemory => "out of memory",
            Self::Buffer => "buffer error",
            Self::Aborted => "connection aborted",
            Self::Reset => "connection reset",
            Self::Closed => "connection closed",
            Self::NotConnected => "not connected",
            Self::InvalidValue => "invalid value",
            Self::InvalidArgument => "invalid argument",
            Self::NoRoute => "no route to the host",
            Self::AddressInUse => "address in use",
            Self::Interface => "network interface error",
            Self::AlreadyConnected => "already connected",
            Self::WouldBlock => "operation would block",
            Self::InProgress => "connection attempt in progress",
            Self::NotASocket => "not a socket",
            Self::TooManySockets => "too many open sockets",
            Self::UnsupportedOption => "socket option not supported",
            Self::NoAddress => "no address from a DHCP server",
        })
    }
}

impl core::error::Error for Error {}

/// Reason why a received packet was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Discard {
    /// A header or a length field asks for more data than the packet has.
    Truncated,
    /// A checksum does not match.
    Checksum,
    /// A header field has an impossible value.
    Malformed,
    /// Nothing here handles the protocol or the port.
    Unsupported,
    /// The packet is for another host.
    NotForUs,
    /// There is no room to store the packet.
    NoMemory,
}

impl fmt::Display for Discard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Truncated => "packet is too short",
            Self::Checksum => "checksum mismatch",
            Self::Malformed => "malformed header",
            Self::Unsupported => "no handler for the packet",
            Self::NotForUs => "packet for another host",
            Self::NoMemory => "no room for the packet",
        })
    }
}

impl core::error::Error for Discard {}
