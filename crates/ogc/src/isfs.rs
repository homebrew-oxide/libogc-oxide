// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! Files in the flash memory of the console.
//!
//! Functions return a [`Request`]: [`wait`](Request::wait) sleeps until the
//! service is done, and [`then`](Request::then) calls a function.
//!
//! [`Flash`] connects this module to [`fs`](crate::fs).

use alloc::string::String;
use alloc::vec::Vec;

use ogc_core::nand::{NAME_SIZE, split_names};
use ogc_hw::interrupt::IrqCell;

pub use ogc_core::nand::{Attributes, Permission, Stats};

pub use flash::{Flash, FlashFile};

use crate::ipc::{self, Device, DmaBuf, Error, Fd, Mode, Reply, Request, Result, Whence};

pub(crate) mod flash;

/// Error codes of this module.
pub mod error {
    use super::Error;

    #[doc(alias = "ISFS_ENOMEM")]
    pub const NO_MEMORY: Error = Error(-22);
    /// An argument is invalid, or [`init`](super::init) was not called.
    #[doc(alias = "ISFS_EINVAL")]
    pub const INVALID: Error = Error(-101);
}

/// Commands of the service.
#[allow(dead_code)]
mod command {
    pub const FORMAT: u32 = 1;
    pub const GET_STATS: u32 = 2;
    pub const CREATE_DIR: u32 = 3;
    pub const READ_DIR: u32 = 4;
    pub const SET_ATTRIBUTES: u32 = 5;
    pub const GET_ATTRIBUTES: u32 = 6;
    pub const DELETE: u32 = 7;
    pub const RENAME: u32 = 8;
    pub const CREATE_FILE: u32 = 9;
    pub const SET_FILE_VERSION_CONTROL: u32 = 10;
    pub const GET_FILE_STATS: u32 = 11;
    pub const GET_USAGE: u32 = 12;
    pub const SHUT_DOWN: u32 = 13;
}

static DEVICE: IrqCell<Option<Device>> = IrqCell::new(None);

/// Connects to the service.
#[doc(alias = "ISFS_Initialize")]
pub fn init() -> Result<()> {
    if DEVICE.with(|d| d.as_ref().is_some_and(|d| !d.is_stale())) {
        return Ok(());
    }
    let device = ipc::open("/dev/fs", Mode::None)?;
    let old = DEVICE.with(|d| d.replace(device));
    drop(old);
    Ok(())
}

/// Ends the connection.
#[doc(alias = "ISFS_Deinitialize")]
pub fn close() {
    // Closing sleeps, so it must happen outside of the cell.
    let device = DEVICE.with(Option::take);
    drop(device);
}

/// Connects again if there is a connection, to use new permissions.
pub(crate) fn reopen() {
    if DEVICE.with(|d| d.is_some()) {
        close();
        // Later calls fail when this does not work.
        let _ = init();
    }
}

fn device() -> Result<Fd> {
    DEVICE
        .with(|d| d.as_ref().map(Device::fd))
        .ok_or(error::INVALID)
}

fn path_buffer(path: &str) -> Result<DmaBuf> {
    ipc::path_buffer(path).map_err(|_| error::INVALID)
}

fn or_failed<T>(request: Result<Request<T>>) -> Request<T> {
    request.unwrap_or_else(Request::failed)
}

fn ioctl(fd: Fd, command: u32, input: DmaBuf, output: DmaBuf) -> Request<Reply> {
    // SAFETY: the service only uses the buffers, no command takes an address.
    #[allow(unsafe_code)]
    unsafe {
        fd.ioctl_request(command, input, output)
    }
}

fn ioctlv(fd: Fd, command: u32, inputs: Vec<DmaBuf>, outputs: Vec<DmaBuf>) -> Request<Reply> {
    // SAFETY: the service only uses the buffers, no command takes an address.
    #[allow(unsafe_code)]
    unsafe {
        fd.ioctlv_request(command, inputs, outputs)
    }
}

/// Request without an answer other than its success.
fn action(command: u32, input: Result<DmaBuf>) -> Request<()> {
    or_failed((|| {
        let request = ioctl(device()?, command, input?, ipc::buffer(0));
        Ok(request.decode(|reply| reply.result.map(drop)))
    })())
}

fn number(buf: &[u8]) -> u32 {
    buf.first_chunk().copied().map_or(0, u32::from_be_bytes)
}

/// Start of the first output with a known size.
fn output<const N: usize>(reply: Reply) -> Result<[u8; N]> {
    reply.result?;
    reply.outputs[0]
        .first_chunk()
        .copied()
        .ok_or(error::INVALID)
}

/// Erases all files. The console does not start any more after that.
#[doc(alias = "ISFS_Format")]
#[doc(alias = "ISFS_FormatAsync")]
pub fn format() -> Request<()> {
    action(command::FORMAT, Ok(ipc::buffer(0)))
}

/// Use of the whole flash memory.
#[doc(alias = "ISFS_GetStats")]
#[doc(alias = "ISFS_GetStatsAsync")]
pub fn stats() -> Request<Stats> {
    or_failed(device().map(|fd| {
        ioctl(
            fd,
            command::GET_STATS,
            ipc::buffer(0),
            ipc::buffer(Stats::SIZE),
        )
        .decode(|reply| output(reply).map(|bytes| Stats::decode(&bytes)))
    }))
}

fn attributes_buffer(path: &str, attributes: &Attributes) -> Result<DmaBuf> {
    path_buffer(path)?;
    Ok(ipc::buffer_of(&attributes.encode(path)))
}

/// Creates a directory. The owner and group are those of the running title.
#[doc(alias = "ISFS_CreateDir")]
#[doc(alias = "ISFS_CreateDirAsync")]
pub fn create_dir(path: &str, attributes: &Attributes) -> Request<()> {
    action(command::CREATE_DIR, attributes_buffer(path, attributes))
}

/// Creates an empty file. The owner and group are those of the running title.
#[doc(alias = "ISFS_CreateFile")]
#[doc(alias = "ISFS_CreateFileAsync")]
pub fn create_file(path: &str, attributes: &Attributes) -> Request<()> {
    action(command::CREATE_FILE, attributes_buffer(path, attributes))
}

/// Changes the owner and permissions.
#[doc(alias = "ISFS_SetAttr")]
#[doc(alias = "ISFS_SetAttrAsync")]
pub fn set_attributes(path: &str, attributes: &Attributes) -> Request<()> {
    action(command::SET_ATTRIBUTES, attributes_buffer(path, attributes))
}

/// Owner and permissions of a file or directory.
#[doc(alias = "ISFS_GetAttr")]
#[doc(alias = "ISFS_GetAttrAsync")]
pub fn attributes(path: &str) -> Request<Attributes> {
    or_failed((|| {
        let out = ipc::buffer(Attributes::SIZE);
        let request = ioctl(device()?, command::GET_ATTRIBUTES, path_buffer(path)?, out);
        Ok(request.decode(|reply| output(reply).map(|bytes| Attributes::decode(&bytes))))
    })())
}

/// Deletes a file or a directory with its contents.
#[doc(alias = "ISFS_Delete")]
#[doc(alias = "ISFS_DeleteAsync")]
pub fn delete(path: &str) -> Request<()> {
    action(command::DELETE, path_buffer(path))
}

/// Moves a file or directory.
#[doc(alias = "ISFS_Rename")]
#[doc(alias = "ISFS_RenameAsync")]
pub fn rename(from: &str, to: &str) -> Request<()> {
    let paths = || {
        let mut paths = ipc::buffer(2 * ipc::MAX_PATH);
        let (first, second) = paths.split_at_mut(ipc::MAX_PATH);
        first.copy_from_slice(&path_buffer(from)?);
        second.copy_from_slice(&path_buffer(to)?);
        Ok(paths)
    };
    action(command::RENAME, paths())
}

/// Number of entries in a directory.
pub fn dir_len(path: &str) -> Request<u32> {
    or_failed((|| {
        let inputs = Vec::from([path_buffer(path)?]);
        let outputs = Vec::from([ipc::buffer(4)]);
        let request = ioctlv(device()?, command::READ_DIR, inputs, outputs);
        Ok(request.decode(|reply| output(reply).map(u32::from_be_bytes)))
    })())
}

/// Names in a directory, up to a number of them. [`dir_len`] returns how many
/// there are.
#[doc(alias = "ISFS_ReadDir")]
#[doc(alias = "ISFS_ReadDirAsync")]
pub fn read_dir(path: &str, max: u32) -> Request<Vec<String>> {
    or_failed((|| {
        let count = ipc::buffer_of(&max.to_be_bytes());
        let inputs = Vec::from([path_buffer(path)?, count]);
        let outputs = Vec::from([ipc::buffer(max as usize * NAME_SIZE), ipc::buffer(4)]);
        let request = ioctlv(device()?, command::READ_DIR, inputs, outputs);
        Ok(request.decode(|reply| {
            reply.result?;
            Ok(split_names(
                &reply.outputs[0],
                number(&reply.outputs[1]) as usize,
            ))
        }))
    })())
}

/// Space that a directory uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    /// Clusters of 16 KB.
    pub clusters: u32,
    /// Files and directories.
    pub files: u32,
}

/// Space that a directory uses with everything in it.
#[doc(alias = "ISFS_GetUsage")]
#[doc(alias = "ISFS_GetUsageAsync")]
pub fn usage(path: &str) -> Request<Usage> {
    or_failed((|| {
        let inputs = Vec::from([path_buffer(path)?]);
        let outputs = Vec::from([ipc::buffer(4), ipc::buffer(4)]);
        let request = ioctlv(device()?, command::GET_USAGE, inputs, outputs);
        Ok(request.decode(|reply| {
            reply.result?;
            Ok(Usage {
                clusters: number(&reply.outputs[0]),
                files: number(&reply.outputs[1]),
            })
        }))
    })())
}

/// Size of a file and the position in it.
#[doc(alias = "fstats")]
#[doc(alias = "_fstats")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStats {
    #[doc(alias = "file_length")]
    pub len: u32,
    #[doc(alias = "file_pos")]
    pub position: u32,
}

/// Open file. It closes when it is dropped.
#[derive(Debug)]
pub struct File(Device);

/// Opens a file.
#[doc(alias = "ISFS_Open")]
#[doc(alias = "ISFS_OpenAsync")]
pub fn open(path: &str, mode: Mode) -> Request<File> {
    // A device path would reach a service with commands that are not safe.
    if path.starts_with("/dev") || device().is_err() {
        return Request::failed(error::INVALID);
    }
    ipc::open_as(path, mode)
}

impl From<Device> for File {
    fn from(device: Device) -> File {
        File(device)
    }
}

impl File {
    /// Reads up to `data.len()` bytes and returns how many there were.
    #[doc(alias = "ISFS_Read")]
    pub fn read(&mut self, data: &mut [u8]) -> Result<u32> {
        if data.is_empty() {
            return Err(error::INVALID);
        }
        self.0.read(data)
    }

    /// Same as [`read`](Self::read) as a request, which returns the bytes.
    #[doc(alias = "ISFS_ReadAsync")]
    pub fn read_request(&mut self, len: usize) -> Request<DmaBuf> {
        self.0.read_request(len)
    }

    /// Writes bytes and returns how many were written.
    #[doc(alias = "ISFS_Write")]
    pub fn write(&mut self, data: &[u8]) -> Result<u32> {
        if data.is_empty() {
            return Err(error::INVALID);
        }
        self.0.write(data)
    }

    /// Same as [`write`](Self::write) as a request.
    #[doc(alias = "ISFS_WriteAsync")]
    pub fn write_request(&mut self, data: DmaBuf) -> Request<u32> {
        self.0.write_request(data)
    }

    /// Moves the position and returns the new one.
    #[doc(alias = "ISFS_Seek")]
    #[doc(alias = "ISFS_SeekAsync")]
    pub fn seek(&mut self, to: i32, whence: Whence) -> Request<u32> {
        self.0.seek_request(to, whence)
    }

    /// Size of the file and the position in it.
    #[doc(alias = "ISFS_GetFileStats")]
    #[doc(alias = "ISFS_GetFileStatsAsync")]
    pub fn stats(&self) -> Request<FileStats> {
        ioctl(
            self.0.fd(),
            command::GET_FILE_STATS,
            ipc::buffer(0),
            ipc::buffer(8),
        )
        .decode(|reply| {
            let bytes: [u8; 8] = output(reply)?;
            Ok(FileStats {
                len: number(&bytes),
                position: number(&bytes[4..]),
            })
        })
    }

    /// Closes the file and reports errors, unlike a drop.
    #[doc(alias = "ISFS_Close")]
    #[doc(alias = "ISFS_CloseAsync")]
    pub fn close(self) -> Request<()> {
        let fd = self.0.fd();
        core::mem::forget(self);
        fd.close_request()
    }
}
