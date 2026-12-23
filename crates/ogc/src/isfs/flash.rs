// SPDX-License-Identifier: Zlib

use alloc::string::String;
use alloc::vec::Vec;

use ogc_core::nand::NAME_SIZE;

use super::{Attributes, Permission};
use crate::fs::{DirEntry, EntryKind, Error, FileSystem, Metadata, OpenOptions, Result, Space};
use crate::ipc::{self, MAX_PATH, Mode, Whence};

/// The flash memory as a device for [`fs::mount`](crate::fs::mount).
///
/// New files and directories belong to the running title, and no other title may
/// use them. [`set_attributes`](super::set_attributes) changes that.
///
/// The service has limits of its own. Names have up to 12 bytes and paths up to 63.
/// Files grow only at their end, and keep their size until they are emptied. They can
/// move to another directory, but not get another name.
#[derive(Debug)]
pub struct Flash(());

/// Open file of a [`Flash`].
#[derive(Debug)]
pub struct FlashFile {
    file: super::File,
    /// Position of the service, or `None` when an error left it unknown.
    position: Option<u32>,
}

const ATTRIBUTES: Attributes = Attributes {
    owner_id: 0,
    group_id: 0,
    owner: Permission::ReadWrite,
    group: Permission::None,
    other: Permission::None,
    flags: 0,
};

/// Largest transfer, because data that is not aligned is copied first.
const MAX_TRANSFER: usize = 0x1_0000;

/// Meaning of an error code of the file system service. Other services pass these
/// codes on.
pub(crate) fn error(error: ipc::Error) -> Error {
    match error.0 {
        -4 | -101 => Error::InvalidInput,
        -102 => Error::PermissionDenied,
        -105 => Error::AlreadyExists,
        -6 | -106 => Error::NotFound,
        -107 | -108 => Error::NoSpace,
        -110 => Error::NameTooLong,
        -113 | -114 => Error::Corrupted,
        -115 => Error::DirectoryNotEmpty,
        code => Error::System(code),
    }
}

fn check(path: &str) -> Result {
    if path.len() >= MAX_PATH || path.split('/').any(|name| name.len() >= NAME_SIZE) {
        return Err(Error::NameTooLong);
    }
    // Services have paths in this directory.
    if path == "/dev" || path.starts_with("/dev/") {
        return Err(Error::NotFound);
    }
    Ok(())
}

impl Flash {
    /// Connects to the service.
    pub fn new() -> ipc::Result<Flash> {
        super::init()?;
        Ok(Flash(()))
    }
}

impl FlashFile {
    fn len(&self) -> Result<u32> {
        Ok(self.file.stats().wait().map_err(error)?.len)
    }

    /// Moves to an offset, which may be the end of the file but not behind it.
    fn move_to(&mut self, offset: u64) -> Result {
        if self.position.map(u64::from) == Some(offset) {
            return Ok(());
        }
        if offset > self.len()?.into() {
            return Err(Error::InvalidInput);
        }
        self.position = None;
        let position = self.file.seek(offset as i32, Whence::Start).wait();
        self.position = Some(position.map_err(error)?);
        Ok(())
    }

    fn transfer(
        &mut self,
        offset: u64,
        action: impl FnOnce(&mut super::File) -> ipc::Result<u32>,
    ) -> Result<usize> {
        self.move_to(offset)?;
        self.position = None;
        let len = action(&mut self.file).map_err(error)?;
        self.position = u32::try_from(offset).ok().and_then(|o| o.checked_add(len));
        Ok(len as usize)
    }
}

impl FileSystem for Flash {
    type File = FlashFile;

    fn open(&mut self, path: &str, options: &OpenOptions) -> Result<FlashFile> {
        check(path)?;
        if options.create || options.create_new {
            match super::create_file(path, &ATTRIBUTES).wait().map_err(error) {
                Err(Error::AlreadyExists) if !options.create_new => {}
                result => result?,
            }
        }
        let mode = match (options.read, options.can_write()) {
            (true, true) => Mode::ReadWrite,
            (false, true) => Mode::Write,
            _ => Mode::Read,
        };
        let open = || match super::open(path, mode).wait().map_err(error) {
            Err(Error::InvalidInput) if super::dir_len(path).wait().is_ok() => {
                Err(Error::IsADirectory)
            }
            result => result,
        };
        let mut file = open()?;
        if options.truncate && file.stats().wait().map_err(error)?.len != 0 {
            // The service cannot shorten a file.
            drop(file);
            let attributes = super::attributes(path).wait().map_err(error)?;
            super::delete(path).wait().map_err(error)?;
            super::create_file(path, &attributes)
                .wait()
                .map_err(error)?;
            file = open()?;
        }
        Ok(FlashFile {
            file,
            position: Some(0),
        })
    }

    fn close(&mut self, file: FlashFile) -> Result {
        file.file.close().wait().map_err(error)
    }

    fn read(&mut self, file: &mut FlashFile, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if offset >= file.len()?.into() {
            return Ok(0);
        }
        let len = buffer.len().min(MAX_TRANSFER);
        file.transfer(offset, |file| file.read(&mut buffer[..len]))
    }

    /// Writes up to the size of one transfer. The offset must not be behind the end
    /// of the file.
    fn write(&mut self, file: &mut FlashFile, offset: u64, data: &[u8]) -> Result<usize> {
        let len = data.len().min(MAX_TRANSFER);
        file.transfer(offset, |file| file.write(&data[..len]))
    }

    fn set_len(&mut self, _: &mut FlashFile, _: u64) -> Result {
        Err(Error::Unsupported)
    }

    fn file_metadata(&mut self, file: &mut FlashFile) -> Result<Metadata> {
        Ok(Metadata::new(EntryKind::File, file.len()?.into()))
    }

    fn metadata(&mut self, path: &str) -> Result<Metadata> {
        check(path)?;
        match super::dir_len(path).wait().map_err(error) {
            Ok(_) => Ok(Metadata::new(EntryKind::Directory, 0)),
            // This is how the service says that it is a file.
            Err(Error::InvalidInput) => {
                let file = super::open(path, Mode::Read).wait().map_err(error)?;
                let stats = file.stats().wait().map_err(error)?;
                Ok(Metadata::new(EntryKind::File, stats.len.into()))
            }
            Err(error) => Err(error),
        }
    }

    /// Entries that this title may not read have the kind
    /// [`Unknown`](EntryKind::Unknown).
    fn read_dir(&mut self, path: &str) -> Result<Vec<DirEntry>> {
        check(path)?;
        let names = super::dir_len(path)
            .wait()
            .and_then(|len| match len {
                0 => Ok(Vec::new()),
                len => super::read_dir(path, len).wait(),
            })
            .map_err(|code| match error(code) {
                Error::InvalidInput => Error::NotADirectory,
                error => error,
            })?;
        let directory = path.trim_end_matches('/');
        let describe = |name: String| {
            let metadata = match self.metadata(&[directory, "/", &name].concat()) {
                Err(Error::PermissionDenied) => Metadata::new(EntryKind::Unknown, 0),
                result => result?,
            };
            Ok(DirEntry { name, metadata })
        };
        names.into_iter().map(describe).collect()
    }

    fn create_dir(&mut self, path: &str) -> Result {
        check(path)?;
        super::create_dir(path, &ATTRIBUTES).wait().map_err(error)
    }

    fn remove_dir(&mut self, path: &str) -> Result {
        // The service would delete a file or everything in the directory.
        match super::dir_len(path).wait().map_err(error) {
            Ok(0) => super::delete(path).wait().map_err(error),
            Ok(_) => Err(Error::DirectoryNotEmpty),
            Err(Error::InvalidInput) => Err(Error::NotADirectory),
            Err(error) => Err(error),
        }
    }

    fn remove_file(&mut self, path: &str) -> Result {
        check(path)?;
        if super::dir_len(path).wait().is_ok() {
            return Err(Error::IsADirectory);
        }
        super::delete(path).wait().map_err(error)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result {
        check(from)?;
        check(to)?;
        super::rename(from, to).wait().map_err(error)
    }

    fn space(&mut self) -> Result<Space> {
        let stats = super::stats().wait().map_err(error)?;
        let size = |clusters| u64::from(stats.cluster_size) * u64::from(clusters);
        Ok(Space {
            free: size(stats.free_clusters),
            total: size(stats.free_clusters) + size(stats.used_clusters),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_have_limits() {
        assert_eq!(check("/tmp/name12345678"), Ok(()));
        assert_eq!(check("/tmp/name123456789"), Err(Error::NameTooLong));
        assert_eq!(check(&"/abcdefg".repeat(7)), Ok(()));
        assert_eq!(check(&"/abcdefg".repeat(8)), Err(Error::NameTooLong));
        assert_eq!(check("/dev/es"), Err(Error::NotFound));
        assert_eq!(check("/dev"), Err(Error::NotFound));
        assert_eq!(check("/device"), Ok(()));
    }
}
