// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008-2010 tipoloski, clava, shagkur, Tantric, joedj

use alloc::vec::Vec;

use ogc_core::disc::Disc;
use ogc_fs::{DirEntry, EntryKind, FileSystem, Metadata, OpenOptions, Result, Space};

use crate::{Entry, Error, File, SECTOR_SIZE, Volume};

impl<E> From<Error<E>> for ogc_fs::Error {
    fn from(error: Error<E>) -> Self {
        match error {
            Error::NoDisc | Error::Device(_) => Self::Io,
            Error::SectorSize => Self::Unsupported,
            Error::NoVolume | Error::Corrupt => Self::Corrupted,
            Error::NotFound => Self::NotFound,
            Error::IsDirectory => Self::IsADirectory,
            Error::NotDirectory => Self::NotADirectory,
        }
    }
}

impl From<&Entry> for Metadata {
    fn from(entry: &Entry) -> Self {
        let kind = if entry.is_dir {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        Self {
            inode: entry.sector.into(),
            ..Self::new(kind, entry.size.into())
        }
    }
}

impl<D: Disc> FileSystem for Volume<D> {
    type File = File;

    fn open(&mut self, path: &str, options: &OpenOptions) -> Result<File> {
        if options.can_change() {
            return Err(ogc_fs::Error::ReadOnly);
        }
        Ok(self.open(path)?)
    }

    fn read(&mut self, file: &mut File, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        file.position = file.size.min(u32::try_from(offset).unwrap_or(u32::MAX));
        Ok(file.read(self, buffer)?)
    }

    fn file_metadata(&mut self, file: &mut File) -> Result<Metadata> {
        Ok(Metadata {
            inode: file.sector.into(),
            ..Metadata::new(EntryKind::File, file.size.into())
        })
    }

    fn metadata(&mut self, path: &str) -> Result<Metadata> {
        Ok((&self.metadata(path)?).into())
    }

    fn read_dir(&mut self, path: &str) -> Result<Vec<DirEntry>> {
        let entries = self.read_dir(path)?.into_iter();
        let entries = entries.map(|entry| DirEntry {
            metadata: (&entry).into(),
            name: entry.name,
        });
        Ok(entries.collect())
    }

    fn space(&mut self) -> Result<Space> {
        Ok(Space {
            free: 0,
            total: u64::from(self.sectors) * SECTOR_SIZE as u64,
        })
    }
}
