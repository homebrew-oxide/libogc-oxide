// SPDX-License-Identifier: LGPL-2.1-or-later

//! Answer to a login challenge, from the NTLM v1 chapter of [MS-NLMP].

use alloc::vec::Vec;

use crate::{des, md4};

/// Spreads 56 bits over the upper 7 bits of 8 bytes.
fn des_key(bits: &[u8; 7]) -> [u8; 8] {
    let bits = bits
        .iter()
        .fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
    core::array::from_fn(|i| (bits >> (49 - 7 * i) << 1) as u8 & 0xfe)
}

fn password_hash(password: &str) -> [u8; 16] {
    let text: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    md4::digest(&text)
}

/// Proves knowledge of the password without sending it.
pub(crate) fn respond(password: &str, challenge: [u8; 8]) -> [u8; 24] {
    let mut keys = [[0; 7]; 3];
    keys.as_flattened_mut()[..16].copy_from_slice(&password_hash(password));
    let mut response = [[0; 8]; 3];
    for (part, key) in response.iter_mut().zip(&keys) {
        *part = des::encrypt(des_key(key), challenge);
    }
    let mut bytes = [0; 24];
    bytes.copy_from_slice(response.as_flattened());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Example from [MS-NLMP] 4.2.2.
    #[test]
    fn microsoft_example() {
        assert_eq!(
            password_hash("Password"),
            0xa4f49c406510bdcab6824ee7c30fd852_u128.to_be_bytes()
        );
        assert_eq!(
            respond("Password", 0x0123456789abcdef_u64.to_be_bytes()),
            [
                0x67, 0xc4, 0x30, 0x11, 0xf3, 0x02, 0x98, 0xa2, 0xad, 0x35, 0xec, 0xe6, 0x4f, 0x16,
                0x33, 0x1c, 0x44, 0xbd, 0xbe, 0xd9, 0x27, 0x84, 0x1f, 0x94,
            ]
        );
    }

    /// Example from RFC 2433, appendix B.2, which uses the same response.
    #[test]
    fn rfc_example() {
        assert_eq!(
            password_hash("MyPw"),
            0xfc156af7edcd6c0edde3337d427f4eac_u128.to_be_bytes()
        );
        assert_eq!(
            respond("MyPw", 0x102db5df085d3041_u64.to_be_bytes()),
            [
                0x4e, 0x9d, 0x3c, 0x8f, 0x9c, 0xfd, 0x38, 0x5d, 0x5b, 0xf4, 0xd3, 0x24, 0x67, 0x91,
                0x95, 0x6c, 0xa4, 0xc3, 0x51, 0xab, 0x40, 0x9a, 0x3d, 0x61,
            ]
        );
    }
}
