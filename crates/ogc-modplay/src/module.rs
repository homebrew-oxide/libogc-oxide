// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2002,2003, Christian Nowak <chnowak@web.de>
// SPDX-FileCopyrightText: Modified by Francisco Muñoz 'Hermes' MAY 2008

//! MOD files.

use alloc::borrow::Cow;
use alloc::vec::Vec;
use core::ops::Range;

/// Lines of a pattern.
pub const LINES: usize = 64;
/// Entries of the arrangement in a file.
const POSITIONS: usize = 128;

/// Why a file is not a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// The file ends before the samples.
    TooShort,
}

impl core::fmt::Display for ParseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the module ends before its samples")
    }
}

impl core::error::Error for ParseError {}

/// Sample of a module and how to play it.
#[doc(alias = "MOD_INSTR")]
#[doc(alias = "_modinstr")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Instrument {
    name: Vec<u8>,
    /// Position of the samples in the file.
    pub(crate) data: Range<usize>,
    /// Pitch change in eighths of a semitone, from -8 to 7.
    pub finetune: i8,
    /// Loudness from 0 to 64.
    pub volume: u8,
    /// Samples that repeat after the first pass.
    pub repeat: Option<Range<usize>>,
}

impl Instrument {
    /// Name, which authors often use for messages.
    pub fn name(&self) -> Cow<'_, str> {
        alloc::string::String::from_utf8_lossy(&self.name)
    }

    /// Number of samples.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Whether the instrument has no samples.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// What one voice does in one line of a pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// Period of the note in ticks of the Amiga sound clock, or zero.
    #[doc(alias = "getNote")]
    pub period: u16,
    /// Number of the instrument from one, or zero.
    #[doc(alias = "getInstr")]
    pub instrument: u8,
    #[doc(alias = "getEffect")]
    pub effect: u8,
    /// Parameter of the effect.
    #[doc(alias = "getEffectOp")]
    pub operand: u8,
}

/// Music in the MOD format.
#[derive(Clone, Debug)]
pub struct Module {
    file: Cow<'static, [u8]>,
    name: Vec<u8>,
    instruments: Vec<Instrument>,
    positions: [u8; POSITIONS],
    len: usize,
    voices: usize,
    patterns: usize,
    /// Position of the first pattern in the file.
    pattern_data: usize,
}

/// Bytes up to the first zero, without spaces at the end.
fn text(bytes: &[u8]) -> Vec<u8> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end].trim_ascii_end().to_vec()
}

/// Voices of modules with 31 instruments. Older ones have no such mark.
fn voices(mark: &[u8]) -> Option<usize> {
    match mark {
        b"M.K." | b"FLT4" => Some(4),
        b"2CHN" => Some(2),
        b"6CHN" => Some(6),
        b"8CHN" => Some(8),
        &[tens @ b'1'..=b'3', ones, b'C', b'H'] if ones.is_ascii_digit() => {
            let count = usize::from(tens - b'0') * 10 + usize::from(ones - b'0');
            (count % 2 == 0 && count <= 32).then_some(count)
        }
        _ => None,
    }
}

impl Module {
    /// Reads a module from the contents of a file. Files without a known mark are
    /// taken for modules with 15 instruments and four voices.
    ///
    /// Samples may be shorter than they should be, which is common.
    #[doc(alias = "MOD_SetMOD")]
    #[doc(alias = "MOD_Load")]
    pub fn parse(file: impl Into<Cow<'static, [u8]>>) -> Result<Module, ParseError> {
        let file = file.into();
        let (count, voices) = match file.get(1080..1084).and_then(voices) {
            Some(voices) => (31, voices),
            None => (15, 4),
        };
        let mut rest = &file[..];
        let mut take = |len| rest.split_off(..len).ok_or(ParseError::TooShort);
        let name = text(take(20)?);
        let headers = take(count * 30)?;
        let len = usize::from(take(2)?[0]).min(POSITIONS);
        let mut positions = [0; POSITIONS];
        for (position, &pattern) in positions.iter_mut().zip(take(POSITIONS)?) {
            *position = pattern & 63;
        }
        if count == 31 {
            take(4)?;
        }
        let patterns = positions.iter().fold(0, |max, &p| max.max(p)) as usize + 1;
        let pattern_len = LINES * voices * 4;
        take(pattern_len * patterns)?;

        let mut start = file.len() - rest.len();
        let pattern_data = start - pattern_len * patterns;
        let instruments = headers.as_chunks::<30>().0.iter().map(|header| {
            let double = |at| usize::from(u16::from_be_bytes([header[at], header[at + 1]])) * 2;
            let end = start + double(22);
            let data = start.min(file.len())..end.min(file.len());
            start = end;
            let (first, repeated) = (double(26), double(28));
            let last = data.len().min(first + repeated);
            Instrument {
                name: text(&header[..22]),
                repeat: (repeated > 2 && first < last).then_some(first..last),
                data,
                finetune: ((header[24] & 15) << 4) as i8 >> 4,
                volume: header[25].min(64),
            }
        });
        let instruments = instruments.collect();
        Ok(Module {
            name,
            instruments,
            positions,
            len,
            voices,
            patterns,
            pattern_data,
            file,
        })
    }

    pub fn name(&self) -> Cow<'_, str> {
        alloc::string::String::from_utf8_lossy(&self.name)
    }

    pub fn instruments(&self) -> &[Instrument] {
        &self.instruments
    }

    /// Numbers of the patterns in the order that they play.
    pub fn arrangement(&self) -> &[u8] {
        &self.positions[..self.len]
    }

    /// Number of patterns.
    pub fn patterns(&self) -> usize {
        self.patterns
    }

    /// Number of voices.
    pub fn voices(&self) -> usize {
        self.voices
    }

    /// Cells of all voices at a line of a position in the arrangement.
    pub(crate) fn line(&self, position: usize, line: usize) -> impl Iterator<Item = Cell> {
        let pattern = usize::from(self.positions[position]);
        let len = self.voices * 4;
        let start = self.pattern_data + (pattern * LINES + line) * len;
        let (cells, _) = self.file[start..start + len].as_chunks::<4>();
        cells.iter().map(|&[a, b, c, d]| Cell {
            period: u16::from(a & 15) << 8 | u16::from(b),
            instrument: a & 0xf0 | c >> 4,
            effect: c & 15,
            operand: d,
        })
    }

    /// What a voice does at a line of a position in the arrangement.
    #[doc(alias = "getCurPatternData")]
    pub fn cell(&self, position: usize, line: usize, voice: usize) -> Option<Cell> {
        if position >= self.len || line >= LINES {
            return None;
        }
        self.line(position, line).nth(voice)
    }

    /// Samples of an instrument, which are signed bytes.
    pub(crate) fn samples(&self, instrument: &Instrument) -> &[u8] {
        &self.file[instrument.data.clone()]
    }
}
