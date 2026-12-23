// SPDX-License-Identifier: Zlib

//! The interface between file systems and the programs that use them.
//!
//! A driver implements [`FileSystem`]. The module `fs` of the crate `ogc` mounts it
//! under a name and offers functions for paths such as `sd:/apps/file.txt`.
//! [`Devices`] is the table behind that.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

mod devices;
mod error;

pub use devices::Devices;
pub use error::{Error, Result};

/// How to open a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions {
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub truncate: bool,
    pub create: bool,
    pub create_new: bool,
    pub sync: bool,
}

impl OpenOptions {
    pub const fn new() -> Self {
        Self {
            read: false,
            write: false,
            append: false,
            truncate: false,
            create: false,
            create_new: false,
            sync: false,
        }
    }

    pub const fn read(mut self, read: bool) -> Self {
        self.read = read;
        self
    }

    pub const fn write(mut self, write: bool) -> Self {
        self.write = write;
        self
    }

    /// Writes at the end of the file, wherever the current position is. Implies
    /// `write`.
    pub const fn append(mut self, append: bool) -> Self {
        self.append = append;
        self
    }

    /// Empties the file. Has no effect without `write`.
    pub const fn truncate(mut self, truncate: bool) -> Self {
        self.truncate = truncate;
        self
    }

    /// Creates the file if it does not exist.
    pub const fn create(mut self, create: bool) -> Self {
        self.create = create;
        self
    }

    /// Creates the file, and fails if it exists.
    pub const fn create_new(mut self, create_new: bool) -> Self {
        self.create_new = create_new;
        self
    }

    /// Calls [`FileSystem::sync`] after every write.
    pub const fn sync(mut self, sync: bool) -> Self {
        self.sync = sync;
        self
    }

    /// Whether the file is opened for writing, at the end or anywhere.
    pub const fn can_write(&self) -> bool {
        self.write || self.append
    }

    /// Whether the options can change something on the device.
    pub const fn can_change(&self) -> bool {
        self.can_write() || self.create || self.create_new
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryKind {
    File,
    Directory,
    /// Something in a directory that the program may not look at.
    Unknown,
}

/// Seconds since 1970, in the time zone that the device uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeStamps {
    pub created: u64,
    pub modified: u64,
    pub accessed: u64,
}

/// What is known about a file or directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub kind: EntryKind,
    /// Size in bytes. Zero for directories on devices that do not store one.
    pub size: u64,
    /// Number of the file on the device, or zero if the device has none.
    pub inode: u64,
    pub link_count: u32,
    pub time_stamps: Option<TimeStamps>,
}

impl Metadata {
    /// Metadata of something about which only the size is known.
    pub const fn new(kind: EntryKind, size: u64) -> Self {
        Self {
            kind,
            size,
            inode: 0,
            link_count: 1,
            time_stamps: None,
        }
    }

    pub const fn is_dir(&self) -> bool {
        matches!(self.kind, EntryKind::Directory)
    }

    pub const fn is_file(&self) -> bool {
        matches!(self.kind, EntryKind::File)
    }
}

/// An entry of a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub metadata: Metadata,
}

/// The size of a device in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

/// A position in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeekFrom {
    Start(u64),
    Current(i64),
    End(i64),
}

impl SeekFrom {
    /// The new position. `size` is only called when it is needed.
    pub fn resolve(self, current: u64, size: impl FnOnce() -> Result<u64>) -> Result<u64> {
        let (start, offset) = match self {
            Self::Start(position) => (position, 0),
            Self::Current(offset) => (current, offset),
            Self::End(offset) => (size()?, offset),
        };
        start
            .checked_add_signed(offset)
            .filter(|&position| i64::try_from(position).is_ok())
            .ok_or(Error::InvalidInput)
    }
}

/// A file system on a device.
///
/// All paths are absolute and clean: they start with a slash, have single slashes
/// between the names and none at the end, and contain no `.` or `..`. The top
/// directory is `/`.
///
/// Files have no position of their own. Whoever calls keeps it, and checks that a
/// file is open for reading or writing.
///
/// File systems that cannot be changed only need the functions without a default.
pub trait FileSystem {
    /// An open file. It always goes back to the file system that opened it.
    type File;

    /// Opens a file. `append` means the same as `write` here.
    fn open(&mut self, path: &str, options: &OpenOptions) -> Result<Self::File>;

    /// Closes a file and reports errors of earlier writes.
    fn close(&mut self, file: Self::File) -> Result {
        drop(file);
        Ok(())
    }

    /// Reads from an offset and returns the number of bytes. It is zero at the end
    /// of the file and behind it.
    fn read(&mut self, file: &mut Self::File, offset: u64, buffer: &mut [u8]) -> Result<usize>;

    /// Writes to an offset and returns the number of bytes.
    fn write(&mut self, _file: &mut Self::File, _offset: u64, _data: &[u8]) -> Result<usize> {
        Err(Error::ReadOnly)
    }

    /// Cuts the file off or extends it.
    fn set_len(&mut self, _file: &mut Self::File, _size: u64) -> Result {
        Err(Error::ReadOnly)
    }

    /// Writes cached data of a file to the device.
    fn sync(&mut self, _file: &mut Self::File) -> Result {
        Ok(())
    }

    fn file_metadata(&mut self, file: &mut Self::File) -> Result<Metadata>;

    fn metadata(&mut self, path: &str) -> Result<Metadata>;

    /// Lists a directory, without entries for itself and its parent.
    fn read_dir(&mut self, path: &str) -> Result<Vec<DirEntry>>;

    fn create_dir(&mut self, _path: &str) -> Result {
        Err(Error::ReadOnly)
    }

    /// Removes an empty directory.
    fn remove_dir(&mut self, _path: &str) -> Result {
        Err(Error::ReadOnly)
    }

    fn remove_file(&mut self, _path: &str) -> Result {
        Err(Error::ReadOnly)
    }

    /// Moves a file or directory.
    fn rename(&mut self, _from: &str, _to: &str) -> Result {
        Err(Error::ReadOnly)
    }

    fn space(&mut self) -> Result<Space> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_positions() {
        let size = || Ok(10);
        assert_eq!(SeekFrom::Start(4).resolve(3, size), Ok(4));
        assert_eq!(SeekFrom::Current(-3).resolve(3, size), Ok(0));
        assert_eq!(SeekFrom::End(5).resolve(3, size), Ok(15));
        for from in [
            SeekFrom::Current(-4),
            SeekFrom::Current(i64::MAX),
            SeekFrom::Start(u64::MAX),
            SeekFrom::End(-11),
        ] {
            assert_eq!(from.resolve(3, size), Err(Error::InvalidInput));
        }
        assert_eq!(
            SeekFrom::End(0).resolve(3, || Err(Error::Io)),
            Err(Error::Io)
        );
    }

    #[test]
    fn options_tell_what_they_change() {
        let options = OpenOptions::new().read(true);
        assert!(!options.can_write() && !options.can_change());
        assert!(options.append(true).can_write());
        assert!(!options.create(true).can_write() && options.create(true).can_change());
    }
}
