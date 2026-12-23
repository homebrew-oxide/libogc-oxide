// SPDX-License-Identifier: Zlib

extern crate std;

use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::*;

/// Keeps files in memory. A directory has no data.
#[derive(Default)]
struct Memory {
    entries: BTreeMap<String, Option<Vec<u8>>>,
    closed: Arc<AtomicU32>,
    synced: u32,
    fails_to_close: bool,
}

fn parent(path: &str) -> &str {
    &path[..path.rfind('/').unwrap()]
}

impl Memory {
    fn data(&mut self, path: &str) -> Result<&mut Vec<u8>> {
        match self.entries.get_mut(path) {
            Some(Some(data)) => Ok(data),
            Some(None) => Err(Error::IsADirectory),
            None => Err(Error::NotFound),
        }
    }

    fn check_parent(&self, path: &str) -> Result {
        match parent(path) {
            "" => Ok(()),
            parent => match self.entries.get(parent) {
                Some(None) => Ok(()),
                Some(Some(_)) => Err(Error::NotADirectory),
                None => Err(Error::NotFound),
            },
        }
    }
}

impl FileSystem for Memory {
    type File = String;

    fn open(&mut self, path: &str, options: &OpenOptions) -> Result<String> {
        self.check_parent(path)?;
        if self.entries.contains_key(path) {
            if options.create_new {
                return Err(Error::AlreadyExists);
            }
        } else if options.create || options.create_new {
            self.entries.insert(path.into(), Some(Vec::new()));
        }
        let data = self.data(path)?;
        if options.truncate {
            data.clear();
        }
        Ok(path.into())
    }

    fn close(&mut self, _: String) -> Result {
        self.closed.fetch_add(1, Relaxed);
        if self.fails_to_close {
            return Err(Error::Io);
        }
        Ok(())
    }

    /// Returns up to four bytes at once, as devices may.
    fn read(&mut self, file: &mut String, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let data = self.data(file)?;
        let rest = data.get(offset as usize..).unwrap_or(&[]);
        let size = rest.len().min(buffer.len()).min(4);
        buffer[..size].copy_from_slice(&rest[..size]);
        Ok(size)
    }

    fn write(&mut self, file: &mut String, offset: u64, bytes: &[u8]) -> Result<usize> {
        let data = self.data(file)?;
        let bytes = &bytes[..bytes.len().min(3)];
        let end = offset as usize + bytes.len();
        data.resize(data.len().max(end), 0);
        data[offset as usize..end].copy_from_slice(bytes);
        Ok(bytes.len())
    }

    fn set_len(&mut self, file: &mut String, size: u64) -> Result {
        self.data(file)?.resize(size as usize, 0);
        Ok(())
    }

    fn sync(&mut self, _: &mut String) -> Result {
        self.synced += 1;
        Ok(())
    }

    fn file_metadata(&mut self, file: &mut String) -> Result<Metadata> {
        self.metadata(&file.clone())
    }

    fn metadata(&mut self, path: &str) -> Result<Metadata> {
        match self.data(path) {
            Ok(data) => Ok(Metadata::new(EntryKind::File, data.len() as u64)),
            Err(Error::IsADirectory) => Ok(Metadata::new(EntryKind::Directory, 0)),
            Err(_) if path == "/" => Ok(Metadata::new(EntryKind::Directory, 0)),
            Err(error) => Err(error),
        }
    }

    fn read_dir(&mut self, path: &str) -> Result<Vec<DirEntry>> {
        let path = path.trim_end_matches('/');
        let names: Vec<_> = self.entries.keys().cloned().collect();
        let names = names.into_iter().filter(|name| parent(name) == path);
        names
            .map(|name| {
                Ok(DirEntry {
                    metadata: self.metadata(&name)?,
                    name: name[path.len() + 1..].into(),
                })
            })
            .collect()
    }

    fn create_dir(&mut self, path: &str) -> Result {
        self.check_parent(path)?;
        self.entries.insert(path.into(), None);
        Ok(())
    }

    fn remove_dir(&mut self, path: &str) -> Result {
        if !self.read_dir(path)?.is_empty() {
            return Err(Error::DirectoryNotEmpty);
        }
        self.entries.remove(path).map(drop).ok_or(Error::NotFound)
    }

    fn remove_file(&mut self, path: &str) -> Result {
        self.data(path)?;
        self.entries.remove(path);
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result {
        let entry = self.entries.remove(from).ok_or(Error::NotFound)?;
        self.entries.insert(to.into(), entry);
        Ok(())
    }

    fn space(&mut self) -> Result<Space> {
        Ok(Space {
            free: 1,
            total: 100,
        })
    }
}

/// Reads only, with nothing but the functions that have no default.
struct Constant;

impl FileSystem for Constant {
    type File = ();

    fn open(&mut self, path: &str, options: &OpenOptions) -> Result<()> {
        match path {
            "/seven" if options.can_change() => Err(Error::ReadOnly),
            "/seven" => Ok(()),
            _ => Err(Error::NotFound),
        }
    }

    fn read(&mut self, _: &mut (), offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let size = buffer.len().min(7_u64.saturating_sub(offset) as usize);
        buffer[..size].fill(7);
        Ok(size)
    }

    fn file_metadata(&mut self, _: &mut ()) -> Result<Metadata> {
        Ok(Metadata::new(EntryKind::File, 7))
    }

    fn metadata(&mut self, _: &str) -> Result<Metadata> {
        Ok(Metadata::new(EntryKind::File, 7))
    }

    fn read_dir(&mut self, _: &str) -> Result<Vec<DirEntry>> {
        Err(Error::NotADirectory)
    }
}

const READ_WRITE: OpenOptions = OpenOptions::new().read(true).write(true);

/// The table of devices is shared, and all threads of the host look like the same
/// thread of the console.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

#[test]
fn reads_and_writes_files() {
    let _guard = one_at_a_time();
    mount("rw:", Memory::default()).unwrap();
    write("rw:/a", b"0123456789").unwrap();
    assert_eq!(read("rw:/a").unwrap(), b"0123456789");
    assert_eq!(read("rw:/b"), Err(Error::NotFound));

    let mut file = File::open_with("rw:a", READ_WRITE).unwrap();
    assert_eq!(file.seek(SeekFrom::End(-2)), Ok(8));
    file.write_all(b"abcd").unwrap();
    assert_eq!(file.position(), 12);
    assert_eq!(file.seek(SeekFrom::Current(-6)), Ok(6));
    let mut data = b"> ".to_vec();
    assert_eq!(file.read_to_end(&mut data), Ok(6));
    assert_eq!(data, b"> 67abcd");
    assert_eq!(file.read(&mut [0; 4]), Ok(0));
    assert_eq!(file.seek(SeekFrom::Current(-13)), Err(Error::InvalidInput));
    assert_eq!(file.position(), 12);

    file.set_len(2).unwrap();
    assert_eq!(file.read_to_end(&mut data), Ok(0));
    file.write_all(b"z").unwrap();
    assert_eq!(file.metadata().unwrap().size, 13);
    file.close().unwrap();
    assert_eq!(read("rw:/a").unwrap(), b"01\0\0\0\0\0\0\0\0\0\0z");
    unmount("rw").unwrap();
}

#[test]
fn options_limit_what_a_file_does() {
    let _guard = one_at_a_time();
    mount("options", Memory::default()).unwrap();
    let none = OpenOptions::new();
    let open = |options| File::open_with("options:/a", options);
    assert_eq!(open(none).unwrap_err(), Error::InvalidInput);
    assert_eq!(open(none.create(true)).unwrap_err(), Error::InvalidInput);
    assert_eq!(open(none.write(true)).unwrap_err(), Error::NotFound);

    let mut file = open(none.write(true).create_new(true)).unwrap();
    assert_eq!(file.read(&mut [0]), Err(Error::WrongMode));
    file.write_all(b"12345").unwrap();
    let again = open(none.write(true).create_new(true));
    assert_eq!(again.unwrap_err(), Error::AlreadyExists);

    // Emptying a file takes the right to write.
    let mut file = open(none.read(true).truncate(true)).unwrap();
    assert_eq!(file.write(b"1"), Err(Error::WrongMode));
    assert_eq!(file.set_len(0), Err(Error::WrongMode));
    assert_eq!(file.metadata().unwrap().size, 5);

    let mut file = open(none.append(true).sync(true)).unwrap();
    file.write_all(b"6789").unwrap();
    assert_eq!(read("options:/a").unwrap(), b"123456789");
    assert_eq!(with("options", |fs: &mut Memory| fs.synced), Ok(2));
    unmount("options").unwrap();
}

#[test]
fn directories_and_moves() {
    let _guard = one_at_a_time();
    mount("dirs", Memory::default()).unwrap();
    mount("other", Memory::default()).unwrap();
    create_dir("dirs:/a").unwrap();
    create_dir("dirs:/a/b/").unwrap();
    write("dirs:/a/b/../file", b"abc").unwrap();
    assert_eq!(set_current_dir("dirs:/a/file"), Err(Error::NotADirectory));
    assert_eq!(set_current_dir("dirs:/c"), Err(Error::NotFound));
    set_current_dir("dirs:/a").unwrap();
    assert_eq!(current_dir().unwrap(), "dirs:/a");
    assert_eq!(read("dirs:file").unwrap(), b"abc");

    let entries = read_dir("dirs:").unwrap();
    let entries: Vec<_> = entries
        .iter()
        .map(|entry| (&*entry.name, entry.metadata.kind, entry.metadata.size))
        .collect();
    let expected = [("b", EntryKind::Directory, 0), ("file", EntryKind::File, 3)];
    assert_eq!(entries, expected);

    assert_eq!(remove_dir("dirs:/a"), Err(Error::DirectoryNotEmpty));
    rename("dirs:file", "dirs:/moved").unwrap();
    assert!(metadata("dirs:/moved").unwrap().is_file());
    let moved = rename("dirs:/moved", "other:/moved");
    assert_eq!(moved, Err(Error::CrossesDevices));
    remove_file("dirs:/moved").unwrap();
    remove_dir("dirs:b").unwrap();
    assert_eq!(read_dir("dirs:").unwrap(), []);
    let space = space("dirs:/").unwrap();
    assert_eq!((space.free, space.total), (1, 100));
    unmount("dirs").unwrap();
    unmount("other").unwrap();
}

#[test]
fn files_outlive_the_mount() {
    let _guard = one_at_a_time();
    let memory = Memory::default();
    let closed = Arc::clone(&memory.closed);
    mount("gone", memory).unwrap();
    assert_eq!(mount("gone", Constant), Err(Error::AlreadyExists));
    assert!(devices().iter().any(|name| name == "gone"));
    let mut file = File::create("gone:/a").unwrap();
    unmount("gone").unwrap();
    assert_eq!(unmount("gone"), Err(Error::NoDevice));
    assert_eq!(metadata("gone:/a"), Err(Error::NoDevice));
    file.write_all(b"abc").unwrap();
    assert_eq!(file.metadata().unwrap().size, 3);
    assert_eq!(closed.load(Relaxed), 0);
    drop(file);
    assert_eq!(closed.load(Relaxed), 1);
    assert_eq!(Arc::strong_count(&closed), 1);
}

#[test]
fn close_reports_late_errors_once() {
    let _guard = one_at_a_time();
    let memory = Memory {
        fails_to_close: true,
        ..Memory::default()
    };
    let closed = Arc::clone(&memory.closed);
    mount("late", memory).unwrap();
    assert_eq!(write("late:/a", b"abc"), Err(Error::Io));
    assert_eq!(closed.load(Relaxed), 1);
    unmount("late").unwrap();
}

#[test]
fn small_file_systems_are_read_only() {
    let _guard = one_at_a_time();
    mount("constant", Constant).unwrap();
    assert_eq!(read("constant:/seven").unwrap(), [7; 7]);
    assert_eq!(write("constant:/seven", b""), Err(Error::ReadOnly));
    assert_eq!(create_dir("constant:/a"), Err(Error::ReadOnly));
    assert_eq!(remove_dir("constant:/a"), Err(Error::ReadOnly));
    assert_eq!(remove_file("constant:/a"), Err(Error::ReadOnly));
    assert_eq!(rename("constant:/a", "constant:/b"), Err(Error::ReadOnly));
    assert_eq!(space("constant:/"), Err(Error::Unsupported));
    let other_type = with("constant", |_: &mut Memory| ());
    assert_eq!(other_type, Err(Error::NoDevice));
    unmount("constant").unwrap();
}
