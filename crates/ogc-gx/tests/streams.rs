// SPDX-License-Identifier: Zlib
//! Compares the command stream with `streams.txt`, which holds what libogc sends for the same
//! calls. Every scenario starts right after `GX_Init`.

use ogc_gx::*;

const C1: Color = Color::new(0x11, 0x22, 0x33, 0x44);
const MODE: RenderMode = RenderMode::NTSC_480_INT_DF;
const M34: [[f32; 4]; 3] = [
    [1.5, 2.0, 3.0, 4.0],
    [5.0, 6.25, 7.0, 8.0],
    [9.0, 10.0, -11.0, 12.0],
];
const PERSP: [[f32; 4]; 4] = [
    [1.2, 0.0, 0.1, 0.0],
    [0.0, 1.6, 0.2, 0.0],
    [0.0, 0.0, -0.01, -1.01],
    [0.0, 0.0, -1.0, 0.0],
];
const ORTHO: [[f32; 4]; 4] = [
    [0.003125, 0.0, 0.0, -1.0],
    [0.0, -0.004, 0.0, 1.0],
    [0.0, 0.0, -0.01, -1.0],
    [0.0, 0.0, 0.0, 1.0],
];
const TEXELS: PhysAddr = PhysAddr::new(0x8065_4320);

type Encoder = Gx<Vec<u8>>;

fn context(console: Console) -> Encoder {
    Gx::new(Vec::new(), console, &MODE)
}

fn expected(console: Console, name: &str) -> &'static str {
    let prefix = if console == Console::GameCube {
        "gc/"
    } else {
        "wii/"
    };
    include_str!("streams.txt")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(key, _)| key.strip_prefix(prefix).unwrap_or(key) == name)
        .unwrap_or_else(|| panic!("no stream called {name}"))
        .1
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Shows the place where two streams part instead of thousands of digits.
#[track_caller]
fn assert_stream(console: Console, name: &str, got: &str, want: &str) {
    if got == want {
        return;
    }
    let at = got
        .bytes()
        .zip(want.bytes())
        .take_while(|(a, b)| a == b)
        .count()
        / 2
        * 2;
    let window = |s: &str| {
        let start = at.saturating_sub(40);
        s[start.min(s.len())..(at + 60).min(s.len())].to_owned()
    };
    panic!(
        "{console:?}/{name} differs at byte {}, lengths {} and {}\n got ..{}\nwant ..{}",
        at / 2,
        got.len() / 2,
        want.len() / 2,
        window(got),
        window(want),
    );
}

#[track_caller]
fn check(name: &str, commands: impl Fn(&mut Encoder)) {
    for console in [Console::GameCube, Console::Wii] {
        let mut gx = context(console);
        gx.take_commands();
        commands(&mut gx);
        assert_stream(
            console,
            name,
            &hex(&gx.take_commands()),
            expected(console, name),
        );
    }
}

struct Signal(Vec<&'static str>);

impl DrawDoneSignal for Signal {
    fn arm(&mut self) {
        self.0.push("arm");
    }

    fn wait(&mut self) {
        self.0.push("wait");
    }
}

struct NoRegs;

impl PixelRegs for NoRegs {
    fn pe(&self, _: PeReg) -> u16 {
        unreachable!()
    }
    fn set_pe(&mut self, _: PeReg, _: u16) {
        unreachable!()
    }
    fn efb(&self, _: u32) -> u32 {
        unreachable!()
    }
    fn set_efb(&mut self, _: u32, _: u32) {
        unreachable!()
    }
}

impl GpRegs for NoRegs {
    fn cp(&self, _: CpReg) -> u16 {
        unreachable!()
    }
    fn set_cp(&mut self, reg: CpReg, _: u16) {
        assert_eq!(reg, CpReg::PerfSelect);
    }
    fn pi(&self, _: PiReg) -> u32 {
        unreachable!()
    }
    fn set_pi(&mut self, _: PiReg, _: u32) {
        unreachable!()
    }
    fn mi(&self, _: MiReg) -> u16 {
        unreachable!()
    }
    fn sync(&mut self) {}
    fn delay(&mut self, _: u32) {}
    fn reset_write_gather_pipe(&mut self) {}
}

fn target(addr: u32) -> CopyTarget {
    // SAFETY: nothing runs the commands.
    unsafe { CopyTarget::new(PhysAddr::new(addr), u32::MAX) }
}

fn texture(
    width: u16,
    height: u16,
    format: TexFormat,
    s: WrapMode,
    t: WrapMode,
    mip: bool,
) -> TexObj {
    TexObj::new(TEXELS, width, height, format, s, t, mip).unwrap()
}

fn clamped(width: u16, height: u16, format: TexFormat) -> TexObj {
    texture(
        width,
        height,
        format,
        WrapMode::Clamp,
        WrapMode::Clamp,
        false,
    )
}

#[test]
fn init() {
    for console in [Console::GameCube, Console::Wii] {
        let stream = context(console).into_fifo();
        assert_stream(console, "init", &hex(&stream), expected(console, "init"));
    }
}

#[test]
fn pixel_engine() {
    check("copy_clear", |gx| gx.set_copy_clear(C1, 0xff12_3456));
    check("z_mode", |gx| {
        gx.set_z_mode(false, Compare::GreaterEqual, true);
        gx.set_z_mode(true, Compare::Less, false);
        gx.set_z_comp_loc(false);
        gx.set_z_comp_loc(true);
    });
    check("blend", |gx| {
        use {BlendMode as B, DstFactor as D, LogicOp as L, SrcFactor as S};
        gx.set_blend_mode(B::Blend, S::DstColor, D::InvSrcAlpha, L::NoOp);
        gx.set_blend_mode(B::Logic, S::One, D::Zero, L::Xor);
        gx.set_blend_mode(B::Subtract, S::InvDstAlpha, D::InvSrcColor, L::Set);
        gx.set_blend_mode(B::None, S::One, D::Zero, L::Copy);
        gx.set_color_update(false);
        gx.set_alpha_update(false);
        gx.set_dither(false);
        gx.set_dst_alpha(Some(0x7f));
    });
    check("pixel_fmt", |gx| {
        for (i, &format) in PixelFmt::ALL.iter().enumerate() {
            gx.set_pixel_fmt(format, ZFmt::ALL[i & 3]);
        }
        gx.flush();
    });
    check("fields", |gx| {
        gx.set_field_mask(true, false);
        gx.set_field_mask(false, true);
        gx.set_field_mode(true, true);
        gx.set_field_mode(false, false);
    });
    check("z_texture", |gx| {
        gx.set_z_texture(ZTexOp::Add, TexFormat::Z8, 0xff00_0123);
        gx.set_z_texture(ZTexOp::Replace, TexFormat::Z16, 1);
        gx.set_z_texture(ZTexOp::Replace, TexFormat::Z24x8, 2);
    });
    check("syncs", |gx| {
        gx.pix_mode_sync();
        gx.tex_mode_sync();
        gx.clear_bounding_box();
        gx.inv_vtx_cache();
        gx.invalidate_tex_all();
        gx.clear_vcache_metric();
        gx.init_xf_ras_metric();
    });
    check("draw_sync", |gx| {
        let mut signal = Signal(Vec::new());
        gx.set_draw_sync(0xbeef);
        gx.set_draw_done(&mut signal);
        gx.draw_done(&mut signal);
        assert_eq!(signal.0, ["arm", "arm", "wait"]);
    });
    check("raster", |gx| {
        gx.set_cull_mode(CullMode::None);
        gx.set_co_planar(true);
        gx.set_cull_mode(CullMode::Front);
        gx.flush();
        gx.set_cull_mode(CullMode::All);
        gx.flush();
        gx.set_line_width(24, TexOffset::Half);
        gx.set_point_size(48, TexOffset::One);
        gx.enable_tex_offsets(TexCoordId::Coord5, true, false);
        gx.enable_tex_offsets(TexCoordId::Coord5, false, true);
    });
    check("misc", |gx| {
        gx.set_misc(Misc::XfFlush(true));
        gx.flush();
        gx.set_misc(Misc::XfFlush(false));
        gx.flush();
    });
}

#[test]
fn copies() {
    check("copy_filter", |gx| {
        let pattern = core::array::from_fn(|i| [i as u8, 11 - i as u8]);
        gx.set_copy_filter(Some(&pattern), Some(&[1, 2, 3, 40, 5, 6, 7]));
        gx.set_copy_filter(None, None);
    });
    check("copy_disp", |gx| {
        gx.set_disp_copy_src(16, 8, 640, 456);
        gx.set_disp_copy_dst(656);
        assert_eq!(gx.set_disp_copy_y_scale(1.2), 547);
        gx.set_copy_clamp(CopyClamp::Top);
        gx.set_disp_copy_gamma(Gamma::Gamma2_2);
        gx.set_disp_copy_frame2field(CopyMode::InterlacedOdd);
        gx.copy_disp(&target(0xc034_5680), true).unwrap();
        gx.copy_disp(&target(0x9034_5680), false).unwrap();
        gx.set_pixel_fmt(PixelFmt::Z24, ZFmt::Linear);
        gx.copy_disp(&target(0x8034_5680), false).unwrap();
    });
    check("copy_tex", |gx| {
        gx.set_tex_copy_src(2, 4, 320, 240);
        gx.set_tex_copy_dst(320, CopyFormat::Rgb565, false);
        gx.copy_tex(&target(0x8040_0000), true).unwrap();
        gx.set_tex_copy_dst(160, CopyFormat::I8, true);
        gx.copy_tex(&target(0x8040_0020), false).unwrap();
        gx.set_tex_copy_dst(320, CopyFormat::Z24x8, false);
        gx.copy_tex(&target(0x8040_0040), false).unwrap();
        gx.set_tex_copy_dst(320, CopyFormat::Rgba8, false);
        gx.copy_tex(&target(0x8040_0060), false).unwrap();
    });
    check("tex_copy_formats", |gx| {
        use CopyFormat::*;
        gx.set_tex_copy_src(0, 0, 64, 64);
        for format in [
            I4, I8, Ia4, Ia8, Rgb565, Rgb5a3, Rgba8, R4, Ra4, Ra8, A8, R8, G8, B8, Rg8, Gb8, Z8,
            Z16, Z24x8, Z4, Z8m, Z8l, Z16l,
        ] {
            gx.set_tex_copy_dst(61, format, false);
            gx.copy_tex(&target(0x8040_0000), false).unwrap();
        }
    });
}

#[test]
fn transforms() {
    check("viewport", |gx| {
        gx.set_viewport(10.0, 20.0, 640.0, 480.0, 0.0, 1.0);
        gx.set_viewport_jitter(0.0, 0.0, 320.0, 240.0, 0.25, 0.75, false);
        gx.set_clip_mode(ClipMode::Disable);
    });
    check("scissor", |gx| {
        gx.set_scissor(4, 6, 100, 200);
        gx.set_scissor_box_offset(-20, 30);
    });
    check("projection", |gx| {
        gx.load_projection_mtx(&PERSP, Projection::Perspective);
        gx.load_projection_mtx(&ORTHO, Projection::Orthographic);
    });
    check("matrices", |gx| {
        gx.load_pos_mtx_imm(&M34, PosMtx::Mtx3);
        gx.load_pos_mtx_idx(5, PosMtx::Mtx9);
        gx.load_nrm_mtx_imm(&M34, PosMtx::Mtx2);
        let m33 = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.5]];
        gx.load_nrm_mtx_imm_3x3(&m33, PosMtx::Mtx4);
        gx.load_nrm_mtx_idx_3x3(300, PosMtx::Mtx1);
        gx.load_tex_mtx_imm(&M34, TexMtx::Mtx1, MtxType::Mtx2x4);
        gx.load_tex_mtx_imm(&M34, TexMtx::Mtx9, MtxType::Mtx3x4);
        gx.load_tex_mtx_imm(&M34, PostMtx::Mtx3, MtxType::Mtx3x4);
        gx.load_tex_mtx_idx(7, TexMtx::Mtx2, MtxType::Mtx2x4);
        gx.load_tex_mtx_idx(8, PostMtx::Mtx5, MtxType::Mtx3x4);
        gx.set_current_mtx(PosMtx::Mtx6);
        gx.flush();
    });
}

#[test]
fn texture_coordinates() {
    use {TexCoordId::*, TexGenSrc as Src, TexGenType as Gen};
    const NONE: TexMtx = TexMtx::Identity;
    check("tex_gens", |gx| {
        gx.set_num_tex_gens(8);
        gx.set_tex_coord_gen(Coord0, Gen::Mtx3x4, Src::Position, TexMtx::Mtx0);
        gx.set_tex_coord_gen(Coord1, Gen::Mtx2x4, Src::Tex3, NONE);
        let (kind, src) = (Gen::Mtx3x4, Src::Normal);
        gx.set_tex_coord_gen2(Coord2, kind, src, TexMtx::Mtx4, true, PostMtx::Mtx7);
        gx.set_tex_coord_gen(Coord3, Gen::Bump2, Src::TexCoord1, NONE);
        gx.set_tex_coord_gen(Coord4, Gen::Srtg, Src::Color0, NONE);
        gx.set_tex_coord_gen(Coord5, Gen::Srtg, Src::Color1, NONE);
        gx.set_tex_coord_gen(Coord6, Gen::Mtx2x4, Src::Binormal, PosMtx::Mtx0);
        gx.set_tex_coord_gen(Coord7, Gen::Mtx2x4, Src::Tangent, TexMtx::Mtx9);
        gx.flush();
    });
    check("tex_gen_sources", |gx| {
        for &src in Src::ALL {
            for kind in [Gen::Mtx2x4, Gen::Bump7, Gen::Srtg] {
                gx.set_tex_coord_gen(Coord1, kind, src, NONE);
                gx.flush();
            }
        }
    });
    check("tex_coord_scale", |gx| {
        gx.set_tex_coord_scale_manually(Coord3, Some((256, 64)));
        gx.set_tex_coord_cyl_wrap(Coord3, true, false);
        gx.set_tex_coord_bias(Coord3, false, true);
        gx.set_tex_coord_scale_manually(Coord3, None);
        gx.set_tex_coord_cyl_wrap(Coord3, false, true);
        gx.enable_tex_offsets(Coord3, false, false);
    });
}

#[test]
fn lighting() {
    check("chans", |gx| {
        gx.set_num_chans(2);
        let lights = Light::Light0 | Light::Light5 | Light::Light7;
        for (i, &chan) in ColorChannel::ALL.iter().enumerate() {
            let (vertex, register) = (ColorSrc::Vertex, ColorSrc::Register);
            let (diffuse, attn) = (DiffuseFn::Clamp, AttnFn::ALL[i % 3]);
            gx.set_chan_ctrl(chan, i & 1 != 0, vertex, register, lights, diffuse, attn);
            let i = i as u8;
            let color = Color::new(i, i + 16, i + 32, i + 48);
            gx.set_chan_amb_color(chan, color);
            gx.set_chan_mat_color(
                chan,
                Color {
                    r: 0x80 | i,
                    ..color
                },
            );
            gx.flush();
        }
    });
    for console in [Console::GameCube, Console::Wii] {
        let mut gx = context(console);
        gx.take_commands();
        let mut light = LightObj::default();
        light.set_pos([1.0, 2.0, 3.0]);
        light.set_dir([4.0, 5.0, 6.0]);
        light.set_color(C1);
        light.set_attn([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
        gx.load_light_obj(&light, Light::Light0);
        light.set_attn_a([7.0, 8.0, 9.0]);
        light.set_attn_k([10.0, 11.0, 12.0]);
        gx.load_light_obj(&light, Light::Light7);
        light.set_shininess(32.0);
        gx.load_light_obj(&light, Light::Light3);
        gx.load_light_obj_idx(0x1234, Light::Light4);
        light.set_specular_dir_ha(console, [0.5, 0.25, -1.0], [0.1, 0.2, 0.3]);
        gx.load_light_obj(&light, Light::Light1);
        light.set_specular_dir(console, [0.0, 0.6, -0.8]);
        gx.load_light_obj(&light, Light::Light1);
        let stream = hex(&gx.take_commands());
        assert_stream(console, "lights", &stream, expected(console, "lights"));
    }
    check("light_attn", |gx| {
        let mut light = LightObj::default();
        for &curve in DistAttnFn::ALL {
            light.set_dist_attn(10.0, 0.5, curve);
            gx.load_light_obj(&light, Light::Light0);
        }
        light.set_dist_attn(-1.0, 0.5, DistAttnFn::Steep);
        gx.load_light_obj(&light, Light::Light0);
        light.set_dist_attn(1.0, 1.0, DistAttnFn::Steep);
        gx.load_light_obj(&light, Light::Light0);
    });
}

#[test]
fn vertex_formats() {
    check("arrays", |gx| {
        use VtxArray::*;
        let arrays = [
            Position, Normal, Color0, Color1, Tex0, Tex7, PosMtx, NrmMtx, TexMtx, Light, Normal,
        ];
        for (i, array) in arrays.into_iter().enumerate() {
            let i = i as u32;
            gx.set_array(array, PhysAddr::new(0x8000_1000 + i * 4), 12 + i as u8);
        }
    });
    check("vtx_desc", |gx| {
        let matrices = TexCoordId::ALL.iter().map(|&c| VtxDesc::TexMtxIdx(c, true));
        let index = AttrInput::Index16;
        let coords = TexCoordId::ALL.iter().map(|&c| VtxDesc::TexCoord(c, index));
        let descs = [VtxDesc::PosMtxIdx(true)]
            .into_iter()
            .chain(matrices)
            .chain([VtxDesc::Position(index), VtxDesc::Normal(index)])
            .chain([VtxDesc::Color0(index), VtxDesc::Color1(index)])
            .chain(coords);
        for desc in descs {
            gx.clear_vtx_desc();
            gx.set_vtx_desc(desc);
            assert!(gx.vtx_descs().eq([desc]));
            gx.flush();
        }
        gx.set_vtx_descs([
            VtxDesc::Nbt(AttrInput::Index8),
            VtxDesc::Color0(AttrInput::Direct),
            VtxDesc::Color1(AttrInput::Direct),
            VtxDesc::TexCoord(TexCoordId::Coord2, AttrInput::Index8),
        ]);
        gx.flush();
        gx.set_vtx_desc(VtxDesc::Nbt(AttrInput::None));
        gx.flush();
    });
    check("vtx_fmt", |gx| {
        use {CompType::*, VtxFmt::*};
        let position = |count, ty, frac| VtxAttrFmt::Position { count, ty, frac };
        let normal = |count, ty| VtxAttrFmt::Normal { count, ty };
        gx.set_vtx_attr_fmt(Fmt0, position(PosCount::Xy, S16, 3));
        gx.set_vtx_attr_fmt(Fmt1, position(PosCount::Xyz, F32, 0));
        gx.set_vtx_attr_fmt(Fmt1, normal(NrmCount::Xyz, NrmType::S8));
        gx.set_vtx_attr_fmt(Fmt2, normal(NrmCount::Nbt, NrmType::S16));
        gx.set_vtx_attr_fmt(Fmt3, normal(NrmCount::Nbt3, NrmType::F32));
        gx.set_vtx_attr_fmts(
            Fmt4,
            [
                VtxAttrFmt::Color0 {
                    count: ClrCount::Rgb,
                    format: ColorFmt::Rgb565,
                },
                VtxAttrFmt::Color1 {
                    count: ClrCount::Rgba,
                    format: ColorFmt::Rgba8,
                },
            ],
        );
        gx.set_vtx_attr_fmts(
            Fmt5,
            [
                VtxAttrFmt::Color0 {
                    count: ClrCount::Rgba,
                    format: ColorFmt::Rgba6,
                },
                VtxAttrFmt::Color1 {
                    count: ClrCount::Rgb,
                    format: ColorFmt::Rgbx8,
                },
            ],
        );
        for (i, &coord) in TexCoordId::ALL.iter().enumerate() {
            let frac = i as u8;
            let tex = |count, ty, frac| VtxAttrFmt::TexCoord {
                coord,
                count,
                ty,
                frac,
            };
            gx.set_vtx_attr_fmt(Fmt6, tex(TexCount::St, U16, frac + 1));
            gx.set_vtx_attr_fmt(
                Fmt7,
                tex(TexCount::ALL[i & 1], CompType::ALL[i % 5], 31 - frac),
            );
        }
        gx.flush();
    });
}

#[test]
fn primitives() {
    check("quad", |gx| {
        gx.clear_vtx_desc();
        gx.set_vtx_descs([
            VtxDesc::PosMtxIdx(true),
            VtxDesc::Position(AttrInput::Direct),
            VtxDesc::Normal(AttrInput::Index8),
            VtxDesc::Color0(AttrInput::Direct),
            VtxDesc::TexCoord(TexCoordId::Coord0, AttrInput::Direct),
            VtxDesc::TexCoord(TexCoordId::Coord1, AttrInput::Index16),
        ]);
        let tex = |coord, ty, frac| VtxAttrFmt::TexCoord {
            coord,
            count: TexCount::St,
            ty,
            frac,
        };
        gx.set_vtx_attr_fmts(
            VtxFmt::Fmt1,
            [
                VtxAttrFmt::Position {
                    count: PosCount::Xyz,
                    ty: CompType::F32,
                    frac: 0,
                },
                VtxAttrFmt::Normal {
                    count: NrmCount::Xyz,
                    ty: NrmType::F32,
                },
                VtxAttrFmt::Color0 {
                    count: ClrCount::Rgba,
                    format: ColorFmt::Rgba8,
                },
                tex(TexCoordId::Coord0, CompType::S16, 8),
                tex(TexCoordId::Coord1, CompType::F32, 0),
            ],
        );
        let mut quad = gx.begin(Primitive::Quads, VtxFmt::Fmt1, 4);
        for i in 0..4i16 {
            let x = f32::from(i);
            quad.matrix_index(PosMtx::Mtx1);
            // The integer 0 has no sign, unlike -0.0.
            quad.position([x, x + 0.5, f32::from(-i)]);
            quad.normal_index(i as u8);
            quad.color(Color::new(i as u8, 2, 3, 4));
            quad.tex_coord([-i, i * 256]);
            quad.tex_coord_index(0x100 + i as u16);
        }
        assert_eq!(quad.end(), Ok(()));
    });
    check("primitives", |gx| {
        use Primitive::*;
        gx.clear_vtx_desc();
        gx.set_vtx_desc(VtxDesc::Position(AttrInput::Index8));
        let all = [
            Points,
            Lines,
            LineStrip,
            Triangles,
            TriangleStrip,
            TriangleFan,
            Quads,
        ];
        for (i, primitive) in all.into_iter().enumerate() {
            let mut vertices = gx.begin(primitive, VtxFmt::ALL[i], 1);
            vertices.position_index(i as u8);
            vertices.end().unwrap();
        }
    });
}

#[test]
fn tev() {
    use TevStage::*;
    check("tev_regs", |gx| {
        let s10 = ColorS10 {
            r: -1024,
            g: 1023,
            b: -1,
            a: 5,
        };
        for i in 0..4 {
            gx.set_tev_color(TevReg::ALL[i], C1);
            gx.set_tev_color_s10(TevReg::ALL[i], s10);
            gx.set_tev_k_color(KColor::ALL[i], C1);
            gx.set_tev_k_color_s10(KColor::ALL[i], s10);
        }
    });
    check("tev_ops", |gx| {
        for &mode in TevMode::ALL {
            gx.set_tev_op(Stage0, mode);
            gx.set_tev_op(Stage3, mode);
        }
    });
    check("tev_env", |gx| {
        use {TevAlphaArg as A, TevColorArg as C};
        gx.set_tev_color_in(Stage5, C::PrevColor, C::Konst, C::Half, C::Alpha2);
        gx.set_tev_alpha_in(Stage5, A::Konst, A::Alpha0, A::RasAlpha, A::Zero);
        let (bias, scale) = (TevBias::SubHalf, TevScale::Divide2);
        gx.set_tev_color_op(Stage5, TevOp::Sub, bias, scale, false, TevReg::Reg2);
        let (bias, scale) = (TevBias::AddHalf, TevScale::Scale4);
        gx.set_tev_alpha_op(Stage5, TevOp::Add, bias, scale, true, TevReg::Reg0);
        for &op in &TevOp::ALL[2..] {
            gx.set_tev_color_op(
                Stage15,
                op,
                TevBias::Zero,
                TevScale::Scale1,
                true,
                TevReg::Reg1,
            );
            let bias = TevBias::AddHalf;
            gx.set_tev_alpha_op(Stage15, op, bias, TevScale::Scale2, false, TevReg::Prev);
        }
    });
    check("tev_order", |gx| {
        use {RasColor as R, TexCoordId as T, TexMapId as M};
        gx.set_num_tev_stages(4);
        gx.set_tev_order(Stage0, Some(T::Coord2), M::Map3.into(), R::Color1A1);
        gx.set_tev_order(Stage1, None, TevTexMap::Null, R::Color0A0);
        gx.set_tev_order(
            Stage2,
            Some(T::Coord1),
            TevTexMap::Disabled(M::Map5),
            R::Null,
        );
        gx.set_tev_order(Stage3, Some(T::Coord7), M::Map7.into(), R::AlphaBumpN);
        for &color in &R::ALL[..9] {
            gx.set_tev_order(Stage4, Some(T::Coord0), M::Map0.into(), color);
        }
        gx.flush();
    });
    check("tev_ksel", |gx| {
        use Channel::*;
        for (i, &stage) in TevStage::ALL.iter().enumerate() {
            gx.set_tev_k_color_sel(stage, KColorSel::try_from(0x0c + i as u32).unwrap());
            gx.set_tev_k_alpha_sel(stage, KAlphaSel::try_from(0x10 + i as u32).unwrap());
        }
        gx.set_tev_swap_mode(Stage6, TevSwap::Swap2, TevSwap::Swap3);
        gx.set_tev_swap_mode_table(TevSwap::Swap1, Alpha, Blue, Green, Red);
        gx.set_tev_swap_mode_table(TevSwap::Swap3, Red, Alpha, Blue, Green);
    });
    check("alpha_compare", |gx| {
        gx.set_alpha_compare(Compare::Greater, 10, AlphaOp::Or, Compare::Less, 200);
        gx.set_alpha_compare(Compare::Never, 1, AlphaOp::Xnor, Compare::NotEqual, 2);
    });
}

#[test]
fn indirect_textures() {
    use {IndTexMtx as Mtx, IndTexStage as Ind, TevStage::*};
    check("indirect", |gx| {
        gx.set_num_ind_stages(3);
        gx.set_ind_tex_order(Ind::Stage0, TexCoordId::Coord1, TexMapId::Map2);
        gx.set_ind_tex_order(Ind::Stage1, TexCoordId::Coord3, TexMapId::Map4);
        gx.set_ind_tex_order(Ind::Stage2, TexCoordId::Coord5, TexMapId::Map6);
        gx.set_ind_tex_order(Ind::Stage3, TexCoordId::Coord7, TexMapId::Map0);
        for (i, &stage) in Ind::ALL.iter().enumerate() {
            gx.set_ind_tex_coord_scale(stage, IndTexScale::ALL[1 + i], IndTexScale::ALL[8 - i]);
        }
        gx.set_tev_indirect(
            Stage9,
            Ind::Stage2,
            IndTexFormat::Bits4,
            IndTexBias::Tu,
            Mtx::T1,
            IndTexWrap::Wrap64,
            IndTexWrap::Wrap16,
            true,
            true,
            IndTexAlphaSel::U,
        );
        gx.set_tev_direct(Stage4);
        gx.set_tev_ind_warp(Stage2, Ind::Stage1, true, true, Mtx::Mtx1);
        gx.set_tev_ind_warp(Stage2, Ind::Stage1, false, false, Mtx::Mtx0);
        gx.set_tev_ind_bump_xyz(Stage1, Ind::Stage3, Mtx::Mtx2);
        gx.set_tev_ind_repeat(Stage7);
        gx.set_tev_ind_bump_st(Stage3, Ind::Stage1, Mtx::Mtx0);
        gx.set_tev_ind_bump_st(Stage3, Ind::Stage1, Mtx::Mtx2);
        gx.set_tev_ind_bump_st(Stage3, Ind::Stage1, Mtx::Off);
        gx.set_tev_ind_tile(
            Stage2,
            Ind::Stage1,
            [16, 256],
            [64, 40],
            IndTexFormat::Bits3,
            Mtx::Mtx1,
            IndTexBias::St,
            IndTexAlphaSel::S,
        );
        gx.set_tev_ind_tile(
            Stage2,
            Ind::Stage1,
            [32, 12],
            [1, 2],
            IndTexFormat::Bits5,
            Mtx::Mtx0,
            IndTexBias::None,
            IndTexAlphaSel::Off,
        );
        gx.flush();
    });
    check("ind_mtx", |gx| {
        let offset = [[0.5, -0.25, 0.999], [-1.0, 0.125, 0.0]];
        gx.set_ind_tex_matrix(Mtx::Mtx0, &offset, 1);
        gx.set_ind_tex_matrix(Mtx::Mtx1, &offset, -17);
        gx.set_ind_tex_matrix(Mtx::Mtx2, &offset, 46);
    });
}

#[test]
fn fog() {
    check("fog", |gx| {
        for &kind in FogType::ALL {
            gx.set_fog(kind, 10.0, 500.0, 0.5, 1000.0, C1);
        }
        gx.set_fog(FogType::PerspLin, 1.0, 1.0, 0.1, 100.0, C1);
        gx.set_fog(FogType::OrthoLin, 1.0, 2.0, 5.0, 5.0, C1);
        gx.set_fog_color(C1);
    });
    check("fog_adj", |gx| {
        gx.set_fog_range_adj(320, Some(&FogAdjTable::new(640, &PERSP)));
        gx.set_fog_range_adj(160, Some(&FogAdjTable::new(320, &ORTHO)));
        gx.set_fog_range_adj(0, None);
    });
}

#[test]
fn textures() {
    use {TexFormat as F, TexMapId::*, WrapMode::*};
    check("tex_obj", |gx| {
        gx.load_tex_obj(&texture(64, 32, F::Rgb5a3, Repeat, Mirror, false), Map0);
        gx.flush();
        gx.load_tex_obj(&texture(128, 256, F::Cmpr, Clamp, Repeat, true), Map5);
        let mut obj = texture(1024, 1, F::Rgba8, Clamp, Clamp, true);
        let (min, mag) = (MinFilter::LinMipLin, MagFilter::Near);
        obj.set_lod(min, mag, 0.5, 4.25, -1.5, true, true, Anisotropy::X4);
        gx.load_tex_obj(&obj, Map7);
        let (min, mag) = (MinFilter::Near, MagFilter::Linear);
        obj.set_lod(min, mag, -1.0, 11.0, 4.0, false, false, Anisotropy::X1);
        gx.load_tex_obj(&obj, Map1);
        obj.set_lod_bias(-9.0);
        obj.set_min_lod(2.5);
        obj.set_max_lod(3.5);
        obj.set_bias_clamp(true);
        obj.set_edge_lod(true);
        obj.set_max_aniso(Anisotropy::X2);
        obj.set_filter_mode(MinFilter::LinMipNear, MagFilter::Near);
        obj.set_wrap_mode(Mirror, Clamp);
        obj.set_data(PhysAddr::new(0x9000_1000)).unwrap();
        gx.load_tex_obj(&obj, Map2);
    });
    check("tex_formats", |gx| {
        let formats = F::ALL.iter().filter(|f| !f.is_indexed());
        for (i, &format) in formats.enumerate() {
            gx.load_tex_obj(&clamped(64, 64, format), TexMapId::ALL[i & 7]);
        }
    });
    check("tex_ci", |gx| {
        let mut last = None;
        for (i, format) in [F::Ci4, F::Ci8, F::Ci14].into_iter().enumerate() {
            let name = TlutName::ALL[i * 8];
            let data = PhysAddr::new(0x8070_0000);
            gx.load_tlut(&TlutObj::new(data, TlutFormat::ALL[i], 256).unwrap(), name);
            let mip = i & 1 != 0;
            let obj = TexObj::new_ci(TEXELS, 32, 32, format, Clamp, Clamp, mip, name).unwrap();
            gx.load_tex_obj(&obj, TexMapId::ALL[i]);
            last = Some(obj);
        }
        let mut obj = last.unwrap();
        obj.set_tlut(TlutName::Tlut8).unwrap();
        gx.load_tex_obj(&obj, Map7);
    });
    check("tex_regions", |gx| {
        use TexCacheSize::*;
        let region = TexRegion::cache(true, 0x2_0000, Kb128, 0xa_0000, Kb512);
        gx.load_tex_obj_preloaded(&texture(64, 64, F::I8, Clamp, Clamp, true), &region, Map3);
        gx.invalidate_tex_region(&region);
        gx.invalidate_tex_region(&TexRegion::cache(false, 0x8000, Kb32, 0x8_8000, Kb32));
        let region = TexRegion::preload(0x4_0000, 0xc_0000);
        gx.invalidate_tex_region(&region);
        gx.preload_entire_texture(&clamped(64, 64, F::I8), &region);
        gx.load_tex_obj_preloaded(&clamped(64, 64, F::I8), &region, Map2);
        gx.preload_entire_texture(&clamped(128, 128, F::Cmpr), &region);
        gx.preload_entire_texture(&clamped(32, 16, F::Rgba8), &region);
    });
    check("su_regs", |gx| {
        use {TevStage::*, TexCoordId::*};
        let color = RasColor::Color0A0;
        gx.set_num_tev_stages(3);
        gx.set_num_tex_gens(2);
        gx.set_num_ind_stages(1);
        gx.set_ind_tex_order(IndTexStage::Stage0, Coord1, Map4);
        gx.set_tev_order(Stage0, Some(Coord0), Map0.into(), color);
        gx.set_tev_order(Stage1, Some(Coord1), Map1.into(), color);
        gx.set_tev_order(Stage2, None, TevTexMap::Null, color);
        gx.load_tex_obj(&texture(256, 128, F::I4, Repeat, Clamp, false), Map0);
        gx.load_tex_obj(&texture(16, 512, F::I4, Clamp, Repeat, false), Map1);
        let small = texture(32, 8, F::I4, Mirror, Repeat, false);
        gx.load_tex_obj(&small, Map4);
        gx.flush();
        gx.set_tex_coord_scale_manually(Coord1, Some((99, 77)));
        gx.load_tex_obj(&small, Map1);
        gx.flush();
    });
}

#[test]
fn performance_counters() {
    check("perf", |gx| {
        for &metric in Perf0::ALL {
            gx.set_gp_metric(&mut NoRegs, metric, Perf1::None);
        }
        for &metric in Perf1::ALL {
            gx.set_gp_metric(&mut NoRegs, Perf0::None, metric);
        }
    });
}

#[test]
fn display_lists() {
    check("call_list", |gx| {
        gx.set_cull_mode(CullMode::None);
        // SAFETY: nothing runs the commands.
        unsafe { gx.call_display_list(PhysAddr::new(0x8012_3440), 0x60) };
    });

    for console in [Console::GameCube, Console::Wii] {
        let mut gx = context(console);
        gx.take_commands();
        let [before, recorded, after] = expected(console, "record")
            .split('|')
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        gx.set_cull_mode(CullMode::None);
        let mut buf = [0xcc; 0x100];
        let list = gx.record(&mut buf, |list| {
            list.set_cull_mode(CullMode::All);
            list.set_z_mode(false, Compare::Never, false);
            list.set_num_chans(1);
        });
        let list = hex(list.unwrap().as_bytes());
        assert_stream(console, "record", &hex(&gx.take_commands()), before);
        // libogc adds 32 zeros and drops what doesn't fill a block.
        assert_eq!(list.len(), 64);
        assert_stream(console, "record", &list, &recorded[..64]);
        assert!(recorded[64..].bytes().all(|b| b == b'0'));
        gx.set_z_mode(true, Compare::Less, true);
        gx.flush();
        assert_stream(console, "record", &hex(&gx.take_commands()), after);

        let mut gx = context(console);
        gx.take_commands();
        let expected = expected(console, "record_keep")
            .split('|')
            .collect::<Vec<_>>();
        gx.set_misc(Misc::DisplayListSaveContext(false));
        let list = gx.record(&mut buf, |list| {
            list.set_cull_mode(CullMode::All);
            list.set_num_chans(1);
        });
        let mut stream = hex(list.unwrap().as_bytes());
        stream.insert_str(0, &hex(&gx.take_commands()));
        assert_stream(
            console,
            "record_keep",
            &stream,
            &expected[0][..stream.len()],
        );
        gx.set_num_tev_stages(2);
        gx.flush();
        assert_stream(
            console,
            "record_keep",
            &hex(&gx.take_commands()),
            expected[1],
        );
    }
}
