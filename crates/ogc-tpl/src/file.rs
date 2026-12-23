// SPDX-License-Identifier: Zlib

use alloc::vec::Vec;
use core::fmt;

use ogc_gx::{
    Anisotropy, MagFilter, MinFilter, PhysAddr, TexError, TexFormat, TexObj, TlutFormat, TlutName,
    TlutObj, WrapMode,
};

use crate::data::{Data, Source, load};

/// Offset of the descriptor table, which has two offsets for each image.
const DESCRIPTORS: u32 = 12;

/// Reasons why a TPL file can't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<E> {
    /// The source failed.
    Source(E),
    /// There is no image with this index.
    Index,
    /// A header has a value without a meaning, like an unknown format.
    Header(u32),
    /// The graphics processor can't use the image.
    Texture(TexError),
}

impl<E: fmt::Display> fmt::Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(e) => e.fmt(f),
            Self::Index => f.write_str("there is no such image"),
            Self::Header(value) => write!(f, "unknown header value {value:#x}"),
            Self::Texture(e) => e.fmt(f),
        }
    }
}

impl<E: core::error::Error> core::error::Error for Error<E> {}

/// Header of an image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Image {
    pub width: u16,
    pub height: u16,
    pub format: TexFormat,
    pub wrap_s: WrapMode,
    pub wrap_t: WrapMode,
    pub min_filter: MinFilter,
    pub mag_filter: MagFilter,
    pub lod_bias: f32,
    pub edge_lod: u8,
    pub min_lod: u8,
    /// The last level of detail. There is only one level if this is 0.
    pub max_lod: u8,
    pub unpacked: u8,
    /// Position of the texels in the file.
    pub data_offset: u32,
    pub palette: Option<Palette>,
}

impl Image {
    /// Returns the size of the texels with all levels of detail.
    fn data_size(&self) -> Result<usize, TexError> {
        if !(1..=1024).contains(&self.width) || !(1..=1024).contains(&self.height) {
            return Err(TexError::Size);
        }
        let mipmap = self.max_lod > 0;
        let levels = self.max_lod.saturating_add(1);
        Ok(self
            .format
            .buffer_size(self.width, self.height, mipmap, levels) as usize)
    }
}

/// Header of a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// Number of colors.
    pub entries: u16,
    pub format: TlutFormat,
    pub unpacked: u8,
    /// Position of the colors in the file.
    pub data_offset: u32,
}

const IMAGE_SIZE: usize = 36;
const PALETTE_SIZE: usize = 12;

struct RawImage {
    image: [u8; IMAGE_SIZE],
    palette: Option<[u8; PALETTE_SIZE]>,
}

fn u32_at(header: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(core::array::from_fn(|i| header[offset + i]))
}

fn u16_at(header: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([header[offset], header[offset + 1]])
}

impl RawImage {
    /// Interprets the headers, or returns the first value that makes no sense.
    fn parse(&self) -> Result<Image, u32> {
        let image = &self.image;
        let palette = self.palette.as_ref().map(|palette| {
            Ok::<_, u32>(Palette {
                entries: u16_at(palette, 0),
                unpacked: palette[2],
                format: u32_at(palette, 4).try_into()?,
                data_offset: u32_at(palette, 8),
            })
        });
        Ok(Image {
            height: u16_at(image, 0),
            width: u16_at(image, 2),
            format: u32_at(image, 4).try_into()?,
            data_offset: u32_at(image, 8),
            wrap_s: u32_at(image, 12).try_into()?,
            wrap_t: u32_at(image, 16).try_into()?,
            min_filter: u32_at(image, 20).try_into()?,
            mag_filter: u32_at(image, 24).try_into()?,
            lod_bias: f32::from_bits(u32_at(image, 28)),
            edge_lod: image[32],
            min_lod: image[33],
            max_lod: image[34],
            unpacked: image[35],
            palette: palette.transpose()?,
        })
    }
}

/// An open TPL file.
#[doc(alias = "TPLFile", alias = "_tplfile", alias = "TPL_CloseTPLFile")]
pub struct Tpl<S> {
    source: S,
    version: u32,
    images: Vec<RawImage>,
}

impl<'a, S: Source<'a>> Tpl<S> {
    /// Reads the headers of all images.
    ///
    /// Like libogc, this doesn't check the version number. Dropping the value closes the source.
    #[doc(alias = "TPL_OpenTPLFromFile", alias = "TPL_OpenTPLFromMemory")]
    pub fn open(mut source: S) -> Result<Self, Error<S::Error>> {
        let [version, count] = read_words(&mut source, 0)?;
        let mut images = Vec::new();
        for i in 0..count {
            // Offsets that wrap around fail in the source, a file can't have that many images.
            let descriptor = i.wrapping_mul(8).wrapping_add(DESCRIPTORS);
            let [image, palette] = read_words(&mut source, descriptor)?;
            images.push(RawImage {
                image: read(&mut source, image)?,
                palette: match palette {
                    0 => None,
                    offset => Some(read(&mut source, offset)?),
                },
            });
        }
        Ok(Self {
            source,
            version,
            images,
        })
    }

    /// Returns the version number, 0x0020AF30 in all known files.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// Returns the number of images.
    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    /// Returns the header of an image.
    #[doc(alias = "TPL_GetTextureInfo")]
    pub fn info(&self, index: usize) -> Result<Image, Error<S::Error>> {
        self.images
            .get(index)
            .ok_or(Error::Index)?
            .parse()
            .map_err(Error::Header)
    }

    /// Reads an image and its palette.
    ///
    /// Data that is in memory at a multiple of 32 bytes is used in place.
    pub fn load(&mut self, index: usize) -> Result<Texture<'a>, Error<S::Error>> {
        let image = self.info(index)?;
        let size = image.data_size().map_err(Error::Texture)?;
        let data = load(&mut self.source, image.data_offset, size).map_err(Error::Source)?;
        let palette = image
            .palette
            .map(|p| load(&mut self.source, p.data_offset, usize::from(p.entries) * 2))
            .transpose()
            .map_err(Error::Source)?;
        Ok(Texture {
            image,
            data,
            palette,
        })
    }
}

fn read<'a, S: Source<'a>, const N: usize>(
    source: &mut S,
    offset: u32,
) -> Result<[u8; N], Error<S::Error>> {
    let mut buf = [0; N];
    source.read_at(offset, &mut buf).map_err(Error::Source)?;
    Ok(buf)
}

fn read_words<'a, S: Source<'a>>(source: &mut S, offset: u32) -> Result<[u32; 2], Error<S::Error>> {
    let bytes: [u8; 8] = read(source, offset)?;
    Ok([u32_at(&bytes, 0), u32_at(&bytes, 4)])
}

/// An image with its texels in memory.
///
/// Has to live as long as the graphics processor uses the objects that it creates. Write
/// [`data`](Self::data) and [`palette_data`](Self::palette_data) back from the data cache before
/// loading them.
#[derive(Debug)]
pub struct Texture<'a> {
    image: Image,
    data: Data<'a>,
    palette: Option<Data<'a>>,
}

impl Texture<'_> {
    pub fn image(&self) -> &Image {
        &self.image
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn palette_data(&self) -> Option<&[u8]> {
        self.palette.as_deref()
    }

    /// Creates the texture object of an image without a palette.
    #[doc(alias = "TPL_GetTexture")]
    pub fn tex_obj(&self) -> Result<TexObj, TexError> {
        let Image {
            width,
            height,
            format,
            wrap_s,
            wrap_t,
            max_lod,
            ..
        } = self.image;
        let data = PhysAddr::of(self.data.as_ptr());
        let obj = TexObj::new(data, width, height, format, wrap_s, wrap_t, max_lod > 0)?;
        Ok(self.with_lod(obj))
    }

    /// Creates the texture object and the palette object of an image with an indexed format.
    ///
    /// The palette has to be loaded under the name `tlut`.
    #[doc(alias = "TPL_GetTextureCI")]
    pub fn tex_obj_ci(&self, tlut: TlutName) -> Result<(TexObj, TlutObj), TexError> {
        let (header, colors) = self
            .image
            .palette
            .zip(self.palette.as_ref())
            .ok_or(TexError::Palette)?;
        let palette = TlutObj::new(PhysAddr::of(colors.as_ptr()), header.format, header.entries)?;
        let Image {
            width,
            height,
            format,
            wrap_s,
            wrap_t,
            max_lod,
            ..
        } = self.image;
        let data = PhysAddr::of(self.data.as_ptr());
        let obj = TexObj::new_ci(
            data,
            width,
            height,
            format,
            wrap_s,
            wrap_t,
            max_lod > 0,
            tlut,
        )?;
        Ok((self.with_lod(obj), palette))
    }

    fn with_lod(&self, mut obj: TexObj) -> TexObj {
        let image = &self.image;
        if image.max_lod > 0 {
            // The header has no field for these, libogc derives them this way.
            let bias_clamp = image.lod_bias > 0.0;
            let edge_lod = bias_clamp;
            let max_aniso = match image.edge_lod & 3 {
                0 => Anisotropy::X1,
                1 => Anisotropy::X2,
                _ => Anisotropy::X4,
            };
            obj.set_lod(
                image.min_filter,
                image.mag_filter,
                image.min_lod.into(),
                image.max_lod.into(),
                image.lod_bias,
                bias_clamp,
                edge_lod,
                max_aniso,
            );
        }
        obj
    }
}
