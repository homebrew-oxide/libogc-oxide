// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Decompression of `Yay0` data, which the fonts in the console use.

use alloc::vec::Vec;

/// Size of the header in bytes.
const HEADER: usize = 16;

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

/// Size that the data will have after decompression, or `None` if this is not
/// `Yay0` data.
#[doc(alias = "__get_fontsize")]
pub fn decompressed_size(data: &[u8]) -> Option<usize> {
    data.starts_with(b"Yay0")
        .then(|| word(data, 4))?
        .map(|size| size as usize)
}

/// Decompresses the data. Returns `None` when it is damaged.
#[doc(alias = "decode_szp")]
#[doc(alias = "yay0header")]
#[doc(alias = "_yay0header")]
pub fn decompress(data: &[u8]) -> Option<Vec<u8>> {
    let size = decompressed_size(data)?;
    let mut links = word(data, 8)? as usize;
    let mut chunks = word(data, 12)? as usize;
    let mut masks = HEADER;
    let (mut mask, mut bits) = (0, 0);

    let mut out = Vec::with_capacity(size.min(data.len() * 32));
    while out.len() < size {
        if bits == 0 {
            mask = word(data, masks)?;
            masks += 4;
            bits = 32;
        }
        if mask & 0x8000_0000 != 0 {
            out.push(*data.get(chunks)?);
            chunks += 1;
        } else {
            let link = usize::from(u16::from_be_bytes(*data.get(links..)?.first_chunk()?));
            links += 2;
            let length = match link >> 12 {
                0 => {
                    let extra = usize::from(*data.get(chunks)?);
                    chunks += 1;
                    extra + 18
                }
                n => n + 2,
            };
            let from = out.len().checked_sub((link & 0xfff) + 1)?;
            for i in from..from + length {
                out.push(out[i]);
            }
        }
        mask <<= 1;
        bits -= 1;
    }
    out.truncate(size);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_and_links() {
        // Three literals, a link of 3 + 2 bytes and one with an extra length byte.
        let mut data = Vec::from(*b"Yay0");
        data.extend(28u32.to_be_bytes());
        data.extend(20u32.to_be_bytes());
        data.extend(24u32.to_be_bytes());
        data.extend(0xe000_0000u32.to_be_bytes());
        data.extend([0x30, 0x02, 0x00, 0x00]);
        data.extend(*b"abc\x02");
        assert_eq!(decompress(&data).unwrap(), b"abcabcabbbbbbbbbbbbbbbbbbbbb");
        assert_eq!(decompress(&data[..26]), None);
        assert_eq!(decompress(b"Yaz0"), None);
    }
}
