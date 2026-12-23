// SPDX-License-Identifier: Zlib

use alloc::string::String;
use alloc::vec::Vec;

use crate::{Error, Result};

struct Device<V> {
    name: String,
    volume: V,
    /// Clean path of the current directory.
    directory: String,
}

/// The mounted devices, and what a path stands for.
///
/// A path names its device before a colon, as in `sd:/apps/file.txt`. Paths without
/// a device use the current one, which is the first that was mounted until
/// [`set_current_dir`](Self::set_current_dir) chooses another. A path without a
/// slash at the start continues at the current directory of its device.
pub struct Devices<V> {
    devices: Vec<Device<V>>,
    /// The name of the current device.
    current: Option<String>,
}

impl<V> Default for Devices<V> {
    fn default() -> Self {
        Self::new()
    }
}

/// Splits off the name of the device.
fn split(path: &str) -> Result<(Option<&str>, &str)> {
    let (device, path) = match path.split_once(':') {
        Some((device, path)) => (Some(device), path),
        None => (None, path),
    };
    if path.contains([':', '\0']) {
        return Err(Error::InvalidPath);
    }
    Ok((device, path))
}

/// Continues a clean path. `..` at the top stays there.
fn join(directory: &str, path: &str) -> String {
    let start = if path.starts_with('/') { "" } else { directory };
    let mut clean = String::with_capacity(start.len() + path.len() + 1);
    for name in start.split('/').chain(path.split('/')) {
        match name {
            "" | "." => {}
            ".." => clean.truncate(clean.rfind('/').unwrap_or(0)),
            _ => {
                clean.push('/');
                clean.push_str(name);
            }
        }
    }
    if clean.is_empty() {
        clean.push('/');
    }
    clean
}

/// The name may end with a colon.
fn without_colon(name: &str) -> &str {
    name.strip_suffix(':').unwrap_or(name)
}

impl<V> Devices<V> {
    pub const fn new() -> Self {
        Self {
            devices: Vec::new(),
            current: None,
        }
    }

    /// Adds a device. In all functions its name may end with a colon.
    pub fn mount(&mut self, name: &str, volume: V) -> Result {
        let name = without_colon(name);
        if name.is_empty() || name.contains([':', '/', '\0']) {
            return Err(Error::InvalidInput);
        }
        if self.get(name).is_ok() {
            return Err(Error::AlreadyExists);
        }
        self.devices.push(Device {
            name: name.into(),
            volume,
            directory: "/".into(),
        });
        self.current.get_or_insert_with(|| name.into());
        Ok(())
    }

    pub fn unmount(&mut self, name: &str) -> Result<V> {
        let name = without_colon(name);
        let index = self.devices.iter().position(|device| device.name == name);
        let device = self.devices.remove(index.ok_or(Error::NoDevice)?);
        if self.current.as_deref() == Some(name) {
            self.current = None;
        }
        Ok(device.volume)
    }

    fn find(&self, name: Option<&str>) -> Result<&Device<V>> {
        let name = name.or(self.current.as_deref()).ok_or(Error::NoDevice)?;
        let device = self.devices.iter().find(|device| device.name == name);
        device.ok_or(Error::NoDevice)
    }

    pub fn get(&self, name: &str) -> Result<&V> {
        Ok(&self.find(Some(without_colon(name)))?.volume)
    }

    /// The names of all devices.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.devices.iter().map(|device| device.name.as_str())
    }

    /// The device for a path, and the clean path on it.
    pub fn resolve(&self, path: &str) -> Result<(&V, String)> {
        let (name, path) = split(path)?;
        let device = self.find(name)?;
        Ok((&device.volume, join(&device.directory, path)))
    }

    /// Changes the current directory of a device, and makes it the current device.
    /// This does not check whether the directory exists.
    pub fn set_current_dir(&mut self, path: &str) -> Result {
        let (name, path) = split(path)?;
        let name = self.find(name)?.name.clone();
        for device in &mut self.devices {
            if device.name == name {
                device.directory = join(&device.directory, path);
            }
        }
        self.current = Some(name);
        Ok(())
    }

    /// The current directory with the name of its device.
    pub fn current_dir(&self) -> Result<String> {
        let device = self.find(None)?;
        Ok([&device.name, ":", &device.directory].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve<'a>(devices: &Devices<&'a str>, path: &str) -> Result<(&'a str, String)> {
        devices.resolve(path).map(|(volume, path)| (*volume, path))
    }

    #[test]
    fn cleans_paths() {
        for (directory, path, expected) in [
            ("/", "", "/"),
            ("/", ".", "/"),
            ("/", "a", "/a"),
            ("/a/b", "", "/a/b"),
            ("/a/b", "c/", "/a/b/c"),
            ("/a/b", "../c", "/a/c"),
            ("/a/b", "../../../c", "/c"),
            ("/a/b", "/c//d/./e/..", "/c/d"),
            ("/a", "...", "/a/..."),
        ] {
            assert_eq!(join(directory, path), expected, "{directory} {path}");
        }
    }

    #[test]
    fn finds_devices() {
        let mut devices = Devices::new();
        assert_eq!(resolve(&devices, "/a"), Err(Error::NoDevice));
        devices.mount("sd", "card").unwrap();
        devices.mount("smb:", "share").unwrap();
        assert_eq!(devices.mount("sd", "other"), Err(Error::AlreadyExists));
        for name in ["", ":", "a:b", "a/b"] {
            assert_eq!(devices.mount(name, "bad"), Err(Error::InvalidInput));
        }
        assert!(devices.names().eq(["sd", "smb"]));

        assert_eq!(resolve(&devices, "a"), Ok(("card", "/a".into())));
        assert_eq!(resolve(&devices, "smb:/a"), Ok(("share", "/a".into())));
        assert_eq!(resolve(&devices, "usb:/a"), Err(Error::NoDevice));
        assert_eq!(resolve(&devices, ":/a"), Err(Error::NoDevice));
        assert_eq!(resolve(&devices, "sd:/a:b"), Err(Error::InvalidPath));
        assert_eq!(resolve(&devices, "sd:/a\0"), Err(Error::InvalidPath));

        assert_eq!(devices.unmount("sd:"), Ok("card"));
        assert_eq!(devices.unmount("sd"), Err(Error::NoDevice));
        assert_eq!(resolve(&devices, "a"), Err(Error::NoDevice));
        assert_eq!(devices.get("smb:"), Ok(&"share"));
    }

    #[test]
    fn every_device_has_a_current_directory() {
        let mut devices = Devices::new();
        devices.mount("sd", "card").unwrap();
        devices.mount("smb", "share").unwrap();
        assert_eq!(devices.current_dir().as_deref(), Ok("sd:/"));
        devices.set_current_dir("smb:games/new").unwrap();
        assert_eq!(devices.current_dir().as_deref(), Ok("smb:/games/new"));
        assert_eq!(resolve(&devices, "a"), Ok(("share", "/games/new/a".into())));
        assert_eq!(resolve(&devices, "sd:a"), Ok(("card", "/a".into())));
        devices.set_current_dir("..").unwrap();
        devices.set_current_dir("sd:/x").unwrap();
        assert_eq!(resolve(&devices, "smb:a"), Ok(("share", "/games/a".into())));
        assert_eq!(devices.set_current_dir("usb:/"), Err(Error::NoDevice));
    }
}
