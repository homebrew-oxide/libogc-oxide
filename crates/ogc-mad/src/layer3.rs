// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

//! Layer III, better known as MP3.

use core::ops::Range;

use crate::bits::BitReader;
use crate::fixed::Fixed;
use crate::frame::{Overlap, Subbands};
use crate::header::{Flags, Header, Mode};
use crate::huffman::{self, Table};
use crate::imdct;
use crate::stream::{Error, MAIN_DATA_LEN, Options, Source, Stream};

/// Frequency lines of a granule.
const LINES: usize = 576;
/// Largest number of scale factor bands, which is reached with short blocks.
const BANDS: usize = 39;

/// Bits of the mode extension.
const INTENSITY: u8 = 1;
const MIDDLE_SIDE: u8 = 2;

/// What the side information says about one channel of a granule, and the scale
/// factors that follow in the main data.
#[derive(Clone, Copy)]
struct Channel {
    /// Bits of the scale factors and the frequency lines.
    len: usize,
    big_values: usize,
    global_gain: i32,
    scale_factor_mode: u32,
    has_preemphasis: bool,
    has_coarse_factors: bool,
    second_quad_table: bool,
    /// 0 is a normal block, 1 starts and 3 ends a row of short blocks, which are 2.
    block_type: u8,
    /// The two lowest subbands are long blocks.
    is_mixed: bool,
    tables: [u8; 3],
    subblock_gains: [i32; 3],
    /// Number of bands that use the first and the second table.
    regions: [usize; 2],
    factors: [u8; BANDS],
}

impl Channel {
    const EMPTY: Channel = Channel {
        len: 0,
        big_values: 0,
        global_gain: 0,
        scale_factor_mode: 0,
        has_preemphasis: false,
        has_coarse_factors: false,
        second_quad_table: false,
        block_type: 0,
        is_mixed: false,
        tables: [0; 3],
        subblock_gains: [0; 3],
        regions: [0; 2],
        factors: [0; BANDS],
    };

    const fn is_short(&self) -> bool {
        self.block_type == 2
    }

    fn read(
        bits: &mut BitReader<'_>,
        is_low_rate: bool,
        shares_factors: bool,
    ) -> Result<Channel, Error> {
        let mut channel = Channel {
            len: bits.read(12) as usize,
            big_values: bits.read(9) as usize,
            global_gain: bits.read(8) as i32,
            scale_factor_mode: bits.read(if is_low_rate { 9 } else { 4 }),
            ..Channel::EMPTY
        };
        if channel.big_values > LINES / 2 {
            return Err(Error::BadBigValues);
        }
        if bits.read_flag() {
            channel.block_type = bits.read(2) as u8;
            if channel.block_type == 0 {
                return Err(Error::BadBlockType);
            }
            if channel.is_short() && shares_factors {
                return Err(Error::BadScaleFactorSelection);
            }
            channel.is_mixed = bits.read_flag();
            channel.regions[0] = if channel.is_short() && !channel.is_mixed {
                9
            } else {
                8
            };
            // The third table is not in use.
            channel.regions[1] = BANDS;
            for table in &mut channel.tables[..2] {
                *table = bits.read(5) as u8;
            }
            channel.subblock_gains = [(); 3].map(|()| bits.read(3) as i32);
        } else {
            channel.tables = [(); 3].map(|()| bits.read(5) as u8);
            channel.regions = [bits.read(4) as usize + 1, bits.read(3) as usize + 1];
        }
        channel.has_preemphasis = !is_low_rate && bits.read_flag();
        channel.has_coarse_factors = bits.read_flag();
        channel.second_quad_table = bits.read_flag();
        Ok(channel)
    }
}

struct SideInfo {
    /// Bytes of this frame that are in earlier frames.
    main_data_start: usize,
    private_bits: u16,
    /// For each channel, which scale factors the second granule shares with the
    /// first.
    shared_factors: [u32; 2],
    granules: [[Channel; 2]; 2],
}

impl SideInfo {
    const EMPTY: SideInfo = SideInfo {
        main_data_start: 0,
        private_bits: 0,
        shared_factors: [0; 2],
        granules: [[Channel::EMPTY; 2]; 2],
    };

    /// Length in bytes.
    fn len(header: &Header) -> usize {
        match (header.is_low_rate(), header.channels()) {
            (true, 1) => 9,
            (false, 2) => 32,
            _ => 17,
        }
    }

    /// Everything before an error is valid.
    fn read(&mut self, bits: &mut BitReader<'_>, header: &Header) -> Result<(), Error> {
        let is_low_rate = header.is_low_rate();
        let channels = header.channels();
        self.main_data_start = bits.read(if is_low_rate { 8 } else { 9 }) as usize;
        self.private_bits = bits.read(private_len(header)) as u16;
        if !is_low_rate {
            for shared in &mut self.shared_factors[..channels] {
                *shared = bits.read(4);
            }
        }
        for granule in &mut self.granules[..granules(header)] {
            for (channel, shared) in granule[..channels].iter_mut().zip(self.shared_factors) {
                *channel = Channel::read(bits, is_low_rate, shared != 0)?;
            }
        }
        Ok(())
    }
}

fn granules(header: &Header) -> usize {
    if header.is_low_rate() { 1 } else { 2 }
}

fn private_len(header: &Header) -> u32 {
    match (header.is_low_rate(), header.channels()) {
        (true, 1) => 1,
        (true, _) => 2,
        (false, 1) => 5,
        (false, _) => 3,
    }
}

/// Number of lines in each scale factor band. Unused entries are zero.
struct BandWidths {
    long: [u8; BANDS],
    short: [u8; BANDS],
    mixed: [u8; BANDS],
}

impl BandWidths {
    /// `short` has the widths for one window, and the three windows alternate.
    const fn new(long: [u8; 22], short: [u8; 13]) -> BandWidths {
        let mut widths = BandWidths {
            long: [0; BANDS],
            short: [0; BANDS],
            mixed: [0; BANDS],
        };
        let mut lines = 0;
        let mut mixed = 0;
        let mut i = 0;
        while i < long.len() {
            widths.long[i] = long[i];
            if lines < 36 {
                widths.mixed[i] = long[i];
                mixed = i + 1;
            }
            lines += long[i] as usize;
            i += 1;
        }
        // The long part of mixed blocks replaces the first 12 lines of each window.
        let mut replaced = 12;
        i = 0;
        while i < BANDS {
            let width = short[i / 3];
            widths.short[i] = width;
            if width > replaced {
                widths.mixed[mixed] = width - replaced;
                mixed += 1;
            }
            if i % 3 == 2 {
                replaced = replaced.saturating_sub(width);
            }
            i += 1;
        }
        widths
    }

    fn of(header: &Header, channel: &Channel) -> &'static [u8; BANDS] {
        let widths = match header.sample_rate {
            48000 => &WIDTHS_48000,
            44100 => &WIDTHS_44100,
            32000 => &WIDTHS_32000,
            24000 => &WIDTHS_24000,
            22050 => &WIDTHS_22050,
            8000 => &WIDTHS_8000,
            _ => &WIDTHS_16000,
        };
        match (channel.is_short(), channel.is_mixed) {
            (false, _) => &widths.long,
            (true, false) => &widths.short,
            (true, true) => &widths.mixed,
        }
    }
}

static WIDTHS_48000: BandWidths = BandWidths::new(
    [
        4, 4, 4, 4, 4, 4, 6, 6, 6, 8, 10, 12, 16, 18, 22, 28, 34, 40, 46, 54, 54, 192,
    ],
    [4, 4, 4, 4, 6, 6, 10, 12, 14, 16, 20, 26, 66],
);
static WIDTHS_44100: BandWidths = BandWidths::new(
    [
        4, 4, 4, 4, 4, 4, 6, 6, 8, 8, 10, 12, 16, 20, 24, 28, 34, 42, 50, 54, 76, 158,
    ],
    [4, 4, 4, 4, 6, 8, 10, 12, 14, 18, 22, 30, 56],
);
static WIDTHS_32000: BandWidths = BandWidths::new(
    [
        4, 4, 4, 4, 4, 4, 6, 6, 8, 10, 12, 16, 20, 24, 30, 38, 46, 56, 68, 84, 102, 26,
    ],
    [4, 4, 4, 4, 6, 8, 12, 16, 20, 26, 34, 42, 12],
);
static WIDTHS_24000: BandWidths = BandWidths::new(
    [
        6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 18, 22, 26, 32, 38, 46, 54, 62, 70, 76, 36,
    ],
    [4, 4, 4, 6, 8, 10, 12, 14, 18, 24, 32, 44, 12],
);
static WIDTHS_22050: BandWidths = BandWidths::new(
    [
        6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 38, 46, 52, 60, 68, 58, 54,
    ],
    [4, 4, 4, 6, 6, 8, 10, 14, 18, 26, 32, 42, 18],
);
/// Also for 12000 and 11025 Hz.
static WIDTHS_16000: BandWidths = BandWidths::new(
    [
        6, 6, 6, 6, 6, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 38, 46, 52, 60, 68, 58, 54,
    ],
    [4, 4, 4, 6, 8, 10, 12, 14, 18, 24, 30, 40, 18],
);
static WIDTHS_8000: BandWidths = BandWidths::new(
    [
        12, 12, 12, 12, 12, 12, 16, 20, 24, 28, 32, 40, 48, 56, 64, 76, 90, 2, 2, 2, 2, 2,
    ],
    [8, 8, 8, 12, 16, 20, 24, 28, 36, 2, 2, 2, 26],
);

/// Number of bands before the short blocks of a granule.
fn long_bands(channel: &Channel, widths: &[u8; BANDS]) -> usize {
    match (channel.is_short(), channel.is_mixed) {
        (false, _) => BANDS,
        (true, false) => 0,
        (true, true) => band_lines(widths)
            .take_while(|lines| lines.start < 36)
            .count(),
    }
}

/// Lines of each band.
fn band_lines(widths: &[u8; BANDS]) -> impl Iterator<Item = Range<usize>> {
    let mut end = 0;
    widths.iter().map_while(move |&width| {
        let start = end;
        end += usize::from(width);
        (start < LINES).then_some(start..end)
    })
}

/// Reads the scale factors of MPEG-1.
fn read_factors(bits: &mut BitReader<'_>, channel: &mut Channel, first: &Channel, shared: u32) {
    const LENS: [[u32; 2]; 16] = [
        [0, 0],
        [0, 1],
        [0, 2],
        [0, 3],
        [3, 0],
        [1, 1],
        [1, 2],
        [1, 3],
        [2, 1],
        [2, 2],
        [2, 3],
        [3, 1],
        [3, 2],
        [3, 3],
        [4, 2],
        [4, 3],
    ];
    let [low, high] = LENS[channel.scale_factor_mode as usize];
    let is_mixed = channel.is_mixed;
    let factors = &mut channel.factors;
    if channel.block_type == 2 {
        let split = if is_mixed { 17 } else { 18 };
        for (i, factor) in factors[..split + 18].iter_mut().enumerate() {
            *factor = bits.read(if i < split { low } else { high }) as u8;
        }
        return;
    }
    let parts = [
        (0..6, low, 8),
        (6..11, low, 4),
        (11..16, high, 2),
        (16..21, high, 1),
    ];
    for (bands, len, flag) in parts {
        if shared & flag != 0 {
            factors[bands.clone()].copy_from_slice(&first.factors[bands]);
        } else {
            factors[bands].fill_with(|| bits.read(len) as u8);
        }
    }
}

/// Reads the scale factors for low sample rates. With intensity stereo the second
/// channel has positions instead, and `illegal` receives which of them are none.
fn read_factors_low_rate(
    bits: &mut BitReader<'_>,
    channel: &mut Channel,
    illegal: Option<&mut [bool; BANDS]>,
) {
    // Number of bands with each length, for long, short and mixed blocks.
    const COUNTS: [[[u8; 4]; 3]; 6] = [
        [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
        [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
        [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
        [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
        [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
        [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
    ];
    let mode = channel.scale_factor_mode;
    let (counts, lens) = if illegal.is_none() {
        match mode {
            0..400 => (0, [mode / 80, mode / 16 % 5, mode / 4 % 4, mode % 4]),
            400..500 => {
                let mode = mode - 400;
                (1, [mode / 20, mode / 4 % 5, mode % 4, 0])
            }
            _ => {
                let mode = mode - 500;
                channel.has_preemphasis = true;
                (2, [mode / 3, mode % 3, 0, 0])
            }
        }
    } else {
        match mode / 2 {
            mode @ 0..180 => (3, [mode / 36, mode % 36 / 6, mode % 6, 0]),
            mode @ 180..244 => {
                let mode = mode - 180;
                (4, [mode / 16, mode / 4 % 4, mode % 4, 0])
            }
            mode => {
                let mode = mode - 244;
                (5, [mode / 3, mode % 3, 0, 0])
            }
        }
    };
    let blocks = match (channel.is_short(), channel.is_mixed) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    };
    let lens = COUNTS[counts][blocks]
        .into_iter()
        .zip(lens)
        .flat_map(|(count, len)| core::iter::repeat_n(len, count.into()));
    match illegal {
        None => {
            for (factor, len) in channel.factors.iter_mut().zip(lens) {
                *factor = bits.read(len) as u8;
            }
        }
        Some(illegal) => {
            let bands = channel.factors.iter_mut().zip(illegal);
            for ((factor, illegal), len) in bands.zip(lens) {
                let position = bits.read(len);
                *factor = position as u8;
                *illegal = position == (1 << len) - 1;
            }
        }
    }
}

/// Exponents of the bands in steps of a quarter.
fn exponents(channel: &Channel, widths: &[u8; BANDS]) -> [i32; BANDS] {
    const PREEMPHASIS: [u8; 22] = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0,
    ];
    let shift = if channel.has_coarse_factors { 2 } else { 1 };
    let long_bands = long_bands(channel, widths);
    core::array::from_fn(|band| {
        let mut factor = i32::from(channel.factors[band]);
        let mut gain = channel.global_gain - 210;
        if band >= long_bands {
            gain -= 8 * channel.subblock_gains[(band - long_bands) % 3];
        } else if channel.has_preemphasis {
            factor += i32::from(PREEMPHASIS.get(band).copied().unwrap_or(0));
        }
        gain - (factor << shift)
    })
}

/// `x^(4/3)` for all values that a line can have. The upper 5 bits are an exponent
/// and the others a mantissa with 28 bits after the point.
static POWERS: [u32; 8207] = {
    let mut powers = [0; 8207];
    let mut exponent = 2;
    let mut x = 1;
    while x < powers.len() {
        let cube = (x as u128).pow(4) << (3 * (30 - exponent));
        // Four times the mantissa. Newton's method starts above it.
        let mut root = 1 << 30;
        loop {
            let next = (2 * root + cube / (root * root)) / 3;
            if next >= root {
                break;
            }
            root = next;
        }
        if root >> 29 != 0 {
            exponent += 1;
            continue;
        }
        powers[x] = (exponent as u32) << 27 | ((root + 1) / 4) as u32;
        x += 1;
    }
    powers
};

/// `2^(i / 4)` for `i` from -3 to 3.
const ROOTS: [Fixed; 7] = [
    Fixed(0x0983_7f05),
    Fixed(0x0b50_4f33),
    Fixed(0x0d74_4fcd),
    Fixed(0x1000_0000),
    Fixed(0x1306_fe0a),
    Fixed(0x16a0_9e66),
    Fixed(0x1ae8_9f99),
];

/// Turns values of a band into lines. Results for small values are kept.
struct Requantizer {
    exponent: i32,
    is_known: u16,
    known: [Fixed; 16],
}

impl Requantizer {
    fn new(exponent: i32) -> Requantizer {
        Requantizer {
            exponent,
            is_known: 0,
            known: [Fixed::ZERO; 16],
        }
    }

    fn set_exponent(&mut self, exponent: i32) {
        if self.exponent != exponent {
            self.exponent = exponent;
            self.is_known = 0;
        }
    }

    /// Value below 16.
    fn small(&mut self, value: u32) -> Fixed {
        let at = value as usize;
        if self.is_known & 1 << value == 0 {
            self.is_known |= 1 << value;
            self.known[at] = self.any(value);
        }
        self.known[at]
    }

    fn any(&self, value: u32) -> Fixed {
        let power = POWERS[value as usize];
        let mantissa = (power & 0x07ff_ffff) as i32;
        let line = match self.exponent / 4 + (power >> 27) as i32 {
            ..=-32 => 0,
            exponent @ -31..0 => (mantissa + (1 << (-exponent - 1))) >> -exponent,
            exponent @ 0..5 => mantissa << exponent,
            _ => i32::MAX,
        };
        match self.exponent % 4 {
            0 => Fixed(line),
            rest => Fixed(line) * ROOTS[(3 + rest) as usize],
        }
    }
}

fn signed(bits: &mut BitReader<'_>, line: Fixed) -> Fixed {
    if bits.read_flag() { -line } else { line }
}

/// Decodes the frequency lines of a channel that end after `len` bits.
fn read_lines(
    mut bits: BitReader<'_>,
    len: usize,
    channel: &Channel,
    widths: &[u8; BANDS],
) -> Result<[Fixed; LINES], Error> {
    let end = bits.position() + len;
    let exponents = exponents(channel, widths);
    let table = |region: usize| {
        let table = huffman::PAIRS[usize::from(channel.tables[region])].as_ref();
        table.ok_or(Error::BadHuffmanTable)
    };

    let mut lines = [Fixed::ZERO; LINES];
    let mut band = 0;
    let mut band_end = usize::from(widths[0]);
    let mut requantizer = Requantizer::new(exponents[0]);
    let mut region = 0;
    let mut region_end = channel.regions[0];
    let mut pairs: &Table = table(0)?;
    let mut at = 0;
    while at < 2 * channel.big_values && bits.position() < end {
        if at == band_end {
            band += 1;
            band_end += usize::from(widths[band]);
            requantizer.set_exponent(exponents[band]);
            if region < 2 && band == region_end {
                region_end += channel.regions[1];
                region += 1;
                pairs = table(region)?;
            }
        }
        let pair = pairs.read(&mut bits);
        for value in [pair >> 4, pair & 15] {
            if value == 15 && pairs.extra_bits > 0 {
                let value = value + bits.read(pairs.extra_bits);
                lines[at] = signed(&mut bits, requantizer.any(value));
            } else if value > 0 {
                lines[at] = signed(&mut bits, requantizer.small(value));
            }
            at += 1;
        }
    }
    if bits.position() > end {
        return Err(Error::BadHuffmanData);
    }

    // The rest are values from -1 to 1 in groups of four.
    let quads = &huffman::QUADS[usize::from(channel.second_quad_table)];
    while at <= LINES - 4 && bits.position() < end {
        let quad = quads.read(&mut bits);
        for i in 0..4 {
            if at == band_end {
                band += 1;
                band_end += usize::from(widths[band]);
                requantizer.set_exponent(exponents[band]);
            }
            if quad & 8 >> i != 0 {
                lines[at] = signed(&mut bits, requantizer.small(1));
            }
            at += 1;
        }
    }
    if bits.position() > end {
        // Some encoders fill up the frame with bits that are not a whole group.
        lines[at - 4..at].fill(Fixed::ZERO);
    }
    Ok(lines)
}

/// `2^(-steps / 4)`
fn low_rate_scale(steps: usize) -> Fixed {
    // The first four values with 60 bits after the point.
    const BASES: [u64; 4] = [
        1 << 60,
        0x0d74_4fcc_ad69_d6af,
        0x0b50_4f33_3f9d_e648,
        0x0983_7f05_18db_8a96,
    ];
    let shift = 60 - Fixed::FRACTION_BITS as usize + steps / 4;
    Fixed(((BASES[steps % 4] + (1 << (shift - 1))) >> shift) as i32)
}

/// Turns joint stereo into left and right.
fn separate(
    lines: &mut [[Fixed; LINES]; 2],
    granule: &[Channel; 2],
    illegal: &[bool; BANDS],
    header: &mut Header,
    widths: &[u8; BANDS],
) -> Result<(), Error> {
    // `tan(i * PI / 12) / (1 + tan(i * PI / 12))`
    const POSITIONS: [Fixed; 7] = [
        Fixed(0x0000_0000),
        Fixed(0x0361_962f),
        Fixed(0x05db_3d74),
        Fixed(0x0800_0000),
        Fixed(0x0a24_c28c),
        Fixed(0x0c9e_69d1),
        Fixed(0x1000_0000),
    ];
    let [left, right] = granule;
    if (left.block_type, left.is_mixed) != (right.block_type, right.is_mixed) {
        return Err(Error::BadStereo);
    }
    let mode = header.mode_extension;
    if mode & INTENSITY != 0 {
        header.flags |= Flags::INTENSITY_STEREO;
    }
    if mode & MIDDLE_SIDE != 0 {
        header.flags |= Flags::MIDDLE_SIDE_STEREO;
    }

    // Intensity stereo starts after the last line of the right channel, for each
    // window of its own.
    let long_bands = long_bands(right, widths);
    let mut long_end = 0;
    let mut short_ends = [0; 3];
    for (band, range) in band_lines(widths).enumerate() {
        if lines[1][range].iter().all(|&line| line == Fixed::ZERO) {
            continue;
        }
        if band < long_bands {
            long_end = band + 1;
        } else {
            long_end = long_bands;
            short_ends[(band - long_bands) % 3] = band + 1;
        }
    }

    let [left_lines, right_lines] = lines;
    for (band, range) in band_lines(widths).enumerate() {
        let end = if band < long_bands {
            long_end
        } else {
            short_ends[(band - long_bands) % 3]
        };
        let lines = left_lines[range.clone()]
            .iter_mut()
            .zip(&mut right_lines[range]);
        let position = usize::from(right.factors[band]);
        let is_illegal = if header.is_low_rate() {
            illegal[band]
        } else {
            position >= POSITIONS.len()
        };
        if mode & INTENSITY != 0 && band >= end && !is_illegal {
            if !header.is_low_rate() {
                for (left, right) in lines {
                    *right = *left * POSITIONS[6 - position];
                    *left = *left * POSITIONS[position];
                }
                continue;
            }
            let steps = position.div_ceil(2) << (right.scale_factor_mode & 1);
            let scale = low_rate_scale(steps);
            for (left, right) in lines {
                let (full, scaled) = (*left, *left * scale);
                (*left, *right) = if position % 2 == 1 {
                    (scaled, full)
                } else {
                    (full, scaled)
                };
            }
        } else if mode & MIDDLE_SIDE != 0 {
            for (left, right) in lines {
                let (middle, side) = (*left, *right);
                *left = (middle + side) * ROOTS[1];
                *right = (middle - side) * ROOTS[1];
            }
        }
    }
    Ok(())
}

/// Sorts the lines of short blocks by frequency. They come band by band, with the
/// three windows of a band one after the other.
fn reorder(lines: &mut [Fixed; LINES], channel: &Channel, widths: &[u8; BANDS]) {
    let long_bands = long_bands(channel, widths);
    let start = if channel.is_mixed { 36 } else { 0 };
    let source = *lines;
    let mut counts = [0; 3];
    for (band, range) in band_lines(widths).enumerate().skip(long_bands) {
        let window = (band - long_bands) % 3;
        for &line in &source[range] {
            let count = counts[window];
            // Each subband has six lines of the first window, then of the second.
            lines[start + count / 6 * 18 + window * 6 + count % 6] = line;
            counts[window] += 1;
        }
    }
}

/// Removes what the filters of neighboring subbands have in common.
fn reduce_alias(lines: &mut [Fixed]) {
    // `(1 / sqrt(1 + c^2), c / sqrt(1 + c^2))`
    const FACTORS: [(Fixed, Fixed); 8] = [
        (Fixed(0x0db8_4a81), Fixed(-0x083b_5fe7)),
        (Fixed(0x0e1b_9d7f), Fixed(-0x078c_36d2)),
        (Fixed(0x0f31_adcf), Fixed(-0x0503_9814)),
        (Fixed(0x0fbb_a815), Fixed(-0x02e9_1dd1)),
        (Fixed(0x0fed_a417), Fixed(-0x0183_603a)),
        (Fixed(0x0ffc_8fc8), Fixed(-0x00a7_cb87)),
        (Fixed(0x0fff_964c), Fixed(-0x003a_2847)),
        (Fixed(0x0fff_f8d3), Fixed(-0x000f_27b4)),
    ];
    for border in (18..lines.len()).step_by(18) {
        for (i, (cs, ca)) in FACTORS.into_iter().enumerate() {
            let below = lines[border - 1 - i];
            let above = lines[border + i];
            lines[border - 1 - i] = below * cs + -above * ca;
            lines[border + i] = above * cs + below * ca;
        }
    }
}

/// Turns the lines of a granule into 18 values of each subband.
fn synthesize(
    lines: &[Fixed; LINES],
    channel: &Channel,
    overlap: &mut Overlap,
    times: &mut [[Fixed; 32]],
) {
    let used = lines.iter().rposition(|&line| line != Fixed::ZERO);
    // The two lowest subbands always count as used.
    let used = used.map_or(0, |last| last / 18).max(1);
    let bands = lines.as_chunks::<18>().0.iter().zip(overlap);
    for (band, (lines, overlap)) in bands.enumerate() {
        let block_type = match channel.block_type {
            _ if channel.is_mixed && band < 2 => 0,
            block_type => block_type,
        };
        let output = if band > used {
            [Fixed::ZERO; 36]
        } else if block_type == 2 {
            imdct::short(lines)
        } else {
            imdct::long(lines, block_type)
        };
        for (time, (values, overlap)) in times.iter_mut().zip(overlap).enumerate() {
            let value = output[time] + *overlap;
            values[band] = if time & band & 1 != 0 { -value } else { value };
            *overlap = output[18 + time];
        }
    }
}

fn decode_granules(
    bits: &mut BitReader<'_>,
    info: &mut SideInfo,
    header: &mut Header,
    subbands: &mut [Subbands; 2],
    overlap: &mut [Overlap; 2],
) -> Result<(), Error> {
    let channels = header.channels();
    let mut illegal = [false; BANDS];
    for at in 0..granules(header) {
        let mut lines = [[Fixed::ZERO; LINES]; 2];
        for ch in 0..channels {
            let first = info.granules[0][ch];
            let channel = &mut info.granules[at][ch];
            let start = bits.position();
            if header.is_low_rate() {
                let has_positions = ch == 1 && header.mode_extension & INTENSITY != 0;
                read_factors_low_rate(bits, channel, has_positions.then_some(&mut illegal));
            } else {
                let shared = if at == 0 { 0 } else { info.shared_factors[ch] };
                read_factors(bits, channel, &first, shared);
            }
            let len = channel.len.checked_sub(bits.position() - start);
            let len = len.ok_or(Error::BadPart3Len)?;
            let widths = BandWidths::of(header, channel);
            lines[ch] = read_lines(*bits, len, channel, widths)?;
            bits.skip(len);
        }
        let granule = &info.granules[at];
        if header.mode == Mode::JointStereo && header.mode_extension != 0 {
            let widths = BandWidths::of(header, &granule[0]);
            separate(&mut lines, granule, &illegal, header, widths)?;
        }
        for ch in 0..channels {
            let channel = &granule[ch];
            let lines = &mut lines[ch];
            if channel.is_short() {
                reorder(lines, channel, BandWidths::of(header, channel));
                // The standard does not ask for this, but encoders expect it.
                if channel.is_mixed {
                    reduce_alias(&mut lines[..36]);
                }
            } else {
                reduce_alias(lines);
            }
            let times = &mut subbands[ch][18 * at..][..18];
            synthesize(lines, channel, &mut overlap[ch], times);
        }
    }
    Ok(())
}

/// Number of bytes that the frame after this one takes from earlier frames.
fn next_main_data_start(stream: &Stream<'_>) -> usize {
    let mut bits = BitReader::at(&stream.data, stream.next_frame * 8);
    let header = bits.read(32);
    if header & 0xffe6_0000 != 0xffe2_0000 {
        return 0;
    }
    if header & 0x0001_0000 == 0 {
        bits.skip(16);
    }
    bits.read(if header & 0x0008_0000 != 0 { 9 } else { 8 }) as usize
}

/// Decodes a frame. Its main data can start in earlier frames, and the end of the
/// frame can belong to later ones.
pub fn decode(
    stream: &mut Stream<'_>,
    header: &mut Header,
    subbands: &mut [Subbands; 2],
    overlap: &mut [Overlap; 2],
) -> Result<(), Error> {
    let mut bits = BitReader::at(&stream.data, stream.position);
    let info_len = SideInfo::len(header);
    let info_end = bits.next_byte() + info_len;
    let Some(space) = stream.next_frame.checked_sub(info_end) else {
        stream.main_data_len = 0;
        return Err(Error::BadFrameLen);
    };

    let mut result = Ok(());
    if header.flags.contains(Flags::PROTECTION) {
        header.crc_check = bits.crc(info_len * 8, header.crc_check);
        let is_ignored = stream.options.contains(Options::IGNORE_CRC);
        if header.crc_check != header.crc_target && !is_ignored {
            result = Err(Error::BadCrc);
        }
    }
    let mut info = SideInfo::EMPTY;
    result = result.and(info.read(&mut bits, header));
    header.flags |= Flags::from_bits_retain(private_len(header) as u16);
    header.private_bits |= info.private_bits;

    let start = info.main_data_start;
    let next_start = match next_main_data_start(stream) {
        next if next > start + space => 0,
        next => next,
    };
    let len = start + space - next_start;
    let mut used = 0;
    let mut source = Source::Data;
    let mut position = info_end * 8;
    if start == 0 {
        used = len;
        stream.main_data_len = 0;
    } else if start > stream.main_data_len {
        result = result.and(Err(Error::BadDataPointer));
    } else {
        source = Source::MainData;
        position = (stream.main_data_len - start) * 8;
        used = len.saturating_sub(start);
        let end = stream.main_data_len + used;
        // Only frames with a free bit rate can be too long.
        if end > MAIN_DATA_LEN {
            stream.main_data_len = 0;
            return Err(Error::BadFrameLen);
        }
        stream.main_data[stream.main_data_len..end]
            .copy_from_slice(&stream.data[info_end..info_end + used]);
        stream.main_data_len = end;
    }
    let free = space - used;

    if result.is_ok() {
        let data = match source {
            Source::Data => &stream.data[..],
            Source::MainData => &stream.main_data[..],
        };
        let mut bits = BitReader::at(data, position);
        result = decode_granules(&mut bits, &mut info, header, subbands, overlap);
        let position = bits.position();
        let audio: usize = info
            .granules
            .iter()
            .flatten()
            .map(|channel| channel.len)
            .sum();
        stream.set_ancillary(source, position, (len * 8).saturating_sub(audio));
    }

    // Keep what the next frame needs.
    let end = stream.next_frame;
    let mut kept = 0;
    let missing = next_start.saturating_sub(free);
    if missing > 0 && len < start {
        let old = stream.main_data_len;
        kept = missing.min(start - len).min(old);
        stream.main_data.copy_within(old - kept..old, 0);
    }
    let new = free.min(next_start);
    stream.main_data[kept..kept + new].copy_from_slice(&stream.data[end - new..end]);
    stream.main_data_len = kept + new;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checksum(values: impl IntoIterator<Item = u32>) -> u32 {
        values.into_iter().fold(0, |sum: u32, value| {
            sum.wrapping_mul(31).wrapping_add(value)
        })
    }

    // The checksums come from upstream's tables.
    #[test]
    fn tables_match_upstream() {
        assert_eq!(checksum(POWERS), 3_144_335_349);
        let scales = (1..=15).flat_map(|i| [i, 2 * i]);
        assert_eq!(
            checksum(scales.map(|steps| low_rate_scale(steps).0 as u32)),
            2_436_727_486
        );
        let widths = [
            &WIDTHS_48000,
            &WIDTHS_44100,
            &WIDTHS_32000,
            &WIDTHS_24000,
            &WIDTHS_22050,
            &WIDTHS_16000,
            &WIDTHS_8000,
        ];
        let widths = widths.map(|widths| [widths.long, widths.short, widths.mixed]);
        for widths in widths.as_flattened() {
            assert_eq!(
                widths
                    .iter()
                    .map(|&width| usize::from(width))
                    .sum::<usize>(),
                LINES
            );
        }
        let widths = widths.as_flattened().as_flattened();
        assert_eq!(
            checksum(widths.iter().map(|&width| width.into())),
            4_243_432_312
        );
    }
}
