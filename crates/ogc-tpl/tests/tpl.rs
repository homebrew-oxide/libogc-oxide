// SPDX-License-Identifier: Zlib

use ogc_gx::{
    Anisotropy, MagFilter, MinFilter, PhysAddr, TexError, TexFormat, TexObj, TlutFormat, TlutName,
    WrapMode,
};
use ogc_tpl::*;

const PALETTE: u32 = 0x100;
const PLAIN: u32 = 0x120;
const INDEXED: u32 = 0x1a0;

#[repr(align(32))]
struct Aligned([u8; 0x300]);

/// A file with an 8x8 RGB565 image that has two levels, and an 8x4 CI8 image.
fn file() -> Aligned {
    let mut file = Aligned(std::array::from_fn(|i| i as u8));
    let mut put = |offset: usize, words: &[u32]| {
        for (dest, word) in file.0[offset..].chunks_mut(4).zip(words) {
            dest.copy_from_slice(&word.to_be_bytes());
        }
    };
    put(0, &[0x0020_af30, 2, 12, 0x20, 0, 0x50, 0x80]);
    let bias = 0.5f32.to_bits();
    put(
        0x20,
        &[8 << 16 | 8, 4, PLAIN, 1, 2, 5, 1, bias, 0x0100_0100],
    );
    put(0x50, &[4 << 16 | 8, 9, INDEXED, 0, 1, 1, 0, 0, 0]);
    put(0x80, &[16 << 16, 1, PALETTE]);
    file
}

/// Behaves like a file, without access to the data in memory.
struct Disc<'a> {
    data: &'a [u8],
    reads: Vec<(u32, usize)>,
}

impl<'a> Source<'a> for Disc<'a> {
    type Error = UnexpectedEnd;

    fn read_at(&mut self, offset: u32, buf: &mut [u8]) -> Result<(), UnexpectedEnd> {
        self.reads.push((offset, buf.len()));
        self.data.read_at(offset, buf)
    }
}

fn is_aligned(data: &[u8]) -> bool {
    data.as_ptr().addr().is_multiple_of(32)
}

#[test]
fn headers() {
    let file = file();
    let tpl = Tpl::open(&file.0[..]).unwrap();
    assert_eq!(
        (tpl.version(), tpl.len(), tpl.is_empty()),
        (0x0020_af30, 2, false)
    );
    let expected = Image {
        width: 8,
        height: 8,
        format: TexFormat::Rgb565,
        wrap_s: WrapMode::Repeat,
        wrap_t: WrapMode::Mirror,
        min_filter: MinFilter::LinMipLin,
        mag_filter: MagFilter::Linear,
        lod_bias: 0.5,
        edge_lod: 1,
        min_lod: 0,
        max_lod: 1,
        unpacked: 0,
        data_offset: PLAIN,
        palette: None,
    };
    assert_eq!(tpl.info(0), Ok(expected));
    let indexed = tpl.info(1).unwrap();
    assert_eq!(
        (indexed.width, indexed.height, indexed.format),
        (8, 4, TexFormat::Ci8)
    );
    let palette = Palette {
        entries: 16,
        format: TlutFormat::Rgb565,
        unpacked: 0,
        data_offset: PALETTE,
    };
    assert_eq!(indexed.palette, Some(palette));
    assert_eq!(tpl.info(2), Err(Error::Index));
}

#[test]
fn textures_in_memory_are_used_in_place() {
    let file = file();
    let mut tpl = Tpl::open(&file.0[..]).unwrap();
    let texture = tpl.load(0).unwrap();
    // Four tiles and one for the 4x4 level.
    let expected = &file.0[PLAIN as usize..][..5 * 32];
    assert_eq!(texture.data().as_ptr(), expected.as_ptr());
    assert_eq!(texture.data(), expected);
    assert!(texture.palette_data().is_none());

    let data = PhysAddr::of(expected.as_ptr());
    let (s, t) = (WrapMode::Repeat, WrapMode::Mirror);
    let mut obj = TexObj::new(data, 8, 8, TexFormat::Rgb565, s, t, true).unwrap();
    let (min, mag) = (MinFilter::LinMipLin, MagFilter::Linear);
    obj.set_lod(min, mag, 0.0, 1.0, 0.5, true, true, Anisotropy::X2);
    assert_eq!(texture.tex_obj(), Ok(obj));
    assert_eq!(texture.tex_obj_ci(TlutName::Tlut0), Err(TexError::Palette));
}

#[test]
fn unaligned_files_are_copied() {
    let mut shifted = Aligned([0; 0x300]);
    let file = file();
    shifted.0[4..].copy_from_slice(&file.0[..0x2fc]);
    let mut tpl = Tpl::open(&shifted.0[4..]).unwrap();
    let texture = tpl.load(0).unwrap();
    assert!(is_aligned(texture.data()));
    assert_eq!(texture.data(), &file.0[PLAIN as usize..][..5 * 32]);
    assert!(texture.tex_obj().is_ok());
}

#[test]
fn textures_from_disc() {
    let file = file();
    let mut tpl = Tpl::open(Disc {
        data: &file.0,
        reads: Vec::new(),
    })
    .unwrap();
    // Loading an image again works, too.
    for _ in 0..2 {
        let texture = tpl.load(1).unwrap();
        assert!(is_aligned(texture.data()) && is_aligned(texture.palette_data().unwrap()));
        assert_eq!(texture.data(), &file.0[INDEXED as usize..][..32]);
        assert_eq!(
            texture.palette_data().unwrap(),
            &file.0[PALETTE as usize..][..32]
        );

        let (obj, palette) = texture.tex_obj_ci(TlutName::Tlut3).unwrap();
        assert_eq!(obj.data(), PhysAddr::of(texture.data().as_ptr()));
        assert_eq!((obj.tlut(), obj.mipmap()), (Some(TlutName::Tlut3), false));
        assert_eq!(
            (palette.format(), palette.entries()),
            (TlutFormat::Rgb565, 16)
        );
        assert_eq!(texture.tex_obj(), Err(TexError::Palette));
    }
}

#[test]
fn broken_files() {
    let open = |data: &[u8]| Tpl::open(data).map(|tpl| tpl.len());
    assert_eq!(open(&[]), Err(Error::Source(UnexpectedEnd)));
    // The number of images is far more than the file can hold.
    let mut many = file();
    many.0[4..8].fill(0xff);
    assert!(open(&many.0).is_err());

    let mut unknown = file();
    unknown.0[0x27] = 7;
    let mut tpl = Tpl::open(&unknown.0[..]).unwrap();
    assert_eq!(tpl.load(0).unwrap_err(), Error::Header(7));
    assert!(tpl.load(1).is_ok());

    let mut large = file();
    large.0[0x20..0x24].fill(0xff);
    let error = Tpl::open(&large.0[..]).unwrap().load(0).unwrap_err();
    assert_eq!(error, Error::Texture(TexError::Size));

    let file = file();
    let mut tpl = Tpl::open(&file.0[..PLAIN as usize + 5 * 32 - 1]).unwrap();
    assert_eq!(tpl.load(0).unwrap_err(), Error::Source(UnexpectedEnd));
}

#[test]
fn conversion_to_tiles() {
    // Every pixel holds its position, the line in the high byte.
    let stride = 10;
    let src: Vec<u16> = (0..9 * stride)
        .map(|i| ((i / stride) << 8) | (i % stride))
        .collect();
    let mut dst = [0xffff; 70];
    make_texture_565(&src, stride.into(), &mut dst, 9, 8);
    let tile = |x: u16, y: u16| (0..16).map(move |i| (y + i / 4) << 8 | (x + i % 4));
    let expected: Vec<u16> = tile(0, 0)
        .chain(tile(4, 0))
        .chain(tile(0, 4))
        .chain(tile(4, 4))
        .collect();
    assert_eq!(dst[..64], expected);
    assert_eq!(dst[64..], [0xffff; 6]);

    make_texture_565(&[], 512, &mut [], 3, 100);
}
