// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

use core::fmt;

/// Reason for a failure, with the codes of the C library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i8)]
pub enum Error {
    /// Out of memory or of slots.
    #[doc(alias = "ERR_MEM")]
    OutOfMemory = -1,
    /// The data does not fit and was cut.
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
    BadValue = -7,
    #[doc(alias = "ERR_ARG")]
    BadArgument = -8,
    #[doc(alias = "ERR_RTE")]
    Routing = -9,
    #[doc(alias = "ERR_USE")]
    InUse = -10,
    #[doc(alias = "ERR_IF")]
    Interface = -11,
    /// The packet is too short or its lengths do not add up.
    #[doc(alias = "ERR_PKTSIZE")]
    PacketSize = -17,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::OutOfMemory => "out of memory",
            Error::Buffer => "data does not fit",
            Error::Aborted => "connection aborted",
            Error::Reset => "connection reset",
            Error::Closed => "connection closed",
            Error::NotConnected => "not connected",
            Error::BadValue => "bad value",
            Error::BadArgument => "bad argument",
            Error::Routing => "routing problem",
            Error::InUse => "already in use",
            Error::Interface => "transport failed",
            Error::PacketSize => "bad packet size",
        })
    }
}

impl core::error::Error for Error {}
