// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 softdev, Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

/// Converts a linear image with 16 bits per pixel to a texture of 4x4 tiles.
///
/// `stride` is the distance of the lines in `src` in pixels. libogc always uses 512. Width and
/// height are rounded down to a multiple of 4. Besides RGB565, this works for RGB5A3 and IA8.
///
/// # Panics
///
/// Panics if `src` or `dst` is too small.
#[doc(alias = "MakeTexture565")]
pub fn make_texture_565(src: &[u16], stride: usize, dst: &mut [u16], width: usize, height: usize) {
    let width = width / 4 * 4;
    if width == 0 {
        return;
    }
    let dst = &mut dst[..width * (height / 4 * 4)];
    for (row, tiles) in dst.chunks_exact_mut(width * 4).enumerate() {
        for (column, tile) in tiles.as_chunks_mut::<16>().0.iter_mut().enumerate() {
            for (line, texels) in tile.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let start = (row * 4 + line) * stride + column * 4;
                texels.copy_from_slice(&src[start..start + 4]);
            }
        }
    }
}
