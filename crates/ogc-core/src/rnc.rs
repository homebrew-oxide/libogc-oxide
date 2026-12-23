// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Decompression of data from the Rob Northen packer.
//!
//! The format has two methods. The first one packs better, the second one
//! unpacks faster.

use alloc::vec::Vec;
use core::fmt;

/// Size of the header in bytes.
const HEADER: usize = 18;
const SIGNATURE: &[u8] = b"RNC\x01";

/// Reason why data could not be unpacked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data does not start with the signature of the first method.
    #[doc(alias = "RNC_FILE_IS_NOT_RNC")]
    NotRnc,
    /// The packed data contains a code that does not exist, or refers to data
    /// before the start.
    #[doc(alias = "RNC_HUF_DECODE_ERROR")]
    Decode,
    /// The data does not have the size from the header, or it ends too early.
    #[doc(alias = "RNC_FILE_SIZE_MISMATCH")]
    Size,
    /// The checksum of the packed data is wrong.
    #[doc(alias = "RNC_PACKED_CRC_ERROR")]
    PackedChecksum,
    /// The checksum of the unpacked data is wrong.
    #[doc(alias = "RNC_UNPACKED_CRC_ERROR")]
    UnpackedChecksum,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::NotRnc => "not packed with the first method of RNC",
            Error::Decode => "packed data is damaged",
            Error::Size => "size of the data is wrong",
            Error::PackedChecksum => "checksum of the packed data is wrong",
            Error::UnpackedChecksum => "checksum of the unpacked data is wrong",
        })
    }
}

impl core::error::Error for Error {}

const CRC_TABLE: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u16;
        let mut bit = 0;
        while bit < 8 {
            value = (value >> 1) ^ if value & 1 != 0 { 0xa001 } else { 0 };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
};

fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0, |crc, &byte| {
        (crc >> 8) ^ CRC_TABLE[usize::from(crc as u8 ^ byte)]
    })
}

/// Repeats `len` bytes that start `distance` bytes before the end.
fn repeat(out: &mut Vec<u8>, distance: usize, len: usize) -> Result<(), Error> {
    let from = out.len().checked_sub(distance).ok_or(Error::Decode)?;
    for i in from..from + len {
        out.push(out[i]);
    }
    Ok(())
}

/// Bits in little endian words, the lowest bit first. Plain bytes lie between
/// the words.
struct Words<'a> {
    data: &'a [u8],
    /// Position of the last word in `buffer`. None of its bits are used yet, so
    /// plain bytes start here and move the word back.
    at: usize,
    buffer: u32,
    /// Bits in `buffer`, at least 16.
    count: u32,
}

impl<'a> Words<'a> {
    fn new(data: &'a [u8]) -> Words<'a> {
        let mut words = Words {
            data,
            at: 0,
            buffer: 0,
            count: 16,
        };
        words.buffer = words.word();
        words
    }

    /// The word at the current position. The buffer is ahead of the used bits,
    /// so this may be past the end.
    fn word(&self) -> u32 {
        let byte = |at| u32::from(self.data.get(at).copied().unwrap_or(0));
        byte(self.at) | byte(self.at + 1) << 8
    }

    /// Removes up to 16 bits.
    fn skip(&mut self, count: u32) {
        self.buffer >>= count;
        self.count -= count;
        if self.count < 16 {
            self.at += 2;
            self.buffer |= self.word() << self.count;
            self.count += 16;
        }
    }

    fn bits(&mut self, count: u32) -> u32 {
        let bits = self.buffer & ((1 << count) - 1);
        self.skip(count);
        bits
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let bytes = self.data.get(self.at..).and_then(|rest| rest.get(..len));
        self.at += len;
        self.count -= 16;
        self.buffer &= (1 << self.count) - 1;
        self.buffer |= self.word() << self.count;
        self.count += 16;
        bytes.ok_or(Error::Size)
    }
}

#[derive(Clone, Copy)]
struct Code {
    bits: u32,
    len: u32,
    /// Number of significant bits in the values that the code stands for.
    value: u32,
}

/// Huffman codes for numbers.
struct Table {
    codes: [Code; 31],
    len: usize,
}

impl Table {
    const EMPTY: Table = Table {
        codes: [Code {
            bits: 0,
            len: 0,
            value: 0,
        }; 31],
        len: 0,
    };

    /// Reads a new table. An empty one means that the old one stays.
    fn update(&mut self, words: &mut Words<'_>) {
        let count = words.bits(5) as usize;
        if count == 0 {
            return;
        }
        let mut lengths = [0; 31];
        lengths[..count].fill_with(|| words.bits(4));

        self.len = 0;
        let mut code = 0u32;
        for len in 1..16 {
            for (value, _) in (0..).zip(&lengths[..count]).filter(|&(_, &l)| l == len) {
                self.codes[self.len] = Code {
                    bits: code.reverse_bits() >> (32 - len),
                    len,
                    value,
                };
                self.len += 1;
                code += 1;
            }
            code <<= 1;
        }
    }

    fn number(&self, words: &mut Words<'_>) -> Result<usize, Error> {
        let code = self.codes[..self.len]
            .iter()
            .find(|code| words.buffer & ((1 << code.len) - 1) == code.bits)
            .ok_or(Error::Decode)?;
        words.skip(code.len);
        match code.value {
            value @ 0..2 => Ok(value as usize),
            value @ 2..=17 => Ok((1 << (value - 1) | words.bits(value - 1)) as usize),
            _ => Err(Error::Decode),
        }
    }
}

/// Size that data of the first method has after [`unpack`].
#[doc(alias = "depackrnc1_ulen")]
pub fn unpacked_size(data: &[u8]) -> Result<usize, Error> {
    if !data.starts_with(SIGNATURE) {
        return Err(Error::NotRnc);
    }
    let header = data.first_chunk::<HEADER>().ok_or(Error::Size)?;
    Ok(word(header, 4))
}

fn word(header: &[u8; HEADER], at: usize) -> usize {
    u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]) as usize
}

/// Unpacks data of the first method.
#[doc(alias = "depackrnc1")]
pub fn unpack(data: &[u8]) -> Result<Vec<u8>, Error> {
    let size = unpacked_size(data)?;
    let (header, packed) = data.split_first_chunk::<HEADER>().ok_or(Error::Size)?;
    let packed = packed.get(..word(header, 8)).ok_or(Error::Size)?;
    if crc(packed) != u16::from_be_bytes([header[14], header[15]]) {
        return Err(Error::PackedChecksum);
    }

    let mut words = Words::new(packed);
    words.skip(2);
    let [mut literals, mut distances, mut lengths] = [const { Table::EMPTY }; 3];
    let mut out = Vec::with_capacity(size.min(packed.len().saturating_mul(16)));
    while out.len() < size {
        literals.update(&mut words);
        distances.update(&mut words);
        lengths.update(&mut words);
        let mut pairs = words.bits(16);
        loop {
            let len = literals.number(&mut words)?;
            if len != 0 {
                out.extend_from_slice(words.bytes(len)?);
            }
            pairs = pairs.wrapping_sub(1);
            if pairs == 0 {
                break;
            }
            let distance = distances.number(&mut words)? + 1;
            let len = lengths.number(&mut words)? + 2;
            repeat(&mut out, distance, len)?;
            // The last byte may be padding that the packer left out.
            if out.len() > size || words.at > packed.len() + 1 {
                return Err(Error::Size);
            }
        }
    }
    if out.len() != size {
        return Err(Error::Size);
    }
    if crc(&out) != u16::from_be_bytes([header[12], header[13]]) {
        return Err(Error::UnpackedChecksum);
    }
    Ok(out)
}

/// Bits in single bytes, the highest bit first. Plain bytes lie between them.
struct Bytes<'a> {
    data: core::slice::Iter<'a, u8>,
    buffer: u8,
    count: u32,
}

impl Bytes<'_> {
    fn byte(&mut self) -> Result<u8, Error> {
        self.data.next().copied().ok_or(Error::Size)
    }

    fn bit(&mut self) -> Result<bool, Error> {
        if self.count == 0 {
            self.buffer = self.byte()?;
            self.count = 8;
        }
        self.count -= 1;
        Ok(self.buffer >> self.count & 1 != 0)
    }

    fn bits(&mut self, count: u32) -> Result<usize, Error> {
        (0..count).try_fold(0, |bits, _| Ok(bits << 1 | usize::from(self.bit()?)))
    }

    /// Distance of a copy, which is at least 1.
    fn distance(&mut self) -> Result<usize, Error> {
        let mut high = 0;
        if self.bit()? {
            high = self.bits(1)?;
            let more = if self.bit()? {
                high = high << 1 | self.bits(1)? | 4;
                !self.bit()?
            } else if high == 0 {
                high = 1;
                true
            } else {
                false
            };
            if more {
                high = high << 1 | self.bits(1)?;
            }
        }
        self.near_distance(high)
    }

    fn near_distance(&mut self, high: usize) -> Result<usize, Error> {
        Ok((high << 8 | usize::from(self.byte()?)) + 1)
    }
}

/// Unpacks data of the second method. This looks at nothing in the header, not
/// even the signature.
#[doc(alias = "depackrnc2")]
pub fn unpack_method_2(data: &[u8]) -> Result<Vec<u8>, Error> {
    let mut input = Bytes {
        data: data.get(HEADER..).ok_or(Error::Size)?.iter(),
        buffer: 0,
        count: 0,
    };
    input.bits(2)?;
    let mut out = Vec::new();
    loop {
        if !input.bit()? {
            out.push(input.byte()?);
            continue;
        }
        let len = if !input.bit()? {
            let len = 4 + input.bits(1)?;
            if input.bit()? {
                match (len - 1) << 1 | input.bits(1)? {
                    9 => {
                        for _ in 0..(input.bits(4)? + 3) * 4 {
                            out.push(input.byte()?);
                        }
                        continue;
                    }
                    len => len,
                }
            } else {
                len
            }
        } else if !input.bit()? {
            let distance = input.near_distance(0)?;
            repeat(&mut out, distance, 2)?;
            continue;
        } else if !input.bit()? {
            3
        } else {
            match input.byte()? {
                0 if input.bit()? => continue,
                0 => return Ok(out),
                len => usize::from(len) + 8,
            }
        };
        let distance = input.distance()?;
        repeat(&mut out, distance, len)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[rustfmt::skip]
    const METHOD_1: [u8; 58] = [
        0x52, 0x4e, 0x43, 0x01, 0x00, 0x00, 0x00, 0x21, 0x00, 0x00, 0x00, 0x28,
        0xe1, 0xc3, 0xce, 0x23, 0x00, 0x02, 0x14, 0x91, 0x19, 0x31, 0x33, 0x32,
        0x23, 0x24, 0x64, 0xa6, 0x00, 0x60, 0xb1, 0xc4, 0x61, 0x62, 0x63, 0xff,
        0x46, 0x77, 0x78, 0x79, 0x7a, 0x77, 0x78, 0x79, 0x51, 0x21, 0x01, 0x21,
        0x18, 0x21, 0x32, 0x00, 0x30, 0x0e, 0x7a, 0x7a, 0x1a, 0x00,
    ];

    #[rustfmt::skip]
    const METHOD_2: [u8; 166] = [
        0x52, 0x4e, 0x43, 0x02, 0x00, 0x00, 0x0f, 0xef, 0x00, 0x00, 0x00, 0x94,
        0xe0, 0x85, 0x36, 0x8c, 0x00, 0x01, 0x07, 0x61, 0x62, 0x63, 0x34, 0x02,
        0x00, 0x29, 0x04, 0x01, 0x71, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47,
        0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x4e, 0x4f, 0x50, 0x92, 0x06, 0x6b,
        0x08, 0x3d, 0x0f, 0x01, 0x00, 0xff, 0x00, 0xc0, 0x7b, 0x31, 0xf7, 0xc7,
        0x91, 0xff, 0xab, 0x00, 0x79, 0xff, 0xc0, 0x4c, 0x23, 0xf1, 0x04, 0x12,
        0xe7, 0xc0, 0x4c, 0x24, 0x9f, 0xc0, 0x4c, 0x24, 0x04, 0x3e, 0x1b, 0xc0,
        0x4c, 0x7d, 0x25, 0x04, 0x7c, 0x24, 0xc0, 0x4c, 0x26, 0xfb, 0x04, 0xf9,
        0x2d, 0xc0, 0x4c, 0x27, 0xfd, 0x04, 0x36, 0xf3, 0xc0, 0x4c, 0x28, 0xff,
        0x04, 0x3f, 0xe7, 0xc0, 0x4c, 0x29, 0x9f, 0xc0, 0x4c, 0x29, 0x04, 0x47,
        0x48, 0x9f, 0xc0, 0x4c, 0x2a, 0x04, 0x4f, 0x51, 0x9f, 0xc0, 0x4c, 0x2b,
        0x04, 0x67, 0x5a, 0x9e, 0xc0, 0x4c, 0x2e, 0xc0, 0x4c, 0x79, 0x2e, 0xc0,
        0x4c, 0x2e, 0xe7, 0xc0, 0x4c, 0x2e, 0xf3, 0x04, 0x75, 0xe7, 0xc0, 0x4c,
        0x30, 0x9f, 0xc0, 0x4c, 0x30, 0x04, 0xef, 0x87, 0x80, 0x00,
    ];

    #[test]
    fn unpacks_first_method() {
        assert_eq!(unpacked_size(&METHOD_1), Ok(33));
        let unpacked = unpack(&METHOD_1).unwrap();
        assert_eq!(unpacked, b"abcabcabbbwxyzwxycabbQcab!zzbbbbb");
    }

    #[test]
    fn unpacks_second_method() {
        let unpacked = unpack_method_2(&METHOD_2).unwrap();
        assert_eq!(unpacked.len(), 4079);
        assert!(unpacked.starts_with(b"abcabcccabcccccccABCDEFGHIJKLMNOPJKLMNO"));
        assert_eq!(crc(&unpacked), 0xe085);
    }

    #[test]
    fn rejects_damaged_data() {
        assert_eq!(unpack(&METHOD_2), Err(Error::NotRnc));
        assert_eq!(unpack(&METHOD_1[..10]), Err(Error::Size));
        assert_eq!(unpack(&METHOD_1[..50]), Err(Error::Size));

        let mut data = METHOD_1;
        data[30] ^= 1;
        assert_eq!(unpack(&data), Err(Error::PackedChecksum));
        let mut data = METHOD_1;
        data[12] ^= 1;
        assert_eq!(unpack(&data), Err(Error::UnpackedChecksum));
        let mut data = METHOD_1;
        data[7] -= 1;
        assert_eq!(unpack(&data), Err(Error::Size));

        for len in 0..METHOD_2.len() {
            assert_eq!(unpack_method_2(&METHOD_2[..len]), Err(Error::Size));
        }
    }

    #[test]
    fn survives_any_data() {
        for at in HEADER..METHOD_1.len() {
            for bit in 0..8 {
                let mut data = METHOD_1;
                data[at] ^= 1 << bit;
                let crc = crc(&data[HEADER..]);
                data[14..16].copy_from_slice(&crc.to_be_bytes());
                let _ = unpack(&data);
            }
        }
        for at in HEADER..METHOD_2.len() {
            for bit in 0..8 {
                let mut data = METHOD_2;
                data[at] ^= 1 << bit;
                let _ = unpack_method_2(&data);
            }
        }
    }
}
