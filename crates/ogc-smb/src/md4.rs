// SPDX-License-Identifier: LGPL-2.1-or-later

//! MD4, from RFC 1320.

const START: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];

/// Order of the message words, shifts and constant of a round.
type Round = ([u8; 16], [u32; 4], u32);

const ROUNDS: [Round; 3] = [
    (
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [3, 7, 11, 19],
        0,
    ),
    (
        [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15],
        [3, 5, 9, 13],
        0x5a82_7999,
    ),
    (
        [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15],
        [3, 9, 11, 15],
        0x6ed9_eba1,
    ),
];

fn mix(round: usize, x: u32, y: u32, z: u32) -> u32 {
    match round {
        0 => x & y | !x & z,
        1 => x & y | x & z | y & z,
        _ => x ^ y ^ z,
    }
}

fn update(state: &mut [u32; 4], block: &[u8; 64]) {
    let (words, _) = block.as_chunks();
    let [mut a, mut b, mut c, mut d] = *state;
    for (round, (order, shifts, constant)) in ROUNDS.iter().enumerate() {
        for (step, word) in order.iter().enumerate() {
            let sum = a
                .wrapping_add(mix(round, b, c, d))
                .wrapping_add(u32::from_le_bytes(words[usize::from(*word)]))
                .wrapping_add(*constant);
            (a, b, c, d) = (d, sum.rotate_left(shifts[step % 4]), b, c);
        }
    }
    for (value, add) in state.iter_mut().zip([a, b, c, d]) {
        *value = value.wrapping_add(add);
    }
}

pub(crate) fn digest(data: &[u8]) -> [u8; 16] {
    let mut state = START;
    let (blocks, rest) = data.as_chunks();
    for block in blocks {
        update(&mut state, block);
    }
    let mut end = [[0; 64]; 2];
    let bytes = end.as_flattened_mut();
    bytes[..rest.len()].copy_from_slice(rest);
    bytes[rest.len()] = 0x80;
    let len = if rest.len() < 56 { 64 } else { 128 };
    bytes[len - 8..len].copy_from_slice(&(data.len() as u64 * 8).to_le_bytes());
    for block in &end[..len / 64] {
        update(&mut state, block);
    }
    let mut digest = [0; 16];
    for (bytes, value) in digest.as_chunks_mut().0.iter_mut().zip(state) {
        *bytes = value.to_le_bytes();
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Test suite of RFC 1320, appendix A.5.
    #[test]
    fn known_answers() {
        for (text, expected) in [
            ("", 0x31d6cfe0d16ae931b73c59d7e0c089c0_u128),
            ("a", 0xbde52cb31de33e46245e05fbdbd6fb24),
            ("abc", 0xa448017aaf21d8525fc10ae87aa6729d),
            ("message digest", 0xd9130a8164549fe818874806e1c7014b),
            (
                "abcdefghijklmnopqrstuvwxyz",
                0xd79e1c308aa5bbcdeea8ed63df412da9,
            ),
            (
                "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                0x043f8582f241db351ce627e153e7f0e4,
            ),
            (
                "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                0xe33b4ddc9c38f2199c3e7b164fcc0536,
            ),
        ] {
            assert_eq!(digest(text.as_bytes()), expected.to_be_bytes(), "{text}");
        }
    }
}
