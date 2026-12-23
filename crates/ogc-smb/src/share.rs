// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use ogc_fs::{DirEntry, EntryKind, FileSystem, Metadata, OpenOptions, Result, Space, TimeStamps};

use crate::{Access, Attributes, Client, Entry, Error, File, Login, Network, OpenMode, Sharing};

#[doc(alias = "SMB_READ_BUFFERSIZE")]
const PAGE_SIZE: usize = 65472;
const PAGES: usize = 8;
#[doc(alias = "SMB_WRITE_BUFFERSIZE")]
const WRITE_SIZE: usize = 60 * 1024;
/// How often a transfer is tried.
const TRIES: u32 = 3;

/// File of a [`Share`].
#[derive(Debug, PartialEq, Eq)]
pub struct ShareFile(u32);

/// A share as a [`FileSystem`].
///
/// It reads ahead and collects small writes. The data that waits is written with
/// [`flush`](Self::flush), when its file is read, synchronized or closed, and before
/// all functions that take a path. An error of such a late write comes with the next
/// call for its file.
///
/// When the connection is lost, transfers make a new one and open their file again.
#[doc(alias = "smb_env")]
pub struct Share<N: Network> {
    client: Client<N>,
    search: Attributes,
    files: BTreeMap<u32, OpenFile>,
    next_id: u32,
    /// The page that was used last is at the end.
    pages: Vec<Page>,
    waiting: Waiting,
}

#[doc(alias = "SMBFILESTRUCT")]
struct OpenFile {
    path: String,
    access: Access,
    /// `None` when it could not be opened again.
    handle: Option<File>,
    /// Its size leaves out data that waits.
    metadata: Metadata,
    late_error: Option<ogc_fs::Error>,
}

/// Part of a file that was read.
#[doc(alias = "smb_cache_page")]
struct Page {
    file: u32,
    offset: u64,
    data: Vec<u8>,
}

/// Data that has to be written.
#[doc(alias = "smb_write_cache")]
#[derive(Default)]
struct Waiting {
    file: u32,
    offset: u64,
    /// Empty when nothing waits.
    data: Vec<u8>,
    /// Whether there was a write since the last [`Share::flush_idle`].
    is_recent: bool,
}

fn overlaps(start: u64, len: usize, other: u64, other_len: usize) -> bool {
    start < other + other_len as u64 && other < start + len as u64
}

/// Whether opening the file again may help.
fn is_lost(error: Error) -> bool {
    match error {
        Error::Refused(status) => status.is_bad_handle(),
        Error::StaleFile => true,
        error => error.ends_connection(),
    }
}

impl OpenFile {
    /// Runs a command that can be repeated.
    fn run<N: Network, T>(
        &mut self,
        client: &mut Client<N>,
        mut action: impl FnMut(&mut Client<N>, &File) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut tries = TRIES;
        loop {
            let result = match &self.handle {
                Some(handle) => action(client, handle),
                None => Err(Error::StaleFile),
            };
            tries -= 1;
            match result {
                Err(error) if tries > 0 && is_lost(error) => {}
                result => return result,
            }
            if let Some(handle) = self.handle.take() {
                // The server has usually forgotten it.
                let _ = client.close(handle);
            }
            match client.open(&self.path, self.access, Sharing::Compatible, OpenMode::OPEN) {
                Ok(handle) => self.handle = Some(handle),
                Err(error) if is_lost(error) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl From<&Entry> for Metadata {
    fn from(entry: &Entry) -> Self {
        let kind = if entry.is_directory() {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        let [created, modified, accessed] = [entry.created, entry.modified, entry.accessed]
            .map(|time| u64::try_from(time.unix_seconds()).unwrap_or(0));
        Self {
            time_stamps: Some(TimeStamps {
                created,
                modified,
                accessed,
            }),
            ..Self::new(kind, entry.size)
        }
    }
}

impl<N: Network> Share<N> {
    /// Connects to a share.
    pub fn new(network: N, login: Login) -> Result<Self, Error> {
        Ok(Client::new(network, login)?.into())
    }

    /// Makes sure that the server still answers, and connects again if not.
    pub fn check_connection(&mut self) -> Result<(), Error> {
        self.client.ensure_connected()
    }

    /// Chooses which entries a directory list contains, see [`Client::search`].
    /// Hidden and system files are missing from it at first.
    pub fn set_search_attributes(&mut self, attributes: Attributes) {
        self.search = attributes;
    }

    /// Writes the data that waits.
    #[doc(alias = "FlushWriteSMBCache")]
    pub fn flush(&mut self) -> Result {
        let mut data = core::mem::take(&mut self.waiting.data);
        let result = match self.files.get_mut(&self.waiting.file) {
            Some(file) if !data.is_empty() => {
                let start = self.waiting.offset;
                let mut done = 0;
                let result = loop {
                    let (at, rest) = (start + done as u64, &data[done..]);
                    if rest.is_empty() {
                        break Ok(());
                    }
                    match file.run(&mut self.client, |client, file| {
                        client.write(file, at, rest)
                    }) {
                        Ok(0) => break Err(ogc_fs::Error::NoSpace),
                        Ok(len) => done += len,
                        Err(error) => break Err(error.into()),
                    }
                };
                file.metadata.size = file.metadata.size.max(start + done as u64);
                result
            }
            _ => Ok(()),
        };
        data.clear();
        self.waiting.data = data;
        result
    }

    /// Writes the data that waits if there was no write since the last call. A
    /// program can call this from time to time, so that data does not wait forever.
    pub fn flush_idle(&mut self) {
        if !core::mem::take(&mut self.waiting.is_recent) {
            self.flush_for_others();
        }
    }

    /// Writes the data that waits, and keeps an error for its file.
    fn flush_for_others(&mut self) {
        if let Err(error) = self.flush()
            && let Some(file) = self.files.get_mut(&self.waiting.file)
        {
            file.late_error = Some(error);
        }
    }

    /// Writes the data that waits for a file, and reports its late error.
    fn settle(&mut self, id: u32) -> Result<&mut OpenFile> {
        if self.waiting.file == id {
            self.flush()?;
        }
        let file = self.files.get_mut(&id).ok_or(ogc_fs::Error::InvalidInput)?;
        match file.late_error.take() {
            Some(error) => Err(error),
            None => Ok(file),
        }
    }

    /// Size of a file with the data that waits.
    fn size(&self, id: u32) -> Result<u64> {
        let file = self.files.get(&id).ok_or(ogc_fs::Error::InvalidInput)?;
        let waiting = match &self.waiting {
            waiting if waiting.file == id && !waiting.data.is_empty() => {
                waiting.offset + waiting.data.len() as u64
            }
            _ => 0,
        };
        Ok(file.metadata.size.max(waiting))
    }

    /// Describes something on the server. This can be repeated safely.
    fn entry(&mut self, path: &str) -> Result<Entry, Error> {
        match self.client.entry(path) {
            Err(error) if error.ends_connection() => self.client.entry(path),
            result => result,
        }
    }

    /// The data of a file from an offset on, as far as it is in a page. It is empty
    /// at the end of the file.
    #[doc(alias = "ReadSMBFromCache")]
    fn page(&mut self, id: u32, offset: u64) -> Result<&[u8]> {
        let hit = self.pages.iter().position(|page| {
            page.file == id && (page.offset..page.offset + page.data.len() as u64).contains(&offset)
        });
        let page = match hit {
            Some(index) => self.pages.remove(index),
            None => self.load(id, offset)?,
        };
        self.pages.push(page);
        let page = &self.pages[self.pages.len() - 1];
        Ok(&page.data[(offset - page.offset) as usize..])
    }

    fn load(&mut self, id: u32, offset: u64) -> Result<Page> {
        let file = self.files.get_mut(&id).ok_or(ogc_fs::Error::InvalidInput)?;
        let rest = file.metadata.size.saturating_sub(offset);
        let len = rest.min(PAGE_SIZE as u64) as usize;
        self.pages
            .retain(|page| page.file != id || !overlaps(offset, len, page.offset, page.data.len()));
        let mut data = if self.pages.len() < PAGES {
            Vec::new()
        } else {
            self.pages.remove(0).data
        };
        data.clear();
        data.try_reserve_exact(PAGE_SIZE)
            .map_err(|_| ogc_fs::Error::NoMemory)?;
        data.resize(len, 0);
        let len = file.run(&mut self.client, |client, file| {
            client.read(file, offset, &mut data)
        })?;
        data.truncate(len);
        Ok(Page {
            file: id,
            offset,
            data,
        })
    }
}

impl<N: Network> From<Client<N>> for Share<N> {
    fn from(client: Client<N>) -> Self {
        Self {
            client,
            search: Attributes::DIRECTORY.union(Attributes::READ_ONLY),
            files: BTreeMap::new(),
            next_id: 0,
            pages: Vec::new(),
            waiting: Waiting::default(),
        }
    }
}

impl<N: Network> Drop for Share<N> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

impl<N: Network> FileSystem for Share<N> {
    type File = ShareFile;

    fn open(&mut self, path: &str, options: &OpenOptions) -> Result<ShareFile> {
        self.flush_for_others();
        let access = match (options.read, options.can_write()) {
            (true, true) => Access::ReadWrite,
            (false, true) => Access::Write,
            _ => Access::Read,
        };
        let (mode, mut metadata) = match self.entry(path).map_err(ogc_fs::Error::from) {
            Ok(_) if options.create_new => return Err(ogc_fs::Error::AlreadyExists),
            Ok(entry) if entry.is_directory() => return Err(ogc_fs::Error::IsADirectory),
            Ok(entry) if options.truncate => (OpenMode::TRUNCATE, Metadata::from(&entry)),
            Ok(entry) => (OpenMode::OPEN, Metadata::from(&entry)),
            Err(ogc_fs::Error::NotFound) if options.create || options.create_new => {
                (OpenMode::CREATE, Metadata::new(EntryKind::File, 0))
            }
            Err(error) => return Err(error),
        };
        if mode == OpenMode::TRUNCATE {
            metadata.size = 0;
        }
        let handle = self.client.open(path, access, Sharing::Compatible, mode)?;
        let id = self.next_id;
        self.next_id += 1;
        let file = OpenFile {
            path: path.into(),
            access,
            handle: Some(handle),
            metadata,
            late_error: None,
        };
        self.files.insert(id, file);
        Ok(ShareFile(id))
    }

    fn close(&mut self, ShareFile(id): ShareFile) -> Result {
        let result = self.settle(id).map(drop);
        self.pages.retain(|page| page.file != id);
        let file = self.files.remove(&id);
        let closed = match file.and_then(|file| file.handle) {
            Some(handle) => self.client.close(handle),
            None => Ok(()),
        };
        match closed {
            Err(error @ Error::Refused(_)) => result.and(Err(error.into())),
            // A lost connection closes the file too, and all data was confirmed.
            _ => result,
        }
    }

    fn read(&mut self, file: &mut ShareFile, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        self.settle(file.0)?;
        let mut done = 0;
        while done < buffer.len() {
            match self.page(file.0, offset + done as u64) {
                Ok([]) => break,
                Ok(data) => {
                    let len = data.len().min(buffer.len() - done);
                    buffer[done..done + len].copy_from_slice(&data[..len]);
                    done += len;
                }
                // The next call finds the error again.
                Err(_) if done > 0 => break,
                Err(error) => return Err(error),
            }
        }
        Ok(done)
    }

    /// Writes data. The offset must not be behind the end of the file.
    #[doc(alias = "WriteSMBUsingCache")]
    fn write(&mut self, file: &mut ShareFile, offset: u64, data: &[u8]) -> Result<usize> {
        let id = file.0;
        let end = self.waiting.offset + self.waiting.data.len() as u64;
        let continues = self.waiting.file == id && end == offset;
        if !continues && self.waiting.file != id {
            self.flush_for_others();
        }
        if !continues {
            self.settle(id)?;
        }
        if offset > self.size(id)? {
            return Err(ogc_fs::Error::InvalidInput);
        }
        self.pages.retain(|page| {
            page.file != id || !overlaps(offset, data.len(), page.offset, page.data.len())
        });
        let mut rest = data;
        while !rest.is_empty() {
            if self.waiting.data.is_empty() {
                self.settle(id)?;
                let reserved = self.waiting.data.try_reserve_exact(WRITE_SIZE);
                reserved.map_err(|_| ogc_fs::Error::NoMemory)?;
                self.waiting.file = id;
                self.waiting.offset = offset + (data.len() - rest.len()) as u64;
            }
            let len = rest.len().min(WRITE_SIZE - self.waiting.data.len());
            let (now, later) = rest.split_at(len);
            self.waiting.data.extend_from_slice(now);
            rest = later;
            if self.waiting.data.len() == WRITE_SIZE {
                self.flush()?;
            }
        }
        self.waiting.is_recent = true;
        Ok(data.len())
    }

    fn set_len(&mut self, _: &mut ShareFile, _: u64) -> Result {
        Err(ogc_fs::Error::Unsupported)
    }

    fn sync(&mut self, file: &mut ShareFile) -> Result {
        self.settle(file.0).map(drop)
    }

    /// The time stamps are from when the file was opened.
    fn file_metadata(&mut self, file: &mut ShareFile) -> Result<Metadata> {
        let size = self.size(file.0)?;
        Ok(Metadata {
            size,
            ..self.files[&file.0].metadata
        })
    }

    fn metadata(&mut self, path: &str) -> Result<Metadata> {
        if path == "/" {
            return Ok(Metadata::new(EntryKind::Directory, 0));
        }
        self.flush_for_others();
        Ok((&self.entry(path)?).into())
    }

    fn read_dir(&mut self, path: &str) -> Result<Vec<DirEntry>> {
        if !self.metadata(path)?.is_dir() {
            return Err(ogc_fs::Error::NotADirectory);
        }
        self.flush_for_others();
        let pattern = [path.trim_end_matches('/'), "/*"].concat();
        let entries = self.client.search(&pattern, self.search)?;
        let entries = entries.filter_map(|entry| match entry {
            Ok(entry) if entry.name == "." || entry.name == ".." => None,
            Ok(entry) => Some(Ok(DirEntry {
                metadata: (&entry).into(),
                name: entry.name,
            })),
            Err(error) => Some(Err(error.into())),
        });
        entries.collect()
    }

    fn create_dir(&mut self, path: &str) -> Result {
        Ok(self.client.create_directory(path)?)
    }

    fn remove_dir(&mut self, path: &str) -> Result {
        Ok(self.client.delete_directory(path)?)
    }

    fn remove_file(&mut self, path: &str) -> Result {
        self.flush_for_others();
        Ok(self.client.delete(path)?)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result {
        self.flush_for_others();
        Ok(self.client.rename(from, to)?)
    }

    fn space(&mut self) -> Result<Space> {
        let space = self.client.disk_space()?;
        let size = |blocks| u64::from(space.block_size) * u64::from(blocks);
        Ok(Space {
            free: size(space.free_blocks),
            total: size(space.blocks),
        })
    }
}
