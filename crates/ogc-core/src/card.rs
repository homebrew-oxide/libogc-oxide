// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! File system and access protocol of GameCube memory cards.
//!
//! The first five sectors hold a header, two copies of the directory and two
//! copies of the block map. Changes always go to the older copy, so that the card
//! stays readable when power fails in between.

use alloc::vec::Vec;

/// Bytes of a system sector that are in use.
const PART: usize = 0x2000;
/// Size of the system area as [`System`] keeps it.
#[doc(alias = "CARD_WORKAREA_SIZE")]
pub const SYSTEM_SIZE: usize = SYSTEM_BLOCKS * PART;
/// Sectors in front of the files.
#[doc(alias = "CARD_SYSAREA")]
pub const SYSTEM_BLOCKS: usize = 5;
/// Smallest unit for reads.
#[doc(alias = "CARD_READSIZE")]
pub const READ_SIZE: usize = 512;
/// Unit for writes.
pub const PAGE_SIZE: usize = 128;
/// Longest name of a file.
#[doc(alias = "CARD_FILENAMELEN")]
pub const NAME_LEN: usize = 32;
/// Most files on a card.
#[doc(alias = "CARD_MAXFILES")]
pub const MAX_FILES: usize = 127;

const ENTRY_SIZE: usize = 64;
const END_OF_FILE: u16 = 0xffff;
const DIRECTORIES: usize = 1;
const MAPS: usize = 3;

/// Why something with a card failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The card is in use.
    #[doc(alias = "CARD_ERROR_BUSY")]
    Busy = -1,
    /// The slot has another kind of device.
    #[doc(alias = "CARD_ERROR_WRONGDEVICE")]
    WrongDevice = -2,
    #[doc(alias = "CARD_ERROR_NOCARD")]
    NoCard = -3,
    /// There is no such file.
    #[doc(alias = "CARD_ERROR_NOFILE")]
    NoFile = -4,
    /// The card did not do what it was told.
    #[doc(alias = "CARD_ERROR_IOERROR")]
    Io = -5,
    /// The file system has errors, or the card is not formatted.
    #[doc(alias = "CARD_ERROR_BROKEN")]
    Broken = -6,
    /// Another file has the same name.
    #[doc(alias = "CARD_ERROR_EXIST")]
    Exists = -7,
    /// The directory is full.
    #[doc(alias = "CARD_ERROR_NOENT")]
    DirectoryFull = -8,
    /// Not enough blocks are free.
    #[doc(alias = "CARD_ERROR_INSSPACE")]
    NoSpace = -9,
    #[doc(alias = "CARD_ERROR_NOPERM")]
    NoPermission = -10,
    /// The range is not in the file.
    #[doc(alias = "CARD_ERROR_LIMIT")]
    Limit = -11,
    #[doc(alias = "CARD_ERROR_NAMETOOLONG")]
    NameTooLong = -12,
    /// The card was formatted for consoles of another region.
    #[doc(alias = "CARD_ERROR_ENCODING")]
    Encoding = -13,
    #[doc(alias = "CARD_ERROR_CANCELED")]
    Canceled = -14,
    /// The card is locked, and there is no program to unlock it.
    Locked = -15,
    /// An argument is invalid.
    #[doc(alias = "CARD_ERROR_FATAL_ERROR")]
    Invalid = -128,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Error::Busy => "the memory card is busy",
            Error::WrongDevice => "the device is not a memory card",
            Error::NoCard => "there is no memory card",
            Error::NoFile => "there is no such file",
            Error::Io => "the memory card reported an error",
            Error::Broken => "the file system of the memory card is broken",
            Error::Exists => "the file exists already",
            Error::DirectoryFull => "the directory is full",
            Error::NoSpace => "the memory card is full",
            Error::NoPermission => "the file does not permit this",
            Error::Limit => "the range is outside of the file",
            Error::NameTooLong => "the file name is too long",
            Error::Encoding => "the memory card is for another region",
            Error::Canceled => "the operation was canceled",
            Error::Locked => "the memory card is locked",
            Error::Invalid => "an argument is invalid",
        })
    }
}

impl core::error::Error for Error {}

/// Size and timing of a card, which its identifier tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Size in megabits.
    pub megabits: u16,
    /// Size of a block in bytes, which is erased as a whole.
    pub sector_size: usize,
    /// Number of blocks, including the system area.
    pub blocks: u16,
    /// Bytes to wait between a read command and its data.
    pub latency: usize,
}

impl Geometry {
    /// Decodes the identifier of the device. Returns `None` for other devices.
    #[doc(alias = "__card_iscard")]
    pub fn from_id(id: u32) -> Option<Self> {
        let megabits = (id & 0xfc) as u16;
        if id & 0xffff_0003 != 0 || !megabits.is_power_of_two() {
            return None;
        }
        let sector_size = match id >> 11 & 7 {
            shift @ 0..=5 => 0x2000 << shift,
            _ => return None,
        };
        let blocks = (usize::from(megabits) << 17) / sector_size;
        (blocks > 8).then_some(Self {
            megabits,
            sector_size,
            blocks: blocks as u16,
            latency: 4 << (id >> 8 & 7),
        })
    }
}

bitflags::bitflags! {
    /// What the console menu may do with a file.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Attributes: u8 {
        #[doc(alias = "CARD_ATTRIB_PUBLIC")]
        const PUBLIC = 0x04;
        #[doc(alias = "CARD_ATTRIB_NOCOPY")]
        const NO_COPY = 0x08;
        #[doc(alias = "CARD_ATTRIB_NOMOVE")]
        const NO_MOVE = 0x10;
        const _ = !0;
    }
}

/// Width of a banner in pixels.
#[doc(alias = "CARD_BANNER_W")]
pub const BANNER_WIDTH: usize = 96;
/// Height of a banner in pixels.
#[doc(alias = "CARD_BANNER_H")]
pub const BANNER_HEIGHT: usize = 32;
/// Width of an icon in pixels.
#[doc(alias = "CARD_ICON_W")]
pub const ICON_WIDTH: usize = 32;
/// Height of an icon in pixels.
#[doc(alias = "CARD_ICON_H")]
pub const ICON_HEIGHT: usize = 32;
/// Most icons of an animation.
#[doc(alias = "CARD_MAXICONS")]
pub const MAX_ICONS: usize = 8;

/// Pixels of a banner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum BannerFormat {
    #[default]
    #[doc(alias = "CARD_BANNER_NONE")]
    None = 0,
    /// 8-bit indices with a palette of 256 colors.
    #[doc(alias = "CARD_BANNER_CI")]
    Indexed = 1,
    /// RGB5A3.
    #[doc(alias = "CARD_BANNER_RGB")]
    Rgb = 2,
}

/// Pixels of an icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum IconFormat {
    #[default]
    #[doc(alias = "CARD_ICON_NONE")]
    None = 0,
    /// 8-bit indices with a palette that all such icons share.
    #[doc(alias = "CARD_ICON_CI")]
    IndexedShared = 1,
    /// RGB5A3.
    #[doc(alias = "CARD_ICON_RGB")]
    Rgb = 2,
    /// 8-bit indices with a palette behind the icon.
    Indexed = 3,
}

/// How long an icon is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum IconSpeed {
    /// The animation ends before this icon.
    #[default]
    #[doc(alias = "CARD_SPEED_END")]
    End = 0,
    /// 4 frames.
    #[doc(alias = "CARD_SPEED_FAST")]
    Fast = 1,
    /// 8 frames.
    #[doc(alias = "CARD_SPEED_MIDDLE")]
    Middle = 2,
    /// 12 frames.
    #[doc(alias = "CARD_SPEED_SLOW")]
    Slow = 3,
}

/// Where an image is in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image<F> {
    pub format: F,
    pub offset: u32,
    /// Offset of the palette, for indexed formats.
    pub palette: Option<u32>,
}

/// Images that the console menu shows for a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Images {
    pub banner: Option<Image<BannerFormat>>,
    pub icons: [Option<(Image<IconFormat>, IconSpeed)>; MAX_ICONS],
}

/// Directory entry of a file.
#[doc(alias = "card_direntry")]
#[doc(alias = "_card_direntry")]
#[doc(alias = "card_stat")]
#[doc(alias = "_card_stat")]
#[doc(alias = "card_dir")]
#[doc(alias = "_card_dir")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Code of the game that owns the file.
    pub game: [u8; 4],
    /// Code of the company that owns the file.
    pub company: [u8; 2],
    /// Format of the banner, and the order of the icons.
    pub banner: u8,
    /// Name, filled up with zeros.
    pub name: [u8; NAME_LEN],
    /// Time of the last change in seconds since 2000.
    pub modified: u32,
    /// Offset of the images in the file.
    pub image_offset: Option<u32>,
    /// Two bits per icon.
    pub icon_formats: u16,
    /// Two bits per icon.
    pub icon_speeds: u16,
    pub attributes: Attributes,
    /// How often the file was copied.
    pub copies: u8,
    /// First block of the file.
    pub block: u16,
    /// Number of blocks.
    pub blocks: u16,
    /// Offset of the two lines of text in the file.
    pub comment_offset: Option<u32>,
}

impl Entry {
    #[doc(alias = "CARD_BANNER_MASK")]
    const BANNER_FORMAT: u8 = 0x03;
    #[doc(alias = "CARD_ANIM_MASK")]
    #[doc(alias = "CARD_ANIM_BOUNCE")]
    #[doc(alias = "CARD_ANIM_LOOP")]
    const BANNER_BOUNCE: u8 = 0x04;
    const NO_BANNER: u8 = 0x10;
    #[doc(alias = "CARD_ICON_MASK")]
    #[doc(alias = "CARD_SPEED_MASK")]
    const ICON: u16 = 0x03;

    /// Decodes an entry. Returns `None` for a free one.
    fn decode(data: &[u8; ENTRY_SIZE]) -> Option<Self> {
        if data[0] == 0xff {
            return None;
        }
        let half = |at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
        let word = |at: usize| u32::from(half(at)) << 16 | u32::from(half(at + 2));
        let offset = |at: usize| Some(word(at)).filter(|&offset| offset != u32::MAX);
        let mut name = [0; NAME_LEN];
        name.copy_from_slice(&data[8..40]);
        Some(Self {
            game: [data[0], data[1], data[2], data[3]],
            company: [data[4], data[5]],
            banner: data[7],
            name,
            modified: word(40),
            image_offset: offset(44),
            icon_formats: half(48),
            icon_speeds: half(50),
            attributes: Attributes::from_bits_retain(data[52]),
            copies: data[53],
            block: half(54),
            blocks: half(56),
            comment_offset: offset(60),
        })
    }

    fn encode(&self) -> [u8; ENTRY_SIZE] {
        let mut data = [0xff; ENTRY_SIZE];
        let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, &self.game);
        put(4, &self.company);
        put(7, &[self.banner]);
        put(8, &self.name);
        put(40, &self.modified.to_be_bytes());
        put(44, &self.image_offset.unwrap_or(u32::MAX).to_be_bytes());
        put(48, &self.icon_formats.to_be_bytes());
        put(50, &self.icon_speeds.to_be_bytes());
        put(52, &[self.attributes.bits(), self.copies]);
        put(54, &self.block.to_be_bytes());
        put(56, &self.blocks.to_be_bytes());
        put(60, &self.comment_offset.unwrap_or(u32::MAX).to_be_bytes());
        data
    }

    /// Name without the zeros at its end.
    pub fn name(&self) -> &[u8] {
        let end = self.name.iter().position(|&b| b == 0);
        &self.name[..end.unwrap_or(NAME_LEN)]
    }

    #[doc(alias = "CARD_GetBannerFmt")]
    pub fn banner_format(&self) -> BannerFormat {
        match self.banner & Self::BANNER_FORMAT {
            1 => BannerFormat::Indexed,
            2 => BannerFormat::Rgb,
            _ => BannerFormat::None,
        }
    }

    #[doc(alias = "CARD_SetBannerFmt")]
    pub fn set_banner_format(&mut self, format: BannerFormat) {
        self.banner = self.banner & !Self::BANNER_FORMAT | format as u8;
    }

    /// Whether the icons are shown forwards and then backwards, instead of
    /// starting over.
    pub fn icons_bounce(&self) -> bool {
        self.banner & Self::BANNER_BOUNCE != 0
    }

    /// Sets the order of the icons.
    pub fn set_icons_bounce(&mut self, bounce: bool) {
        let bit = if bounce { Self::BANNER_BOUNCE } else { 0 };
        self.banner = self.banner & !Self::BANNER_BOUNCE | bit;
    }

    #[doc(alias = "CARD_GetIconFmt")]
    pub fn icon_format(&self, icon: usize) -> IconFormat {
        match self.icon_formats >> (2 * icon) & Self::ICON {
            0 => IconFormat::None,
            1 => IconFormat::IndexedShared,
            2 => IconFormat::Rgb,
            _ => IconFormat::Indexed,
        }
    }

    #[doc(alias = "CARD_SetIconFmt")]
    pub fn set_icon_format(&mut self, icon: usize, format: IconFormat) {
        let shift = 2 * icon;
        self.icon_formats = self.icon_formats & !(Self::ICON << shift) | (format as u16) << shift;
    }

    #[doc(alias = "CARD_GetIconSpeed")]
    pub fn icon_speed(&self, icon: usize) -> IconSpeed {
        match self.icon_speeds >> (2 * icon) & Self::ICON {
            0 => IconSpeed::End,
            1 => IconSpeed::Fast,
            2 => IconSpeed::Middle,
            _ => IconSpeed::Slow,
        }
    }

    #[doc(alias = "CARD_SetIconSpeed")]
    pub fn set_icon_speed(&mut self, icon: usize, speed: IconSpeed) {
        let shift = 2 * icon;
        self.icon_speeds = self.icon_speeds & !(Self::ICON << shift) | (speed as u16) << shift;
    }

    /// Finds the images in the file, which follow each other without gaps.
    #[doc(alias = "__card_updateiconoffsets")]
    pub fn images(&self) -> Images {
        let mut images = Images::default();
        let Some(mut offset) = self.image_offset else {
            return images;
        };
        let mut take = |len| {
            let start = offset;
            offset = offset.wrapping_add(len);
            start
        };
        let format = self.banner_format();
        if self.banner & Self::NO_BANNER == 0 && format != BannerFormat::None {
            let indexed = format == BannerFormat::Indexed;
            let start = take(if indexed { 3072 } else { 6144 });
            images.banner = Some(Image {
                format,
                offset: start,
                palette: indexed.then(|| take(512)),
            });
        }
        let first = take(0);
        let format = |icon| match self.icon_speed(icon) {
            IconSpeed::End => IconFormat::None,
            _ => self.icon_format(icon),
        };
        let count = (0..MAX_ICONS)
            .filter(|&icon| format(icon) != IconFormat::None)
            .count();
        for (icon, image) in images.icons.iter_mut().enumerate() {
            let format = format(icon);
            let (offset, palette) = match format {
                IconFormat::None => continue,
                IconFormat::IndexedShared => {
                    // The palette follows the last icon, if all are of this kind.
                    let palette = first.wrapping_add(count as u32 * 1024);
                    (take(1024), Some(palette))
                }
                IconFormat::Rgb => (take(3072), None),
                IconFormat::Indexed => (take(1024), Some(take(512))),
            };
            let place = Image {
                format,
                offset,
                palette,
            };
            *image = Some((place, self.icon_speed(icon)));
        }
        images
    }
}

/// Game and company that files belong to. `None` stands for any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Owner {
    pub game: Option<[u8; 4]>,
    pub company: Option<[u8; 2]>,
}

impl Owner {
    /// Whether the entry can belong to this owner.
    pub fn matches(&self, entry: &Entry) -> bool {
        self.game.is_none_or(|game| game == entry.game)
            && self.company.is_none_or(|company| company == entry.company)
    }
}

impl From<&Entry> for Owner {
    fn from(entry: &Entry) -> Self {
        Self {
            game: Some(entry.game),
            company: Some(entry.company),
        }
    }
}

#[doc(alias = "__card_checksum")]
fn checksum(data: &[u8]) -> [u8; 4] {
    let (halves, _) = data.as_chunks::<2>();
    let sum = |flip: u16| {
        let sum = halves.iter().fold(0_u16, |sum, half| {
            sum.wrapping_add(u16::from_be_bytes(*half) ^ flip)
        });
        if sum == 0xffff { 0 } else { sum }
    };
    let ([a, b], [c, d]) = (sum(0).to_be_bytes(), sum(0xffff).to_be_bytes());
    [a, b, c, d]
}

/// What makes a card recognizable after it was formatted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Serial {
    /// Time base when the card is formatted.
    pub time: u64,
    /// Identifier of the flash memory from the settings of the console.
    pub flash_id: [u8; 12],
    /// Difference between the clock and its counter.
    pub counter_bias: u32,
    /// Language byte of the settings of the console.
    pub language: u32,
    /// Status of the video interface.
    pub video: u16,
    /// Encoding of names: 0 for Windows-1252, 1 for Shift JIS.
    pub encoding: u16,
}

impl Serial {
    fn encode(&self) -> [u8; 32] {
        let mut out = [0; 32];
        let step = |random: u64| random.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039) >> 16;
        let mut random = self.time;
        for (byte, id) in out.iter_mut().zip(self.flash_id) {
            random = step(random);
            *byte = id.wrapping_add(random as u8);
            random = step(random) & 0x7fff;
        }
        out[12..20].copy_from_slice(&self.time.to_be_bytes());
        out[20..24].copy_from_slice(&self.counter_bias.to_be_bytes());
        out[24..28].copy_from_slice(&self.language.to_be_bytes());
        out[28..32].copy_from_slice(&u32::from(self.video).to_be_bytes());
        out
    }
}

/// System area of a card.
#[derive(Clone, Debug)]
pub struct System {
    geometry: Geometry,
    /// Used parts of the first five sectors.
    data: Vec<u8>,
    /// Copies that change next.
    directory: usize,
    map: usize,
}

/// Offset of the counter and the checksums in a directory.
const DIRECTORY_COUNTER: usize = PART - 6;
const MAP_COUNTER: usize = 4;
const MAP_FREE: usize = 6;
const MAP_LAST: usize = 8;
const MAP_START: usize = 10;

impl System {
    /// Checks the system area that was read from a card, 8192 bytes of each of the
    /// first five sectors.
    #[doc(alias = "__card_verify")]
    #[doc(alias = "__card_checkdir")]
    #[doc(alias = "__card_checkfat")]
    pub fn load(geometry: Geometry, data: Vec<u8>) -> Result<Self, Error> {
        if data.len() != SYSTEM_SIZE {
            return Err(Error::Invalid);
        }
        let mut system = Self {
            geometry,
            data,
            directory: DIRECTORIES,
            map: MAPS,
        };
        system.directory = system.choose(DIRECTORIES, DIRECTORY_COUNTER, |system, part| {
            let data = system.part(part);
            checksum(&data[..PART - 4]) == data[PART - 4..]
        })?;
        system.map = system.choose(MAPS, MAP_COUNTER, |system, part| {
            let data = system.part(part);
            let blocks = SYSTEM_BLOCKS as u16..geometry.blocks;
            let free = blocks.filter(|&b| system.next_in(part, b) == 0).count();
            checksum(&data[4..]) == data[..4] && free == usize::from(system.half(part, MAP_FREE))
        })?;
        Ok(system)
    }

    /// Picks the copy that changes next, which is a broken or the older one, and
    /// makes it equal to the other.
    fn choose(
        &mut self,
        first: usize,
        counter: usize,
        is_good: impl Fn(&Self, usize) -> bool,
    ) -> Result<usize, Error> {
        let stale = match (is_good(self, first), is_good(self, first + 1)) {
            (false, false) => return Err(Error::Broken),
            (false, true) => first,
            (true, false) => first + 1,
            (true, true) => {
                let age = self
                    .half(first, counter)
                    .wrapping_sub(self.half(first + 1, counter));
                // The counter wraps around.
                if (age as i16) < 0 { first } else { first + 1 }
            }
        };
        self.copy(2 * first + 1 - stale, stale);
        Ok(stale)
    }

    fn copy(&mut self, from: usize, to: usize) {
        self.data
            .copy_within(from * PART..(from + 1) * PART, to * PART);
    }

    /// Creates the system area for an empty card.
    #[doc(alias = "__card_formatregion")]
    pub fn format(geometry: Geometry, serial: &Serial) -> Self {
        let mut data = Vec::new();
        data.resize(SYSTEM_SIZE, 0xff);
        let header = &mut data[..PART];
        header[..32].copy_from_slice(&serial.encode());
        header[32..34].fill(0);
        header[34..36].copy_from_slice(&geometry.megabits.to_be_bytes());
        header[36..38].copy_from_slice(&serial.encoding.to_be_bytes());
        let sums = checksum(&header[..508]);
        header[508..512].copy_from_slice(&sums);
        for part in DIRECTORIES..DIRECTORIES + 2 {
            let directory = &mut data[part * PART..][..PART];
            let sums = checksum(&directory[..PART - 4]);
            directory[PART - 4..].copy_from_slice(&sums);
        }
        for counter in 0..2 {
            let map = &mut data[(MAPS + counter) * PART..][..PART];
            map.fill(0);
            map[MAP_COUNTER + 1] = counter as u8;
            let free = geometry.blocks - SYSTEM_BLOCKS as u16;
            map[MAP_FREE..MAP_FREE + 2].copy_from_slice(&free.to_be_bytes());
            map[MAP_LAST + 1] = SYSTEM_BLOCKS as u8 - 1;
            let sums = checksum(&map[4..]);
            map[..4].copy_from_slice(&sums);
        }
        Self {
            geometry,
            data,
            directory: DIRECTORIES,
            map: MAPS,
        }
    }

    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Used part of one of the first five sectors.
    pub fn part(&self, part: usize) -> &[u8] {
        &self.data[part * PART..][..PART]
    }

    fn half(&self, part: usize, offset: usize) -> u16 {
        let data = &self.data[part * PART + offset..];
        u16::from_be_bytes([data[0], data[1]])
    }

    fn set_half(&mut self, part: usize, offset: usize, value: u16) {
        self.data[part * PART + offset..][..2].copy_from_slice(&value.to_be_bytes());
    }

    fn next_in(&self, map: usize, block: u16) -> u16 {
        self.half(map, MAP_START + 2 * (usize::from(block) - SYSTEM_BLOCKS))
    }

    fn set_next(&mut self, block: u16, next: u16) {
        let offset = MAP_START + 2 * (usize::from(block) - SYSTEM_BLOCKS);
        self.set_half(self.map, offset, next);
    }

    /// Two numbers that tell cards apart.
    #[doc(alias = "CARD_GetSerialNo")]
    pub fn serial(&self) -> [u32; 2] {
        let (words, _) = self.data[..32].as_chunks::<4>();
        [0, 1].map(|first| {
            let words = words.iter().skip(first).step_by(2);
            words.fold(0, |all, word| all ^ u32::from_be_bytes(*word))
        })
    }

    /// Encoding of names: 0 for Windows-1252, 1 for Shift JIS.
    pub fn encoding(&self) -> u16 {
        self.half(0, 36)
    }

    fn entry_range(&self, file: usize) -> core::ops::Range<usize> {
        let start = self.directory * PART + file * ENTRY_SIZE;
        start..start + ENTRY_SIZE
    }

    /// Directory entry of a file.
    pub fn entry(&self, file: usize) -> Option<Entry> {
        if file >= MAX_FILES {
            return None;
        }
        Entry::decode(self.data[self.entry_range(file)].first_chunk()?)
    }

    /// Numbers and entries of all files.
    pub fn entries(&self) -> impl Iterator<Item = (usize, Entry)> {
        (0..MAX_FILES).filter_map(|file| Some((file, self.entry(file)?)))
    }

    /// Finds a file by its name.
    #[doc(alias = "__card_getfilenum")]
    pub fn find(&self, name: &[u8], owner: Owner) -> Result<usize, Error> {
        self.entries()
            .find(|(_, entry)| entry.name() == name && owner.matches(entry))
            .map(|(file, _)| file)
            .ok_or(Error::NoFile)
    }

    fn check_block(&self, block: u16) -> Result<u16, Error> {
        if (SYSTEM_BLOCKS as u16..self.geometry.blocks).contains(&block) {
            Ok(block)
        } else {
            Err(Error::Broken)
        }
    }

    /// Blocks of a file from the one with the byte `offset` on.
    #[doc(alias = "__card_seek")]
    pub fn blocks(&self, entry: &Entry, offset: usize) -> impl Iterator<Item = Result<u16, Error>> {
        let mut next = self.check_block(entry.block);
        // The length stops walks along a map that goes in circles.
        (0..entry.blocks)
            .map(move |_| {
                let block = next?;
                next = self.check_block(self.next_in(self.map, block));
                Ok(block)
            })
            .skip(offset / self.geometry.sector_size)
    }

    #[doc(alias = "CARD_GetFreeBlocks")]
    pub fn free_blocks(&self) -> u16 {
        self.half(self.map, MAP_FREE)
    }

    /// Checks whether a file can be created and returns its number.
    pub fn check_new(&self, name: &[u8], size: usize, owner: Owner) -> Result<usize, Error> {
        if name.len() > NAME_LEN {
            return Err(Error::NameTooLong);
        }
        let blocks = size / self.geometry.sector_size;
        if name.is_empty() || blocks == 0 || !size.is_multiple_of(self.geometry.sector_size) {
            return Err(Error::Invalid);
        }
        if self.find(name, owner).is_ok() {
            return Err(Error::Exists);
        }
        let file = (0..MAX_FILES)
            .find(|&file| self.entry(file).is_none())
            .ok_or(Error::DirectoryFull)?;
        if usize::from(self.free_blocks()) < blocks {
            return Err(Error::NoSpace);
        }
        Ok(file)
    }

    /// Takes blocks from the free ones and links them. Returns the first one.
    #[doc(alias = "__card_allocblock")]
    pub fn allocate(&mut self, count: u16) -> Result<u16, Error> {
        if self.free_blocks() < count {
            return Err(Error::NoSpace);
        }
        let first = SYSTEM_BLOCKS as u16;
        let mut current = self.half(self.map, MAP_LAST);
        let mut found = Vec::with_capacity(count.into());
        for _ in first..self.geometry.blocks {
            if found.len() == usize::from(count) {
                break;
            }
            current = current.wrapping_add(1);
            if !(first..self.geometry.blocks).contains(&current) {
                current = first;
            }
            if self.next_in(self.map, current) == 0 {
                found.push(current);
            }
        }
        if found.is_empty() || found.len() != usize::from(count) {
            return Err(Error::Broken);
        }
        for (at, &block) in found.iter().enumerate() {
            self.set_next(block, found.get(at + 1).copied().unwrap_or(END_OF_FILE));
        }
        self.set_half(self.map, MAP_FREE, self.free_blocks() - count);
        self.set_half(self.map, MAP_LAST, current);
        Ok(found[0])
    }

    /// Gives the blocks of a file back.
    #[doc(alias = "__card_freeblock")]
    pub fn release(&mut self, first: u16) -> Result<(), Error> {
        let mut block = first;
        while block != END_OF_FILE {
            let next = self.next_in(self.map, self.check_block(block)?);
            if next == 0 {
                return Err(Error::Broken);
            }
            self.set_next(block, 0);
            self.set_half(self.map, MAP_FREE, self.free_blocks() + 1);
            block = next;
        }
        Ok(())
    }

    /// Replaces the entry of a file, or removes it.
    pub fn set_entry(&mut self, file: usize, entry: Option<&Entry>) {
        let data = entry.map_or([0xff; ENTRY_SIZE], Entry::encode);
        let range = self.entry_range(file);
        self.data[range].copy_from_slice(&data);
    }

    /// Replaces the entry of a file after checking that its new name is free. The
    /// place and size of the file stay.
    #[doc(alias = "__card_setstatusexasync")]
    pub fn change_entry(&mut self, file: usize, entry: &Entry) -> Result<(), Error> {
        let old = self.entry(file).ok_or(Error::NoFile)?;
        if matches!(entry.name[0], 0 | 0xff) || entry.game[0] == 0xff {
            return Err(Error::Invalid);
        }
        let same = |other: &Entry| {
            (other.name(), other.game, other.company) == (entry.name(), entry.game, entry.company)
        };
        if self
            .entries()
            .any(|(number, other)| number != file && same(&other))
        {
            return Err(Error::Exists);
        }
        let mut entry = Entry {
            block: old.block,
            blocks: old.blocks,
            ..*entry
        };
        let len = entry.name().len();
        entry.name[len..].fill(0);
        self.set_entry(file, Some(&entry));
        Ok(())
    }

    /// Finishes changes of the directory. Returns the sector to write.
    #[doc(alias = "__card_updatedir")]
    pub fn seal_directory(&mut self) -> usize {
        let part = self.directory;
        self.set_half(
            part,
            DIRECTORY_COUNTER,
            self.half(part, DIRECTORY_COUNTER).wrapping_add(1),
        );
        let sums = checksum(&self.part(part)[..PART - 4]);
        self.data[(part + 1) * PART - 4..(part + 1) * PART].copy_from_slice(&sums);
        part
    }

    /// Finishes changes of the block map. Returns the sector to write.
    #[doc(alias = "__card_updatefat")]
    pub fn seal_map(&mut self) -> usize {
        let part = self.map;
        self.set_half(
            part,
            MAP_COUNTER,
            self.half(part, MAP_COUNTER).wrapping_add(1),
        );
        let sums = checksum(&self.part(part)[4..]);
        self.data[part * PART..][..4].copy_from_slice(&sums);
        part
    }

    /// A sealed sector is on the card, so the next changes go to the other copy.
    pub fn written(&mut self, part: usize) {
        if part == self.directory {
            self.directory = 2 * DIRECTORIES + 1 - part;
            self.copy(part, self.directory);
        } else if part == self.map {
            self.map = 2 * MAPS + 1 - part;
            self.copy(part, self.map);
        }
    }
}

/// Key stream that hides data while a card is locked.
///
/// The card and the console shift the same register with each bit on the bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cipher(u32);

impl Cipher {
    /// State after the first read, which starts at a random address.
    #[doc(alias = "exnor_1st")]
    pub fn start(address: u32, dummy_len: usize) -> Self {
        let feedback = |a: u32| !(a >> 23 ^ a >> 15 ^ a >> 7 ^ a);
        let mut state = address;
        for _ in 0..=dummy_len * 8 {
            state = state >> 1 | feedback(state) << 30 & 0x4000_0000;
        }
        Self((state | feedback(state) << 31).reverse_bits())
    }

    /// Moves on by a number of bits.
    #[doc(alias = "exnor")]
    pub fn advance(&mut self, bits: usize) {
        let feedback = |a: u32| !(a << 23 ^ a << 15 ^ a << 7 ^ a);
        for _ in 0..bits {
            self.0 = self.0 << 1 | feedback(self.0) >> 30 & 2;
        }
        self.0 |= feedback(self.0) >> 31;
    }

    /// Decodes a word, or encodes an address.
    pub fn apply(&self, word: u32) -> u32 {
        word ^ self.0
    }

    /// Decodes the answer to the second read: twelve bytes that identify the flash
    /// memory, and the challenge for the unlock program. Moves on to the state
    /// after the answer and its `dummy_len` bytes.
    pub fn decode_challenge(&mut self, data: &[u8; 20], dummy_len: usize) -> [u32; 5] {
        let (words, _) = data.as_chunks::<4>();
        let decoded = core::array::from_fn(|at| {
            let word = self.apply(u32::from_be_bytes(words[at]));
            if at < 4 {
                self.advance(32);
            }
            word
        });
        self.advance(dummy_len * 8);
        self.advance(33);
        decoded
    }
}

/// Command that reads a locked card. The first read hides the address in other
/// bits than the ones after it.
#[doc(alias = "ogc_card_readarrayunlock")]
pub fn unlock_command(address: u32, is_first: bool) -> [u8; 5] {
    let address = address & 0xffff_f000;
    if is_first {
        [
            0x52,
            (address >> 29 & 3) as u8,
            (address >> 21) as u8,
            (address >> 19 & 3) as u8,
            (address >> 12 & 0x7f) as u8,
        ]
    } else {
        [0x52, (address >> 24) as u8, (address >> 16) as u8, 0, 0]
    }
}

/// Command with an address in the form of a memory card.
pub fn page_command(command: u8, address: usize) -> [u8; 5] {
    [
        command,
        (address >> 17 & 0x7f) as u8,
        (address >> 9) as u8,
        (address >> 7 & 3) as u8,
        (address & 0x7f) as u8,
    ]
}

/// Random numbers for the unlock reads.
#[doc(alias = "__card_rand")]
fn random(seed: u32) -> u32 {
    seed.wrapping_mul(0x41c6_4e6d).wrapping_add(12345) >> 16 & 0x7fff
}

/// Address of the first read of a locked card.
#[doc(alias = "__card_initval")]
pub fn first_address(tick: u32) -> u32 {
    (0x7fec_8000 | random(tick)) & !0xfff
}

/// Random length for a read of a locked card, from a source of random numbers.
#[doc(alias = "__card_dummylen")]
pub fn dummy_len(mut tick: impl FnMut() -> u32) -> usize {
    tick();
    (1..=10)
        .map(|shift| (random(tick() << shift) & 0x1f) + 1)
        .find(|&len| len >= 4)
        .unwrap_or(4) as usize
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    const CARD_59: Geometry = Geometry {
        megabits: 4,
        sector_size: 0x2000,
        blocks: 64,
        latency: 4,
    };
    const GAME: Owner = Owner {
        game: Some(*b"GTST"),
        company: Some(*b"01"),
    };

    fn entry(name: &[u8], block: u16, blocks: u16) -> Entry {
        let mut full = [0; NAME_LEN];
        full[..name.len()].copy_from_slice(name);
        Entry {
            game: *b"GTST",
            company: *b"01",
            banner: 0,
            name: full,
            modified: 7,
            image_offset: None,
            icon_formats: 0,
            icon_speeds: 1,
            attributes: Attributes::PUBLIC,
            copies: 0,
            block,
            blocks,
            comment_offset: None,
        }
    }

    fn create(system: &mut System, name: &[u8], blocks: u16) -> usize {
        let size = usize::from(blocks) * 0x2000;
        let file = system.check_new(name, size, GAME).unwrap();
        let block = system.allocate(blocks).unwrap();
        let map = system.seal_map();
        system.written(map);
        system.set_entry(file, Some(&entry(name, block, blocks)));
        let directory = system.seal_directory();
        system.written(directory);
        file
    }

    #[test]
    fn identifiers_tell_the_geometry() {
        assert_eq!(Geometry::from_id(0x04), Some(CARD_59));
        let large = Geometry::from_id(0x0580).unwrap();
        assert_eq!((large.blocks, large.latency), (2048, 0x80));
        let sectors = Geometry::from_id(0x1080).unwrap();
        assert_eq!((sectors.sector_size, sectors.blocks), (0x8000, 512));
        for id in [0, 0x05, 0x0c, 0x3004, 0x1804, 0x0001_0004] {
            assert_eq!(Geometry::from_id(id), None, "{id:#x}");
        }
    }

    #[test]
    fn entries_keep_all_fields() {
        let mut file = entry(b"file", 5, 3);
        file.image_offset = Some(0x40);
        file.comment_offset = Some(0);
        let data = file.encode();
        assert_eq!((data[6], &data[58..60]), (0xff, &[0xff, 0xff][..]));
        assert_eq!(Entry::decode(&data), Some(file));
        assert_eq!(file.name(), b"file");
        assert_eq!(Entry::decode(&[0xff; 64]), None);
    }

    #[test]
    fn images_follow_each_other() {
        let mut file = entry(b"file", 5, 3);
        assert_eq!(file.images(), Images::default());
        file.image_offset = Some(0x40);
        file.set_banner_format(BannerFormat::Indexed);
        file.set_icons_bounce(true);
        assert!(file.icons_bounce());
        for (icon, format) in [
            IconFormat::IndexedShared,
            IconFormat::Rgb,
            IconFormat::Indexed,
        ]
        .into_iter()
        .enumerate()
        {
            file.set_icon_format(icon, format);
            file.set_icon_speed(icon, IconSpeed::Slow);
        }
        // Without a speed the icon does not count.
        file.set_icon_format(3, IconFormat::Rgb);
        let images = file.images();
        let banner = images.banner.unwrap();
        assert_eq!((banner.offset, banner.palette), (0x40, Some(0x40 + 3072)));
        let start = 0x40 + 3072 + 512;
        let places: Vec<_> = images
            .icons
            .iter()
            .flatten()
            .map(|(image, _)| (image.offset - start, image.palette.map(|p| p - start)))
            .collect();
        assert_eq!(places, [(0, Some(3072)), (1024, None), (4096, Some(5120)),]);
    }

    #[test]
    fn files_survive_a_reload() {
        let mut system = System::format(CARD_59, &Serial::default());
        assert_eq!(system.free_blocks(), 59);
        let a = create(&mut system, b"a", 3);
        let b = create(&mut system, b"b", 2);
        let mut system = System::load(CARD_59, system.data).unwrap();
        assert_eq!((a, b, system.free_blocks()), (0, 1, 54));
        assert_eq!(system.find(b"b", GAME), Ok(b));
        assert_eq!(system.find(b"b", Owner::default()), Ok(b));
        let other = Owner {
            game: Some(*b"GXXX"),
            company: None,
        };
        assert_eq!(system.find(b"b", other), Err(Error::NoFile));
        assert_eq!(system.check_new(b"a", 0x2000, GAME), Err(Error::Exists));
        assert_eq!(system.check_new(b"a", 0x2000, other), Ok(2));
        assert_eq!(system.check_new(b"c", 0x2001, GAME), Err(Error::Invalid));
        assert_eq!(
            system.check_new(b"c", 55 * 0x2000, GAME),
            Err(Error::NoSpace)
        );

        let first = system.entry(a).unwrap();
        let blocks = |system: &System, offset| {
            let blocks = system.blocks(&first, offset);
            blocks.collect::<Result<Vec<_>, _>>().unwrap()
        };
        assert_eq!(blocks(&system, 0), [5, 6, 7]);
        assert_eq!(blocks(&system, 0x4000), [7]);

        system.set_entry(a, None);
        system.release(first.block).unwrap();
        assert_eq!(system.free_blocks(), 57);
        assert_eq!(system.release(first.block), Err(Error::Broken));
        // New blocks come after the last ones, not from the gap.
        assert_eq!(system.allocate(1), Ok(10));
        let big = system.allocate(56).unwrap();
        assert_eq!((big, system.free_blocks()), (11, 0));
        assert_eq!(system.allocate(1), Err(Error::NoSpace));
    }

    #[test]
    fn a_broken_copy_is_replaced() {
        let mut system = System::format(CARD_59, &Serial::default());
        create(&mut system, b"a", 1);
        // The last write went to the first copy, and the second is still empty on
        // the card.
        let empty = System::format(CARD_59, &Serial::default());
        let mut data = system.data.clone();
        data[2 * PART..3 * PART].copy_from_slice(empty.part(2));
        data[4 * PART..].copy_from_slice(empty.part(4));
        let loaded = System::load(CARD_59, data.clone()).unwrap();
        assert_eq!((loaded.directory, loaded.map), (2, 4));
        assert_eq!(loaded.entries().count(), 1);
        data[PART + 1] ^= 1;
        let loaded = System::load(CARD_59, data.clone()).unwrap();
        assert_eq!((loaded.directory, loaded.entries().count()), (1, 0));
        data[2 * PART + 1] ^= 1;
        assert_eq!(System::load(CARD_59, data).err(), Some(Error::Broken));
        let blank = vec![0xff; SYSTEM_SIZE];
        assert_eq!(System::load(CARD_59, blank).err(), Some(Error::Broken));
    }

    #[test]
    fn entries_can_change() {
        let mut system = System::format(CARD_59, &Serial::default());
        let a = create(&mut system, b"a", 1);
        create(&mut system, b"b", 1);
        let mut changed = system.entry(a).unwrap();
        changed.name[..2].copy_from_slice(b"b\0");
        assert_eq!(system.change_entry(a, &changed), Err(Error::Exists));
        changed.name[..4].copy_from_slice(b"c\0xx");
        changed.block = 40;
        system.change_entry(a, &changed).unwrap();
        let now = system.entry(a).unwrap();
        assert_eq!((now.name(), now.name[2], now.block), (&b"c"[..], 0, 5));
        changed.name[0] = 0;
        assert_eq!(system.change_entry(a, &changed), Err(Error::Invalid));
        assert_eq!(system.change_entry(9, &now), Err(Error::NoFile));
    }

    #[test]
    fn headers_and_checksums() {
        assert_eq!(checksum(&[0, 1, 0, 2]), [0, 3, 0xff, 0xfb]);
        assert_eq!(checksum(&[0xff, 0xff]), [0, 0, 0, 0]);
        let serial = Serial {
            time: 0x0123_4567_89ab_cdef,
            counter_bias: 5,
            language: 1,
            video: 2,
            encoding: 1,
            ..Serial::default()
        };
        let system = System::format(CARD_59, &serial);
        let header = system.part(0);
        assert_eq!(header[12..20], serial.time.to_be_bytes());
        assert_eq!(header[32..38], [0, 0, 0, 4, 0, 1]);
        assert_eq!(header[38..508], [0xff; 470]);
        assert_eq!(checksum(&header[..508]), header[508..512]);
        assert_eq!(system.encoding(), 1);
        let words: Vec<u32> = header[..32]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_be_bytes(*w))
            .collect();
        assert_eq!(
            system.serial()[1],
            words[1] ^ words[3] ^ words[5] ^ words[7]
        );
    }

    #[test]
    fn cipher_matches_upstream() {
        assert_eq!(Cipher::start(0x7fef_c000, 9), Cipher(0xc850_1ff7));
        let mut cipher = Cipher(0x1234_5678);
        cipher.advance(32);
        assert_eq!(cipher, Cipher(0xc078_9226));
        let mut cipher = Cipher(0xdead_beef);
        cipher.advance(33);
        assert_eq!(cipher, Cipher(0x7c97_309a));
    }

    #[test]
    fn commands_split_the_address() {
        assert_eq!(page_command(0x52, 0x2_a280), [0x52, 1, 0x51, 1, 0]);
        assert_eq!(page_command(0xf1, 0x2000)[..3], [0xf1, 0, 0x10]);
        assert_eq!(unlock_command(0x7fec_c123, true), [0x52, 3, 0xff, 1, 0x4c]);
        assert_eq!(unlock_command(0x1234_5678, false), [0x52, 0x12, 0x34, 0, 0]);
        assert_eq!(first_address(0) & 0xfff, 0);
        let mut tick = 0;
        for _ in 0..100 {
            let len = dummy_len(|| {
                tick += 12345;
                tick
            });
            assert!((4..=32).contains(&len));
        }
    }
}
