// SPDX-License-Identifier: Zlib

//! Files on mounted devices.
//!
//! [`mount`] gives a [`FileSystem`] a name. A path then starts with it, as in
//! `sd:/apps/file.txt`. Paths without a name use the current device, which is the
//! first one until [`set_current_dir`] chooses another. Paths without a slash at
//! the start continue at the current directory of their device.
//!
//! Drivers for other devices only need the traits of the crate `ogc-fs`, which this
//! module exports.
//!
//! One thread at a time uses a device, others wait. Interrupt handlers cannot use
//! this module.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;

pub use ogc_fs::{
    Devices, DirEntry, EntryKind, Error, FileSystem, Metadata, OpenOptions, Result, SeekFrom,
    Space, TimeStamps,
};

use crate::sync::Mutex;

static DEVICES: Mutex<Devices<Arc<dyn Volume>>> = Mutex::new(Devices::new());

/// A mounted file system, whatever its type is.
trait Volume: Any + Send + Sync {
    fn open(self: Arc<Self>, path: &str, options: &OpenOptions) -> Result<Box<dyn Handle>>;
    fn metadata(&self, path: &str) -> Result<Metadata>;
    fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>>;
    fn create_dir(&self, path: &str) -> Result;
    fn remove_dir(&self, path: &str) -> Result;
    fn remove_file(&self, path: &str) -> Result;
    fn rename(&self, from: &str, to: &str) -> Result;
    fn space(&self) -> Result<Space>;
}

/// An open file of any file system.
trait Handle: Send {
    fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<usize>;
    fn write(&mut self, offset: u64, data: &[u8]) -> Result<usize>;
    fn set_len(&mut self, size: u64) -> Result;
    fn sync(&mut self) -> Result;
    fn metadata(&mut self) -> Result<Metadata>;
    fn close(&mut self) -> Result;
}

struct Mounted<F>(Mutex<F>);

impl<F: FileSystem<File: Send> + Send + 'static> Volume for Mounted<F> {
    fn open(self: Arc<Self>, path: &str, options: &OpenOptions) -> Result<Box<dyn Handle>> {
        let file = self.0.lock().open(path, options)?;
        Ok(Box::new(Opened {
            volume: self,
            file: Some(file),
        }))
    }

    fn metadata(&self, path: &str) -> Result<Metadata> {
        self.0.lock().metadata(path)
    }

    fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>> {
        self.0.lock().read_dir(path)
    }

    fn create_dir(&self, path: &str) -> Result {
        self.0.lock().create_dir(path)
    }

    fn remove_dir(&self, path: &str) -> Result {
        self.0.lock().remove_dir(path)
    }

    fn remove_file(&self, path: &str) -> Result {
        self.0.lock().remove_file(path)
    }

    fn rename(&self, from: &str, to: &str) -> Result {
        self.0.lock().rename(from, to)
    }

    fn space(&self) -> Result<Space> {
        self.0.lock().space()
    }
}

struct Opened<F: FileSystem> {
    volume: Arc<Mounted<F>>,
    /// `None` after it was closed.
    file: Option<F::File>,
}

impl<F: FileSystem> Opened<F> {
    fn with<T>(&mut self, action: impl FnOnce(&mut F, &mut F::File) -> Result<T>) -> Result<T> {
        let file = self.file.as_mut().ok_or(Error::InvalidInput)?;
        action(&mut self.volume.0.lock(), file)
    }
}

impl<F: FileSystem<File: Send> + Send> Handle for Opened<F> {
    fn read(&mut self, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        self.with(|fs, file| fs.read(file, offset, buffer))
    }

    fn write(&mut self, offset: u64, data: &[u8]) -> Result<usize> {
        self.with(|fs, file| fs.write(file, offset, data))
    }

    fn set_len(&mut self, size: u64) -> Result {
        self.with(|fs, file| fs.set_len(file, size))
    }

    fn sync(&mut self) -> Result {
        self.with(|fs, file| fs.sync(file))
    }

    fn metadata(&mut self) -> Result<Metadata> {
        self.with(|fs, file| fs.file_metadata(file))
    }

    fn close(&mut self) -> Result {
        match self.file.take() {
            Some(file) => self.volume.0.lock().close(file),
            None => Ok(()),
        }
    }
}

/// Adds a device under a name, which may end with a colon.
pub fn mount<F>(name: &str, file_system: F) -> Result
where
    F: FileSystem<File: Send> + Send + 'static,
{
    let volume = Arc::new(Mounted(Mutex::new(file_system)));
    DEVICES.lock().mount(name, volume)
}

/// Removes a device. Files that are open keep working, and the file system is
/// dropped with the last one.
pub fn unmount(name: &str) -> Result {
    let volume = DEVICES.lock().unmount(name)?;
    // Dropping it can take long, and the table is free again by now.
    drop(volume);
    Ok(())
}

/// Names of the mounted devices.
pub fn devices() -> Vec<String> {
    DEVICES.lock().names().map(String::from).collect()
}

/// Calls a function with a mounted file system, for what only its type offers.
///
/// Fails with [`Error::NoDevice`] if the device has another type.
///
/// # Panics
///
/// Panics if the function uses files on the same device.
pub fn with<F, T>(name: &str, action: impl FnOnce(&mut F) -> T) -> Result<T>
where
    F: FileSystem<File: Send> + Send + 'static,
{
    let volume = Arc::clone(DEVICES.lock().get(name)?);
    let volume: &dyn Any = &*volume;
    let mounted: &Mounted<F> = volume.downcast_ref().ok_or(Error::NoDevice)?;
    Ok(action(&mut mounted.0.lock()))
}

fn resolve(path: &str) -> Result<(Arc<dyn Volume>, String)> {
    let devices = DEVICES.lock();
    let (volume, path) = devices.resolve(path)?;
    Ok((Arc::clone(volume), path))
}

/// Changes the current directory of a device, and makes it the current device.
pub fn set_current_dir(path: &str) -> Result {
    if !metadata(path)?.is_dir() {
        return Err(Error::NotADirectory);
    }
    DEVICES.lock().set_current_dir(path)
}

/// The current directory with the name of its device.
pub fn current_dir() -> Result<String> {
    DEVICES.lock().current_dir()
}

/// Describes a file or directory.
pub fn metadata(path: &str) -> Result<Metadata> {
    let (volume, path) = resolve(path)?;
    volume.metadata(&path)
}

/// Lists a directory.
pub fn read_dir(path: &str) -> Result<Vec<DirEntry>> {
    let (volume, path) = resolve(path)?;
    volume.read_dir(&path)
}

pub fn create_dir(path: &str) -> Result {
    let (volume, path) = resolve(path)?;
    volume.create_dir(&path)
}

/// Removes an empty directory.
pub fn remove_dir(path: &str) -> Result {
    let (volume, path) = resolve(path)?;
    volume.remove_dir(&path)
}

pub fn remove_file(path: &str) -> Result {
    let (volume, path) = resolve(path)?;
    volume.remove_file(&path)
}

/// Moves a file or directory on its device.
pub fn rename(from: &str, to: &str) -> Result {
    let (volume, from) = resolve(from)?;
    let (target, to) = resolve(to)?;
    if !Arc::ptr_eq(&volume, &target) {
        return Err(Error::CrossesDevices);
    }
    volume.rename(&from, &to)
}

/// The size of the device that a path is on.
pub fn space(path: &str) -> Result<Space> {
    resolve(path)?.0.space()
}

/// Reads a whole file.
pub fn read(path: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    File::open(path)?.read_to_end(&mut data)?;
    Ok(data)
}

/// Creates a file or replaces its contents.
pub fn write(path: &str, data: &[u8]) -> Result {
    let mut file = File::create(path)?;
    file.write_all(data)?;
    file.close()
}

/// An open file. It closes when it is dropped.
pub struct File {
    handle: Box<dyn Handle>,
    options: OpenOptions,
    position: u64,
}

impl File {
    /// Opens a file for reading.
    pub fn open(path: &str) -> Result<File> {
        Self::open_with(path, OpenOptions::new().read(true))
    }

    /// Creates a file for writing, or empties it.
    pub fn create(path: &str) -> Result<File> {
        Self::open_with(
            path,
            OpenOptions::new().write(true).create(true).truncate(true),
        )
    }

    pub fn open_with(path: &str, mut options: OpenOptions) -> Result<File> {
        if !options.read && !options.can_write() {
            return Err(Error::InvalidInput);
        }
        options.truncate &= options.can_write();
        let (volume, path) = resolve(path)?;
        Ok(File {
            handle: volume.open(&path, &options)?,
            options,
            position: 0,
        })
    }

    /// Reads from the current position and returns the number of bytes. It is zero
    /// at the end.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        if !self.options.read {
            return Err(Error::WrongMode);
        }
        if buffer.is_empty() {
            return Ok(0);
        }
        let size = self.handle.read(self.position, buffer)?;
        self.position += size as u64;
        Ok(size)
    }

    /// Reads the rest of the file and returns the number of bytes.
    pub fn read_to_end(&mut self, buffer: &mut Vec<u8>) -> Result<usize> {
        let start = buffer.len();
        let size = self.metadata()?.size;
        let rest = usize::try_from(size.saturating_sub(self.position)).unwrap_or(usize::MAX);
        let reserved = buffer.try_reserve_exact(rest);
        reserved.map_err(|_| Error::NoMemory)?;
        buffer.resize(start + rest, 0);
        let mut end = start;
        let result = loop {
            match self.read(&mut buffer[end..]) {
                Ok(0) => break Ok(end - start),
                Ok(size) => end += size,
                Err(error) => break Err(error),
            }
        };
        buffer.truncate(end);
        result
    }

    /// Writes at the current position and returns the number of bytes.
    pub fn write(&mut self, data: &[u8]) -> Result<usize> {
        if !self.options.can_write() {
            return Err(Error::WrongMode);
        }
        if data.is_empty() {
            return Ok(0);
        }
        if self.options.append {
            self.position = self.metadata()?.size;
        }
        let size = self.handle.write(self.position, data)?;
        self.position += size as u64;
        if self.options.sync {
            self.sync()?;
        }
        Ok(size)
    }

    /// Writes all of the data.
    pub fn write_all(&mut self, mut data: &[u8]) -> Result {
        while !data.is_empty() {
            match self.write(data)? {
                0 => return Err(Error::NoSpace),
                size => data = &data[size..],
            }
        }
        Ok(())
    }

    /// Changes the current position and returns it. It may be behind the end of the
    /// file.
    pub fn seek(&mut self, position: SeekFrom) -> Result<u64> {
        let handle = &mut self.handle;
        self.position = position.resolve(self.position, || Ok(handle.metadata()?.size))?;
        Ok(self.position)
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn metadata(&mut self) -> Result<Metadata> {
        self.handle.metadata()
    }

    /// Cuts the file off or extends it.
    pub fn set_len(&mut self, size: u64) -> Result {
        if !self.options.can_write() {
            return Err(Error::WrongMode);
        }
        self.handle.set_len(size)
    }

    /// Writes cached data to the device.
    pub fn sync(&mut self) -> Result {
        self.handle.sync()
    }

    /// Closes the file and reports errors of earlier writes, unlike a drop.
    pub fn close(mut self) -> Result {
        self.handle.close()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = self.handle.close();
    }
}

impl core::fmt::Debug for File {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("File")
            .field("options", &self.options)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
