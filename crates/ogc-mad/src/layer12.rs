// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

//! Layers I and II.

use crate::bits::BitReader;
use crate::fixed::Fixed;
use crate::frame::Subbands;
use crate::header::{Flags, Header, Mode};
use crate::stream::{Error, Options, Stream};

/// Scale factors, `2^(1 - i / 3)`. The standard stops before the last one, but
/// some streams use it.
static SCALE_FACTORS: [Fixed; 64] = {
    // 2, 2^(2/3) and 2^(1/3) with 60 bits after the point.
    const BASES: [u64; 3] = [1 << 61, 0x1965_fea5_3d6e_3c82, 0x1428_a2f9_8d72_8ae2];
    let mut factors = [Fixed::ZERO; 64];
    let mut i = 0;
    while i < 63 {
        let shift = 60 - Fixed::FRACTION_BITS as usize + i / 3;
        factors[i] = Fixed(((BASES[i % 3] + (1 << (shift - 1))) >> shift) as i32);
        i += 1;
    }
    factors
};

/// How samples with a certain number of levels are stored.
#[derive(Clone, Copy)]
struct Quantizer {
    levels: u32,
    sample_bits: u32,
    /// Distance of the middle level to zero.
    offset: Fixed,
    /// Stretches the levels to the range from -1 to 1.
    factor: Fixed,
}

impl Quantizer {
    const fn new(levels: u32) -> Quantizer {
        let sample_bits = u32::BITS - levels.leading_zeros();
        let half_levels = match levels {
            5 | 9 => 2,
            _ => (levels as i32 + 1) / 2,
        };
        // This is the only factor that is rounded up.
        let rounding = if levels == 5 { 4 } else { 0 };
        let factor = ((1 << (sample_bits + Fixed::FRACTION_BITS)) + rounding) / levels as u64;
        Quantizer {
            levels,
            sample_bits,
            offset: Fixed(Fixed::ONE.0 / half_levels),
            factor: Fixed(factor as i32),
        }
    }

    fn scale(&self, sample: u32) -> Fixed {
        // The most significant bit is the sign, but inverted.
        let value = sample as i32 - (1 << (self.sample_bits - 1));
        let value = Fixed(value << (Fixed::FRACTION_BITS + 1 - self.sample_bits));
        (value + self.offset) * self.factor
    }

    fn read(&self, bits: &mut BitReader<'_>) -> Fixed {
        self.scale(bits.read(self.sample_bits))
    }

    /// Reads three samples. With few levels they share one number.
    fn read_three(&self, bits: &mut BitReader<'_>) -> [Fixed; 3] {
        let group_bits = match self.levels {
            3 => 5,
            5 => 7,
            9 => 10,
            _ => return [(); 3].map(|()| self.read(bits)),
        };
        let mut group = bits.read(group_bits);
        [(); 3].map(|()| {
            let sample = group % self.levels;
            group /= self.levels;
            self.scale(sample)
        })
    }
}

/// Quantizers of layer I by their number in the stream, which starts at 1.
static QUANTIZERS_1: [Quantizer; 14] = {
    let mut quantizers = [Quantizer::new(3); 14];
    let mut i = 0;
    while i < quantizers.len() {
        quantizers[i] = Quantizer::new((4 << i) - 1);
        i += 1;
    }
    quantizers
};

static QUANTIZERS_2: [Quantizer; 17] = {
    let mut quantizers = [Quantizer::new(3); 17];
    quantizers[1] = Quantizer::new(5);
    quantizers[2] = Quantizer::new(7);
    quantizers[3] = Quantizer::new(9);
    let mut i = 4;
    while i < quantizers.len() {
        quantizers[i] = Quantizer::new((1 << i) - 1);
        i += 1;
    }
    quantizers
};

/// Quantizers that a subband of layer II can use, as indices of `QUANTIZERS_2`.
struct Choice {
    bits: u32,
    quantizers: &'static [u8],
}

const fn choice(bits: u32, quantizers: &'static [u8]) -> Choice {
    Choice { bits, quantizers }
}

static CHOICES: [Choice; 8] = [
    choice(2, &[0, 1, 16]),
    choice(2, &[0, 1, 3]),
    choice(3, &[0, 1, 3, 4, 5, 6, 7]),
    choice(3, &[0, 1, 2, 3, 4, 5, 16]),
    choice(4, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]),
    choice(4, &[0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]),
    choice(4, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 16]),
    choice(4, &[0, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]),
];

/// Index into `CHOICES` for each subband that is in use.
static LAYOUTS: [&[u8]; 5] = [
    &[
        7, 7, 7, 6, 6, 6, 6, 6, 6, 6, 6, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0,
    ],
    &[
        7, 7, 7, 6, 6, 6, 6, 6, 6, 6, 6, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 0, 0, 0, 0, 0, 0, 0,
    ],
    &[5, 5, 2, 2, 2, 2, 2, 2],
    &[5, 5, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2],
    &[
        4, 4, 4, 4, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    ],
];

/// First subband whose samples are the same in both channels.
fn joint_start(header: &mut Header) -> usize {
    if header.mode != Mode::JointStereo {
        return 32;
    }
    header.flags |= Flags::INTENSITY_STEREO;
    4 + usize::from(header.mode_extension) * 4
}

fn check(
    header: &mut Header,
    options: Options,
    bits: BitReader<'_>,
    len: usize,
) -> Result<(), Error> {
    if header.flags.contains(Flags::PROTECTION) {
        header.crc_check = bits.crc(len, header.crc_check);
        if header.crc_check != header.crc_target && !options.contains(Options::IGNORE_CRC) {
            return Err(Error::BadCrc);
        }
    }
    Ok(())
}

/// Decodes a frame of layer I and returns the position after its last bit.
pub fn decode_1(
    stream: &Stream<'_>,
    header: &mut Header,
    subbands: &mut [Subbands; 2],
) -> Result<usize, Error> {
    let mut bits = BitReader::at(&stream.data, stream.position);
    let channels = header.channels();
    let joint = joint_start(header);
    let len = 4 * (joint * channels + (32 - joint));
    check(header, stream.options, bits, len)?;

    // Channels that share what is stored once for channel `ch`.
    let sharing = |band, ch| {
        if band < joint {
            ch..ch + 1
        } else {
            0..channels
        }
    };
    let stored = |band| if band < joint { channels } else { 1 };

    let mut quantizers = [[None; 2]; 32];
    for (band, quantizers) in quantizers.iter_mut().enumerate() {
        for ch in 0..stored(band) {
            let quantizer = match bits.read(4) {
                0 => None,
                number => {
                    let quantizer = QUANTIZERS_1.get(number as usize - 1);
                    Some(quantizer.ok_or(Error::BadBitAllocation)?)
                }
            };
            quantizers[sharing(band, ch)].fill(quantizer);
        }
    }
    let mut factors = [[Fixed::ZERO; 2]; 32];
    for (quantizers, factors) in quantizers.iter().zip(&mut factors) {
        for (quantizer, factor) in quantizers[..channels].iter().zip(factors) {
            if quantizer.is_some() {
                *factor = SCALE_FACTORS[bits.read(6) as usize];
            }
        }
    }
    let [first, second] = subbands;
    for (first, second) in first.iter_mut().zip(second).take(12) {
        let values = [first, second];
        for (band, (quantizers, factors)) in quantizers.iter().zip(&factors).enumerate() {
            for (ch, quantizer) in quantizers[..stored(band)].iter().enumerate() {
                let sample = quantizer.map_or(Fixed::ZERO, |quantizer| quantizer.read(&mut bits));
                for ch in sharing(band, ch) {
                    values[ch][band] = sample * factors[ch];
                }
            }
        }
    }
    Ok(bits.position())
}

/// Decodes a frame of layer II and returns the position after its last bit.
pub fn decode_2(
    stream: &Stream<'_>,
    header: &mut Header,
    subbands: &mut [Subbands; 2],
) -> Result<usize, Error> {
    let mut bits = BitReader::at(&stream.data, stream.position);
    let channels = header.channels();
    let layout = match header.bit_rate / channels as u32 {
        _ if header.is_low_rate() => 4,
        32000 | 48000 if header.sample_rate == 32000 => 3,
        32000 | 48000 => 2,
        56000 | 64000 | 80000 => 0,
        _ if header.sample_rate == 48000 => 0,
        _ => 1,
    };
    let layout = LAYOUTS[layout];
    let joint = joint_start(header).min(layout.len());
    let sharing = |band, ch| {
        if band < joint {
            ch..ch + 1
        } else {
            0..channels
        }
    };
    let stored = |band| if band < joint { channels } else { 1 };

    let start = bits;
    let mut quantizers = [[None; 2]; 32];
    let quantizers = &mut quantizers[..layout.len()];
    for (band, (&choice, quantizers)) in layout.iter().zip(&mut *quantizers).enumerate() {
        let choice = &CHOICES[usize::from(choice)];
        for ch in 0..stored(band) {
            let quantizer = match bits.read(choice.bits) {
                0 => None,
                number => {
                    let class = choice.quantizers[number as usize - 1];
                    Some(&QUANTIZERS_2[usize::from(class)])
                }
            };
            quantizers[sharing(band, ch)].fill(quantizer);
        }
    }
    let mut selections = [[0; 2]; 32];
    for (quantizers, selections) in quantizers.iter().zip(&mut selections) {
        for (quantizer, selection) in quantizers[..channels].iter().zip(selections) {
            if quantizer.is_some() {
                *selection = bits.read(2);
            }
        }
    }
    let len = bits.position() - start.position();
    check(header, stream.options, start, len)?;

    // One scale factor for each third of the frame.
    let mut factors = [[[Fixed::ZERO; 3]; 2]; 32];
    let bands = quantizers.iter().zip(&selections).zip(&mut factors);
    for ((quantizers, selections), factors) in bands {
        let stored = quantizers.iter().zip(selections).zip(factors);
        for ((quantizer, selection), factors) in stored.take(channels) {
            if quantizer.is_none() {
                continue;
            }
            let mut read = || SCALE_FACTORS[bits.read(6) as usize];
            let first = read();
            *factors = match selection {
                0 => [first, read(), read()],
                1 => [first, first, read()],
                2 => [first; 3],
                _ => {
                    let rest = read();
                    [first, rest, rest]
                }
            };
        }
    }
    for group in 0..12 {
        for (band, (quantizers, factors)) in quantizers.iter().zip(&factors).enumerate() {
            for (ch, quantizer) in quantizers[..stored(band)].iter().enumerate() {
                let samples = quantizer.map_or([Fixed::ZERO; 3], |quantizer| {
                    quantizer.read_three(&mut bits)
                });
                for ch in sharing(band, ch) {
                    let factor = factors[ch][group / 4];
                    for (i, &sample) in samples.iter().enumerate() {
                        subbands[ch][3 * group + i][band] = sample * factor;
                    }
                }
            }
        }
    }
    for channel in &mut subbands[..channels] {
        for bands in channel {
            bands[layout.len()..].fill(Fixed::ZERO);
        }
    }
    Ok(bits.position())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_match_upstream() {
        let sum = |values: &mut dyn Iterator<Item = i32>| {
            values.fold(0_u32, |sum, v| sum.wrapping_mul(31).wrapping_add(v as u32))
        };
        let factors = &mut SCALE_FACTORS.iter().map(|factor| factor.0);
        assert_eq!(sum(factors), 4_133_521_269);
        let quantizers = QUANTIZERS_1.iter().chain(&QUANTIZERS_2);
        assert_eq!(
            sum(&mut quantizers.clone().map(|q| q.factor.0)),
            3_161_985_882
        );
        assert_eq!(sum(&mut quantizers.map(|q| q.offset.0)), 1_337_630_720);
    }
}
