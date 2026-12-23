// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::bits::field;
use crate::enums::*;
use crate::{Color, FifoSink, Gx};

/// Corrects fog at the sides of the screen, where points are farther away than their depth says.
#[doc(alias = "GXFogAdjTbl")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FogAdjTable {
    /// Range factors in steps of 32 pixels from the center, with 8 fractional bits.
    pub r: [u16; 10],
}

impl FogAdjTable {
    /// Computes the table for a viewport `width` and a projection matrix.
    #[doc(alias = "GX_InitFogAdjTable")]
    pub fn new(width: u16, projection: &[[f32; 4]; 4]) -> Self {
        let p = projection;
        let (depth, side) = if p[3][3] == 0.0 {
            let depth = p[2][3] / (p[2][2] - 1.0);
            (depth, depth / p[0][0])
        } else {
            let side = 1.0 / p[0][0];
            (side * 1.732_05, side)
        };
        let step = 2.0 / f32::from(width);
        Self {
            r: core::array::from_fn(|i| {
                let x = (i + 1) as f32 * 32.0 * step * side;
                let ratio = x * x / (depth * depth);
                ((libm::sqrtf(ratio + 1.0) * 256.0) as u32 & 0xfff) as u16
            }),
        }
    }
}

/// Parameters of the fog function, `a / (b - z) - c` for perspective projections and
/// `a * z - c` for orthographic ones.
struct Curve {
    a: f32,
    b_mantissa: u32,
    b_exponent: i32,
    c: f32,
}

impl Curve {
    fn orthographic(start: f32, end: f32, near: f32, far: f32) -> Self {
        let (a, c) = if far == near || end == start {
            (0.0, 0.0)
        } else {
            let scale = 1.0 / (end - start);
            ((far - near) * scale, (start - near) * scale)
        };
        Self {
            a,
            b_mantissa: 0,
            b_exponent: 0,
            c,
        }
    }

    fn perspective(start: f32, end: f32, near: f32, far: f32) -> Self {
        let (a, mut b, c) = if far == near || end == start {
            (0.0, 0.5, 0.0)
        } else {
            (
                far * near / ((far - near) * (end - start)),
                far / (far - near),
                start / (end - start),
            )
        };
        let mut b_exponent = 1;
        while b > 1.0 && b.is_finite() {
            b /= 2.0;
            b_exponent += 1;
        }
        while b > 0.0 && b < 0.5 {
            b *= 2.0;
            b_exponent -= 1;
        }
        Self {
            a: libm::scalbnf(a, -b_exponent),
            b_mantissa: (b * 8_388_638.0) as u32,
            b_exponent,
            c,
        }
    }
}

impl<F: FifoSink> Gx<F> {
    /// Sets the fog. All distances are positive and measured from the viewer.
    #[doc(alias = "GX_SetFog")]
    pub fn set_fog(
        &mut self,
        kind: FogType,
        start: f32,
        end: f32,
        near: f32,
        far: f32,
        color: Color,
    ) {
        let orthographic = kind.bits() & 8 != 0;
        let curve = if orthographic {
            Curve::orthographic(start, end, near, far)
        } else {
            Curve::perspective(start, end, near, far)
        };
        self.bp(0xee00_0000 | curve.a.to_bits() >> 12);
        self.bp(0xef00_0000 | field(curve.b_mantissa, 0, 24));
        self.bp(0xf000_0000 | field(curve.b_exponent as u32, 0, 5));
        self.bp(0xf100_0000
            | field(kind.bits(), 21, 3)
            | u32::from(orthographic) << 20
            | curve.c.to_bits() >> 12);
        self.set_fog_color(color);
    }

    #[doc(alias = "GX_SetFogColor")]
    pub fn set_fog_color(&mut self, color: Color) {
        self.bp(0xf200_0000 | color.to_rgba() >> 8);
    }

    /// Turns the range correction on with a table, or off with `None`.
    ///
    /// `center` is the horizontal center of the viewport.
    #[doc(alias = "GX_SetFogRangeAdj")]
    pub fn set_fog_range_adj(&mut self, center: u16, table: Option<&FogAdjTable>) {
        if let Some(table) = table {
            for (reg, pair) in (0xe9..).zip(table.r.as_chunks::<2>().0) {
                let [low, high] = pair.map(u32::from);
                self.bp(reg << 24 | field(high, 12, 12) | field(low, 0, 12));
            }
        }
        let center = u32::from(center) + 342;
        self.bp(0xe800_0000 | u32::from(table.is_some()) << 10 | field(center, 0, 10));
    }
}
