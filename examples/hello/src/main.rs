// SPDX-License-Identifier: Zlib

//! Prints text on the screen and in the log.

#![cfg_attr(target_arch = "powerpc", no_std, no_main)]

use ogc::console::{self, escape};
use ogc::pad::{self, Buttons, Port};
use ogc::video::{self, Framebuffer, ScanMode};
use ogc::{println, reportln, system};

#[cfg(target_arch = "powerpc")]
ogc::entry!(main);

fn main() {
    video::init();
    pad::init();

    let mode = video::preferred_mode();
    let framebuffer = Framebuffer::new(&mode);
    video::configure(&mode);
    video::set_next_framebuffer(&framebuffer);
    console::init(framebuffer, 20, 20);
    video::set_black(false);
    video::flush();
    video::wait_vsync();
    if mode.tv_mode.scan == ScanMode::Interlaced {
        video::wait_vsync();
    }

    println!("\n\n{}Hello from Rust{}", escape::GREEN, escape::RESET);
    println!("Pi is about {:.4}", core::hint::black_box(355.0) / 113.0);
    println!("Press START to exit");
    reportln!("hello: ready");

    while system::main_loop() {
        pad::scan();
        if pad::pad(Port::One).is_some_and(|pad| pad.pressed.contains(Buttons::START)) {
            break;
        }
        video::wait_vsync();
    }
}
