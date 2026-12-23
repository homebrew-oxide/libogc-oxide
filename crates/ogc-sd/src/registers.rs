// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Registers that describe a card.

/// Identification of a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(alias = "g_CID")]
pub struct Cid(pub [u8; 16]);

impl Cid {
    /// Number of the manufacturer.
    #[doc(alias = "MANUFACTURER_ID")]
    pub fn manufacturer(&self) -> u8 {
        self.0[0]
    }
}

/// Properties of a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(alias = "g_CSD")]
pub struct Csd(pub [u8; 16]);

impl Csd {
    /// Highest transfer speed, encoded as in the register.
    #[doc(alias = "TRAN_SPEED")]
    pub fn transfer_speed(&self) -> u8 {
        self.0[3]
    }

    /// One bit for each class of commands that the card knows.
    #[doc(alias = "CCC")]
    pub fn command_classes(&self) -> u16 {
        u16::from(self.0[4]) << 4 | u16::from(self.0[5] >> 4)
    }

    /// Longest block for reads, as a power of two.
    #[doc(alias = "READ_BL_LEN")]
    pub fn read_block_len(&self) -> u8 {
        self.0[5] & 0x0f
    }

    /// Longest block for writes, as a power of two.
    #[doc(alias = "WRITE_BL_LEN")]
    pub fn write_block_len(&self) -> u8 {
        (self.0[12] & 3) << 2 | self.0[13] >> 6
    }

    /// Size field of cards without high capacity.
    #[doc(alias = "C_SIZE")]
    pub fn size(&self) -> u16 {
        u16::from(self.0[6] & 3) << 10 | u16::from(self.0[7]) << 2 | u16::from(self.0[8] >> 6)
    }

    /// Multiplier for the size field of cards without high capacity.
    #[doc(alias = "C_SIZE_MULT")]
    pub fn size_multiplier(&self) -> u8 {
        (self.0[9] & 3) << 1 | self.0[10] >> 7
    }
}

/// Puts a register from the answer of the host controller in order. The answer has
/// the lowest word first and leaves out the checksum at the end.
#[cfg(any(feature = "wii", test))]
pub fn from_host(words: [u32; 4]) -> [u8; 16] {
    let bits = words
        .iter()
        .rev()
        .fold(0, |bits: u128, word| bits << 32 | u128::from(*word));
    (bits << 8).to_be_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Register of a card with 2 GB.
    const REGISTER: [u8; 16] = [
        0x00, 0x26, 0x00, 0x32, 0x5b, 0x5a, 0x83, 0xba, 0xad, 0xb7, 0xff, 0xbf, 0x16, 0x80, 0x00,
        0x15,
    ];

    #[test]
    fn fields_of_the_properties() {
        let csd = Csd(REGISTER);
        assert_eq!(csd.transfer_speed(), 0x32);
        assert_eq!(csd.command_classes(), 0x5b5);
        assert_eq!(csd.read_block_len(), 10);
        assert_eq!(csd.write_block_len(), 10);
        assert_eq!(csd.size(), 0xeea);
        assert_eq!(csd.size_multiplier(), 7);
        let sectors = (u32::from(csd.size()) + 1) << (csd.size_multiplier() + 2);
        assert_eq!(sectors * 2, 3_910_656);
        assert_eq!(Cid(REGISTER).manufacturer(), 0);
    }

    #[test]
    fn answers_of_the_host_controller_are_turned_around() {
        let mut expected = REGISTER;
        expected[15] = 0;
        let host = [0xbfad_b7ff, 0, 0, 0];
        assert_eq!(from_host(host)[11..], [0xbf, 0xad, 0xb7, 0xff, 0]);
        let bits = u128::from_be_bytes(REGISTER) >> 8;
        let host: [u32; 4] = core::array::from_fn(|i| (bits >> (32 * i)) as u32);
        assert_eq!(from_host(host), expected);
        // Where the original driver looks for the fields.
        let bytes: [u8; 16] = core::array::from_fn(|i| host[i / 4].to_be_bytes()[i % 4]);
        assert_eq!(bytes[8], Csd(REGISTER).transfer_speed());
        let classes = u16::from(bytes[9]) << 4 | u16::from(bytes[10] >> 4);
        assert_eq!(classes, Csd(REGISTER).command_classes());
    }
}
