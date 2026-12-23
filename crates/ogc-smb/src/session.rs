// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! Commands on one connection to a share.

use alloc::string::String;
use alloc::vec::Vec;

use bitflags::bitflags;

use crate::message::{Answer, Command, Ids, Reader, Request};
use crate::netbios::{self, MAX_TRANSFER};
use crate::{Error, Login, Stream, ntlm};

bitflags! {
    /// Attributes of files. A search leaves out hidden and system files and
    /// directories unless it asks for them.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Attributes: u32 {
        #[doc(alias = "SMB_SRCH_READONLY")]
        const READ_ONLY = 1;
        #[doc(alias = "SMB_SRCH_HIDDEN")]
        const HIDDEN = 2;
        #[doc(alias = "SMB_SRCH_SYSTEM")]
        const SYSTEM = 4;
        #[doc(alias = "SMB_SRCH_VOLUME")]
        const VOLUME = 8;
        #[doc(alias = "SMB_SRCH_DIRECTORY")]
        const DIRECTORY = 16;
        #[doc(alias = "SMB_SRCH_ARCHIVE")]
        const ARCHIVE = 32;
        const _ = !0;
    }
}

/// What a program does with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Access {
    #[doc(alias = "SMB_OPEN_READING")]
    Read = 0,
    #[doc(alias = "SMB_OPEN_WRITING")]
    Write = 1,
    #[doc(alias = "SMB_OPEN_READWRITE")]
    ReadWrite = 2,
}

/// What others may do with a file in the meantime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Sharing {
    /// The rules of DOS.
    #[doc(alias = "SMB_OPEN_COMPATIBLE")]
    Compatible = 0,
    #[doc(alias = "SMB_DENY_READWRITE")]
    DenyReadWrite = 0x10,
    #[doc(alias = "SMB_DENY_WRITE")]
    DenyWrite = 0x20,
    #[doc(alias = "SMB_DENY_READ")]
    DenyRead = 0x30,
    #[doc(alias = "SMB_DENY_NONE")]
    DenyNone = 0x40,
}

bitflags! {
    /// What happens when a file exists and when it does not. Without a flag for a
    /// case, opening fails.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct OpenMode: u16 {
        /// Opens files that exist.
        #[doc(alias = "SMB_OF_OPEN")]
        const OPEN = 1;
        /// Opens files that exist and removes their contents.
        #[doc(alias = "SMB_OF_TRUNCATE")]
        const TRUNCATE = 2;
        /// Creates files that do not exist.
        #[doc(alias = "SMB_OF_CREATE")]
        const CREATE = 16;
    }
}

/// Steps of 100 ns since the start of 1601, in the local time of the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileTime(pub u64);

impl FileTime {
    /// Seconds since the start of 1970.
    pub const fn unix_seconds(self) -> i64 {
        (self.0 / 10_000_000) as i64 - 11_644_473_600
    }
}

/// File or directory on the server.
#[doc(alias = "SMBDIRENTRY")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub attributes: Attributes,
    pub created: FileTime,
    pub accessed: FileTime,
    pub modified: FileTime,
}

impl Entry {
    pub fn is_directory(&self) -> bool {
        self.attributes.contains(Attributes::DIRECTORY)
    }
}

/// Size of a share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskSpace {
    /// Bytes in a block.
    pub block_size: u32,
    pub blocks: u32,
    pub free_blocks: u32,
}

/// Subcommands of [`Command::Transaction`].
#[derive(Clone, Copy, Debug)]
#[repr(u16)]
enum Transaction {
    #[doc(alias = "SMB_FIND_FIRST2")]
    FindFirst = 1,
    #[doc(alias = "SMB_FIND_NEXT2")]
    FindNext = 2,
    #[doc(alias = "SMB_QUERY_PATH_INFO")]
    PathInformation = 5,
}

/// Structure of the data that the server sends about files.
#[doc(alias = "SMB_QUERY_FILE_ALL_INFO")]
const ALL_INFORMATION: u16 = 0x107;
const BOTH_DIRECTORY_INFORMATION: u16 = 0x104;

/// Progress of a directory search.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Position {
    id: u16,
    /// The server closes the search after the last entry.
    pub is_done: bool,
}

#[doc(alias = "CAP_UNICODE")]
const CAN_UNICODE: u32 = 0x0004;
const CAN_WRITE_LARGE: u32 = 0x8000;

/// What the server said about itself.
#[derive(Debug, Default)]
struct Server {
    max_buffer: u16,
    max_requests: u16,
    max_circuits: u16,
    key: u32,
    capabilities: u32,
    challenge: Option<[u8; 8]>,
    domain: String,
    /// Difference between UTC and its local time.
    time_offset: i64,
}

#[doc(alias = "SMBSESSION")]
#[derive(Debug)]
pub(crate) struct Session<S> {
    stream: S,
    ids: Ids,
    server: Server,
    is_unicode: bool,
    /// Holds a request and then the answer to it.
    buffer: Vec<u8>,
}

impl<S: Stream> Session<S> {
    /// Logs in and opens the share.
    #[doc(alias = "do_smbconnect")]
    pub fn new(stream: S, login: &Login) -> Result<Self, Error> {
        let mut session = Self {
            stream,
            ids: Ids::default(),
            server: Server::default(),
            is_unicode: false,
            buffer: Vec::new(),
        };
        session.negotiate()?;
        session.log_in(login)?;
        session.open_share(login)?;
        Ok(session)
    }

    fn exchange(
        &mut self,
        command: Command,
        build: impl FnOnce(&mut Request<'_>),
    ) -> Result<Answer<'_>, Error> {
        let mut request = Request::new(&mut self.buffer, command, self.ids, self.is_unicode);
        build(&mut request);
        netbios::send(&mut self.stream, request.finish())?;
        netbios::receive(&mut self.stream, &mut self.buffer)?;
        Answer::new(&self.buffer, command)
    }

    #[doc(alias = "SMB_NegotiateProtocol")]
    fn negotiate(&mut self) -> Result<(), Error> {
        let answer = self.exchange(Command::Negotiate, |request| {
            request.begin_bytes();
            request.bytes(b"\x02NT LM 0.12\0");
        })?;
        let (mut words, mut bytes) = answer.parts()?;
        // Servers without a common dialect answer with a single word.
        if words.u16()? != 0 {
            return Err(Error::NoCommonDialect);
        }
        let _security_mode = words.u8().map_err(|_| Error::NoCommonDialect)?;
        let max_requests = words.u16()?;
        let max_circuits = words.u16()?;
        let max_buffer = words.u32()?.min(MAX_TRANSFER as u32) as u16;
        let _max_raw = words.u32()?;
        let key = words.u32()?;
        let capabilities = words.u32()?;
        let _time = words.u64()?;
        let time_zone = words.u16()? as i16;
        let is_unicode = capabilities & CAN_UNICODE != 0;
        let challenge = match words.u8()? {
            0 => None,
            8 => {
                let mut challenge = [0; 8];
                challenge.copy_from_slice(bytes.bytes(8)?);
                Some(challenge)
            }
            _ => return Err(Error::ChallengeLength),
        };
        self.server = Server {
            max_buffer,
            max_requests,
            max_circuits,
            key,
            capabilities,
            challenge,
            domain: bytes.text(is_unicode),
            time_offset: i64::from(time_zone) * 60 * 10_000_000,
        };
        self.is_unicode = is_unicode;
        Ok(())
    }

    #[doc(alias = "SMB_SetupAndX")]
    fn log_in(&mut self, login: &Login) -> Result<(), Error> {
        // Without a challenge the server wants the password itself. It gets none.
        let proof = self
            .server
            .challenge
            .map(|challenge| ntlm::respond(&login.password, challenge));
        let proof = proof.as_ref().map_or(&[][..], |proof| &proof[..]);
        let server = core::mem::take(&mut self.server);
        let is_unicode = self.is_unicode;

        let answer = self.exchange(Command::SessionSetup, |request| {
            request.no_second_command();
            request.u16(server.max_buffer);
            request.u16(server.max_requests);
            request.u16(server.max_circuits);
            request.u32(server.key);
            // The weaker proof for old servers is left empty.
            request.u16(proof.len() as u16);
            request.u16(proof.len() as u16);
            request.u32(0);
            request.u32(if is_unicode { CAN_UNICODE } else { 0 });
            request.begin_bytes();
            request.zeros(proof.len());
            request.bytes(proof);
            request.text(&login.user.to_ascii_uppercase());
            request.text(if login.user.is_empty() {
                ""
            } else {
                &server.domain
            });
            request.text("Unix (libOGC)");
            request.text("Nintendo Wii");
        })?;
        self.ids.user = answer.ids().user;
        self.server = server;
        Ok(())
    }

    #[doc(alias = "SMB_TreeAndX")]
    fn open_share(&mut self, login: &Login) -> Result<(), Error> {
        let path = alloc::format!("\\\\{}\\{}", login.server, login.share).to_ascii_uppercase();
        let answer = self.exchange(Command::TreeConnect, |request| {
            request.no_second_command();
            request.u16(0);
            // Length of an empty password.
            request.u16(1);
            request.begin_bytes();
            request.u8(0);
            request.text(&path);
            // Any kind of share.
            request.bytes(b"?????\0");
        })?;
        self.ids.tree = answer.ids().tree;
        Ok(())
    }

    pub fn open(
        &mut self,
        path: &str,
        access: Access,
        sharing: Sharing,
        mode: OpenMode,
    ) -> Result<u16, Error> {
        let answer = self.exchange(Command::Open, |request| {
            request.no_second_command();
            request.u16(0);
            request.u16(access as u16 | sharing as u16);
            request.u16((Attributes::HIDDEN | Attributes::SYSTEM).bits() as u16);
            // Attributes and time of a new file.
            request.u16(0);
            request.u32(0);
            request.u16(mode.bits());
            // Size, time limit and reserved words.
            request.zeros(12);
            request.begin_bytes();
            request.text(path);
        })?;
        let mut words = answer.words()?;
        words.skip(4)?;
        words.u16()
    }

    pub fn close(&mut self, file: u16) -> Result<(), Error> {
        const KEEP_TIME: u32 = u32::MAX;
        self.exchange(Command::Close, |request| {
            request.u16(file);
            request.u32(KEEP_TIME);
        })
        .map(drop)
    }

    /// Reads up to [`MAX_TRANSFER`] bytes.
    pub fn read(&mut self, file: u16, offset: u64, buffer: &mut [u8]) -> Result<usize, Error> {
        let limit = buffer.len().min(MAX_TRANSFER) as u16;
        let answer = self.exchange(Command::Read, |request| {
            request.no_second_command();
            request.u16(file);
            request.u32(offset as u32);
            request.u16(limit);
            request.u16(limit);
            request.u32(0);
            request.u16(limit);
            request.u32((offset >> 32) as u32);
        })?;
        let mut words = answer.words()?;
        words.skip(10)?;
        let len = words.u16()?;
        let data_offset = words.u16()?;
        if len > limit {
            return Err(Error::Malformed);
        }
        let data = answer.section(data_offset, len)?.rest();
        buffer[..data.len()].copy_from_slice(data);
        Ok(data.len())
    }

    /// Writes some of the data and returns how much.
    pub fn write(&mut self, file: u16, offset: u64, data: &[u8]) -> Result<usize, Error> {
        /// Room for everything in front of the data.
        const HEADERS: usize = 64;
        const MIN_BUFFER: usize = 1024;
        let limit = if self.server.capabilities & CAN_WRITE_LARGE != 0 {
            MAX_TRANSFER
        } else {
            usize::from(self.server.max_buffer).max(MIN_BUFFER)
        };
        let data = &data[..data.len().min(limit - HEADERS)];

        let answer = self.exchange(Command::Write, |request| {
            request.no_second_command();
            request.u16(file);
            request.u32(offset as u32);
            // Time limit, mode, bytes left and upper half of the length.
            request.zeros(10);
            request.u16(data.len() as u16);
            // The data starts behind this word, four more and the byte count.
            request.u16(request.offset() as u16 + 8);
            request.u32((offset >> 32) as u32);
            request.begin_bytes();
            request.bytes(data);
        })?;
        let mut words = answer.words()?;
        words.skip(4)?;
        let written = usize::from(words.u16()?);
        if written > data.len() {
            return Err(Error::Malformed);
        }
        Ok(written)
    }

    pub fn create_directory(&mut self, path: &str) -> Result<(), Error> {
        self.exchange(Command::CreateDirectory, |request| {
            request.begin_bytes();
            request.marked_text(path);
        })
        .map(drop)
    }

    pub fn delete_directory(&mut self, path: &str) -> Result<(), Error> {
        self.exchange(Command::DeleteDirectory, |request| {
            request.begin_bytes();
            request.marked_text(path);
        })
        .map(drop)
    }

    pub fn delete(&mut self, path: &str) -> Result<(), Error> {
        self.exchange(Command::Delete, |request| {
            request.u16(Attributes::HIDDEN.bits() as u16);
            request.begin_bytes();
            request.marked_text(path);
        })
        .map(drop)
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.exchange(Command::Rename, |request| {
            request.u16(Attributes::HIDDEN.bits() as u16);
            request.begin_bytes();
            request.marked_text(from);
            request.marked_text(to);
        })
        .map(drop)
    }

    pub fn disk_space(&mut self) -> Result<DiskSpace, Error> {
        let answer = self.exchange(Command::DiskInformation, |_| {})?;
        let mut words = answer.words()?;
        let units = u32::from(words.u16()?);
        let blocks_per_unit = u32::from(words.u16()?);
        let block_size = words.u16()?.into();
        let free_units = u32::from(words.u16()?);
        Ok(DiskSpace {
            block_size,
            blocks: units * blocks_per_unit,
            free_blocks: free_units * blocks_per_unit,
        })
    }

    /// Runs a transaction and returns its parameters and data.
    #[doc(alias = "MakeTRANS2Header")]
    fn transact(
        &mut self,
        kind: Transaction,
        build: impl FnOnce(&mut Request<'_>),
    ) -> Result<(Reader<'_>, Reader<'_>), Error> {
        const MAX_PARAMETERS: u16 = 10;
        const MAX_DATA: u16 = 16384;

        let answer = self.exchange(Command::Transaction, |request| {
            let lengths = request.offset();
            // Lengths of all parameters and all data.
            request.zeros(4);
            request.u16(MAX_PARAMETERS);
            request.u16(MAX_DATA);
            // Setup words, flags, time limit and a reserved word.
            request.zeros(10);
            // Length and offset of parameters and data in this message.
            request.zeros(8);
            request.u16(1);
            request.u16(kind as u16);
            request.begin_bytes();
            // An empty name, and space up to a multiple of four.
            request.zeros(3);
            let start = request.offset();
            build(request);
            let len = (request.offset() - start) as u16;
            request.set_u16(lengths, len);
            request.set_u16(lengths + 18, len);
            request.set_u16(lengths + 20, start as u16);
        })?;
        let mut words = answer.words()?;
        words.skip(6)?;
        let parameters_len = words.u16()?;
        let parameters = words.u16()?;
        words.skip(2)?;
        let data_len = words.u16()?;
        let data = words.u16()?;
        Ok((
            answer.section(parameters, parameters_len)?,
            answer.section(data, data_len)?,
        ))
    }

    pub fn path_information(&mut self, path: &str) -> Result<Entry, Error> {
        let offset = self.server.time_offset;
        let (_, mut data) = self.transact(Transaction::PathInformation, |request| {
            request.u16(ALL_INFORMATION);
            request.u32(0);
            request.text(path);
        })?;
        let [created, accessed, modified] = times(&mut data, offset)?;
        let attributes = Attributes::from_bits_retain(data.u32()?);
        // Reserved bytes and the space that the file takes.
        data.skip(12)?;
        Ok(Entry {
            name: path.into(),
            size: data.u64()?,
            attributes,
            created,
            accessed,
            modified,
        })
    }

    pub fn find_first(
        &mut self,
        pattern: &str,
        attributes: Attributes,
    ) -> Result<(Position, Option<Entry>), Error> {
        const CLOSE_AFTER_LAST: u16 = 2;
        let (offset, is_unicode) = (self.server.time_offset, self.is_unicode);
        let (mut parameters, data) = self.transact(Transaction::FindFirst, |request| {
            request.u16(attributes.bits() as u16);
            // One entry at a time.
            request.u16(1);
            request.u16(CLOSE_AFTER_LAST | WITH_RESUME_KEYS);
            request.u16(BOTH_DIRECTORY_INFORMATION);
            request.u32(0);
            request.text(pattern);
        })?;
        let id = parameters.u16()?;
        let (is_done, entry) = found(parameters, data, offset, is_unicode)?;
        Ok((Position { id, is_done }, entry))
    }

    pub fn find_next(&mut self, position: &mut Position) -> Result<Option<Entry>, Error> {
        const CONTINUE: u16 = 8;
        let (offset, is_unicode) = (self.server.time_offset, self.is_unicode);
        let (parameters, data) = self.transact(Transaction::FindNext, |request| {
            request.u16(position.id);
            request.u16(1);
            request.u16(BOTH_DIRECTORY_INFORMATION);
            request.u32(0);
            request.u16(WITH_RESUME_KEYS | CONTINUE);
            request.text("");
        })?;
        let (is_done, entry) = found(parameters, data, offset, is_unicode)?;
        position.is_done = is_done;
        Ok(entry)
    }

    pub fn close_search(&mut self, position: Position) -> Result<(), Error> {
        self.exchange(Command::CloseSearch, |request| request.u16(position.id))
            .map(drop)
    }
}

const WITH_RESUME_KEYS: u16 = 4;

fn times(data: &mut Reader<'_>, offset: i64) -> Result<[FileTime; 3], Error> {
    let mut time = || Ok(FileTime(data.u64()?.saturating_sub_signed(offset)));
    let times = [time()?, time()?, time()?];
    // The last change of anything about the file.
    data.skip(8)?;
    Ok(times)
}

/// Whether the search has ended, and what it has found.
fn found(
    mut parameters: Reader<'_>,
    mut data: Reader<'_>,
    offset: i64,
    is_unicode: bool,
) -> Result<(bool, Option<Entry>), Error> {
    let count = parameters.u16()?;
    let is_done = parameters.u16()? != 0;
    if count == 0 {
        // Another question would give the same answer.
        return Ok((true, None));
    }
    // Offset and number of the entry.
    data.skip(8)?;
    let [created, accessed, modified] = times(&mut data, offset)?;
    let size = data.u64()?;
    // The space that the file takes.
    data.skip(8)?;
    let attributes = Attributes::from_bits_retain(data.u32()?);
    let name_len = data.u32()?;
    // Extended attributes and the short name.
    data.skip(30)?;
    let entry = Entry {
        name: data.part(name_len as usize)?.text(is_unicode),
        size,
        attributes,
        created,
        accessed,
        modified,
    };
    Ok((is_done, Some(entry)))
}
