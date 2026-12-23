// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

//! Polyphase filter that turns subbands into samples.

use alloc::boxed::Box;

use crate::fixed::Fixed;
use crate::frame::Frame;
use crate::stream::Options;

/// Samples of a frame.
#[doc(alias = "mad_pcm")]
#[derive(Clone, Debug)]
pub struct Pcm {
    sample_rate: u32,
    channels: usize,
    len: usize,
    samples: Box<[[Fixed; 1152]; 2]>,
}

impl Pcm {
    /// Number of the channel in mono.
    #[doc(alias = "MAD_PCM_CHANNEL_SINGLE")]
    pub const MONO: usize = 0;
    #[doc(alias = "MAD_PCM_CHANNEL_DUAL_1")]
    pub const DUAL_1: usize = 0;
    #[doc(alias = "MAD_PCM_CHANNEL_DUAL_2")]
    pub const DUAL_2: usize = 1;
    #[doc(alias = "MAD_PCM_CHANNEL_STEREO_LEFT")]
    pub const LEFT: usize = 0;
    #[doc(alias = "MAD_PCM_CHANNEL_STEREO_RIGHT")]
    pub const RIGHT: usize = 1;

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Number of channels, 1 or 2.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Samples of a channel.
    pub fn channel(&self, number: usize) -> Option<&[Fixed]> {
        let samples = self.samples[..self.channels].get(number)?;
        Some(&samples[..self.len])
    }
}

/// The last eight outputs of the transform for each phase, split into 16 rows.
type History = [[Fixed; 8]; 16];

/// Turns frames into samples. It keeps what neighboring frames share.
#[doc(alias = "mad_synth")]
#[derive(Clone, Debug)]
pub struct Synth {
    /// By channel, half of the output, and parity of the phase.
    filter: Box<[[[History; 2]; 2]; 2]>,
    /// Position in the history, from 0 to 15.
    phase: usize,
    pcm: Pcm,
}

impl Default for Synth {
    fn default() -> Self {
        Self::new()
    }
}

impl Synth {
    #[doc(alias = "mad_synth_init")]
    pub fn new() -> Synth {
        Synth {
            filter: Box::new([[[[[Fixed::ZERO; 8]; 16]; 2]; 2]; 2]),
            phase: 0,
            pcm: Pcm {
                sample_rate: 0,
                channels: 0,
                len: 0,
                samples: Box::new([[Fixed::ZERO; 1152]; 2]),
            },
        }
    }

    /// Forgets the last frame, so that nothing of it is in the next one.
    #[doc(alias = "mad_synth_mute")]
    pub fn mute(&mut self) {
        *self.filter = [[[[[Fixed::ZERO; 8]; 16]; 2]; 2]; 2];
    }

    /// Samples of the last frame.
    pub fn pcm(&self) -> &Pcm {
        &self.pcm
    }

    /// Makes the samples of a frame.
    #[doc(alias = "mad_synth_frame")]
    pub fn render(&mut self, frame: &Frame) -> &Pcm {
        let header = frame.header();
        let times = header.subband_samples();
        let is_half = frame.options().contains(Options::HALF_SAMPLE_RATE);
        let step = if is_half { 2 } else { 1 };
        let block_len = 32 / step;
        self.pcm.sample_rate = header.sample_rate / step as u32;
        self.pcm.channels = header.channels();
        self.pcm.len = block_len * times;

        for ch in 0..header.channels() {
            let blocks = self.pcm.samples[ch].chunks_exact_mut(block_len);
            let subbands = &frame.subbands()[ch][..times];
            for (at, (block, values)) in blocks.zip(subbands).enumerate() {
                let phase = (self.phase + at) % 16;
                synthesize(&mut self.filter[ch], phase, values, block);
            }
        }
        self.phase = (self.phase + times) % 16;
        &self.pcm
    }
}

/// Makes the 32 or 16 samples of one point in time.
fn synthesize(
    filter: &mut [[History; 2]; 2],
    phase: usize,
    subbands: &[Fixed; 32],
    out: &mut [Fixed],
) {
    let parity = phase % 2;
    let slot = phase / 2;
    let values = transform_32(subbands);
    for i in 0..16 {
        filter[1][parity][15 - i][slot] = values[i];
        filter[0][parity][i][slot] = values[16 + i];
    }

    let [low, high] = &*filter;
    let new = &low[parity];
    let old = &high[1 - parity];
    let even = phase & !1;
    let odd = (phase.wrapping_sub(1) % 16) | 1;
    let step = 32 / out.len();
    let half = out.len() / 2;
    let first = &low[1 - parity][0];
    out[0] = forward(&new[0], &WINDOW[0], even) - forward(first, &WINDOW[0], odd);
    for band in (step..16).step_by(step) {
        let window = &WINDOW[band];
        let (new, old) = (&new[band], &old[band - 1]);
        let at = band / step;
        out[at] = forward(new, window, even) - forward(old, window, odd);
        out[2 * half - at] = backward(new, window, even) + backward(old, window, odd);
    }
    out[half] = -forward(&old[15], &WINDOW[16], odd);
}

/// Product of a sample and a factor with 16 bits after the point.
fn scale(value: Fixed, factor: i32) -> Fixed {
    Fixed(((i64::from(value.0) * i64::from(factor)) >> 16) as i32)
}

fn forward(history: &[Fixed; 8], window: &[i32; 16], start: usize) -> Fixed {
    let mut sum = Fixed::ZERO;
    for (i, &value) in history.iter().enumerate() {
        sum += scale(value, window[(start + 16 - 2 * i) % 16]);
    }
    sum
}

/// Same with the window of the subband on the other side of the middle.
fn backward(history: &[Fixed; 8], window: &[i32; 16], start: usize) -> Fixed {
    let mut sum = Fixed::ZERO;
    for (i, &value) in history.iter().enumerate() {
        sum += scale(value, window[(15 + 2 * i - start) % 16]);
    }
    sum
}

/// `cos(i * PI / 64)`
const COSINES: [Fixed; 32] = [
    Fixed(0x1000_0000),
    Fixed(0x0ffb_10f2),
    Fixed(0x0fec_46d2),
    Fixed(0x0fd3_aac0),
    Fixed(0x0fb1_4be8),
    Fixed(0x0f85_3f7e),
    Fixed(0x0f4f_a0ab),
    Fixed(0x0f10_9082),
    Fixed(0x0ec8_35e8),
    Fixed(0x0e76_bd7a),
    Fixed(0x0e1c_5979),
    Fixed(0x0db9_41a3),
    Fixed(0x0d4d_b315),
    Fixed(0x0cd9_f024),
    Fixed(0x0c5e_4036),
    Fixed(0x0bda_ef91),
    Fixed(0x0b50_4f33),
    Fixed(0x0abe_b49a),
    Fixed(0x0a26_7993),
    Fixed(0x0987_fbfe),
    Fixed(0x08e3_9d9d),
    Fixed(0x0839_c3cd),
    Fixed(0x078a_d74e),
    Fixed(0x06d7_4402),
    Fixed(0x061f_78aa),
    Fixed(0x0563_e69d),
    Fixed(0x04a5_018c),
    Fixed(0x03e3_3f2f),
    Fixed(0x031f_1708),
    Fixed(0x0259_020e),
    Fixed(0x0191_7a6c),
    Fixed(0x00c8_fb30),
];

/// Cosine transform that uses two of half its size.
macro_rules! transform {
    ($name:ident, $half:ident, $len:literal) => {
        #[inline]
        fn $name(values: &[Fixed; $len]) -> [Fixed; $len] {
            const HALF: usize = $len / 2;
            let mut sums = [Fixed::ZERO; HALF];
            let mut differences = [Fixed::ZERO; HALF];
            for i in 0..HALF {
                let (a, b) = (values[i], values[$len - 1 - i]);
                sums[i] = a + b;
                differences[i] = (a - b) * COSINES[(2 * i + 1) * (32 / $len)];
            }
            let even = $half(&sums);
            let odd = $half(&differences);
            let mut out = [Fixed::ZERO; $len];
            let mut last = odd[0];
            out[0] = even[0];
            out[1] = last;
            for i in 1..HALF {
                last = odd[i] + odd[i] - last;
                out[2 * i] = even[i];
                out[2 * i + 1] = last;
            }
            out
        }
    };
}

transform!(transform_32, transform_16, 32);
transform!(transform_16, transform_8, 16);
transform!(transform_8, transform_4, 8);
transform!(transform_4, transform_2, 4);

#[inline]
fn transform_2(&[a, b]: &[Fixed; 2]) -> [Fixed; 2] {
    [a + b, (a - b) * COSINES[16]]
}

/// Window from the standard with 16 bits after the point. The rows of the other 15
/// subbands are these backwards.
#[rustfmt::skip]
static WINDOW: [[i32; 16]; 17] = [
    [0, -29, 213, -459, 2037, -5153, 6574, -37489, 75038, 37489, 6574, 5153, 2037, 459, 213, 29],
    [-1, -31, 218, -519, 2000, -5517, 5959, -39336, 74992, 35640, 7134, 4788, 2063, 401, 208, 26],
    [-1, -35, 222, -581, 1952, -5879, 5288, -41176, 74856, 33791, 7640, 4425, 2080, 347, 202, 24],
    [-1, -38, 225, -645, 1893, -6237, 4561, -43006, 74630, 31947, 8092, 4063, 2087, 294, 196, 21],
    [-1, -41, 227, -711, 1822, -6589, 3776, -44821, 74313, 30112, 8492, 3705, 2085, 244, 190, 19],
    [-1, -45, 228, -779, 1739, -6935, 2935, -46617, 73908, 28289, 8840, 3351, 2075, 197, 183, 17],
    [-1, -49, 228, -848, 1644, -7271, 2037, -48390, 73415, 26482, 9139, 3004, 2057, 153, 176, 16],
    [-2, -53, 227, -919, 1535, -7597, 1082, -50137, 72835, 24694, 9389, 2663, 2032, 111, 169, 14],
    [-2, -58, 224, -991, 1414, -7910, 70, -51853, 72169, 22929, 9592, 2330, 2001, 72, 161, 13],
    [-2, -63, 221, -1064, 1280, -8209, -998, -53534, 71420, 21189, 9750, 2006, 1962, 36, 154, 11],
    [-2, -68, 215, -1137, 1131, -8491, -2122, -55178, 70590, 19478, 9863, 1692, 1919, 2, 147, 10],
    [-3, -73, 208, -1210, 970, -8755, -3300, -56778, 69679, 17799, 9935, 1388, 1870, -29, 139, 9],
    [-3, -79, 200, -1283, 794, -8998, -4533, -58333, 68692, 16155, 9966, 1095, 1817, -57, 132, 8],
    [-4, -85, 189, -1356, 605, -9219, -5818, -59838, 67629, 14548, 9959, 814, 1759, -83, 125, 7],
    [-4, -91, 177, -1428, 402, -9416, -7154, -61289, 66494, 12980, 9916, 545, 1698, -106, 117, 7],
    [-5, -97, 163, -1498, 185, -9585, -8540, -62684, 65290, 11455, 9838, 288, 1634, -127, 111, 6],
    [-5, -104, 146, -1567, -45, -9727, -9975, -64019, 64019, 9975, 9727, 45, 1567, -146, 104, 5],
];
