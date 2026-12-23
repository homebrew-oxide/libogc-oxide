// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! Building requests and reading answers. All values are little endian, and
//! offsets count from the start of the SMB header.

use alloc::string::String;
use alloc::vec::Vec;

use crate::netbios::HEADER_LEN as FRAME_LEN;
use crate::{Error, Status};

#[doc(alias = "SMB_HEADER_SIZE")]
pub(crate) const HEADER_LEN: usize = 32;
#[doc(alias = "SMB_PROTO")]
const PROTOCOL: [u8; 4] = *b"\xffSMB";

/// Names may be longer than in DOS.
const LONG_NAMES: u16 = 0x0001;
const NT_STATUS: u16 = 0x4000;
const UNICODE: u16 = 0x8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Command {
    #[doc(alias = "SMB_COM_CREATE_DIRECTORY")]
    CreateDirectory = 0x00,
    #[doc(alias = "SMB_COM_DELETE_DIRECTORY")]
    DeleteDirectory = 0x01,
    #[doc(alias = "SMB_CLOSE")]
    Close = 0x04,
    #[doc(alias = "SMB_COM_DELETE")]
    Delete = 0x06,
    #[doc(alias = "SMB_COM_RENAME")]
    Rename = 0x07,
    #[doc(alias = "SMB_OPEN_ANDX")]
    Open = 0x2d,
    #[doc(alias = "SMB_READ_ANDX")]
    Read = 0x2e,
    #[doc(alias = "SMB_WRITE_ANDX")]
    Write = 0x2f,
    #[doc(alias = "SMB_TRANS2")]
    Transaction = 0x32,
    #[doc(alias = "SMB_FIND_CLOSE2")]
    CloseSearch = 0x34,
    #[doc(alias = "SMB_NEG_PROTOCOL")]
    Negotiate = 0x72,
    #[doc(alias = "SMB_SETUP_ANDX")]
    SessionSetup = 0x73,
    #[doc(alias = "SMB_TREEC_ANDX")]
    TreeConnect = 0x75,
    #[doc(alias = "SMB_COM_QUERY_INFORMATION_DISK")]
    DiskInformation = 0x80,
}

/// Numbers that the server gave out for the header.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ids {
    pub tree: u16,
    pub user: u16,
}

#[derive(Debug)]
pub(crate) struct Request<'a> {
    data: &'a mut Vec<u8>,
    is_unicode: bool,
    /// Where the byte count is, after all words were added.
    byte_count: Option<usize>,
}

impl<'a> Request<'a> {
    /// Starts a request in `data`, with a frame around it.
    #[doc(alias = "MakeSMBHeader")]
    pub fn new(data: &'a mut Vec<u8>, command: Command, ids: Ids, is_unicode: bool) -> Self {
        const CASELESS_PATHS: u8 = 0x08;
        const PROCESS: u16 = 0xdead;
        const MESSAGE: u16 = 1;
        let unicode = if is_unicode { UNICODE } else { 0 };

        data.clear();
        let mut request = Self {
            data,
            is_unicode,
            byte_count: None,
        };
        request.zeros(FRAME_LEN);
        request.bytes(&PROTOCOL);
        request.u8(command as u8);
        request.zeros(4);
        request.u8(CASELESS_PATHS);
        request.u16(LONG_NAMES | unicode);
        request.zeros(12);
        for id in [ids.tree, PROCESS, ids.user, MESSAGE] {
            request.u16(id);
        }
        // The number of words.
        request.u8(0);
        request
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.data.extend_from_slice(bytes);
    }

    pub fn u8(&mut self, value: u8) {
        self.data.push(value);
    }

    pub fn u16(&mut self, value: u16) {
        self.bytes(&value.to_le_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.bytes(&value.to_le_bytes());
    }

    /// Replaces a value at an offset.
    pub fn set_u16(&mut self, offset: usize, value: u16) {
        self.data[FRAME_LEN + offset..][..2].copy_from_slice(&value.to_le_bytes());
    }

    pub fn zeros(&mut self, count: usize) {
        self.data.resize(self.data.len() + count, 0);
    }

    /// Words that say that no second command follows.
    pub fn no_second_command(&mut self) {
        self.bytes(&[0xff, 0, 0, 0]);
    }

    /// Offset of the next byte.
    pub fn offset(&self) -> usize {
        self.data.len() - FRAME_LEN
    }

    /// Ends the words. Everything after them belongs to the bytes.
    pub fn begin_bytes(&mut self) {
        let words = (self.offset() - HEADER_LEN - 1) / 2;
        self.data[FRAME_LEN + HEADER_LEN] = words as u8;
        self.byte_count = Some(self.offset());
        self.u16(0);
    }

    /// Adds text with a zero at the end.
    #[doc(alias = "utf8_to_utf16")]
    pub fn text(&mut self, text: &str) {
        if self.is_unicode {
            self.zeros(self.offset() % 2);
            for unit in text.encode_utf16().chain([0]) {
                self.u16(unit);
            }
        } else {
            self.bytes(text.as_bytes());
            self.u8(0);
        }
    }

    /// Adds text behind the mark that old commands want.
    pub fn marked_text(&mut self, text: &str) {
        self.u8(0x04);
        self.text(text);
    }

    /// Fills in the lengths and returns the frame.
    pub fn finish(mut self) -> &'a [u8] {
        if self.byte_count.is_none() {
            self.begin_bytes();
        }
        if let Some(at) = self.byte_count {
            self.set_u16(at, (self.offset() - at - 2) as u16);
        }
        let len = self.offset() as u32;
        self.data[..FRAME_LEN].copy_from_slice(&len.to_be_bytes());
        self.data
    }
}

/// Values that follow each other.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, len: usize) -> Result<&'a [u8], Error> {
        self.0.split_off(..len).ok_or(Error::Malformed)
    }

    /// The next bytes, to be read on their own.
    pub fn part(&mut self, len: usize) -> Result<Self, Error> {
        self.bytes(len).map(Self)
    }

    pub fn rest(self) -> &'a [u8] {
        self.0
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut array = [0; N];
        array.copy_from_slice(self.bytes(N)?);
        Ok(array)
    }

    pub fn skip(&mut self, len: usize) -> Result<(), Error> {
        self.bytes(len).map(drop)
    }

    pub fn u8(&mut self) -> Result<u8, Error> {
        self.array().map(u8::from_le_bytes)
    }

    pub fn u16(&mut self) -> Result<u16, Error> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, Error> {
        self.array().map(u64::from_le_bytes)
    }

    /// Text up to a zero or the end.
    #[doc(alias = "utf16_to_utf8")]
    pub fn text(self, is_unicode: bool) -> String {
        if is_unicode {
            let (units, _) = self.0.as_chunks();
            let units = units.iter().map(|unit| u16::from_le_bytes(*unit));
            char::decode_utf16(units.take_while(|unit| *unit != 0))
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        } else {
            let end = self.0.iter().position(|byte| *byte == 0);
            String::from_utf8_lossy(&self.0[..end.unwrap_or(self.0.len())]).into_owned()
        }
    }
}

/// Answer that belongs to the request and reports success.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Answer<'a>(&'a [u8]);

impl<'a> Answer<'a> {
    #[doc(alias = "SMBCheck")]
    pub fn new(data: &'a [u8], command: Command) -> Result<Self, Error> {
        let mut header = Reader(data);
        if header.array().map_err(|_| Error::NotSmb)? != PROTOCOL {
            return Err(Error::NotSmb);
        }
        if header.u8()? != command as u8 {
            return Err(Error::WrongAnswer);
        }
        let status = header.u32()?;
        header.skip(1)?;
        let flags = header.u16()?;
        if data.len() < HEADER_LEN {
            return Err(Error::Malformed);
        }
        match status {
            0 => Ok(Self(data)),
            status if flags & NT_STATUS != 0 => Err(Error::Refused(Status::Nt(status))),
            status => Err(Error::Refused(Status::Dos {
                class: status as u8,
                code: (status >> 16) as u16,
            })),
        }
    }

    pub fn ids(&self) -> Ids {
        let id = |at| u16::from_le_bytes([self.0[at], self.0[at + 1]]);
        Ids {
            tree: id(24),
            user: id(28),
        }
    }

    /// The words, and the bytes behind them.
    pub fn parts(&self) -> Result<(Reader<'a>, Reader<'a>), Error> {
        let mut rest = Reader(&self.0[HEADER_LEN..]);
        let count = rest.u8()?;
        let words = rest.part(usize::from(count) * 2)?;
        rest.skip(2)?;
        Ok((words, rest))
    }

    pub fn words(&self) -> Result<Reader<'a>, Error> {
        self.parts().map(|(words, _)| words)
    }

    /// Part of the message that the answer points to.
    pub fn section(&self, offset: u16, len: u16) -> Result<Reader<'a>, Error> {
        if len == 0 {
            return Ok(Reader(&[]));
        }
        let mut rest = Reader(self.0);
        rest.skip(offset.into())?;
        rest.part(len.into())
    }
}
