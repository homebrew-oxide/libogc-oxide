// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use core::fmt;

/// Reason why a remote cannot do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NotConnected,
    /// Too many commands wait for an answer.
    QueueFull,
    /// The data for a command is empty or too long.
    BadLength,
    /// The report is shorter than its kind demands.
    ShortReport,
    /// The remote sent a report of an unknown kind.
    UnknownReport(u8),
    /// The remote answered something that was not asked.
    Unexpected,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotConnected => f.write_str("remote is not connected"),
            Error::QueueFull => f.write_str("too many commands are waiting"),
            Error::BadLength => f.write_str("data is empty or too long"),
            Error::ShortReport => f.write_str("report is too short"),
            Error::UnknownReport(kind) => write!(f, "unknown report {kind:#04x}"),
            Error::Unexpected => f.write_str("answer without a question"),
        }
    }
}

impl core::error::Error for Error {}
