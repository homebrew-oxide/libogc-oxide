// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use ogc_core::video::{RenderMode, ScanMode, XfbMode};

/// Shrinks the picture by `hor` pixels and `ver` lines on each side.
#[doc(alias = "GX_AdjustForOverscan")]
#[must_use]
pub fn adjust_for_overscan(mode: &RenderMode, hor: u16, ver: u16) -> RenderMode {
    let progressive = mode.tv_mode.scan == ScanMode::Progressive;
    let efb = u32::from(mode.efb_height);
    let single_field = mode.xfb_mode == XfbMode::Single && !progressive;
    RenderMode {
        fb_width: mode.fb_width - (hor << 1),
        efb_height: (efb - efb * u32::from(ver << 1) / u32::from(mode.xfb_height)) as u16,
        xfb_height: mode.xfb_height - if single_field { ver } else { ver << 1 },
        vi_width: mode.vi_width - (hor << 1),
        vi_height: mode.vi_height - if progressive { ver << 2 } else { ver << 1 },
        vi_x_origin: mode.vi_x_origin + hor,
        vi_y_origin: mode.vi_y_origin + ver,
        ..*mode
    }
}

/// Returns how many lines a display copy writes at a scale of `256 / y_scale`.
pub(crate) fn xfb_lines(efb_height: u32, mut y_scale: u32) -> u32 {
    if y_scale == 0 {
        return 1024;
    }
    let mut lines = ((efb_height - 1) << 8) / y_scale + 1;
    if y_scale > 128 && y_scale < 256 {
        y_scale >>= y_scale.trailing_zeros();
        if efb_height.is_multiple_of(y_scale) {
            lines += 1;
        }
    }
    lines.min(1024)
}

/// Converts a scale factor to the 9 bit register value.
pub(crate) fn y_scale_bits(scale: f32) -> u32 {
    (256.0 / scale) as u32 & 0x1ff
}

/// Finds the vertical scale that turns `efb_height` lines into `xfb_height` lines.
#[doc(alias = "GX_GetYScaleFactor")]
pub fn y_scale_factor(efb_height: u16, xfb_height: u16) -> f32 {
    let efb = f32::from(efb_height);
    let target = u32::from(xfb_height);
    let lines = |scale: f32| xfb_lines(efb_height.into(), y_scale_bits(scale));
    let mut scale = efb / f32::from(xfb_height);
    let mut count = target;
    while lines(scale) >= target && count > 0 {
        scale = count as f32 / efb;
        count -= 1;
    }
    while lines(scale) < target {
        scale = count as f32 / efb;
        count += 1;
    }
    scale
}
