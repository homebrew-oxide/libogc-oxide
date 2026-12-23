// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Checksums of commands and data.

const CRC7: [u8; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        // The seven bits sit at the top of the byte.
        let mut crc = i as u8;
        let mut bit = 0;
        while bit < 8 {
            crc = crc << 1 ^ if crc & 0x80 != 0 { 0x09 << 1 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

const CRC16: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = crc << 1 ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// Last byte of a command: the checksum and the end bit.
pub fn command(bytes: &[u8]) -> u8 {
    let crc = bytes
        .iter()
        .fold(0, |crc: u8, byte| CRC7[usize::from(crc ^ byte)]);
    crc | 1
}

/// Checksum of a block of data.
pub fn data(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc: u16, byte| {
        crc << 8 ^ CRC16[usize::from((crc >> 8) as u8 ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_the_specification() {
        assert_eq!(command(&[0x40, 0, 0, 0, 0]), 0x95);
        assert_eq!(command(&[0x48, 0, 0, 1, 0xaa]), 0x87);
        assert_eq!(command(&[0x51, 0, 0, 0, 0]), 0x55);
        assert_eq!(data(&[0xff; 512]), 0x7fa1);
        assert_eq!(data(b"123456789"), 0x31c3);
    }
}
