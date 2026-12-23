// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), fincs

//! Screen that tells the developer about a crash.
//!
//! It also sends the text to the log, and to a USB Gecko in the second slot.

use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use core::time::Duration;

use ogc_core::console::{Canvas, Console};
use ogc_hw::boot;
use ogc_hw::context::Context;
use ogc_hw::exception::{self, Exception};
use ogc_hw::interrupt;
use ogc_hw::lowmem::BOOTSTUB;
use ogc_hw::mem;
use ogc_hw::spr::{self, num};

use crate::exi::Channel;
use crate::pad::{self, Buttons, Port};
use crate::time::busy_wait;
use crate::usbgecko::Gecko;
use crate::video::{self, PixelPair, TvFormat};
use crate::{debug, gx, report, system, thread};

/// Physical address of the picture, above the memory that programs use.
const PICTURE: u32 = 0x0170_0000;
const WIDTH: usize = 640;
const STRIDE: usize = WIDTH / 2;
const TRACE_DEPTH: usize = 10;

const TICK: Duration = Duration::from_millis(20);
/// Ticks until the program ends on its own, or less than zero for never.
static COUNTDOWN: AtomicI32 = AtomicI32::new(-1);
static CRASHED: AtomicBool = AtomicBool::new(false);

/// Ends the program some time after a crash instead of waiting for a button.
#[doc(alias = "__exception_setreload")]
pub fn reload_after(delay: Option<Duration>) {
    let ticks = delay.map_or(-1, |delay| (delay.as_millis() / TICK.as_millis()) as i32);
    COUNTDOWN.store(ticks, Relaxed);
}

#[doc(alias = "__SYS_InstallPanicHandler")]
pub(crate) fn install() {
    exception::set_panic_handler(on_exception);
}

struct Screen {
    console: Console<'static>,
    pixels: &'static mut [u32],
    corner: usize,
    gecko: Option<Gecko>,
}

impl Screen {
    /// Takes over the picture. Interrupts must be off for good.
    fn new() -> Screen {
        gx::abort_after_crash();
        let pal = video::current_format() == TvFormat::Pal;
        let height = if pal { 574 } else { 480 };
        let (border_x, border_y) = (48, if pal { 96 } else { 48 });
        let start = core::ptr::with_exposed_provenance_mut(mem::physical_to_k1(PICTURE) as usize);
        // SAFETY: the program has crashed. Nothing else runs any more, so the
        // memory may be overwritten.
        #[allow(unsafe_code)]
        let pixels: &'static mut [u32] =
            unsafe { core::slice::from_raw_parts_mut(start, STRIDE * height) };
        pixels.fill(PixelPair::MAROON.0);
        video::show_after_crash(PICTURE);
        Screen {
            console: Console::new(WIDTH - 2 * border_x, height - 2 * border_y),
            pixels,
            corner: border_y * STRIDE + border_x / 2,
            gecko: Gecko::new(Channel::One),
        }
    }

    fn print(&mut self, text: fmt::Arguments<'_>) {
        // Neither the screen nor the arguments used here report errors.
        let _ = self.write_fmt(text);
        report::report(text);
    }

    fn print_trace(&mut self, pc: Option<u32>, stack_pointer: u32) {
        self.print(format_args!("\nSTACK DUMP:\n"));
        let addresses = pc.into_iter().chain(frames(stack_pointer));
        for (i, address) in addresses.take(TRACE_DEPTH).enumerate() {
            let arrow = if i == 0 {
                ""
            } else if i % 4 == 0 {
                " -->\n"
            } else {
                " --> "
            };
            self.print(format_args!("{arrow}{address:08x}"));
        }
        self.print(format_args!("\n"));
    }

    fn wait_for_reload(&mut self) -> ! {
        pad::init();
        let text = "\nPress RESET, or Z on a GameCube Controller, to reload\n";
        self.print(format_args!("{text}"));
        let mut countdown = COUNTDOWN.load(Relaxed);
        loop {
            busy_wait(TICK);
            pad::scan();
            let pressed = pad::pad(Port::One).map_or(Buttons::empty(), |pad| pad.pressed);
            if countdown == 0 || system::is_reset_button_down() || pressed.contains(Buttons::Z) {
                self.print(format_args!("\x1b[2K\rReload\n"));
                system::reload();
            }
            if pressed.contains(Buttons::A) {
                self.print(format_args!("\x1b[2K\rReset\n"));
                BOOTSTUB.write(Default::default());
                system::reload();
            }
            if countdown > 0 {
                let seconds = 1 + countdown / 50;
                // Only on the screen, because this repeats.
                let _ = write!(self, "\x1b[2K\rReloading in {seconds} seconds");
                countdown -= 1;
            }
        }
    }
}

impl Write for Screen {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let mut canvas = Canvas {
            pixels: &mut self.pixels[self.corner..],
            stride: STRIDE,
        };
        self.console.write(&mut canvas, s.as_bytes());
        if let Some(gecko) = self.gecko {
            gecko.try_send_all(s.as_bytes(), Some(0x1_0000));
        }
        Ok(())
    }
}

/// Return addresses on the stack.
fn frames(stack_pointer: u32) -> impl Iterator<Item = u32> {
    let valid = |address: &u32| {
        let physical = mem::virtual_to_physical(*address);
        let mem2 = mem::MEM2..mem::MEM2 + mem::MEM2_SIZE;
        address % 4 == 0
            && *address >= mem::CACHED
            && ((0x100..mem::MEM1_SIZE).contains(&physical)
                || cfg!(feature = "wii") && mem2.contains(&physical))
    };
    // SAFETY: `valid` accepts only addresses of memory.
    #[allow(unsafe_code)]
    let read = |address: u32| unsafe {
        core::ptr::with_exposed_provenance::<u32>(address as usize).read_volatile()
    };
    core::iter::successors(Some(stack_pointer).filter(valid), move |frame| {
        Some(read(*frame)).filter(valid)
    })
    .skip(1)
    .map(move |frame| read(frame + 4))
}

/// Keeps a crash inside of this module from starting over.
fn enter() {
    core::mem::forget(interrupt::disable());
    if CRASHED.swap(true, Relaxed) {
        system::reload();
    }
}

#[doc(alias = "__libogc_panic")]
fn on_exception(number: u32, context: &mut Context) {
    if debug::handle(number, context) {
        return;
    }
    enter();
    let exception = Exception::from_number(number);
    let mut screen = Screen::new();
    let name = exception.map_or("Unknown", Exception::name);
    screen.print(format_args!("Exception ({name}) occurred!\n"));
    for i in 0..8 {
        for column in 0..4 {
            let index = i + 8 * column;
            let end = if column == 3 { '\n' } else { ' ' };
            screen.print(format_args!(
                "GPR{index:02} {:08X}{end}",
                context.gpr[index]
            ));
        }
    }
    let thread = thread::current().id().as_token();
    let Context {
        pc,
        lr,
        msr,
        cr,
        ctr,
        xer,
        ..
    } = *context;
    screen.print(format_args!(
        "   PC {pc:08X}    LR {lr:08X}   MSR {msr:08X}  Thrd {thread:08X}\n"
    ));
    screen.print(format_args!(
        "   CR {cr:08X}   CTR {ctr:08X}   XER {xer:08X}\n"
    ));
    let data_fault = exception == Some(Exception::Dsi);
    if data_fault {
        let (dar, dsisr) = (spr::read::<{ num::DAR }>(), spr::read::<{ num::DSISR }>());
        screen.print(format_args!("  DAR {dar:08X} DSISR {dsisr:08X}\n"));
    }
    screen.print_trace(Some(pc), context.gpr[1]);
    if data_fault {
        screen.print(format_args!("\nCODE DUMP:\n"));
        for line in 0..3 {
            let start = pc + 16 * line;
            // SAFETY: the processor just ran this code, so the address is valid.
            #[allow(unsafe_code)]
            let words: [u32; 4] = unsafe {
                core::ptr::with_exposed_provenance::<[u32; 4]>(start as usize).read_volatile()
            };
            let [a, b, c, d] = words;
            screen.print(format_args!(
                "{start:08x}:  {a:08X} {b:08X} {c:08X} {d:08X}\n"
            ));
        }
    }
    screen.wait_for_reload();
}

#[panic_handler]
fn on_panic(info: &core::panic::PanicInfo<'_>) -> ! {
    enter();
    let mut screen = Screen::new();
    screen.print(format_args!("{info}\n"));
    screen.print_trace(None, boot::stack_pointer() as u32);
    screen.wait_for_reload()
}
