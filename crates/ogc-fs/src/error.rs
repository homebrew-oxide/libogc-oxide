// SPDX-License-Identifier: Zlib

use core::fmt;

pub type Result<T = (), E = Error> = core::result::Result<T, E>;

/// Why a file operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NotFound,
    AlreadyExists,
    /// A directory is needed here.
    NotADirectory,
    /// A file is needed here.
    IsADirectory,
    DirectoryNotEmpty,
    /// The path is not one that the device accepts.
    InvalidPath,
    NameTooLong,
    /// There is no device with this name, or none at all.
    NoDevice,
    /// A rename from one device to another.
    CrossesDevices,
    PermissionDenied,
    /// The device does not allow changes.
    ReadOnly,
    /// The file is not open for this operation.
    WrongMode,
    InvalidInput,
    NoSpace,
    /// The file does not fit into the memory of the console.
    NoMemory,
    Unsupported,
    /// The data on the device is damaged.
    Corrupted,
    /// The device failed or is no longer there.
    Io,
    /// Any other error of the device, with its own code.
    System(i32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "no such file or directory",
            Self::AlreadyExists => "the file or directory exists already",
            Self::NotADirectory => "not a directory",
            Self::IsADirectory => "is a directory",
            Self::DirectoryNotEmpty => "the directory is not empty",
            Self::InvalidPath => "invalid path",
            Self::NameTooLong => "the name is too long",
            Self::NoDevice => "no such device",
            Self::CrossesDevices => "the paths are on different devices",
            Self::PermissionDenied => "permission denied",
            Self::ReadOnly => "read-only file system",
            Self::WrongMode => "the file is not open for this operation",
            Self::InvalidInput => "invalid argument",
            Self::NoSpace => "no space left",
            Self::NoMemory => "not enough memory",
            Self::Unsupported => "not supported by the device",
            Self::Corrupted => "damaged data",
            Self::Io => "the device failed",
            Self::System(code) => return write!(f, "device error {code} ({code:#x})"),
        })
    }
}

impl core::error::Error for Error {}
