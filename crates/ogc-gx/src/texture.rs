// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::fmt;

use crate::bits::{field, get, set, wrap};
use crate::context::{State, dirty};
use crate::enums::*;
use crate::{Console, FifoSink, Gx, PhysAddr};

/// Size of a 32 byte tile, and how many tiles hold one block of pixels.
#[derive(Clone, Copy)]
pub(crate) struct Tile {
    w_shift: u32,
    h_shift: u32,
    planes: u32,
}

impl Tile {
    const fn new(w_shift: u32, h_shift: u32, planes: u32) -> Self {
        Self {
            w_shift,
            h_shift,
            planes,
        }
    }

    pub const fn columns(self, width: u32) -> u32 {
        width.div_ceil(1 << self.w_shift)
    }

    pub const fn rows(self, height: u32) -> u32 {
        height.div_ceil(1 << self.h_shift)
    }

    /// Size of a row of tiles in units of 32 bytes.
    pub const fn stride(self, width: u32) -> u32 {
        self.columns(width) * self.planes
    }

    /// Size of an image in bytes.
    fn image_size(self, width: u16, height: u16, mipmap: bool, max_lod: u8) -> u32 {
        let (mut width, mut height) = (u32::from(width), u32::from(height));
        let levels = if mipmap { max_lod } else { 1 };
        let mut size = 0;
        for _ in 0..levels {
            size += self.stride(width) * self.rows(height) * 32;
            if mipmap && width == 1 && height == 1 {
                break;
            }
            width = (width >> 1).max(1);
            height = (height >> 1).max(1);
        }
        size
    }
}

impl TexFormat {
    pub(crate) const fn tile(self) -> Tile {
        match self {
            Self::I4 | Self::Ci4 | Self::Cmpr => Tile::new(3, 3, 1),
            Self::I8 | Self::Ia4 | Self::Ci8 | Self::Z8 => Tile::new(3, 2, 1),
            Self::Ia8 | Self::Rgb565 | Self::Rgb5a3 | Self::Ci14 | Self::Z16 => Tile::new(2, 2, 1),
            Self::Rgba8 | Self::Z24x8 => Tile::new(2, 2, 2),
        }
    }

    /// Whether the texture holds indices into a palette.
    pub const fn is_indexed(self) -> bool {
        matches!(self, Self::Ci4 | Self::Ci8 | Self::Ci14)
    }

    /// Returns the size of a texture in bytes.
    ///
    /// With `mipmap`, this is the size of the `max_lod` largest levels.
    #[doc(alias = "GX_GetTexBufferSize")]
    pub fn buffer_size(self, width: u16, height: u16, mipmap: bool, max_lod: u8) -> u32 {
        self.tile().image_size(width, height, mipmap, max_lod)
    }
}

impl CopyFormat {
    pub(crate) const fn tile(self) -> Tile {
        match self {
            Self::I4 | Self::R4 | Self::Z4 => Tile::new(3, 3, 1),
            Self::I8
            | Self::Ia4
            | Self::Ra4
            | Self::A8
            | Self::R8
            | Self::G8
            | Self::B8
            | Self::Z8
            | Self::Z8m
            | Self::Z8l => Tile::new(3, 2, 1),
            Self::Ia8
            | Self::Rgb565
            | Self::Rgb5a3
            | Self::Ra8
            | Self::Rg8
            | Self::Gb8
            | Self::Z16
            | Self::Z16l => Tile::new(2, 2, 1),
            Self::Rgba8 | Self::Yuva8 | Self::Z24x8 => Tile::new(2, 2, 2),
        }
    }

    /// Returns the size of a texture in bytes, see [`TexFormat::buffer_size`].
    pub fn buffer_size(self, width: u16, height: u16, mipmap: bool, max_lod: u8) -> u32 {
        self.tile().image_size(width, height, mipmap, max_lod)
    }
}

/// Reasons why the graphics processor can't use a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexError {
    /// The data doesn't start at a multiple of 32 bytes.
    Unaligned,
    /// The width or the height isn't in the range from 1 to 1024.
    Size,
    /// The format needs a palette, or a palette was given for a format without one.
    Palette,
}

impl fmt::Display for TexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unaligned => "texture data has to be aligned to 32 bytes",
            Self::Size => "textures are 1 to 1024 texels wide and high",
            Self::Palette => "only indexed formats have a palette",
        })
    }
}

impl core::error::Error for TexError {}

/// A texture in main memory with its filter settings.
///
/// The data has to stay in place while the graphics processor uses the texture, and has to be
/// written back from the data cache.
#[doc(alias = "GXTexObj", alias = "_gx_texobj")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexObj {
    filter: u32,
    lod: u32,
    size: u32,
    addr: u32,
    format: TexFormat,
    mipmap: bool,
    tlut: Option<TlutName>,
    user_data: usize,
}

/// The basic properties of a [`TexObj`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexInfo {
    pub data: PhysAddr,
    pub width: u16,
    pub height: u16,
    pub format: TexFormat,
    pub wrap_s: WrapMode,
    pub wrap_t: WrapMode,
    pub mipmap: bool,
}

const fn hw_min_filter(filter: MinFilter) -> u32 {
    match filter {
        MinFilter::Near => 0,
        MinFilter::Linear => 4,
        MinFilter::NearMipNear => 1,
        MinFilter::LinMipNear => 5,
        MinFilter::NearMipLin => 2,
        MinFilter::LinMipLin => 6,
    }
}

const fn wrap_mode(bits: u32) -> WrapMode {
    match bits {
        0 => WrapMode::Clamp,
        1 => WrapMode::Repeat,
        _ => WrapMode::Mirror,
    }
}

/// Converts a level of detail to fixed point with 4 fractional bits.
fn lod_bits(lod: f32) -> u32 {
    (lod.clamp(0.0, 10.0) * 16.0) as u32
}

impl TexObj {
    /// Describes a texture with a direct color format.
    ///
    /// Filters are linear. Textures with `mipmap` also filter between the levels, but the range of
    /// levels has to be set with [`set_lod`](Self::set_lod) or [`set_max_lod`](Self::set_max_lod).
    #[doc(alias = "GX_InitTexObj")]
    pub fn new(
        data: PhysAddr,
        width: u16,
        height: u16,
        format: TexFormat,
        wrap_s: WrapMode,
        wrap_t: WrapMode,
        mipmap: bool,
    ) -> Result<Self, TexError> {
        if format.is_indexed() {
            return Err(TexError::Palette);
        }
        Self::build(data, width, height, format, wrap_s, wrap_t, mipmap, None)
    }

    /// Describes a texture with an indexed format that uses the palette `tlut`.
    #[doc(alias = "GX_InitTexObjCI")]
    #[allow(clippy::too_many_arguments)]
    pub fn new_ci(
        data: PhysAddr,
        width: u16,
        height: u16,
        format: TexFormat,
        wrap_s: WrapMode,
        wrap_t: WrapMode,
        mipmap: bool,
        tlut: TlutName,
    ) -> Result<Self, TexError> {
        if !format.is_indexed() {
            return Err(TexError::Palette);
        }
        Self::build(
            data,
            width,
            height,
            format,
            wrap_s,
            wrap_t,
            mipmap,
            Some(tlut),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        data: PhysAddr,
        width: u16,
        height: u16,
        format: TexFormat,
        wrap_s: WrapMode,
        wrap_t: WrapMode,
        mipmap: bool,
        tlut: Option<TlutName>,
    ) -> Result<Self, TexError> {
        if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
            return Err(TexError::Size);
        }
        let min_filter = match (mipmap, tlut) {
            (false, _) => MinFilter::Linear,
            // Indices can't be blended between levels.
            (true, Some(_)) => MinFilter::LinMipNear,
            (true, None) => MinFilter::LinMipLin,
        };
        let mut obj = Self {
            filter: 0,
            lod: 0,
            size: field(format.bits(), 20, 4)
                | field(u32::from(height) - 1, 10, 10)
                | field(u32::from(width) - 1, 0, 10),
            addr: 0,
            format,
            mipmap,
            tlut,
            user_data: 0,
        };
        obj.set_wrap_mode(wrap_s, wrap_t);
        obj.set_filter_mode(min_filter, MagFilter::Linear);
        obj.set_data(data)?;
        Ok(obj)
    }

    /// Sets the filters and the level of detail.
    ///
    /// Levels are limited to the range from 0 to 10 and `bias` to the range from -4 to 3.99.
    /// `edge_lod` measures the level at the edges of the polygon, `max_aniso` needs it.
    #[doc(alias = "GX_InitTexObjLOD")]
    #[allow(clippy::too_many_arguments)]
    pub fn set_lod(
        &mut self,
        min_filter: MinFilter,
        mag_filter: MagFilter,
        min_lod: f32,
        max_lod: f32,
        bias: f32,
        bias_clamp: bool,
        edge_lod: bool,
        max_aniso: Anisotropy,
    ) {
        self.set_filter_mode(min_filter, mag_filter);
        self.set_min_lod(min_lod);
        self.set_max_lod(max_lod);
        self.set_lod_bias(bias);
        self.set_bias_clamp(bias_clamp);
        self.set_edge_lod(edge_lod);
        self.set_max_aniso(max_aniso);
    }

    /// Points the object at other data of the same size and format.
    #[doc(alias = "GX_InitTexObjData")]
    pub fn set_data(&mut self, data: PhysAddr) -> Result<(), TexError> {
        if !data.is_aligned() {
            return Err(TexError::Unaligned);
        }
        self.addr = data.block();
        Ok(())
    }

    /// Selects another palette. Only works for indexed formats.
    #[doc(alias = "GX_InitTexObjTlut")]
    pub fn set_tlut(&mut self, tlut: TlutName) -> Result<(), TexError> {
        *self.tlut.as_mut().ok_or(TexError::Palette)? = tlut;
        Ok(())
    }

    #[doc(alias = "GX_InitTexObjWrapMode")]
    pub fn set_wrap_mode(&mut self, s: WrapMode, t: WrapMode) {
        set(&mut self.filter, t.bits() << 2 | s.bits(), 0, 4);
    }

    #[doc(alias = "GX_InitTexObjFilterMode")]
    pub fn set_filter_mode(&mut self, min: MinFilter, mag: MagFilter) {
        set(&mut self.filter, hw_min_filter(min) << 1 | mag.bits(), 4, 4);
    }

    #[doc(alias = "GX_InitTexObjMinLOD")]
    pub fn set_min_lod(&mut self, lod: f32) {
        set(&mut self.lod, lod_bits(lod), 0, 8);
    }

    #[doc(alias = "GX_InitTexObjMaxLOD")]
    pub fn set_max_lod(&mut self, lod: f32) {
        set(&mut self.lod, lod_bits(lod), 8, 8);
    }

    #[doc(alias = "GX_InitTexObjLODBias")]
    pub fn set_lod_bias(&mut self, bias: f32) {
        set(&mut self.filter, wrap(32.0 * bias.clamp(-4.0, 3.99)), 9, 8);
    }

    /// Keeps a negative bias from sharpening surfaces that face the viewer.
    #[doc(alias = "GX_InitTexObjBiasClamp")]
    pub fn set_bias_clamp(&mut self, enable: bool) {
        set(&mut self.filter, enable.into(), 21, 1);
    }

    #[doc(alias = "GX_InitTexObjEdgeLOD")]
    pub fn set_edge_lod(&mut self, enable: bool) {
        set(&mut self.filter, (!enable).into(), 8, 1);
    }

    #[doc(alias = "GX_InitTexObjMaxAniso")]
    pub fn set_max_aniso(&mut self, aniso: Anisotropy) {
        set(&mut self.filter, aniso.bits(), 19, 2);
    }

    /// Stores a value for the application.
    #[doc(alias = "GX_InitTexObjUserData")]
    pub fn set_user_data(&mut self, data: usize) {
        self.user_data = data;
    }

    #[doc(alias = "GX_GetTexObjUserData")]
    pub fn user_data(&self) -> usize {
        self.user_data
    }

    #[doc(alias = "GX_GetTexObjFmt")]
    pub fn format(&self) -> TexFormat {
        self.format
    }

    #[doc(alias = "GX_GetTexObjMipMap")]
    pub fn mipmap(&self) -> bool {
        self.mipmap
    }

    #[doc(alias = "GX_GetTexObjData")]
    pub fn data(&self) -> PhysAddr {
        PhysAddr::new(self.addr << 5)
    }

    #[doc(alias = "GX_GetTexObjWrapS")]
    pub fn wrap_s(&self) -> WrapMode {
        wrap_mode(get(self.filter, 0, 2))
    }

    #[doc(alias = "GX_GetTexObjWrapT")]
    pub fn wrap_t(&self) -> WrapMode {
        wrap_mode(get(self.filter, 2, 2))
    }

    #[doc(alias = "GX_GetTexObjWidth")]
    pub fn width(&self) -> u16 {
        get(self.size, 0, 10) as u16 + 1
    }

    #[doc(alias = "GX_GetTexObjHeight")]
    pub fn height(&self) -> u16 {
        get(self.size, 10, 10) as u16 + 1
    }

    /// Returns the smallest and the largest level of detail.
    #[doc(alias = "GX_GetTexObjLOD")]
    pub fn lod(&self) -> (f32, f32) {
        (
            get(self.lod, 0, 8) as f32 / 16.0,
            get(self.lod, 8, 8) as f32 / 16.0,
        )
    }

    #[doc(alias = "GX_GetTexObjFilterMode")]
    pub fn filter_mode(&self) -> (MinFilter, MagFilter) {
        let hw = get(self.filter, 5, 3);
        let min = MinFilter::ALL
            .iter()
            .copied()
            .find(|&f| hw_min_filter(f) == hw);
        let mag = if get(self.filter, 4, 1) != 0 {
            MagFilter::Linear
        } else {
            MagFilter::Near
        };
        (min.unwrap_or(MinFilter::Near), mag)
    }

    /// Returns the palette of an indexed texture.
    pub fn tlut(&self) -> Option<TlutName> {
        self.tlut
    }

    #[doc(alias = "GX_GetTexObjAll")]
    pub fn info(&self) -> TexInfo {
        TexInfo {
            data: self.data(),
            width: self.width(),
            height: self.height(),
            format: self.format,
            wrap_s: self.wrap_s(),
            wrap_t: self.wrap_t(),
            mipmap: self.mipmap,
        }
    }
}

/// A part of texture memory, either a cache or a place for a whole texture.
#[doc(alias = "GXTexRegion", alias = "_gx_texreg", alias = "GXTexReg")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexRegion {
    even: u32,
    odd: u32,
    mipmap_32bit: bool,
}

impl TexRegion {
    /// Uses two areas of texture memory as caches, for even and odd levels of detail.
    ///
    /// Formats with 32 bits per texel use both for each level. `mipmap_32bit` tells that such a
    /// texture has levels of detail.
    #[doc(alias = "GX_InitTexCacheRegion")]
    pub fn cache(
        mipmap_32bit: bool,
        even: u32,
        even_size: TexCacheSize,
        odd: u32,
        odd_size: TexCacheSize,
    ) -> Self {
        let bits = |addr: u32, size: TexCacheSize| {
            let size = match size {
                TexCacheSize::Kb32 | TexCacheSize::None => 3,
                TexCacheSize::Kb128 => 4,
                TexCacheSize::Kb512 => 5,
            };
            field(addr >> 5, 0, 15) | size << 15 | size << 18
        };
        Self {
            even: bits(even, even_size),
            odd: bits(odd, odd_size),
            mipmap_32bit,
        }
    }

    /// Uses two areas of texture memory for a texture that
    /// [`preload_entire_texture`](Gx::preload_entire_texture) loads.
    ///
    /// The hardware doesn't check sizes. The levels of the texture have to fit.
    #[doc(alias = "GX_InitTexPreloadRegion")]
    pub fn preload(even: u32, odd: u32) -> Self {
        Self {
            even: field(even >> 5, 0, 15) | 1 << 21,
            odd: field(odd >> 5, 0, 15),
            mipmap_32bit: false,
        }
    }
}

/// Picks a [`TexRegion`] for a texture that gets loaded.
#[doc(alias = "GXTexRegionCallback")]
pub type TexRegionFn = fn(&TexObj, TexMapId) -> TexRegion;

/// A palette in main memory.
#[doc(alias = "GXTlutObj", alias = "_gx_tlutobj")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlutObj {
    addr: u32,
    format: TlutFormat,
    entries: u16,
}

impl TlutObj {
    #[doc(alias = "GX_InitTlutObj")]
    pub fn new(data: PhysAddr, format: TlutFormat, entries: u16) -> Result<Self, TexError> {
        if !data.is_aligned() {
            return Err(TexError::Unaligned);
        }
        Ok(Self {
            addr: data.block(),
            format,
            entries,
        })
    }

    pub fn data(&self) -> PhysAddr {
        PhysAddr::new(self.addr << 5)
    }

    pub fn format(&self) -> TlutFormat {
        self.format
    }

    pub fn entries(&self) -> u16 {
        self.entries
    }
}

/// A place for a palette in the upper half of texture memory.
#[doc(alias = "GXTlutRegion", alias = "_gx_tlutreg")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TlutRegion {
    config: u32,
}

impl TlutRegion {
    /// Describes a region at `addr`, which has to be 0x80000 or more. Loading a palette always
    /// copies `size` entries.
    #[doc(alias = "GX_InitTlutRegion")]
    pub fn new(addr: u32, size: TlutSize) -> Self {
        let offset = addr.wrapping_sub(0x80000) >> 9;
        Self {
            config: 0x65 << 24 | field(size.bits(), 10, 11) | field(offset, 0, 10),
        }
    }
}

/// Picks a [`TlutRegion`] for a palette name.
#[doc(alias = "GXTlutRegionCallback")]
pub type TlutRegionFn = fn(TlutName) -> TlutRegion;

/// How textures and palettes are placed in texture memory. Display lists don't restore this.
#[derive(Clone, Copy, Default)]
pub(crate) struct Placement {
    tex: Option<TexRegionFn>,
    tlut: Option<TlutRegionFn>,
    next_direct: u8,
    next_indexed: u8,
}

const KB32: TexCacheSize = TexCacheSize::Kb32;

/// The GameCube has a cache for each of the last 8 direct and the last 4 indexed textures.
fn gamecube_region(placement: &mut Placement, obj: &TexObj) -> TexRegion {
    let (even, odd) = if obj.format.is_indexed() {
        let i = u32::from(placement.next_indexed & 3) * 2;
        placement.next_indexed = placement.next_indexed.wrapping_add(1);
        (8 + i, 9 + i)
    } else {
        let i = u32::from(placement.next_direct & 7);
        placement.next_direct = placement.next_direct.wrapping_add(1);
        (i, 16 + i)
    };
    TexRegion::cache(false, even << 15, KB32, odd << 15, KB32)
}

/// The Wii has caches for each texture map, which depend on the format.
fn wii_region(obj: &TexObj, map: TexMapId) -> TexRegion {
    let map = map.bits();
    let low = map << 16;
    if obj.format.is_indexed() || (obj.format == TexFormat::Cmpr && !obj.mipmap) {
        return TexRegion::cache(false, low, KB32, low + 0x8000, KB32);
    }
    // The last four maps share the upper half with the first four.
    let shared = if obj.mipmap { 0 } else { (map >> 2) << 15 };
    let high = 0x8_0000 + ((map & 3) << 16) + shared;
    let (even, odd) = if map & 1 == 0 {
        (low, high)
    } else {
        (high, low)
    };
    TexRegion::cache(obj.mipmap, even, KB32, odd, KB32)
}

fn default_tlut_region(name: TlutName) -> TlutRegion {
    match name.bits() {
        i @ 0..16 => TlutRegion::new(0xc_0000 + (i << 13), TlutSize::Entries256),
        i => TlutRegion::new(0xe_0000 + ((i - 16) << 15), TlutSize::Entries1K),
    }
}

impl State {
    fn tex_region(&mut self, obj: &TexObj, map: TexMapId) -> TexRegion {
        match (self.placement.tex, self.console) {
            (Some(pick), _) => pick(obj, map),
            (None, Console::GameCube) => gamecube_region(&mut self.placement, obj),
            (None, Console::Wii) => wii_region(obj, map),
        }
    }
}

/// Returns the texture registers of a map. `reg` counts groups of four.
const fn map_reg(map: TexMapId, reg: u32) -> u32 {
    let map = map.bits();
    (0x80 + reg * 4 + (map & 3) + (map >> 2) * 0x20) << 24
}

impl<F: FifoSink> Gx<F> {
    /// Makes a texture available as `map`.
    #[doc(alias = "GX_LoadTexObj")]
    pub fn load_tex_obj(&mut self, obj: &TexObj, map: TexMapId) {
        let region = self.st.tex_region(obj, map);
        self.load_tex_obj_preloaded(obj, &region, map);
    }

    /// Makes a texture available as `map` and uses `region` of the texture memory for it.
    #[doc(alias = "GX_LoadTexObjPreloaded")]
    pub fn load_tex_obj_preloaded(&mut self, obj: &TexObj, region: &TexRegion, map: TexMapId) {
        for (reg, value) in [
            obj.filter,
            obj.lod,
            obj.size,
            region.even,
            region.odd,
            obj.addr,
        ]
        .iter()
        .enumerate()
        {
            self.bp(map_reg(map, reg as u32) | value);
        }
        if let Some(tlut) = obj.tlut {
            self.bp(map_reg(map, 6) | self.st.tlut_loaded[tlut as usize]);
        }
        self.st.tex_map_size[map as usize] = obj.size;
        self.st.tex_map_wrap[map as usize] = obj.filter;
        self.st.dirty |= dirty::SU_TEX;
    }

    /// Copies a texture with all levels of detail to texture memory.
    ///
    /// Levels alternate between the two halves of the region. Without `mipmap`, only the largest
    /// level gets copied.
    #[doc(alias = "GX_PreloadEntireTexture")]
    pub fn preload_entire_texture(&mut self, obj: &TexObj, region: &TexRegion) {
        let tile = obj.format.tile();
        let kind = match obj.format {
            TexFormat::Cmpr => 0,
            TexFormat::I4 | TexFormat::Ci4 => 1,
            TexFormat::Ci14 => 3,
            _ => 2,
        };
        let (width, height) = (u32::from(obj.width()), u32::from(obj.height()));
        let levels = if obj.mipmap {
            width.max(height).ilog2()
        } else {
            0
        };

        let mut addr = obj.addr;
        let mut halves = [region.even, region.odd];
        self.flush_texture_state();
        for level in 0..=levels {
            let count = tile.columns((width >> level).max(1)) * tile.rows((height >> level).max(1));
            let current = level as usize & 1;
            self.bp(0x60 << 24 | field(addr, 0, 24));
            self.bp(0x61 << 24 | field(halves[current], 0, 15));
            self.bp(0x62 << 24 | field(halves[current ^ 1], 0, 15));
            self.bp(0x63 << 24 | kind << 15 | field(count, 0, 15));

            addr += count * tile.planes;
            halves[current] += count;
            if tile.planes == 2 {
                halves[current ^ 1] += count;
            }
        }
        self.flush_texture_state();
    }

    /// Drops everything from the texture caches. Needed after texture data changed.
    #[doc(alias = "GX_InvalidateTexAll")]
    pub fn invalidate_tex_all(&mut self) {
        self.flush_texture_state();
        self.bp(0x6600_1000);
        self.bp(0x6600_1100);
        self.flush_texture_state();
    }

    /// Drops the cached texels of one region.
    #[doc(alias = "GX_InvalidateTexRegion")]
    pub fn invalidate_tex_region(&mut self, region: &TexRegion) {
        let log_size = |half: u32| [15, 18].map(|shift| get(half, shift, 3).saturating_sub(1));
        let ([even_w, even_h], [odd_w, odd_h]) = (log_size(region.even), log_size(region.odd));
        let (even, odd) = (even_w + even_h, odd_w + odd_h);
        let both = (even + odd).wrapping_sub(2);
        let command = |half: u32, size: u32| {
            let size = if region.mipmap_32bit { both } else { size };
            0x66 << 24 | field(size, 9, 4) | field(half >> 6, 0, 9)
        };
        self.flush_texture_state();
        self.bp(command(region.even, even));
        if odd_w != 0 {
            self.bp(command(region.odd, odd));
        }
        self.flush_texture_state();
    }

    /// Copies a palette to texture memory, under the name that textures use for it.
    #[doc(alias = "GX_LoadTlut")]
    pub fn load_tlut(&mut self, obj: &TlutObj, name: TlutName) {
        let region = self.st.placement.tlut.unwrap_or(default_tlut_region)(name);
        self.flush_texture_state();
        self.bp(0x64 << 24 | obj.addr);
        self.bp(region.config);
        self.flush_texture_state();
        self.st.tlut_loaded[name as usize] = obj.format.bits() << 10 | field(region.config, 0, 10);
    }

    /// Sets the function that places textures in texture memory, or the default one for `None`.
    /// Returns the previous one.
    #[doc(alias = "GX_SetTexRegionCallback")]
    pub fn set_tex_region_fn(&mut self, pick: Option<TexRegionFn>) -> Option<TexRegionFn> {
        core::mem::replace(&mut self.st.placement.tex, pick)
    }

    /// Sets the function that places palettes in texture memory, or the default one for `None`.
    /// Returns the previous one.
    #[doc(alias = "GX_SetTlutRegionCallback")]
    pub fn set_tlut_region_fn(&mut self, pick: Option<TlutRegionFn>) -> Option<TlutRegionFn> {
        core::mem::replace(&mut self.st.placement.tlut, pick)
    }

    /// Sets the size that a texture coordinate is scaled by, instead of the size of its map.
    ///
    /// `None` goes back to the size of the map.
    #[doc(alias = "GX_SetTexCoordScaleManually")]
    pub fn set_tex_coord_scale_manually(&mut self, coord: TexCoordId, size: Option<(u16, u16)>) {
        let i = coord as usize;
        set(
            &mut self.st.tex_coord_manual,
            size.is_some().into(),
            i as u32,
            1,
        );
        if let Some((s, t)) = size {
            set(
                &mut self.st.su_s_size[i],
                u32::from(s).wrapping_sub(1),
                0,
                16,
            );
            set(
                &mut self.st.su_t_size[i],
                u32::from(t).wrapping_sub(1),
                0,
                16,
            );
            self.bp(self.st.su_s_size[i]);
            self.bp(self.st.su_t_size[i]);
        }
    }

    /// Wraps a texture coordinate around a cylinder, so that it takes the short way.
    #[doc(alias = "GX_SetTexCoordCylWrap")]
    pub fn set_tex_coord_cyl_wrap(&mut self, coord: TexCoordId, s: bool, t: bool) {
        self.set_su_flags(coord, 17, s, t);
    }

    /// Turns on the range bias of a texture coordinate, which helps with repeating textures.
    ///
    /// Only lasts while the coordinate is
    /// [scaled manually](Self::set_tex_coord_scale_manually).
    #[doc(alias = "GX_SetTexCoordBias")]
    pub fn set_tex_coord_bias(&mut self, coord: TexCoordId, s: bool, t: bool) {
        self.set_su_flags(coord, 16, s, t);
    }

    fn set_su_flags(&mut self, coord: TexCoordId, bit: u32, s: bool, t: bool) {
        let i = coord as usize;
        set(&mut self.st.su_s_size[i], s.into(), bit, 1);
        set(&mut self.st.su_t_size[i], t.into(), bit, 1);
        if self.st.tex_coord_manual & 1 << i != 0 {
            self.bp(self.st.su_s_size[i]);
            self.bp(self.st.su_t_size[i]);
        }
    }
}
