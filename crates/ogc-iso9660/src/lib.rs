// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008-2010 tipoloski, clava, shagkur, Tantric, joedj

//! Reader for ISO 9660 discs, with the long names of the Joliet extension.
//!
//! [`Volume::mount`] takes any [`Disc`]. Paths use `/`, letter case does not
//! matter, and a path without a leading `/` starts at the current directory.
//!
//! A volume is also a [`FileSystem`](ogc_fs::FileSystem), so `fs::mount` of the crate
//! `ogc` gives it a name.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use ogc_core::disc::Disc;

mod device;

/// Bytes per sector of a volume.
pub const SECTOR_SIZE: usize = 0x800;
/// Longest file name that a volume can hold, in bytes.
pub const NAME_MAX: usize = 208;

const CACHE_SIZE: usize = 0x8000;
const CACHE_SECTORS: u32 = (CACHE_SIZE / SECTOR_SIZE) as u32;

const FIRST_DESCRIPTOR: u32 = 16;
const LAST_DESCRIPTOR: u32 = 31;
const PRIMARY: u8 = 1;
const SUPPLEMENTARY: u8 = 2;
const TERMINATOR: u8 = 0xff;

const RECORD_HEADER: usize = 33;
const PATH_RECORD_HEADER: usize = 8;
const FLAG_DIRECTORY: u8 = 2;

/// Why an operation on a volume failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error<E> {
    /// The drive holds no disc.
    NoDisc,
    /// The device has a sector size that the volume cannot be read with.
    SectorSize,
    /// The disc holds no ISO 9660 volume.
    NoVolume,
    /// The structures on the disc contradict each other.
    Corrupt,
    /// No file or directory has this name.
    NotFound,
    /// The path names a directory where a file is needed.
    IsDirectory,
    /// The path names a file where a directory is needed.
    NotDirectory,
    /// The device failed.
    Device(E),
}

impl<E: core::fmt::Debug> core::fmt::Display for Error<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoDisc => f.write_str("no disc"),
            Self::SectorSize => f.write_str("unsupported sector size"),
            Self::NoVolume => f.write_str("no ISO 9660 volume"),
            Self::Corrupt => f.write_str("corrupt volume"),
            Self::NotFound => f.write_str("not found"),
            Self::IsDirectory => f.write_str("is a directory"),
            Self::NotDirectory => f.write_str("not a directory"),
            Self::Device(error) => write!(f, "device error: {error:?}"),
        }
    }
}

impl<E: core::fmt::Debug> core::error::Error for Error<E> {}

/// A file or directory on a volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Name without the version suffix.
    pub name: String,
    /// First sector of the contents.
    pub sector: u32,
    /// Size of the contents in bytes.
    pub size: u32,
    /// Whether this is a directory.
    pub is_dir: bool,
}

/// An open file.
#[derive(Debug, Clone)]
pub struct File {
    sector: u32,
    size: u32,
    position: u32,
}

/// Where [`File::seek`] counts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekFrom {
    /// The start of the file.
    Start(u32),
    /// The current position.
    Current(i64),
    /// The end of the file.
    End(i64),
}

struct Directory {
    name: String,
    sector: u32,
    parent: usize,
}

#[derive(Clone, Copy)]
enum Names {
    Bytes,
    Joliet,
}

impl Names {
    fn decode(self, bytes: &[u8]) -> String {
        match self {
            Self::Bytes => bytes.iter().map(|&byte| char::from(byte)).collect(),
            Self::Joliet => char::decode_utf16(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&unit| u16::from_be_bytes(unit)),
            )
            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
        }
    }
}

/// A mounted volume.
#[doc(alias = "MOUNT_DESCR")]
pub struct Volume<D> {
    reader: Reader<D>,
    names: Names,
    label: String,
    /// Size of the volume.
    sectors: u32,
    directories: Vec<Directory>,
    current: usize,
}

impl<D: Disc> Volume<D> {
    /// Reads the volume descriptor and the directory tree of a disc.
    #[doc(alias = "ISO9660_Mount")]
    pub fn mount(mut disc: D) -> Result<Self, Error<D::Error>> {
        if !disc.is_inserted() {
            return Err(Error::NoDisc);
        }
        let sector_size = disc.sector_size();
        if sector_size == 0 || !SECTOR_SIZE.is_multiple_of(sector_size) {
            return Err(Error::SectorSize);
        }
        let mut reader = Reader {
            scale: (SECTOR_SIZE / sector_size) as u32,
            disc,
            cache: vec![0; CACHE_SIZE],
            start: 0,
            sectors: 0,
        };
        let (names, descriptor) = match find_descriptor(&mut reader, SUPPLEMENTARY)? {
            Some(descriptor) => (Names::Joliet, descriptor),
            None => (
                Names::Bytes,
                find_descriptor(&mut reader, PRIMARY)?.ok_or(Error::NoVolume)?,
            ),
        };
        let root = &descriptor[156..190];
        let mut directories = vec![Directory {
            name: String::new(),
            sector: be_u32(root, 6).wrapping_add(root[1].into()),
            parent: 0,
        }];
        let table_len = u64::from(be_u32(&descriptor, 136));
        let table = u64::from(be_u32(&descriptor, 148)) * SECTOR_SIZE as u64;
        let label = names
            .decode(&descriptor[40..72])
            .trim_end_matches([' ', '\0'])
            .into();
        // The first record is the root itself, with a padded name of one byte.
        let mut offset = PATH_RECORD_HEADER as u64 + 2;
        while offset < table_len && directories.len() < 0xffff {
            let mut header = [0; PATH_RECORD_HEADER];
            reader.read(table + offset, &mut header)?;
            let mut name = vec![0; header[0].into()];
            offset += PATH_RECORD_HEADER as u64;
            reader.read(table + offset, &mut name)?;
            offset += name.len().next_multiple_of(2) as u64;
            let parent = usize::from(u16::from_be_bytes([header[6], header[7]]));
            if name.is_empty() || parent == 0 || parent > directories.len() {
                return Err(Error::Corrupt);
            }
            directories.push(Directory {
                name: names.decode(&name),
                sector: be_u32(&header, 2).wrapping_add(header[1].into()),
                parent: parent - 1,
            });
        }
        Ok(Self {
            reader,
            names,
            label,
            sectors: be_u32(&descriptor, 84),
            directories,
            current: 0,
        })
    }

    /// Gives the device back.
    #[doc(alias = "ISO9660_Unmount")]
    pub fn unmount(self) -> D {
        self.reader.disc
    }

    /// The name of the volume.
    #[doc(alias = "ISO9660_GetVolumeLabel")]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Looks a file or directory up.
    pub fn metadata(&mut self, path: &str) -> Result<Entry, Error<D::Error>> {
        if let Some(index) = self.directory(path) {
            let directory = &self.directories[index];
            let (name, sector) = (directory.name.clone(), directory.sector);
            return Ok(Entry {
                name,
                sector,
                size: self.directory_size(sector)?,
                is_dir: true,
            });
        }
        let file = path.trim_end_matches('/');
        let (parent, name) = file.split_at(file.rfind('/').map_or(0, |slash| slash + 1));
        let parent = self.directory(parent).ok_or(Error::NotFound)?;
        let sector = self.directories[parent].sector;
        let entry = self
            .entries(sector)?
            .into_iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
            .ok_or(Error::NotFound)?;
        if path.ends_with('/') && !entry.is_dir {
            return Err(Error::NotDirectory);
        }
        Ok(entry)
    }

    /// Lists a directory, without the entries for itself and its parent.
    pub fn read_dir(&mut self, path: &str) -> Result<Vec<Entry>, Error<D::Error>> {
        let index = self.find_directory(path)?;
        self.entries(self.directories[index].sector)
    }

    /// Changes the directory that relative paths start at.
    pub fn set_current_dir(&mut self, path: &str) -> Result<(), Error<D::Error>> {
        self.current = self.find_directory(path)?;
        Ok(())
    }

    /// Opens a file.
    pub fn open(&mut self, path: &str) -> Result<File, Error<D::Error>> {
        let entry = self.metadata(path)?;
        if entry.is_dir {
            return Err(Error::IsDirectory);
        }
        Ok(File {
            sector: entry.sector,
            size: entry.size,
            position: 0,
        })
    }

    /// Reads a whole file.
    pub fn read(&mut self, path: &str) -> Result<Vec<u8>, Error<D::Error>> {
        let mut file = self.open(path)?;
        let mut contents = vec![0; file.size as usize];
        file.read(self, &mut contents)?;
        Ok(contents)
    }

    fn find_directory(&mut self, path: &str) -> Result<usize, Error<D::Error>> {
        match self.directory(path) {
            Some(index) => Ok(index),
            None => Err(match self.metadata(path) {
                Ok(_) => Error::NotDirectory,
                Err(error) => error,
            }),
        }
    }

    fn directory(&self, path: &str) -> Option<usize> {
        let start = if path.starts_with('/') {
            0
        } else {
            self.current
        };
        path.split('/').try_fold(start, |current, name| match name {
            "" | "." => Some(current),
            ".." => Some(self.directories[current].parent),
            // The root is its own parent, so it has to be left out.
            _ => (1..self.directories.len()).find(|&index| {
                let directory = &self.directories[index];
                directory.parent == current && directory.name.eq_ignore_ascii_case(name)
            }),
        })
    }

    fn directory_size(&mut self, sector: u32) -> Result<u32, Error<D::Error>> {
        let mut record = [0; RECORD_HEADER];
        self.reader
            .read(u64::from(sector) * SECTOR_SIZE as u64, &mut record)?;
        Ok(be_u32(&record, 14))
    }

    fn entries(&mut self, sector: u32) -> Result<Vec<Entry>, Error<D::Error>> {
        let sectors = self.directory_size(sector)?.div_ceil(SECTOR_SIZE as u32);
        let mut entries = Vec::new();
        let mut data = vec![0; SECTOR_SIZE];
        for index in 0..sectors {
            let start = u64::from(sector) + u64::from(index);
            self.reader.read(start * SECTOR_SIZE as u64, &mut data)?;
            let mut rest = &data[..];
            // Records do not cross sectors. A zero length ends a sector early.
            while let Some(&len) = rest.first()
                && len != 0
            {
                let (record, next) = rest.split_at_checked(len.into()).ok_or(Error::Corrupt)?;
                rest = next;
                let name = record
                    .get(32)
                    .and_then(|&len| record[RECORD_HEADER..].get(..len.into()))
                    .ok_or(Error::Corrupt)?;
                // The first two records are the directory and its parent.
                if matches!(name, [0] | [1]) {
                    continue;
                }
                let is_dir = record[25] & FLAG_DIRECTORY != 0;
                let mut name = self.names.decode(name);
                if !is_dir && let Some(end) = version_suffix(&name) {
                    name.truncate(end);
                }
                entries.push(Entry {
                    name,
                    sector: be_u32(record, 6).wrapping_add(record[1].into()),
                    size: be_u32(record, 14),
                    is_dir,
                });
            }
        }
        Ok(entries)
    }
}

impl File {
    /// Size of the file in bytes.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// The position of the next read.
    pub fn position(&self) -> u32 {
        self.position
    }

    /// Reads from the current position and returns the number of bytes, which is
    /// smaller than the buffer only at the end of the file.
    ///
    /// `volume` has to be the volume that opened the file.
    pub fn read<D: Disc>(
        &mut self,
        volume: &mut Volume<D>,
        buffer: &mut [u8],
    ) -> Result<usize, Error<D::Error>> {
        let len = buffer.len().min((self.size - self.position) as usize);
        let offset = u64::from(self.sector) * SECTOR_SIZE as u64 + u64::from(self.position);
        volume.reader.read(offset, &mut buffer[..len])?;
        self.position += len as u32;
        Ok(len)
    }

    /// Moves the position and returns it, or `None` when it would leave the file.
    pub fn seek(&mut self, from: SeekFrom) -> Option<u32> {
        let position = match from {
            SeekFrom::Start(offset) => Some(offset.into()),
            SeekFrom::Current(offset) => i64::from(self.position).checked_add(offset),
            SeekFrom::End(offset) => i64::from(self.size).checked_add(offset),
        };
        self.position = position
            .and_then(|position| u32::try_from(position).ok())
            .filter(|&position| position <= self.size)?;
        Some(self.position)
    }
}

struct Reader<D> {
    disc: D,
    /// Device sectors per volume sector.
    scale: u32,
    cache: Vec<u8>,
    start: u32,
    sectors: u32,
}

impl<D: Disc> Reader<D> {
    fn read(&mut self, mut offset: u64, mut buffer: &mut [u8]) -> Result<(), Error<D::Error>> {
        while !buffer.is_empty() {
            let sector = u32::try_from(offset / SECTOR_SIZE as u64).map_err(|_| Error::Corrupt)?;
            if sector < self.start || sector - self.start >= self.sectors {
                self.fill(sector)?;
            }
            let start = (sector - self.start) as usize * SECTOR_SIZE
                + (offset % SECTOR_SIZE as u64) as usize;
            let cached = &self.cache[start..self.sectors as usize * SECTOR_SIZE];
            let len = cached.len().min(buffer.len());
            let (head, rest) = buffer.split_at_mut(len);
            head.copy_from_slice(&cached[..len]);
            buffer = rest;
            offset += len as u64;
        }
        Ok(())
    }

    fn fill(&mut self, sector: u32) -> Result<(), Error<D::Error>> {
        self.sectors = 0;
        // Reading ahead fails close to the end of a disc.
        self.load(sector, CACHE_SECTORS)
            .or_else(|_| self.load(sector, 1))
    }

    fn load(&mut self, sector: u32, count: u32) -> Result<(), Error<D::Error>> {
        let first = sector.checked_mul(self.scale).ok_or(Error::Corrupt)?;
        self.disc
            .read_sectors(first, &mut self.cache[..count as usize * SECTOR_SIZE])
            .map_err(Error::Device)?;
        self.start = sector;
        self.sectors = count;
        Ok(())
    }
}

fn find_descriptor<D: Disc>(
    reader: &mut Reader<D>,
    kind: u8,
) -> Result<Option<Vec<u8>>, Error<D::Error>> {
    let mut data = vec![0; SECTOR_SIZE];
    for sector in FIRST_DESCRIPTOR..=LAST_DESCRIPTOR {
        reader.read(u64::from(sector) * SECTOR_SIZE as u64, &mut data)?;
        if data[1..7] == *b"CD001\x01" {
            if data[0] == kind {
                return Ok(Some(data));
            }
            if data[0] == TERMINATOR {
                break;
            }
        }
    }
    Ok(None)
}

/// Where a version suffix such as `;1` starts.
fn version_suffix(name: &str) -> Option<usize> {
    let end = name.len().checked_sub(2)?;
    (name.as_bytes()[end] == b';').then_some(end)
}

/// Numbers are stored in both byte orders. The offsets here name the big endian one.
fn be_u32(data: &[u8], offset: usize) -> u32 {
    let bytes = &data[offset..offset + 4];
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

#[cfg(test)]
mod tests;
