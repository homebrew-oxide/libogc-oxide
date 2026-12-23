// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Fonts in the format that the consoles keep in read-only memory.

use alloc::vec::Vec;

use crate::yay0;

/// Size of the header in bytes, including the four intensities at its end.
const HEADER: usize = 48;
/// Alignment of a texture.
const ALIGN: usize = 32;

/// Character encoding of the built-in font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Single byte characters of western consoles.
    Ansi,
    /// Shift JIS of Japanese consoles.
    Sjis,
}

impl Encoding {
    /// Place of the compressed font in read-only memory and its size.
    pub const fn rom_range(self) -> (u32, usize) {
        match self {
            Encoding::Ansi => (2_084_608, 12_288),
            Encoding::Sjis => (1_769_216, 315_392),
        }
    }
}

/// Position of a character in the texture of a [`RomFont`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph<'a> {
    /// Texture sheet in the I4 format, aligned to 32 bytes.
    pub sheet: &'a [u8],
    /// Left edge in the sheet.
    pub x: u16,
    /// Top edge in the sheet.
    pub y: u16,
    /// Distance to the next character.
    pub width: u8,
}

/// Font with an unpacked texture.
#[doc(alias = "sys_fontheader")]
#[doc(alias = "_sys_fontheader")]
#[doc(alias = "SYS_FONTSIZE_ANSI")]
#[doc(alias = "SYS_FONTSIZE_SJIS")]
#[derive(Debug)]
pub struct RomFont {
    data: Vec<u8>,
    /// The texture from `start` on. The bytes before it align it.
    image: Vec<u8>,
    start: usize,
}

impl RomFont {
    /// Unpacks a font as it is in read-only memory. Returns `None` when the data is
    /// damaged.
    #[doc(alias = "SYS_InitFont")]
    #[doc(alias = "__SYS_LoadFont")]
    pub fn unpack(packed: &[u8]) -> Option<RomFont> {
        Self::new(yay0::decompress(packed)?)
    }

    /// Unpacks the texture of a font after `Yay0` decompression. Returns `None`
    /// when tables lie outside of the data.
    #[doc(alias = "__expand_font")]
    pub fn new(data: Vec<u8>) -> Option<RomFont> {
        if data.len() < HEADER {
            return None;
        }
        let mut font = RomFont {
            data,
            image: Vec::new(),
            start: 0,
        };
        let packed = font.data.get(font.u32(36) as usize..)?;
        let full = font.u32(40) as usize;
        if font.sheet_format() != 0 || font.columns() == 0 || font.rows() == 0 {
            return None;
        }
        // Two bits per pixel select one of four intensities.
        let shades: [u8; 4] = core::array::from_fn(|i| font.data[44 + i]);
        let pair = |bits: u8| {
            shades[usize::from(bits >> 2 & 3)] & 0xf0 | shades[usize::from(bits & 3)] & 0x0f
        };
        let packed = packed.get(..full / 2)?;
        let mut image = Vec::<u8>::with_capacity(full + ALIGN);
        font.start = image.as_ptr().align_offset(ALIGN);
        image.resize(font.start, 0);
        image.extend(packed.iter().flat_map(|b| [pair(b >> 4), pair(*b)]));
        font.image = image;
        Some(font)
    }

    fn u16(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.data[at], self.data[at + 1]])
    }

    fn u32(&self, at: usize) -> u32 {
        u32::from(self.u16(at)) << 16 | u32::from(self.u16(at + 2))
    }

    fn sheet_format(&self) -> u16 {
        self.u16(24)
    }

    fn columns(&self) -> u16 {
        self.u16(26)
    }

    fn rows(&self) -> u16 {
        self.u16(28)
    }

    /// Height above the baseline.
    pub fn ascent(&self) -> u16 {
        self.u16(8)
    }

    /// Height below the baseline.
    pub fn descent(&self) -> u16 {
        self.u16(10)
    }

    /// Largest width of a character.
    pub fn max_width(&self) -> u16 {
        self.u16(12)
    }

    /// Distance between lines.
    pub fn leading(&self) -> u16 {
        self.u16(14)
    }

    /// Size of a character cell.
    pub fn cell_size(&self) -> (u16, u16) {
        (self.u16(16), self.u16(18))
    }

    /// Size of a texture sheet in pixels.
    pub fn sheet_size(&self) -> (u16, u16) {
        (self.u16(30), self.u16(32))
    }

    /// All texture sheets in the I4 format, aligned to 32 bytes.
    pub fn image(&self) -> &[u8] {
        &self.image[self.start..]
    }

    /// Finds a character. Unknown ones show the replacement of the font.
    #[doc(alias = "SYS_GetFontTexture")]
    pub fn glyph(&self, c: u16) -> Option<Glyph<'_>> {
        let (first, last, replacement) = (self.u16(2), self.u16(4), self.u16(6));
        let index = if c < first || c > last {
            replacement
        } else {
            c - first
        };
        let per_sheet = self.columns().checked_mul(self.rows())?;
        let (sheet, rest) = (usize::from(index / per_sheet), index % per_sheet);
        let size = self.u32(20) as usize;
        let (width, height) = self.cell_size();
        Some(Glyph {
            sheet: self.image().get(sheet * size..(sheet + 1) * size)?,
            x: rest % self.columns() * width,
            y: rest / self.columns() * height,
            width: *self
                .data
                .get(usize::from(self.u16(34)) + usize::from(index))?,
        })
    }

    /// Copies a character into an I4 texture of `stride` bytes per eight lines
    /// of four, with its left edge at pixel `x`. Returns the width.
    #[doc(alias = "SYS_GetFontTexel")]
    pub fn draw(&self, c: u16, target: &mut [u8], x: usize, stride: usize) -> Option<u8> {
        let glyph = self.glyph(c)?;
        let (width, height) = self.cell_size();
        let source_row = usize::from(self.sheet_size().0 / 8) << 5;
        let target_row = ((stride << 1) / 8) << 5;
        let texel = |row, x, y| y / 8 * row + x / 8 * 32 + y % 8 * 4 + x % 8 / 2;
        for dy in 0..usize::from(height) {
            for dx in (0..usize::from(width)).step_by(2) {
                let (sx, sy) = (usize::from(glyph.x) + dx, usize::from(glyph.y) + dy);
                let from = glyph.sheet.get(texel(source_row, sx, sy))?;
                *target.get_mut(texel(target_row, x + dx, dy))? = *from;
            }
        }
        Some(glyph.width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two characters of 8 by 8 pixels in one sheet of 16 by 8.
    fn data() -> Vec<u8> {
        let mut data = Vec::new();
        for v in [
            0u16,
            b'A'.into(),
            b'B'.into(),
            1,
            7,
            1,
            8,
            9,
            8,
            8,
            0,
            64,
            0,
            2,
            1,
            16,
            8,
            48,
        ] {
            data.extend(v.to_be_bytes());
        }
        data.extend(50u32.to_be_bytes());
        data.extend(64u32.to_be_bytes());
        data.extend([0x00, 0x55, 0xaa, 0xff]);
        data.extend([5, 6]);
        data.extend([0b00_01_10_11; 16]);
        data.extend([0b11_11_00_00; 16]);
        data
    }

    fn font() -> RomFont {
        RomFont::new(data()).unwrap()
    }

    #[test]
    fn unpacks_the_data_of_the_chip() {
        let data = data();
        // Nothing but plain bytes, with one bit for each.
        let masks = data.len().div_ceil(32) * 4;
        let start = (16 + masks as u32).to_be_bytes();
        let mut packed = b"Yay0".to_vec();
        packed.extend((data.len() as u32).to_be_bytes());
        packed.extend(start);
        packed.extend(start);
        packed.resize(16 + masks, 0xff);
        packed.extend(&data);
        let font = RomFont::unpack(&packed).unwrap();
        assert_eq!(font.image(), self::font().image());
        assert!(RomFont::unpack(&data).is_none());
    }

    #[test]
    fn sheets_can_be_textures() {
        // Several at once, as one may be aligned by chance.
        for font in [(); 8].map(|()| font()) {
            assert_eq!(font.image().len(), 64);
            assert!(font.image().as_ptr().addr().is_multiple_of(ALIGN));
        }
    }

    #[test]
    fn unpacks_and_finds_characters() {
        let font = font();
        assert_eq!(font.image()[..2], [0x05, 0xaf]);
        let b = font.glyph(b'B'.into()).unwrap();
        assert_eq!((b.x, b.y, b.width, b.sheet.len()), (8, 0, 6, 64));
        assert_eq!(font.glyph(b'z'.into()).unwrap(), b);
        assert_eq!(font.glyph(b'A'.into()).unwrap().width, 5);
    }

    #[test]
    fn draws_into_a_texture() {
        let font = font();
        let mut target = [0u8; 64];
        assert_eq!(font.draw(b'B'.into(), &mut target, 8, 8), Some(6));
        assert_eq!(target[..32], [0; 32]);
        assert_eq!(target[32..36], [0xff, 0x00, 0xff, 0x00]);
        assert_eq!(font.draw(b'B'.into(), &mut target, 16, 8), None);
    }
}
