// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::{fmt, mem};

use bitflags::bitflags;

use crate::bits::BitReader;

/// Bytes that must follow a frame. Put this many zeros after the end of a stream,
/// or its last frame is not decoded.
#[doc(alias = "MAD_BUFFER_GUARD")]
pub const GUARD_LEN: usize = 8;

/// Largest amount of audio data that layer III keeps for later frames.
#[doc(alias = "MAD_BUFFER_MDLEN")]
pub(crate) const MAIN_DATA_LEN: usize = 511 + 2048 + GUARD_LEN;

/// Why there is no header or no frame.
#[doc(alias = "mad_error")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Error {
    /// The stream needs more data, or it is over.
    #[doc(alias = "MAD_ERROR_BUFLEN")]
    #[doc(alias = "MAD_ERROR_BUFPTR")]
    BufferTooSmall = 0x0001,

    /// There is something else where a frame should start.
    #[doc(alias = "MAD_ERROR_LOSTSYNC")]
    LostSync = 0x0101,
    #[doc(alias = "MAD_ERROR_BADLAYER")]
    BadLayer = 0x0102,
    #[doc(alias = "MAD_ERROR_BADBITRATE")]
    BadBitRate = 0x0103,
    #[doc(alias = "MAD_ERROR_BADSAMPLERATE")]
    BadSampleRate = 0x0104,

    #[doc(alias = "MAD_ERROR_BADCRC")]
    BadCrc = 0x0201,
    #[doc(alias = "MAD_ERROR_BADBITALLOC")]
    BadBitAllocation = 0x0211,
    /// The frame is too short for its contents, or too long for a frame.
    #[doc(alias = "MAD_ERROR_BADFRAMELEN")]
    BadFrameLen = 0x0231,
    #[doc(alias = "MAD_ERROR_BADBIGVALUES")]
    BadBigValues = 0x0232,
    #[doc(alias = "MAD_ERROR_BADBLOCKTYPE")]
    BadBlockType = 0x0233,
    #[doc(alias = "MAD_ERROR_BADSCFSI")]
    BadScaleFactorSelection = 0x0234,
    /// Data from earlier frames is missing. This is normal after a jump.
    #[doc(alias = "MAD_ERROR_BADDATAPTR")]
    BadDataPointer = 0x0235,
    #[doc(alias = "MAD_ERROR_BADPART3LEN")]
    BadPart3Len = 0x0236,
    #[doc(alias = "MAD_ERROR_BADHUFFTABLE")]
    BadHuffmanTable = 0x0237,
    #[doc(alias = "MAD_ERROR_BADHUFFDATA")]
    BadHuffmanData = 0x0238,
    #[doc(alias = "MAD_ERROR_BADSTEREO")]
    BadStereo = 0x0239,
}

impl Error {
    /// Whether decoding can go on with the next frame.
    #[doc(alias = "MAD_RECOVERABLE")]
    pub const fn is_recoverable(self) -> bool {
        self as u16 & 0xff00 != 0
    }
}

impl fmt::Display for Error {
    #[doc(alias = "mad_stream_errorstr")]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::BufferTooSmall => "input buffer too small (or EOF)",
            Error::LostSync => "lost synchronization",
            Error::BadLayer => "reserved header layer value",
            Error::BadBitRate => "forbidden bitrate value",
            Error::BadSampleRate => "reserved sample frequency value",
            Error::BadCrc => "CRC check failed",
            Error::BadBitAllocation => "forbidden bit allocation value",
            Error::BadFrameLen => "bad frame length",
            Error::BadBigValues => "bad big_values count",
            Error::BadBlockType => "reserved block_type",
            Error::BadScaleFactorSelection => "bad scalefactor selection info",
            Error::BadDataPointer => "bad main_data_begin pointer",
            Error::BadPart3Len => "bad audio data length",
            Error::BadHuffmanTable => "bad Huffman table select",
            Error::BadHuffmanData => "Huffman data overrun",
            Error::BadStereo => "incompatible block_type for JS",
        })
    }
}

impl core::error::Error for Error {}

bitflags! {
    /// How to decode.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Options: u8 {
        /// Decodes frames with a wrong checksum.
        #[doc(alias = "MAD_OPTION_IGNORECRC")]
        const IGNORE_CRC = 0x01;
        /// Makes samples at half the sample rate, which takes less time.
        #[doc(alias = "MAD_OPTION_HALFSAMPLERATE")]
        const HALF_SAMPLE_RATE = 0x02;
    }
}

/// Bits of a frame that are not audio.
#[derive(Debug, Default)]
struct Ancillary {
    bytes: Vec<u8>,
    /// Bits of the first byte that belong to something else.
    start: usize,
    len: usize,
}

/// Data of a stream and the position in it.
#[doc(alias = "mad_stream")]
#[derive(Debug)]
pub struct Stream<'a> {
    pub(crate) data: Cow<'a, [u8]>,
    /// Bytes to skip before the next frame.
    pub(crate) skip: usize,
    /// The next frame starts exactly where it is expected.
    pub(crate) is_synced: bool,
    /// Bit rate for frames that do not tell it.
    pub(crate) free_bit_rate: u32,
    pub(crate) this_frame: usize,
    pub(crate) next_frame: usize,
    /// Position after the header, in bits.
    pub(crate) position: usize,
    ancillary: Ancillary,
    /// Audio data for the next frames of layer III.
    pub(crate) main_data: Box<[u8; MAIN_DATA_LEN]>,
    pub(crate) main_data_len: usize,
    pub(crate) options: Options,
}

impl<'a> Stream<'a> {
    /// Stream that starts with this data. It can be empty.
    #[doc(alias = "mad_stream_init")]
    pub fn new(data: impl Into<Cow<'a, [u8]>>) -> Stream<'a> {
        Stream {
            data: data.into(),
            skip: 0,
            is_synced: true,
            free_bit_rate: 0,
            this_frame: 0,
            next_frame: 0,
            position: 0,
            ancillary: Ancillary::default(),
            main_data: Box::new([0; MAIN_DATA_LEN]),
            main_data_len: 0,
            options: Options::empty(),
        }
    }

    #[doc(alias = "mad_stream_options")]
    pub fn set_options(&mut self, options: Options) {
        self.options = options;
    }

    /// Replaces the data. A frame is expected right at its start.
    #[doc(alias = "mad_stream_buffer")]
    pub fn set_data(&mut self, data: impl Into<Cow<'a, [u8]>>) {
        self.data = data.into();
        self.is_synced = true;
        self.this_frame = 0;
        self.next_frame = 0;
        self.position = 0;
    }

    /// Adds data at the end and forgets the frames that are done.
    pub fn push(&mut self, data: &[u8]) {
        let mut rest = match mem::take(&mut self.data) {
            Cow::Borrowed(all) => all[self.next_frame..].to_vec(),
            Cow::Owned(mut all) => {
                all.drain(..self.next_frame);
                all
            }
        };
        rest.extend_from_slice(data);
        self.set_data(rest);
    }

    /// Skips bytes before the next frame, also beyond the current data.
    #[doc(alias = "mad_stream_skip")]
    pub fn skip(&mut self, len: usize) {
        self.skip = self.skip.saturating_add(len);
    }

    /// The current data.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Index of the current frame in the data.
    pub fn this_frame(&self) -> usize {
        self.this_frame
    }

    /// Index of the next frame in the data.
    pub fn next_frame(&self) -> usize {
        self.next_frame
    }

    pub(crate) fn has_sync(&self, at: usize) -> bool {
        matches!(self.data.get(at..), Some(&[0xff, next, ..]) if next >= 0xe0)
    }

    /// Finds the next place from byte `start` on where a frame could start.
    #[doc(alias = "mad_stream_sync")]
    pub fn find_sync(&self, start: usize) -> Option<usize> {
        let end = (self.data.len() + 1).saturating_sub(GUARD_LEN);
        (start..end).find(|&at| self.has_sync(at))
    }

    /// Bits of the last frame that are not audio, and how many there are.
    pub fn ancillary(&self) -> (BitReader<'_>, usize) {
        let ancillary = &self.ancillary;
        let bits = BitReader::at(&ancillary.bytes, ancillary.start);
        (bits, ancillary.len)
    }

    /// Keeps the bits from a position in the data.
    pub(crate) fn set_ancillary(&mut self, source: Source, position: usize, len: usize) {
        let source = match source {
            Source::Data => &self.data[..],
            Source::MainData => &self.main_data[..],
        };
        let first = (position / 8).min(source.len());
        let last = (position + len).div_ceil(8).clamp(first, source.len());
        self.ancillary.bytes.clear();
        self.ancillary.bytes.extend_from_slice(&source[first..last]);
        self.ancillary.start = position % 8;
        self.ancillary.len = len;
    }

    pub(crate) fn clear_ancillary(&mut self) {
        self.ancillary.len = 0;
    }
}

/// Where the data of a frame is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Source {
    Data,
    MainData,
}
