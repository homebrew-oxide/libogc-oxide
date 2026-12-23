// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use ogc_mad::{
    BitReader, Broken, Error, Flags, Flow, Frame, GUARD_LEN, Handler, Header, Options, Pcm, Stream,
    Synth, Timer, decode,
};

struct Random(u32);

impl Random {
    fn next(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % limit
    }
}

#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    len: usize,
}

impl BitWriter {
    fn write(&mut self, value: u32, len: u32) {
        for bit in (0..len).rev() {
            if self.len % 8 == 0 {
                self.bytes.push(0);
            }
            let last = self.bytes.last_mut().unwrap();
            *last |= ((value >> bit & 1) as u8) << (7 - self.len % 8);
            self.len += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Version {
    Mpeg1 = 3,
    Mpeg2 = 2,
    Mpeg25 = 0,
}

/// Format of a test stream. The other settings change from frame to frame.
#[derive(Clone, Copy, Debug)]
struct Format {
    version: Version,
    layer: u32,
    /// Index of the sample rate in the header.
    rate: u32,
    /// Channel mode in the header. 1 is joint stereo and 3 is mono.
    mode: u32,
    /// Bits per second for frames without a bit rate in the header.
    free_bit_rate: Option<u32>,
}

impl Format {
    fn channels(self) -> u32 {
        if self.mode == 3 { 1 } else { 2 }
    }

    fn is_low_rate(self) -> bool {
        self.version != Version::Mpeg1
    }

    fn sample_rate(self) -> u32 {
        let rate = [44100, 48000, 32000][self.rate as usize];
        match self.version {
            Version::Mpeg1 => rate,
            Version::Mpeg2 => rate / 2,
            Version::Mpeg25 => rate / 4,
        }
    }

    /// Bits per second for an index in the header.
    fn bit_rate(self, index: u32) -> u32 {
        const RATES: [[u32; 14]; 5] = [
            [
                32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
            ],
            [
                32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
            ],
            [
                32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ],
            [
                32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
            ],
            [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        ];
        let row = match (self.is_low_rate(), self.layer) {
            (false, layer) => layer - 1,
            (true, 1) => 3,
            (true, _) => 4,
        };
        RATES[row as usize][index as usize - 1] * 1000
    }

    fn frame_len(self, bit_rate: u32, padding: u32) -> usize {
        let len = match self.layer {
            1 => (12 * bit_rate / self.sample_rate() + padding) * 4,
            3 if self.is_low_rate() => 72 * bit_rate / self.sample_rate() + padding,
            _ => 144 * bit_rate / self.sample_rate() + padding,
        };
        len as usize
    }

    /// Size of the quantizer number for each subband of layer II.
    fn layer_2_sizes(self, bit_rate: u32) -> Vec<u32> {
        let per_channel = bit_rate / self.channels() / 1000;
        let (four, three, two) = if self.is_low_rate() {
            (4, 7, 19)
        } else if matches!(per_channel, 32 | 48) {
            (2, if self.rate == 2 { 10 } else { 6 }, 0)
        } else if matches!(per_channel, 56 | 64 | 80) || self.rate == 1 {
            (11, 12, 4)
        } else {
            (11, 12, 7)
        };
        [vec![4; four], vec![3; three], vec![2; two]].concat()
    }
}

/// Writes frames with a valid structure and random audio data. All codes have a
/// meaning, so any data is a sound.
fn random_stream(seed: u32, format: Format, frames: u32) -> Vec<u8> {
    let mut random = Random(seed);
    let mut stream = Vec::new();
    let mut reservoir = 0;
    for _ in 0..frames {
        let (index, bit_rate, padding) = match format.free_bit_rate {
            Some(rate) => (0, rate, 0),
            None => {
                let index = 1 + random.next(14);
                (index, format.bit_rate(index), random.next(2))
            }
        };
        let is_protected = random.next(2) == 1;
        let mode_extension = random.next(4);
        let mut frame = BitWriter::default();
        frame.write(0x7ff, 11);
        frame.write(format.version as u32, 2);
        frame.write(4 - format.layer, 2);
        frame.write((!is_protected).into(), 1);
        frame.write(index, 4);
        frame.write(format.rate, 2);
        frame.write(padding, 1);
        frame.write(random.next(2), 1);
        frame.write(format.mode, 2);
        frame.write(mode_extension, 2);
        frame.write(random.next(16), 4);
        if is_protected {
            frame.write(0, 16);
        }
        let start = frame.len;
        let len = format.frame_len(bit_rate, padding);
        match format.layer {
            1 => write_layer_1(&mut frame, &mut random, format, mode_extension, len),
            2 => {
                let sizes = format.layer_2_sizes(bit_rate);
                write_layer_2(&mut frame, &mut random, format, mode_extension, len, &sizes);
            }
            _ => write_layer_3(&mut frame, &mut random, format, len, &mut reservoir),
        }
        if is_protected {
            let mut bits = BitReader::new(&frame.bytes);
            bits.skip(16);
            let crc = bits.crc(16, 0xffff);
            bits.skip(start - 16);
            let crc = bits.crc(frame.len - start, crc);
            frame.bytes[4..6].copy_from_slice(&crc.to_be_bytes());
        }
        while frame.len < len * 8 {
            frame.write(random.next(2), 1);
        }
        stream.extend(&frame.bytes[..len]);
    }
    stream
}

/// Writes which quantizers the subbands use. Everything after that can be random.
fn write_layer_1(
    frame: &mut BitWriter,
    random: &mut Random,
    format: Format,
    mode_extension: u32,
    len: usize,
) {
    let joint = if format.mode == 1 {
        4 + 4 * mode_extension
    } else {
        32
    };
    let numbers = format.channels() * joint + 32 - joint;
    let mut free = (8 * len as i32) - (frame.len as i32) - (4 * numbers as i32);
    for _ in 0..numbers {
        let number = random.next(15);
        let needed = 2 * 6 + 12 * (number as i32 + 1);
        if number == 0 || needed > free {
            frame.write(0, 4);
        } else {
            free -= needed;
            frame.write(number, 4);
        }
    }
}

/// Same for layer II, where the numbers have different sizes. Then it tells how many
/// scale factors there are.
fn write_layer_2(
    frame: &mut BitWriter,
    random: &mut Random,
    format: Format,
    mode_extension: u32,
    len: usize,
    sizes: &[u32],
) {
    let joint = if format.mode == 1 {
        4 + 4 * mode_extension
    } else {
        32
    };
    let mut free = 8 * len as i32 - frame.len as i32;
    let mut used = 0;
    let counts =
        (0..sizes.len() as u32).map(|band| if band < joint { format.channels() } else { 1 });
    let stored = sizes.iter().zip(counts);
    free -= stored
        .clone()
        .map(|(size, count)| size * count)
        .sum::<u32>() as i32;
    for (&size, count) in stored {
        for _ in 0..count {
            let number = random.next(1 << size);
            // Most bits that three samples can take.
            let group = if number + 1 == 1 << size {
                48
            } else {
                3 * (number + 2)
            };
            let sharing = format.channels() / count;
            let needed = (20 * sharing + 12 * group) as i32;
            if number == 0 || needed > free {
                frame.write(0, size);
            } else {
                free -= needed;
                used += sharing;
                frame.write(number, size);
            }
        }
    }
    for _ in 0..used {
        frame.write(random.next(4), 2);
    }
}

/// Writes the side information. `reservoir` is what earlier frames have left.
fn write_layer_3(
    frame: &mut BitWriter,
    random: &mut Random,
    format: Format,
    len: usize,
    reservoir: &mut usize,
) {
    let channels = format.channels() as usize;
    let is_low_rate = format.is_low_rate();
    let granules = if is_low_rate { 1 } else { 2 };
    let info_len = match (is_low_rate, channels) {
        (true, 1) => 9,
        (false, 2) => 32,
        _ => 17,
    };
    let space = len.saturating_sub(frame.len / 8 + info_len);
    let start = match random.next(4) {
        0 => random.next(*reservoir as u32 + 1) as usize,
        _ => *reservoir,
    };
    let mut free = 8 * (start + space);

    let block_types = [(); 2].map(|()| {
        let mut channels = [(); 2].map(|()| {
            let block_type = [0, 0, 0, 1, 2, 2, 3][random.next(7) as usize];
            (block_type, random.next(2))
        });
        if format.mode == 1 {
            channels[1] = channels[0];
        }
        channels
    });
    let (start_len, private_len) = match (is_low_rate, channels) {
        (true, 1) => (8, 1),
        (true, _) => (8, 2),
        (false, 1) => (9, 5),
        (false, _) => (9, 3),
    };
    frame.write(start as u32, start_len);
    frame.write(random.next(32), private_len);
    if !is_low_rate {
        for ch in 0..channels {
            let has_short = block_types.iter().any(|granule| granule[ch].0 == 2);
            frame.write(if has_short { 0 } else { random.next(16) }, 4);
        }
    }
    let mut parts = granules * channels;
    for granule in &block_types[..granules] {
        for &(block_type, is_mixed) in &granule[..channels] {
            let limit = (free * 3 / 2 / parts).min(free).min(4095);
            let part_len = random.next(limit as u32 + 1);
            free -= part_len as usize;
            parts -= 1;
            let has_factors = part_len > 250;
            frame.write(part_len, 12);
            frame.write(random.next((part_len / 10).min(288) + 1), 9);
            frame.write(120 + random.next(100), 8);
            let modes = if !has_factors {
                1
            } else if is_low_rate {
                512
            } else {
                16
            };
            frame.write(random.next(modes), if is_low_rate { 9 } else { 4 });
            let mut table = || match random.next(32) {
                4 | 14 => 1,
                table => table,
            };
            let tables = [table(), table(), table()];
            frame.write((block_type != 0).into(), 1);
            if block_type == 0 {
                for table in tables {
                    frame.write(table, 5);
                }
                frame.write(random.next(128), 7);
            } else {
                frame.write(block_type, 2);
                frame.write(is_mixed, 1);
                frame.write(tables[0], 5);
                frame.write(tables[1], 5);
                frame.write(random.next(512), 9);
            }
            let flags = if is_low_rate { 2 } else { 3 };
            frame.write(random.next(8), flags);
        }
    }
    let most = if is_low_rate { 255 } else { 511 };
    *reservoir = (free / 8).min(most);
}

/// Everything that decoding a stream leads to, as a checksum.
#[derive(Debug, PartialEq)]
struct Outcome {
    frames: u32,
    errors: u32,
    checksum: u64,
}

impl Outcome {
    fn add(&mut self, value: u32) {
        self.checksum = (self.checksum ^ u64::from(value)).wrapping_mul(0x100_0000_01b3);
    }

    fn of(data: &[u8], options: Options) -> Outcome {
        let mut outcome = Outcome {
            frames: 0,
            errors: 0,
            checksum: 0xcbf2_9ce4_8422_2325,
        };
        let mut stream = Stream::new(data);
        stream.set_options(options);
        let mut frame = Frame::new();
        let mut synth = Synth::new();
        loop {
            match frame.decode(&mut stream) {
                Ok(()) => {
                    outcome.frames += 1;
                    let header = frame.header();
                    outcome.add(header.bit_rate);
                    outcome.add(header.flags.bits().into());
                    outcome.add(header.private_bits.into());
                    outcome.add(header.duration.count(ogc_mad::Unit::Hz48000) as u32);
                    let (mut bits, len) = stream.ancillary();
                    outcome.add(len as u32);
                    if header.layer != ogc_mad::Layer::III {
                        let len = len.min(32) as u32;
                        outcome.add(bits.read(len).checked_shl(32 - len).unwrap_or(0));
                    }
                    let pcm = synth.render(&frame);
                    outcome.add(pcm.sample_rate());
                    for ch in 0..pcm.channels() {
                        for sample in pcm.channel(ch).unwrap() {
                            outcome.add(sample.0 as u32);
                        }
                    }
                }
                Err(error) => {
                    outcome.errors += 1;
                    outcome.add(error as u32);
                    if !error.is_recoverable() {
                        return outcome;
                    }
                }
            }
            outcome.add(stream.this_frame() as u32);
            outcome.add(stream.next_frame() as u32);
        }
    }
}

const fn format(version: Version, layer: u32, rate: u32, mode: u32) -> Format {
    Format {
        version,
        layer,
        rate,
        mode,
        free_bit_rate: None,
    }
}

const fn free_format(version: Version, layer: u32, rate: u32, mode: u32) -> Format {
    Format {
        free_bit_rate: Some(96000),
        ..format(version, layer, rate, mode)
    }
}

// The outcomes are those of upstream.
#[test]
fn matches_upstream() {
    use Version::{Mpeg1, Mpeg2, Mpeg25};
    let none = Options::empty();
    let half = Options::HALF_SAMPLE_RATE;
    let cases = [
        (format(Mpeg1, 1, 0, 1), half, 8, 2, 0xb44e_ee84_5061_7c0e),
        (format(Mpeg2, 1, 1, 1), none, 8, 2, 0xaa1f_5afa_51c1_7d94),
        (format(Mpeg25, 1, 2, 1), none, 8, 2, 0xae24_5799_342c_df38),
        (format(Mpeg1, 2, 0, 1), none, 8, 2, 0xc761_da9f_a55d_f297),
        (format(Mpeg1, 2, 1, 3), half, 8, 2, 0x385f_cdc2_2d1c_41c3),
        (format(Mpeg2, 2, 2, 1), none, 8, 2, 0x0d0c_ecef_08a8_1287),
        (format(Mpeg2, 2, 0, 3), none, 8, 2, 0x5ad8_cbf3_4194_da03),
        (format(Mpeg25, 2, 1, 1), none, 8, 2, 0x4ac6_b2e4_4304_9c80),
        (format(Mpeg25, 2, 2, 3), half, 8, 2, 0x529e_81dc_c7be_822b),
        (format(Mpeg1, 3, 0, 1), none, 7, 3, 0x7860_466c_282f_ed62),
        (format(Mpeg1, 3, 1, 0), none, 8, 2, 0xb6b0_309f_c20e_2b88),
        (format(Mpeg1, 3, 2, 3), none, 8, 2, 0xe82e_a5dc_400e_e1b4),
        (format(Mpeg2, 3, 0, 1), half, 6, 4, 0x870c_eb28_4bfe_5880),
        (format(Mpeg2, 3, 1, 0), none, 8, 2, 0xd148_202d_4c34_4173),
        (format(Mpeg2, 3, 2, 3), none, 8, 2, 0xe906_3e3a_6898_c67b),
        (format(Mpeg25, 3, 0, 1), none, 8, 2, 0xd5af_bf04_204d_4076),
        (format(Mpeg25, 3, 1, 0), half, 7, 3, 0xe6bd_e28a_4f70_3c85),
        (format(Mpeg25, 3, 2, 3), none, 8, 2, 0x18b4_9a5b_2f71_acfa),
        (
            free_format(Mpeg1, 1, 0, 1),
            none,
            8,
            2,
            0xa802_84be_c68c_15a0,
        ),
        (
            free_format(Mpeg1, 2, 1, 1),
            none,
            8,
            2,
            0x5006_aa07_5e09_3c19,
        ),
        (
            free_format(Mpeg1, 3, 2, 1),
            none,
            8,
            2,
            0x28f7_3774_beda_c5a7,
        ),
    ];
    for (at, (format, options, frames, errors, checksum)) in cases.into_iter().enumerate() {
        let mut data = random_stream(1 + at as u32, format, 8);
        data.extend([0; GUARD_LEN]);
        let expected = Outcome {
            frames,
            errors,
            checksum,
        };
        assert_eq!(Outcome::of(&data, options), expected, "{format:?}");
    }
}

/// Encodes a tone in layer I, as a constant value in one subband.
fn tone(frames: usize) -> Vec<u8> {
    let mut stream = Vec::new();
    for _ in 0..frames {
        let mut frame = BitWriter::default();
        // MPEG-1 layer I without a checksum, 128 kbit/s, 48 kHz, mono.
        frame.write(0xffff_44c0, 32);
        for band in 0..32 {
            // Four bits for each sample of subband 3.
            frame.write(if band == 3 { 3 } else { 0 }, 4);
        }
        // The factor is 1 and the samples are close to 1.
        frame.write(3, 6);
        for _ in 0..12 {
            frame.write(14, 4);
        }
        frame.bytes.resize(128, 0);
        stream.extend(frame.bytes);
    }
    stream
}

#[test]
fn plays_a_tone() {
    let mut data = tone(4);
    data.extend([0; GUARD_LEN]);
    let mut stream = Stream::new(data);
    let mut frame = Frame::new();
    let mut synth = Synth::new();
    let mut samples = Vec::new();
    while frame.decode(&mut stream).is_ok() {
        let pcm = synth.render(&frame);
        assert_eq!((pcm.sample_rate(), pcm.channels()), (48000, 1));
        assert_eq!(pcm.channel(1), None);
        samples.extend(pcm.channel(0).unwrap().iter().map(|sample| sample.to_f64()));
    }
    assert_eq!(samples.len(), 4 * 384);
    // The tone is at the upper end of the subband, which is 3 kHz.
    let steady = &samples[512..];
    for (at, sample) in steady[..512].iter().enumerate() {
        assert!((sample - steady[at + 16]).abs() < 1e-3, "{at}");
        assert!((sample + steady[at + 8]).abs() < 1e-3, "{at}");
    }
    let peak = steady
        .iter()
        .fold(0.0, |peak: f64, sample| peak.max(sample.abs()));
    assert!((peak - 14.0 / 15.0 * f64::sqrt(2.0)).abs() < 1e-3, "{peak}");
}

#[test]
fn pieces_lead_to_the_same_samples() {
    let mut random = Random(5);
    for layer in 1..=3 {
        let mut data = random_stream(layer, format(Version::Mpeg1, layer, 0, 1), 8);
        data.extend([0; GUARD_LEN]);
        let samples = |stream: &mut Stream<'_>, mut rest: &[u8], random: &mut Random| {
            let mut frame = Frame::new();
            let mut synth = Synth::new();
            let mut samples = Vec::new();
            loop {
                match frame.decode(stream) {
                    Ok(()) => {
                        let pcm = synth.render(&frame);
                        samples.extend_from_slice(pcm.channel(0).unwrap());
                        samples.extend_from_slice(pcm.channel(1).unwrap());
                    }
                    Err(error) if error.is_recoverable() => {}
                    Err(_) if rest.is_empty() => return samples,
                    Err(_) => {
                        let len = rest.len().min(random.next(900) as usize);
                        stream.push(&rest[..len]);
                        rest = &rest[len..];
                    }
                }
            }
        };
        let whole = samples(&mut Stream::new(&data[..]), &[], &mut random);
        let pieces = samples(&mut Stream::new(&data[..100]), &data[100..], &mut random);
        assert!(whole.len() > 5 * 2 * 384);
        assert!(whole == pieces, "layer {layer}");
    }
}

#[test]
fn damaged_streams_lead_to_errors() {
    let mut random = Random(77);
    let mut errors = 0;
    for seed in 0..90 {
        let format = Format {
            version: [Version::Mpeg1, Version::Mpeg2, Version::Mpeg25][seed as usize % 3],
            layer: 1 + seed / 3 % 3,
            rate: random.next(3),
            mode: random.next(4),
            // Such frames can be longer than the space for the main data.
            free_bit_rate: [None, Some(640_000)][seed as usize % 2],
        };
        let mut data = random_stream(1000 + seed, format, 4);
        for _ in 0..random.next(20) {
            let at = random.next(data.len() as u32);
            data[at as usize] = random.next(256) as u8;
        }
        data.truncate(data.len() - random.next(200) as usize);
        for options in [Options::empty(), Options::all()] {
            errors += Outcome::of(&data, options).errors;
        }
    }
    assert!(errors > 180, "{errors}");
    for len in 0..64 {
        let noise: Vec<u8> = (0..len).map(|_| 0xe0 | random.next(256) as u8).collect();
        assert_eq!(Outcome::of(&noise, Options::empty()).frames, 0);
    }
}

#[test]
fn headers_alone_tell_the_duration() {
    let mut data = random_stream(3, format(Version::Mpeg1, 3, 0, 0), 20);
    data.extend([0; GUARD_LEN]);
    let mut stream = Stream::new(&data[..]);
    let mut duration = Timer::ZERO;
    while let Ok(header) = Header::decode(&mut stream) {
        assert_eq!((header.sample_rate, header.channels()), (44100, 2));
        duration += header.duration;
    }
    assert_eq!(duration, Timer::new(0, 20 * 1152, 44100));

    let mut stream = Stream::new(&data[..]);
    stream.skip(10);
    assert_eq!(Header::decode(&mut stream), Err(Error::LostSync));
    // Without sync a frame counts only when another one follows it.
    assert!(Header::decode(&mut stream).is_ok());
}

/// Handler that keeps the loudest sample of each frame.
struct Recorder {
    data: Vec<u8>,
    peaks: Vec<f64>,
    end: Flow,
}

impl Handler for Recorder {
    fn input(&mut self, stream: &mut Stream<'_>) -> Flow {
        if self.data.is_empty() {
            return self.end;
        }
        stream.push(&std::mem::take(&mut self.data));
        Flow::Continue
    }

    fn header(&mut self, header: &Header) -> Flow {
        assert!(header.flags.contains(Flags::INCOMPLETE));
        Flow::Continue
    }

    fn output(&mut self, _: &Header, pcm: &Pcm) -> Flow {
        let samples = pcm.channel(Pcm::MONO).unwrap();
        let peak = samples.iter().map(|sample| sample.to_f64().abs());
        self.peaks.push(peak.fold(0.0, f64::max));
        Flow::Continue
    }
}

#[test]
fn handler_hears_silence_after_two_bad_frames() {
    let mut data = tone(8);
    // Frames 3 to 5 claim to have a checksum.
    for frame in 3..6 {
        data[frame * 128 + 1] = 0xfe;
    }
    data.extend([0; GUARD_LEN]);
    let mut recorder = Recorder {
        data: data.clone(),
        peaks: Vec::new(),
        end: Flow::Stop,
    };
    assert_eq!(decode(&mut recorder, Options::empty()), Ok(()));
    let is_loud = recorder.peaks.iter().map(|&peak| peak > 0.1);
    // The filter still has the end of the last tone in frame 4.
    let expected = [true, true, true, true, true, false, true, true];
    assert_eq!(is_loud.collect::<Vec<_>>(), expected);

    recorder.data = data;
    recorder.end = Flow::Break;
    assert_eq!(decode(&mut recorder, Options::empty()), Err(Broken));
}
