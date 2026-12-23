// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use bitflags::bitflags;

use crate::bits::BitReader;
use crate::stream::{Error, GUARD_LEN, Stream};
use crate::timer::Timer;

#[doc(alias = "mad_layer")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Layer {
    #[doc(alias = "MAD_LAYER_I")]
    I = 1,
    #[doc(alias = "MAD_LAYER_II")]
    II = 2,
    #[default]
    #[doc(alias = "MAD_LAYER_III")]
    III = 3,
}

/// Meaning of the channels.
#[doc(alias = "mad_mode")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Mode {
    #[default]
    #[doc(alias = "MAD_MODE_SINGLE_CHANNEL")]
    Mono = 0,
    /// Two channels that do not belong together, for example two languages.
    #[doc(alias = "MAD_MODE_DUAL_CHANNEL")]
    Dual = 1,
    /// Stereo that stores common parts of the channels once.
    #[doc(alias = "MAD_MODE_JOINT_STEREO")]
    JointStereo = 2,
    #[doc(alias = "MAD_MODE_STEREO")]
    Stereo = 3,
}

/// Filter that a player should undo. The decoder does not.
#[doc(alias = "mad_emphasis")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Emphasis {
    #[default]
    #[doc(alias = "MAD_EMPHASIS_NONE")]
    None = 0,
    /// Time constants of 50 and 15 microseconds.
    #[doc(alias = "MAD_EMPHASIS_50_15_US")]
    Us50_15 = 1,
    #[doc(alias = "MAD_EMPHASIS_RESERVED")]
    Reserved = 2,
    #[doc(alias = "MAD_EMPHASIS_CCITT_J_17")]
    CcittJ17 = 3,
}

bitflags! {
    /// Properties of a frame.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Flags: u16 {
        /// Number of private bits in the side information of layer III.
        #[doc(alias = "MAD_FLAG_NPRIVATE_III")]
        const PRIVATE_III_COUNT = 0x0007;
        /// Only the header is decoded so far.
        #[doc(alias = "MAD_FLAG_INCOMPLETE")]
        const INCOMPLETE = 0x0008;

        /// There is a checksum.
        #[doc(alias = "MAD_FLAG_PROTECTION")]
        const PROTECTION = 0x0010;
        #[doc(alias = "MAD_FLAG_COPYRIGHT")]
        const COPYRIGHT = 0x0020;
        /// Not a copy.
        #[doc(alias = "MAD_FLAG_ORIGINAL")]
        const ORIGINAL = 0x0040;
        /// The frame is one slot longer.
        #[doc(alias = "MAD_FLAG_PADDING")]
        const PADDING = 0x0080;

        /// Uses intensity stereo.
        #[doc(alias = "MAD_FLAG_I_STEREO")]
        const INTENSITY_STEREO = 0x0100;
        /// Uses middle/side stereo.
        #[doc(alias = "MAD_FLAG_MS_STEREO")]
        const MIDDLE_SIDE_STEREO = 0x0200;
        /// The header does not tell the bit rate, so it is an estimate.
        #[doc(alias = "MAD_FLAG_FREEFORMAT")]
        const FREE_FORMAT = 0x0400;

        /// Low sample rate from MPEG-2.
        #[doc(alias = "MAD_FLAG_LSF_EXT")]
        const LOW_RATE = 0x1000;
        /// More than two channels from MPEG-2. The decoder does not set this.
        #[doc(alias = "MAD_FLAG_MC_EXT")]
        const MULTICHANNEL = 0x2000;
        /// Even lower sample rate, unofficially known as MPEG-2.5.
        #[doc(alias = "MAD_FLAG_MPEG_2_5_EXT")]
        const MPEG_2_5 = 0x4000;
    }
}

/// What the start of a frame says about it.
#[doc(alias = "mad_header")]
#[doc(alias = "mad_header_init")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub layer: Layer,
    pub mode: Mode,
    /// Two bits with details about joint stereo.
    pub mode_extension: u8,
    pub emphasis: Emphasis,
    /// Bits per second.
    pub bit_rate: u32,
    pub sample_rate: u32,
    /// Checksum of what was decoded so far.
    pub crc_check: u16,
    /// Checksum from the stream.
    pub crc_target: u16,
    pub flags: Flags,
    /// Bits for the program that made the stream, see [`Header::PRIVATE_HEADER`]
    /// and [`Header::PRIVATE_III`].
    pub private_bits: u16,
    /// Playing time of the frame.
    pub duration: Timer,
}

/// Bit rates in kbit/s.
const BIT_RATES: [[u16; 15]; 5] = [
    [
        0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ],
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    // Low sample rates, first layer I and then the others.
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

const SAMPLE_RATES: [u32; 3] = [44100, 48000, 32000];

impl Header {
    /// Private bit of the header in [`private_bits`](Self::private_bits).
    #[doc(alias = "MAD_PRIVATE_HEADER")]
    pub const PRIVATE_HEADER: u16 = 0x0100;
    /// Up to five private bits of layer III.
    #[doc(alias = "MAD_PRIVATE_III")]
    pub const PRIVATE_III: u16 = 0x001f;

    /// Number of channels, 1 or 2.
    #[doc(alias = "MAD_NCHANNELS")]
    pub const fn channels(&self) -> usize {
        match self.mode {
            Mode::Mono => 1,
            _ => 2,
        }
    }

    /// Number of samples in each of the 32 subbands of a channel.
    #[doc(alias = "MAD_NSBSAMPLES")]
    pub const fn subband_samples(&self) -> usize {
        match self.layer {
            Layer::I => 12,
            Layer::III if self.is_low_rate() => 18,
            _ => 36,
        }
    }

    pub(crate) const fn is_low_rate(&self) -> bool {
        self.flags.contains(Flags::LOW_RATE)
    }

    /// Divisor for the frame length in layers II and III.
    fn slots(&self) -> u64 {
        if self.layer == Layer::III && self.is_low_rate() {
            72
        } else {
            144
        }
    }

    fn padding(&self) -> u64 {
        self.flags.contains(Flags::PADDING).into()
    }

    /// Finds the next frame and reads only its header. That is enough to skip
    /// frames or to add up their duration.
    #[doc(alias = "mad_header_decode")]
    pub fn decode(stream: &mut Stream<'_>) -> Result<Header, Error> {
        let result = Header::find(stream);
        if result.is_err() {
            stream.is_synced = false;
        }
        result
    }

    fn find(stream: &mut Stream<'_>) -> Result<Header, Error> {
        let end = stream.data.len();
        let mut at = stream.next_frame;
        if stream.skip > 0 {
            if !stream.is_synced {
                at = stream.this_frame;
            }
            if end - at < stream.skip {
                stream.skip -= end - at;
                stream.next_frame = end;
                return Err(Error::BufferTooSmall);
            }
            at += stream.skip;
            stream.skip = 0;
            stream.is_synced = true;
        }
        loop {
            if stream.is_synced {
                if end - at < GUARD_LEN {
                    stream.next_frame = at;
                    return Err(Error::BufferTooSmall);
                }
                if !stream.has_sync(at) {
                    stream.this_frame = at;
                    stream.next_frame = at + 1;
                    return Err(Error::LostSync);
                }
            } else if let Some(found) = stream.find_sync(at) {
                at = found;
            } else {
                stream.next_frame = stream.next_frame.max(end.saturating_sub(GUARD_LEN));
                return Err(Error::BufferTooSmall);
            }
            stream.this_frame = at;
            // The sync word can be a coincidence.
            stream.next_frame = at + 1;

            let mut bits = BitReader::at(&stream.data, at * 8);
            let mut header = Header::read(&mut bits)?;
            let start = bits.position();
            if header.bit_rate == 0 {
                if stream.free_bit_rate == 0 || !stream.is_synced {
                    stream.free_bit_rate = header.find_bit_rate(stream, start.div_ceil(8))?;
                }
                header.bit_rate = stream.free_bit_rate;
                header.flags |= Flags::FREE_FORMAT;
            }
            stream.position = start;

            let len = header.frame_len();
            if len + GUARD_LEN as u64 > (end - at) as u64 {
                stream.next_frame = at;
                return Err(Error::BufferTooSmall);
            }
            stream.next_frame = at + len as usize;
            if stream.is_synced || stream.has_sync(stream.next_frame) {
                stream.is_synced = true;
                header.flags |= Flags::INCOMPLETE;
                return Ok(header);
            }
            at += 1;
            stream.next_frame = at;
        }
    }

    fn read(bits: &mut BitReader<'_>) -> Result<Header, Error> {
        let mut header = Header::default();
        bits.skip(11);
        header.flags.set(Flags::MPEG_2_5, !bits.read_flag());
        header.flags.set(Flags::LOW_RATE, !bits.read_flag());
        if header.flags & (Flags::MPEG_2_5 | Flags::LOW_RATE) == Flags::MPEG_2_5 {
            return Err(Error::LostSync);
        }
        header.layer = match bits.read(2) {
            3 => Layer::I,
            2 => Layer::II,
            1 => Layer::III,
            _ => return Err(Error::BadLayer),
        };
        if !bits.read_flag() {
            header.flags |= Flags::PROTECTION;
            header.crc_check = bits.crc(16, 0xffff);
        }
        let rates = match header.layer {
            Layer::I if header.is_low_rate() => 3,
            _ if header.is_low_rate() => 4,
            layer => layer as usize - 1,
        };
        let rate = BIT_RATES[rates].get(bits.read(4) as usize);
        header.bit_rate = u32::from(*rate.ok_or(Error::BadBitRate)?) * 1000;
        let rate = SAMPLE_RATES.get(bits.read(2) as usize);
        header.sample_rate = *rate.ok_or(Error::BadSampleRate)?;
        if header.is_low_rate() {
            header.sample_rate /= 2;
        }
        if header.flags.contains(Flags::MPEG_2_5) {
            header.sample_rate /= 2;
        }
        header.flags.set(Flags::PADDING, bits.read_flag());
        if bits.read_flag() {
            header.private_bits = Header::PRIVATE_HEADER;
        }
        header.mode = match bits.read(2) {
            0 => Mode::Stereo,
            1 => Mode::JointStereo,
            2 => Mode::Dual,
            _ => Mode::Mono,
        };
        header.mode_extension = bits.read(2) as u8;
        header.flags.set(Flags::COPYRIGHT, bits.read_flag());
        header.flags.set(Flags::ORIGINAL, bits.read_flag());
        header.emphasis = match bits.read(2) {
            0 => Emphasis::None,
            1 => Emphasis::Us50_15,
            2 => Emphasis::Reserved,
            _ => Emphasis::CcittJ17,
        };
        if header.flags.contains(Flags::PROTECTION) {
            header.crc_target = bits.read(16) as u16;
        }
        let samples = 32 * header.subband_samples() as u32;
        header.duration = Timer::new(0, samples, header.sample_rate);
        Ok(header)
    }

    /// Finds the bit rate of a frame that does not tell it from the distance to the
    /// next frame. The search starts at byte `at`.
    fn find_bit_rate(&self, stream: &Stream<'_>, mut at: usize) -> Result<u32, Error> {
        while let Some(found) = stream.find_sync(at) {
            let mut bits = BitReader::at(&stream.data, found * 8);
            let is_next = Header::read(&mut bits)
                .is_ok_and(|next| next.layer == self.layer && next.sample_rate == self.sample_rate);
            if is_next {
                let len = (found - stream.this_frame) as u64;
                let sample_rate = u64::from(self.sample_rate);
                let rate = if self.layer == Layer::I {
                    sample_rate * (len + 4 - 4 * self.padding()) / 48 / 1000
                } else {
                    sample_rate * (len + 1 - self.padding()) / self.slots() / 1000
                };
                if rate >= 8 {
                    if self.layer == Layer::III && rate > 640 {
                        break;
                    }
                    return u32::try_from(rate * 1000).map_err(|_| Error::LostSync);
                }
            }
            at = found + 1;
        }
        Err(Error::LostSync)
    }

    fn frame_len(&self) -> u64 {
        let bit_rate = u64::from(self.bit_rate);
        let sample_rate = u64::from(self.sample_rate);
        if self.layer == Layer::I {
            (12 * bit_rate / sample_rate + self.padding()) * 4
        } else {
            self.slots() * bit_rate / sample_rate + self.padding()
        }
    }
}
