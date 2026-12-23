// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

const POLYNOMIAL: u16 = 0x8005;

static CRC_TABLE: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc << 1) ^ ((crc >> 15) * POLYNOMIAL);
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// Reads bits from bytes, the most significant bit first. All bits after the end
/// are zero.
#[doc(alias = "mad_bitptr")]
#[derive(Clone, Copy, Debug)]
pub struct BitReader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> BitReader<'a> {
    #[doc(alias = "mad_bit_init")]
    pub const fn new(data: &'a [u8]) -> BitReader<'a> {
        BitReader { data, position: 0 }
    }

    pub(crate) const fn at(data: &'a [u8], position: usize) -> BitReader<'a> {
        BitReader { data, position }
    }

    /// Number of bits before the next one. The difference between two readers is
    /// the number of bits between them.
    #[doc(alias = "mad_bit_length")]
    pub const fn position(&self) -> usize {
        self.position
    }

    /// Index of the first byte that is untouched.
    #[doc(alias = "mad_bit_nextbyte")]
    pub const fn next_byte(&self) -> usize {
        self.position.div_ceil(8)
    }

    /// Bits that are left in the current byte, from 1 to 8.
    #[doc(alias = "mad_bit_bitsleft")]
    pub const fn bits_in_byte(&self) -> u32 {
        8 - self.position as u32 % 8
    }

    #[doc(alias = "mad_bit_skip")]
    pub const fn skip(&mut self, len: usize) {
        self.position = self.position.saturating_add(len);
    }

    /// The next bits without going on. There can be up to 24.
    pub(crate) fn peek(&self, len: u32) -> u32 {
        let at = self.position / 8;
        let word = match self.data.get(at..).and_then(<[u8]>::first_chunk) {
            Some(&bytes) => u32::from_be_bytes(bytes),
            None => (at..at + 4).fold(0, |word, at| {
                word << 8 | u32::from(self.data.get(at).copied().unwrap_or(0))
            }),
        };
        // Two shifts, because a shift by 32 is not possible.
        word << (self.position % 8) >> 1 >> (31 - len)
    }

    /// Reads a number. Of more than 32 bits the last 32 count.
    #[doc(alias = "mad_bit_read")]
    pub fn read(&mut self, len: u32) -> u32 {
        if len > 24 {
            let high = self.read(len - 24);
            return high << 24 | self.read(24);
        }
        let value = self.peek(len);
        self.skip(len as usize);
        value
    }

    pub(crate) fn read_flag(&mut self) -> bool {
        self.read(1) != 0
    }

    /// Checksum of the next bits.
    #[doc(alias = "mad_bit_crc")]
    pub fn crc(mut self, len: usize, init: u16) -> u16 {
        let mut crc = init;
        for _ in 0..len / 8 {
            let at = crc >> 8 ^ self.read(8) as u16;
            crc = crc << 8 ^ CRC_TABLE[usize::from(at)];
        }
        for _ in 0..len % 8 {
            let bit = crc >> 15 ^ self.read(1) as u16;
            crc = (crc << 1) ^ (bit * POLYNOMIAL);
        }
        crc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_across_bytes() {
        let mut bits = BitReader::new(&[0b1010_0101, 0xff, 0x00, 0x81, 0x42]);
        assert_eq!(bits.read(0), 0);
        assert_eq!(bits.read(3), 0b101);
        assert_eq!((bits.next_byte(), bits.bits_in_byte()), (1, 5));
        assert_eq!(bits.read(9), 0b0_0101_1111);
        assert_eq!(bits.peek(24), 0xf00_814);
        assert_eq!(bits.read(4), 0xf);
        assert_eq!((bits.next_byte(), bits.bits_in_byte()), (2, 8));
        assert_eq!(bits.read(32), 0x0081_4200);
        assert_eq!(bits.read(32), 0);
        bits.skip(usize::MAX);
        assert_eq!(bits.read(8), 0);
    }

    #[test]
    fn crc_of_parts_is_the_crc_of_all() {
        let data = *b"123456789";
        // Check value of CRC-16/CMS, which has these parameters.
        assert_eq!(BitReader::new(&data).crc(72, 0xffff), 0xaee7);
        let first = BitReader::new(&data).crc(29, 0xffff);
        assert_eq!(BitReader::at(&data, 29).crc(43, first), 0xaee7);
    }
}
