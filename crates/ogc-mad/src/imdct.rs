// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

//! Inverse modified cosine transform and windows of layer III.

use crate::fixed::Fixed;

/// `sin((2 * i + 1) * PI / 72)`
const SINES: [Fixed; 18] = [
    Fixed(0x00b2_aa3e),
    Fixed(0x0216_a2a2),
    Fixed(0x0376_8962),
    Fixed(0x04cf_b0e2),
    Fixed(0x061f_78aa),
    Fixed(0x0763_5284),
    Fixed(0x0898_c779),
    Fixed(0x09bd_7ca0),
    Fixed(0x0acf_37ad),
    Fixed(0x0bcb_e352),
    Fixed(0x0cb1_9346),
    Fixed(0x0d7e_8807),
    Fixed(0x0e31_3245),
    Fixed(0x0ec8_35e8),
    Fixed(0x0f42_6cb5),
    Fixed(0x0f9e_e890),
    Fixed(0x0fdc_f549),
    Fixed(0x0ffc_19fd),
];

/// `cos(n * PI / 72)` for an odd `n`.
const fn cosine(n: usize) -> Fixed {
    // The cosine is a sine that starts a quarter earlier.
    let n = (n + 36) % 144;
    let half = n % 72;
    let at = if half < 36 { half } else { 72 - half };
    let sine = SINES[at / 2].0;
    Fixed(if n < 72 { sine } else { -sine })
}

/// Factors of some inputs for one output of the transform with 18 inputs.
const fn factors<const N: usize>(output: usize, inputs: [usize; N]) -> [Fixed; N] {
    let mut factors = [Fixed::ZERO; N];
    let mut i = 0;
    while i < N {
        factors[i] = cosine((2 * output + 19) * (2 * inputs[i] + 1));
        i += 1;
    }
    factors
}

fn dot<const N: usize>(values: [Fixed; N], factors: &[Fixed; N]) -> Fixed {
    let mut sum = Fixed::ZERO;
    for (&value, &factor) in values.iter().zip(factors) {
        sum += value * factor;
    }
    sum
}

/// Outputs in groups of three that share a part of the sum.
const GROUPS: [[usize; 3]; 4] = [[6, 18, 23], [0, 5, 24], [8, 20, 21], [2, 3, 26]];

static GROUP_FACTORS: [[[Fixed; 12]; 3]; 4] = {
    let mut all = [[[Fixed::ZERO; 12]; 3]; 4];
    let mut i = 0;
    while i < 12 {
        let output = GROUPS[i / 3][i % 3];
        all[i / 3][i % 3] = factors(output, [0, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17]);
        i += 1;
    }
    all
};

/// Transform with 18 inputs. The order of the steps decides how they round.
fn transform(x: &[Fixed; 18]) -> [Fixed; 36] {
    let mut out = [Fixed::ZERO; 36];

    // These are parts of the sums of all outputs, up to the sign.
    let even = dot([x[4], x[13]], &const { factors(6, [4, 13]) });
    let odd = dot([x[4], x[13]], &const { factors(5, [4, 13]) });
    let few = [x[1], x[7], x[10], x[16]];
    let many = [
        x[0], x[2], x[3], x[5], x[6], x[8], x[9], x[11], x[12], x[14], x[15], x[17],
    ];
    let shared = [
        dot(few, &const { factors(6, [1, 7, 10, 16]) }) + even,
        dot(few, &const { factors(5, [1, 7, 10, 16]) }) + odd,
        dot(few, &const { factors(8, [1, 7, 10, 16]) }) + odd,
        dot(few, &const { factors(2, [1, 7, 10, 16]) }) - even,
    ];
    for ((outputs, factors), shared) in GROUPS.iter().zip(&GROUP_FACTORS).zip(shared) {
        for (&output, factors) in outputs.iter().zip(factors) {
            let sum = dot(many, factors);
            out[output] = match output {
                18 | 20 => sum - shared,
                _ => sum + shared,
            };
        }
    }

    // The other outputs have the same factor for several inputs.
    let pair = [x[1] - x[10], x[7] + x[16]];
    let four = [
        x[0] - x[11] - x[12],
        x[2] - x[9] - x[14],
        x[3] - x[8] - x[15],
        x[5] - x[6] - x[17],
    ];
    let two = [four[0] - four[2], four[1] + four[3]];
    let shared = dot(pair, &const { factors(7, [1, 7]) }) + even;
    out[7] = dot(four, &const { factors(7, [0, 2, 3, 5]) }) + shared;
    out[19] = dot(four, &const { factors(19, [0, 2, 3, 5]) }) - shared;
    out[22] = dot(two, &const { factors(22, [0, 2]) }) + shared;
    let shared = dot(pair, &const { factors(4, [1, 7]) }) - odd;
    out[1] = dot(four, &const { factors(1, [0, 2, 3, 5]) }) + shared;
    out[4] = dot(two, &const { factors(4, [0, 2]) }) + shared;
    out[25] = dot(four, &const { factors(25, [0, 2, 3, 5]) }) + shared;

    for i in 0..9 {
        out[17 - i] = -out[i];
        out[35 - i] = out[18 + i];
    }
    out
}

/// Windows by block type. The one for short blocks is only for a third of them.
static WINDOWS: [[Fixed; 36]; 4] = {
    let mut windows = [[Fixed::ZERO; 36]; 4];
    let mut i = 0;
    while i < 36 {
        let long = SINES[if i < 18 { i } else { 35 - i }];
        windows[0][i] = long;
        windows[1][i] = match i {
            0..18 => long,
            18..24 => Fixed::ONE,
            24..30 => SINES[88 - 3 * i],
            _ => Fixed::ZERO,
        };
        windows[3][35 - i] = windows[1][i];
        if i < 12 {
            windows[2][i] = SINES[if i < 6 { 3 * i + 1 } else { 34 - 3 * i }];
        }
        i += 1;
    }
    windows
};

/// Transforms a long block of type 0, 1 or 3.
pub fn long(lines: &[Fixed; 18], block_type: u8) -> [Fixed; 36] {
    let mut out = transform(lines);
    for (value, &factor) in out.iter_mut().zip(&WINDOWS[usize::from(block_type)]) {
        *value = *value * factor;
    }
    out
}

/// Factors for the transform with 6 inputs, for outputs 0, 1, 2, 6, 7 and 8.
static SHORT_FACTORS: [[Fixed; 6]; 6] = {
    let mut factors = [[Fixed::ZERO; 6]; 6];
    let mut i = 0;
    while i < 36 {
        let output = i / 6 + i / 18 * 3;
        factors[i / 6][i % 6] = cosine(3 * (2 * output + 7) * (2 * (i % 6) + 1));
        i += 1;
    }
    factors
};

/// Transforms three short blocks and joins them.
pub fn short(lines: &[Fixed; 18]) -> [Fixed; 36] {
    let mut blocks = [[Fixed::ZERO; 12]; 3];
    for (block, lines) in blocks.iter_mut().zip(lines.as_chunks::<6>().0) {
        for i in 0..3 {
            let first = dot(*lines, &SHORT_FACTORS[i]);
            let second = dot(*lines, &SHORT_FACTORS[3 + i]);
            block[i] = first;
            block[5 - i] = -first;
            block[6 + i] = second;
            block[11 - i] = second;
        }
        for (value, &factor) in block.iter_mut().zip(&WINDOWS[2]) {
            *value = *value * factor;
        }
    }
    let mut out = [Fixed::ZERO; 36];
    for (at, block) in blocks.iter().enumerate() {
        for (out, &value) in out[6 + 6 * at..].iter_mut().zip(block) {
            *out += value;
        }
    }
    out
}
