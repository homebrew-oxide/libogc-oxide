// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

//! Sound for the speaker of a remote.

use alloc::vec::Vec;

use crate::Remote;
use crate::protocol::{address, command};

/// Samples per second that the speaker expects.
pub const SAMPLE_RATE: u32 = 6000;
/// Bytes that go to the remote at a time.
pub const CHUNK_LEN: usize = 20;
/// Nanoseconds between two chunks.
pub const CHUNK_INTERVAL: u32 = 6_666_667;

const STEP_SCALE: [i32; 8] = [230, 230, 230, 230, 307, 409, 512, 614];
const MIN_STEP: i32 = 127;
const MAX_STEP: i32 = 24576;

/// Encoder for the Yamaha ADPCM format. Use the same one for all parts of a
/// sound.
#[doc(alias("WPADEncStatus", "_wpad_encstatus", "WPAD_ENC_FIRST", "WPAD_ENC_CONT"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Encoder {
    predictor: i32,
    step: i32,
}

impl Default for Encoder {
    fn default() -> Encoder {
        Encoder {
            predictor: 0,
            step: MIN_STEP,
        }
    }
}

impl Encoder {
    pub fn new() -> Encoder {
        Encoder::default()
    }

    /// Encodes two samples in each byte. Silence follows an odd number of
    /// samples.
    #[doc(alias = "WPAD_EncodeData")]
    pub fn encode(&mut self, samples: &[i16]) -> Vec<u8> {
        samples
            .chunks(2)
            .map(|pair| {
                let first = self.encode_sample(pair[0]);
                first << 4 | self.encode_sample(pair.get(1).copied().unwrap_or(0))
            })
            .collect()
    }

    #[doc(alias = "wencdata")]
    fn encode_sample(&mut self, sample: i16) -> u8 {
        let delta = i32::from(sample) - self.predictor;
        let magnitude = (delta.abs() * 4 / self.step).min(7);
        let change = self.step * (2 * magnitude + 1);
        let change = if delta < 0 { -change } else { change };
        self.predictor = (self.predictor + change / 8).clamp(-32768, 32767);
        let scale = STEP_SCALE[magnitude as usize];
        self.step = ((self.step * scale) >> 8).clamp(MIN_STEP, MAX_STEP);
        magnitude as u8 | if delta < 0 { 8 } else { 0 }
    }
}

impl Remote {
    pub(crate) fn start_speaker(&mut self) {
        self.push_command(command::SPEAKER_MUTE, &[0x04]);
        self.push_command(command::SPEAKER_ENABLE, &[0x04]);
        self.push_write(address::SPEAKER_3, &[0x01]);
        self.push_write(address::SPEAKER_1, &[0x08]);
        // Four bits for a sample, the clock divider for 6 kHz and the volume.
        let configuration = [0x00, 0x00, 0xd0, 0x07, self.speaker_volume, 0x0c, 0x0e];
        self.push_write(address::SPEAKER_1, &configuration);
        self.push_write(address::SPEAKER_2, &[0x01]);
        self.push_command(command::SPEAKER_MUTE, &[0x00]);
    }

    pub(crate) fn stop_speaker(&mut self) {
        self.push_command(command::SPEAKER_MUTE, &[0x04]);
        self.push_write(address::SPEAKER_1, &[0x01]);
        self.push_write(address::SPEAKER_3, &[0x00]);
        self.push_command(command::SPEAKER_ENABLE, &[0x00]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_is_encoded_like_upstream() {
        let samples = [
            0, 1000, 5000, 20000, 32767, 32767, -32768, -32768, 0, -100, 100, 0, 300, -300, 8000,
            -8000,
        ];
        let expected = [0x07, 0x77, 0x77, 0xfc, 0x58, 0x08, 0x08, 0x2c];
        assert_eq!(Encoder::new().encode(&samples), expected);
        // The parts of a sound fit together.
        let mut encoder = Encoder::new();
        let mut parts = encoder.encode(&samples[..6]);
        parts.extend(encoder.encode(&samples[6..]));
        assert_eq!(parts, expected);
        assert_eq!(
            Encoder::new().encode(&[1000, 5000, 20000]),
            Encoder::new().encode(&[1000, 5000, 20000, 0])
        );
    }
}
