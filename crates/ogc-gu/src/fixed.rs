// SPDX-License-Identifier: Zlib

/// Converts to signed 16.16 fixed point, rounding toward zero.
#[doc(alias = "FTOFIX32")]
pub fn f32_to_fix32(x: f32) -> i32 {
    (x * 65536.0) as i32
}

/// Converts from signed 16.16 fixed point.
#[doc(alias = "FIX32TOF")]
pub fn fix32_to_f32(x: i32) -> f32 {
    x as f32 * (1.0 / 65536.0)
}

/// Converts to a signed fraction with 7 fractional bits, as used by `S8` normals.
///
/// Values above 127/128 saturate. Values below -1 wrap, as they do upstream.
#[doc(alias = "FTOFRAC8")]
pub fn f32_to_frac8(x: f32) -> u8 {
    (x * 128.0).min(127.0) as i32 as u8
}
