// SPDX-License-Identifier: Zlib

//! Draws a colored triangle with the graphics processor.

#![cfg_attr(target_arch = "powerpc", no_std, no_main)]

use ogc::gu::{Mtx, Mtx44};
use ogc::gx::{
    AttrInput, ClrCount, Color, ColorFmt, CompType, CopyMode, CullMode, DEFAULT_FIFO_SIZE,
    Graphics, PosCount, PosMtx, Primitive, Projection, RasColor, RenderMode, TevMode, TevStage,
    TevTexMap, VtxAttrFmt, VtxDesc, VtxFmt, y_scale_factor,
};
use ogc::pad::{self, Buttons, Port};
use ogc::video::{self, Framebuffer};
use ogc::{reportln, system};

#[cfg(target_arch = "powerpc")]
ogc::entry!(main);

const BACKGROUND: Color = Color::new(0x10, 0x20, 0x40, 0xff);
const TRIANGLE: [([f32; 2], Color); 3] = [
    ([0.0, 0.7], Color::new(0xff, 0, 0, 0xff)),
    ([0.7, -0.7], Color::new(0, 0xff, 0, 0xff)),
    ([-0.7, -0.7], Color::new(0, 0, 0xff, 0xff)),
];

fn set_up(gx: &mut Graphics, mode: &RenderMode) {
    let (width, height) = (mode.fb_width, mode.efb_height);
    gx.set_copy_clear(BACKGROUND, 0x00ff_ffff);
    gx.set_viewport(0.0, 0.0, width.into(), height.into(), 0.0, 1.0);
    gx.set_scissor(0, 0, width.into(), height.into());
    gx.set_disp_copy_y_scale(y_scale_factor(height, mode.xfb_height));
    gx.set_disp_copy_src(0, 0, width, height);
    gx.set_disp_copy_dst(video::padded_width(width));
    gx.set_copy_filter(
        mode.antialias.then_some(&mode.sample_pattern),
        Some(&mode.vertical_filter),
    );
    gx.set_disp_copy_frame2field(CopyMode::Progressive);
    gx.set_field_mode(mode.field_rendering, mode.vi_height == 2 * mode.xfb_height);
    gx.set_cull_mode(CullMode::None);

    let projection = Mtx44::ortho(1.0, -1.0, -1.0, 1.0, 0.0, 1.0);
    gx.load_projection_mtx(&projection.0, Projection::Orthographic);
    gx.load_pos_mtx_imm(&Mtx::IDENTITY.0, PosMtx::Mtx0);
    gx.set_current_mtx(PosMtx::Mtx0);

    gx.set_num_chans(1);
    gx.set_num_tex_gens(0);
    gx.set_num_tev_stages(1);
    gx.set_tev_order(TevStage::Stage0, None, TevTexMap::Null, RasColor::Color0A0);
    gx.set_tev_op(TevStage::Stage0, TevMode::PassColor);

    gx.clear_vtx_desc();
    gx.set_vtx_descs([
        VtxDesc::Position(AttrInput::Direct),
        VtxDesc::Color0(AttrInput::Direct),
    ]);
    gx.set_vtx_attr_fmts(
        VtxFmt::Fmt0,
        [
            VtxAttrFmt::Position {
                count: PosCount::Xy,
                ty: CompType::F32,
                frac: 0,
            },
            VtxAttrFmt::Color0 {
                count: ClrCount::Rgba,
                format: ColorFmt::Rgba8,
            },
        ],
    );
}

fn draw(gx: &mut Graphics) {
    let mut vertices = gx.begin(Primitive::Triangles, VtxFmt::Fmt0, TRIANGLE.len() as u16);
    for (position, color) in TRIANGLE {
        vertices.position(position);
        vertices.color(color);
    }
    vertices.end().expect("all vertices were sent");
}

fn main() {
    video::init();
    pad::init();

    let mode = video::preferred_mode();
    let mut framebuffers = [Framebuffer::new(&mode), Framebuffer::new(&mode)];
    video::configure(&mode);
    video::set_next_framebuffer(&framebuffers[0]);
    video::set_black(false);
    video::flush();
    video::wait_vsync();

    let mut gx = Graphics::new(&mode, DEFAULT_FIFO_SIZE);
    set_up(&mut gx, &mode);
    // The first copy only clears the embedded framebuffer.
    gx.copy_to_framebuffer(&mut framebuffers[0], true)
        .expect("the picture fits");

    let mut frame = 0usize;
    while system::main_loop() {
        pad::scan();
        if pad::pad(Port::One).is_some_and(|pad| pad.pressed.contains(Buttons::START)) {
            break;
        }
        draw(&mut gx);
        frame += 1;
        let next = &mut framebuffers[frame % 2];
        gx.copy_to_framebuffer(next, true)
            .expect("the picture fits");
        video::set_next_framebuffer(next);
        video::flush();
        video::wait_vsync();
        if frame == 2 {
            reportln!("triangle: ready");
        }
    }
}
