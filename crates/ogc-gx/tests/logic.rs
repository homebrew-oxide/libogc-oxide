// SPDX-License-Identifier: Zlib
//! Tests for everything that is more than a register write: vertex checking, copy sizes, texture
//! sizes, light and scale math.

use ogc_gx::*;

const MODE: RenderMode = RenderMode::NTSC_480_INT_DF;

fn context() -> Gx<Vec<u8>> {
    let mut gx = Gx::new(Vec::new(), Console::GameCube, &MODE);
    gx.flush();
    gx.take_commands();
    gx
}

/// A context whose vertices are a position with three bytes and a 16 bit color.
fn small_vertices() -> Gx<Vec<u8>> {
    let mut gx = context();
    gx.set_vtx_descs([
        VtxDesc::Position(AttrInput::Direct),
        VtxDesc::Color0(AttrInput::Direct),
    ]);
    gx.set_vtx_attr_fmts(
        VtxFmt::Fmt0,
        [
            VtxAttrFmt::Position {
                count: PosCount::Xyz,
                ty: CompType::S8,
                frac: 0,
            },
            VtxAttrFmt::Color0 {
                count: ClrCount::Rgb,
                format: ColorFmt::Rgb565,
            },
        ],
    );
    gx.flush();
    gx.take_commands();
    gx
}

#[test]
fn missing_vertices_become_zeros() {
    let mut gx = small_vertices();
    let mut lines = gx.begin(Primitive::Lines, VtxFmt::Fmt0, 2);
    lines.position([1i8, -2, 3]);
    assert_eq!(lines.remaining(), 2);
    assert_eq!(lines.end(), Err(IncompletePrimitive { missing: 2 }));
    assert_eq!(
        gx.take_commands(),
        [0xa8, 0, 2, 1, 0xfe, 3, 0, 0, 0, 0, 0, 0, 0]
    );
}

#[test]
fn a_leaked_guard_does_not_break_the_stream() {
    let mut gx = small_vertices();
    let mut points = gx.begin(Primitive::Points, VtxFmt::Fmt0, 1);
    points.position([1i8, 2, 3]);
    std::mem::forget(points);
    gx.inv_vtx_cache();
    assert_eq!(gx.take_commands(), [0xb8, 0, 1, 1, 2, 3, 0, 0, 0x48]);

    std::mem::forget(gx.begin(Primitive::Points, VtxFmt::Fmt0, 1));
    assert_eq!(gx.into_fifo(), [0xb8, 0, 1, 0, 0, 0, 0, 0]);
}

#[test]
#[should_panic(expected = "expects Position as i8 (3 bytes) next, not Position as i16 (6 bytes)")]
fn wrong_component_type() {
    small_vertices()
        .begin(Primitive::Points, VtxFmt::Fmt0, 1)
        .position([1i16, 2, 3]);
}

#[test]
#[should_panic(expected = "expects Color as direct (2 bytes) next, not Color as direct (4 bytes)")]
fn wrong_color_size() {
    let mut gx = small_vertices();
    let mut points = gx.begin(Primitive::Points, VtxFmt::Fmt0, 1);
    points.position([1i8, 2, 3]);
    points.color(Color::WHITE);
}

#[test]
#[should_panic(expected = "all announced vertices are sent already")]
fn too_many_vertices() {
    let mut gx = small_vertices();
    let mut points = gx.begin(Primitive::Points, VtxFmt::Fmt0, 1);
    points.position([1i8, 2, 3]);
    points.color_u16(0xffff);
    points.position([1i8, 2, 3]);
}

#[test]
fn normal_layouts() {
    let mut gx = context();
    let send = |gx: &mut Gx<Vec<u8>>, input, count, normals: &[u8]| {
        gx.set_vtx_desc(VtxDesc::Nbt(input));
        gx.set_vtx_attr_fmt(
            VtxFmt::Fmt3,
            VtxAttrFmt::Normal {
                count,
                ty: NrmType::S8,
            },
        );
        gx.flush();
        gx.take_commands();
        let mut points = gx.begin(Primitive::Points, VtxFmt::Fmt3, 1);
        for &n in normals {
            match input {
                AttrInput::Direct => points.normal([n as i8; 3]),
                _ => points.normal_index(n),
            }
        }
        points.end().unwrap();
        gx.take_commands().len() - 3
    };
    assert_eq!(send(&mut gx, AttrInput::Direct, NrmCount::Xyz, &[1]), 3);
    assert_eq!(
        send(&mut gx, AttrInput::Direct, NrmCount::Nbt, &[1, 2, 3]),
        9
    );
    assert_eq!(send(&mut gx, AttrInput::Index8, NrmCount::Nbt, &[1]), 1);
    assert_eq!(
        send(&mut gx, AttrInput::Index8, NrmCount::Nbt3, &[1, 2, 3]),
        3
    );
    // Going back to one index has to drop the flag for three.
    assert_eq!(send(&mut gx, AttrInput::Index8, NrmCount::Nbt, &[1]), 1);
}

#[test]
fn every_texture_coordinate_has_its_own_format() {
    for (i, &coord) in TexCoordId::ALL.iter().enumerate() {
        let mut gx = context();
        let attr = |coord, ty| VtxAttrFmt::TexCoord {
            coord,
            count: TexCount::St,
            ty,
            frac: 31,
        };
        for &other in TexCoordId::ALL {
            gx.set_vtx_attr_fmt(VtxFmt::Fmt0, attr(other, CompType::F32));
        }
        gx.set_vtx_attr_fmt(VtxFmt::Fmt0, attr(coord, CompType::U8));
        gx.set_vtx_descs(
            TexCoordId::ALL
                .iter()
                .map(|&c| VtxDesc::TexCoord(c, AttrInput::Direct)),
        );
        let mut points = gx.begin(Primitive::Points, VtxFmt::Fmt0, 1);
        for j in 0..8 {
            if i == j {
                points.tex_coord([1u8, 2]);
            } else {
                points.tex_coord([1.0f32, 2.0]);
            }
        }
        points.end().unwrap();
    }
}

#[test]
fn colors() {
    let mut gx = context();
    gx.set_vtx_desc(VtxDesc::Color0(AttrInput::Direct));
    let format = VtxAttrFmt::Color0 {
        count: ClrCount::Rgb,
        format: ColorFmt::Rgb8,
    };
    gx.set_vtx_attr_fmt(VtxFmt::Fmt0, format);
    gx.flush();
    gx.take_commands();
    gx.begin(Primitive::Points, VtxFmt::Fmt0, 1)
        .color_rgb_f32([1.0, 0.5, 0.0]);
    assert_eq!(gx.take_commands()[3..], [255, 127, 0]);
}

fn target(addr: u32, len: u32) -> CopyTarget {
    // SAFETY: nothing runs the commands.
    unsafe { CopyTarget::new(PhysAddr::new(addr), len) }
}

#[test]
fn copies_check_the_target() {
    let mut gx = context();
    gx.set_disp_copy_src(0, 0, 640, 480);
    gx.set_disp_copy_dst(640);
    let needed = 640 * 480 * 2;
    assert_eq!(
        gx.copy_disp(&target(0x10, needed), true),
        Err(CopyError::Unaligned)
    );
    let small = target(0x20, needed - 1);
    assert_eq!(
        gx.copy_disp(&small, true),
        Err(CopyError::TooSmall { needed })
    );
    assert!(gx.take_commands().is_empty());
    assert_eq!(gx.copy_disp(&target(0x20, needed), true), Ok(()));

    // One field, every other line of the target. The last line is not followed by a gap.
    gx.set_disp_copy_dst(1280);
    gx.set_disp_copy_frame2field(CopyMode::InterlacedEven);
    let needed = needed - 1280;
    let small = target(0x20, needed - 1);
    assert_eq!(
        gx.copy_disp(&small, false),
        Err(CopyError::TooSmall { needed })
    );
    assert_eq!(gx.copy_disp(&target(0x20, needed), false), Ok(()));

    // 480 lines scaled to 574.
    gx.set_disp_copy_dst(640);
    gx.set_disp_copy_frame2field(CopyMode::Progressive);
    let lines = gx.set_disp_copy_y_scale(y_scale_factor(480, 574));
    assert_eq!(lines, 574);
    let needed = 640 * 2 * lines;
    let small = target(0x20, needed - 1);
    assert_eq!(
        gx.copy_disp(&small, false),
        Err(CopyError::TooSmall { needed })
    );
}

#[test]
fn texture_copies_check_the_target() {
    let mut gx = context();
    let mut needed = |width, height, format, mipmap| {
        gx.set_tex_copy_src(0, 0, width, height);
        gx.set_tex_copy_dst(if mipmap { width / 2 } else { width }, format, mipmap);
        let Err(CopyError::TooSmall { needed }) = gx.copy_tex(&target(0, 0), false) else {
            panic!("no space should be too small");
        };
        assert_eq!(gx.copy_tex(&target(0, needed), false), Ok(()));
        needed
    };
    assert_eq!(needed(64, 64, CopyFormat::I4, false), 64 * 64 / 2);
    assert_eq!(needed(64, 60, CopyFormat::Ra4, false), 64 * 60);
    assert_eq!(needed(64, 64, CopyFormat::Rgb565, true), 32 * 32 * 2);
    assert_eq!(needed(62, 62, CopyFormat::Yuva8, false), 64 * 64 * 4);
    assert_eq!(needed(64, 64, CopyFormat::Gb8, false), 64 * 64 * 2);
}

#[test]
fn texture_sizes() {
    use TexFormat::*;
    let sizes = [
        (I4, [896, 2752, 2816]),
        (I8, [1792, 5440, 5536]),
        (Ia4, [1792, 5440, 5536]),
        (Ia8, [3328, 10880, 10976]),
        (Rgb565, [3328, 10880, 10976]),
        (Rgb5a3, [3328, 10880, 10976]),
        (Rgba8, [6656, 21760, 21952]),
        (Cmpr, [896, 2752, 2816]),
        (Z8, [1792, 5440, 5536]),
        (Z16, [3328, 10880, 10976]),
        (Z24x8, [6656, 21760, 21952]),
        (Ci4, [896, 2752, 2816]),
        (Ci8, [1792, 5440, 5536]),
        (Ci14, [3328, 10880, 10976]),
    ];
    for (format, expected) in sizes {
        let got = [
            format.buffer_size(50, 30, false, 0),
            format.buffer_size(128, 32, true, 4),
            format.buffer_size(64, 64, true, 11),
        ];
        assert_eq!(got, expected, "{format:?}");
    }
    assert_eq!(CopyFormat::Rg8.buffer_size(16, 16, false, 0), 512);
}

#[test]
fn texture_objects() {
    use WrapMode::*;
    let data = PhysAddr::new(0x9000_0040);
    let new = |data, w, h, format| TexObj::new(data, w, h, format, Clamp, Mirror, true);
    assert_eq!(
        new(PhysAddr::new(0x8000_0010), 8, 8, TexFormat::I4),
        Err(TexError::Unaligned)
    );
    assert_eq!(new(data, 0, 8, TexFormat::I4), Err(TexError::Size));
    assert_eq!(new(data, 8, 1025, TexFormat::I4), Err(TexError::Size));
    assert_eq!(new(data, 8, 8, TexFormat::Ci8), Err(TexError::Palette));

    let mut obj = new(data, 1024, 17, TexFormat::Rgb565).unwrap();
    assert_eq!(
        obj.info(),
        TexInfo {
            data: PhysAddr::new(0x1000_0040),
            width: 1024,
            height: 17,
            format: TexFormat::Rgb565,
            wrap_s: Clamp,
            wrap_t: Mirror,
            mipmap: true,
        }
    );
    assert_eq!(obj.filter_mode(), (MinFilter::LinMipLin, MagFilter::Linear));
    for &min in MinFilter::ALL {
        obj.set_filter_mode(min, MagFilter::Near);
        assert_eq!(obj.filter_mode(), (min, MagFilter::Near));
    }
    obj.set_min_lod(1.25);
    obj.set_max_lod(99.0);
    assert_eq!(obj.lod(), (1.25, 10.0));
    obj.set_user_data(7);
    assert_eq!(obj.user_data(), 7);
    assert_eq!(obj.set_tlut(TlutName::Tlut1), Err(TexError::Palette));
}

/// Returns the values of the BP registers `reg` in a stream of BP writes.
fn bp_values(stream: &[u8], reg: u8) -> Vec<u32> {
    let (writes, rest) = stream.as_chunks::<5>();
    assert!(rest.is_empty());
    writes
        .iter()
        .filter(|w| w[0] == 0x61 && w[1] == reg)
        .map(|w| u32::from_be_bytes([0, w[2], w[3], w[4]]))
        .collect()
}

#[test]
fn preloaded_levels_do_not_overlap() {
    let data = PhysAddr::new(0);
    let region = TexRegion::preload(0x4_0000, 0xc_0000);
    let preload = |width, height, format| {
        let clamp = WrapMode::Clamp;
        let obj = TexObj::new(data, width, height, format, clamp, clamp, true).unwrap();
        let mut gx = context();
        gx.preload_entire_texture(&obj, &region);
        let stream = gx.take_commands();
        let [addr, first, second, tiles] =
            [0x60, 0x61, 0x62, 0x63].map(|reg| bp_values(&stream, reg));
        let tiles: Vec<_> = tiles.iter().map(|v| v & 0x7fff).collect();
        (addr, first, second, tiles)
    };
    // 32x16 texels with 8 bits: 16, 4, 1, 1, 1, 1 tiles.
    let (addr, first, _, tiles) = preload(32, 16, TexFormat::I8);
    assert_eq!(tiles, [16, 4, 1, 1, 1, 1]);
    assert_eq!(addr, [0, 16, 20, 21, 22, 23]);
    let (even, odd) = (0x2000, 0x6000);
    assert_eq!(first, [even, odd, even + 16, odd + 4, even + 17, odd + 5]);

    // Formats with 32 bits fill both halves at the same pace.
    let (addr, first, second, tiles) = preload(8, 8, TexFormat::Rgba8);
    assert_eq!(tiles, [4, 1, 1, 1]);
    assert_eq!(addr, [0, 8, 10, 12]);
    assert_eq!(first, [even, odd + 4, even + 5, odd + 6]);
    assert_eq!(second, [odd, even + 4, odd + 5, even + 6]);
}

#[test]
fn large_palettes_keep_their_size() {
    let mut gx = context();
    gx.set_tlut_region_fn(Some(|_| TlutRegion::new(0xc_0000, TlutSize::Entries16K)));
    let palette = TlutObj::new(PhysAddr::new(0x20), TlutFormat::Rgb565, 16384).unwrap();
    gx.load_tlut(&palette, TlutName::Big0);
    let stream = gx.take_commands();
    assert_eq!(bp_values(&stream, 0x64), [1]);
    assert_eq!(bp_values(&stream, 0x65), [1024 << 10 | 0x200]);
}

#[test]
fn custom_texture_regions() {
    let mut gx = context();
    let kb32 = TexCacheSize::Kb32;
    let pick: TexRegionFn = |_, map| {
        TexRegion::cache(
            false,
            0x8000 * map as u32,
            TexCacheSize::Kb32,
            0,
            TexCacheSize::Kb32,
        )
    };
    assert!(gx.set_tex_region_fn(Some(pick)).is_none());
    let clamp = WrapMode::Clamp;
    let data = PhysAddr::new(0x20);
    let obj = TexObj::new(data, 8, 8, TexFormat::I8, clamp, clamp, false).unwrap();
    gx.load_tex_obj(&obj, TexMapId::Map2);
    let by_callback = gx.take_commands();
    gx.load_tex_obj_preloaded(
        &obj,
        &TexRegion::cache(false, 0x1_0000, kb32, 0, kb32),
        TexMapId::Map2,
    );
    assert_eq!(gx.take_commands(), by_callback);
    assert!(gx.set_tex_region_fn(None).is_some());
}

#[test]
fn spot_lights() {
    let bits = [
        [0x3f80_0000, 0, 0],
        [0xc458_81a0, 0x447a_0000, 0],
        [0xc0ce_d9ea, 0x40ee_d9ea, 0],
        [0, 0xc0ce_d9ea, 0x40ee_d9ea],
        [0xbf7b_67ae, 0x42de_d9e8, 0xc25e_d9e8],
        [0xc340_feaa, 0x43cf_ec49, 0xc35e_d9e8],
        [0xc2a5_236e, 0x4340_feaa, 0xc2de_d9e8],
    ];
    let mut light = LightObj::default();
    for (&curve, expected) in SpotFn::ALL.iter().zip(bits) {
        light.set_spot(30.0, curve);
        for (got, want) in light.attn().0.into_iter().zip(expected.map(f32::from_bits)) {
            assert!(
                (got - want).abs() <= want.abs() * 1e-6,
                "{curve:?}: {got} is not {want}"
            );
        }
    }
    light.set_spot(91.0, SpotFn::Sharp);
    assert_eq!(light.attn().0, [1.0, 0.0, 0.0]);
}

#[test]
fn vertical_scales() {
    let bits = [
        ((480, 480), 0x3f7f_7777),
        ((480, 574), 0x3f99_1111),
        ((528, 480), 0x3f68_ba2f),
        ((264, 480), 0x3fe8_ba2f),
        ((240, 240), 0x3f80_0000),
        ((456, 448), 0x3f7b_823f),
        ((242, 528), 0x400b_1b81),
    ];
    for ((efb, xfb), expected) in bits {
        assert_eq!(
            y_scale_factor(efb, xfb).to_bits(),
            expected,
            "{efb} to {xfb}"
        );
    }
}

#[test]
fn overscan() {
    let got = adjust_for_overscan(&MODE, 16, 8);
    assert_eq!(
        (got.fb_width, got.efb_height, got.xfb_height),
        (608, 464, 464)
    );
    assert_eq!((got.vi_x_origin, got.vi_y_origin), (56, 8));
    assert_eq!((got.vi_width, got.vi_height), (608, 464));

    let got = adjust_for_overscan(&RenderMode::NTSC_480_PROG, 16, 8);
    assert_eq!((got.xfb_height, got.vi_height), (464, 448));

    let field = RenderMode {
        efb_height: 480,
        ..RenderMode::NTSC_240_INT
    };
    let got = adjust_for_overscan(&field, 16, 8);
    assert_eq!(
        (got.efb_height, got.xfb_height, got.vi_height),
        (448, 232, 464)
    );
}

#[test]
fn small_display_list_buffers() {
    let mut gx = context();
    let mut buf = [0; 31];
    let result = gx.record(&mut buf, |list| list.inv_vtx_cache());
    assert_eq!(result, Err(DisplayListOverflow { needed: 32 }));
    let mut buf = [0xcc; 40];
    let list = gx.record(&mut buf, |list| list.inv_vtx_cache()).unwrap();
    assert_eq!(list.as_bytes().len(), 32);
    assert_eq!(list.as_bytes()[..2], [0x48, 0]);
}

#[test]
fn constants_convert_from_numbers() {
    assert_eq!(TexFormat::try_from(0xe), Ok(TexFormat::Cmpr));
    assert_eq!(TexFormat::try_from(0x7), Err(0x7));
    assert_eq!(CopyFormat::try_from(0x26), Ok(CopyFormat::Yuva8));
}
