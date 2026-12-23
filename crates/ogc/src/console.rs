// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Text on the screen.
//!
//! [`init`] turns a frame buffer into a console for the [`print!`](crate::print!)
//! and [`println!`](crate::println!) macros. Other consoles can draw with
//! [`Console`] into the [`canvas`](Framebuffer::canvas) of a frame buffer.

use alloc::vec;
use alloc::vec::Vec;
use core::fmt::{self, Write};

use ogc_hw::interrupt::IrqCell;
use ogc_hw::mem;

pub use ogc_core::console::{
    CHAR_HEIGHT, CHAR_WIDTH, Canvas, Console, Font, Style, TextColor, Window, escape,
};

use crate::exi::Channel;
use crate::sync::Mutex;
use crate::usbgecko::Gecko;
use crate::video::{self, Framebuffer, PixelPair, RenderMode};

enum Target {
    /// The console draws into a frame buffer that it owns.
    Direct {
        framebuffer: Framebuffer,
        x: usize,
        y: usize,
    },
    /// The console has its own memory, which is copied to the current frame
    /// buffer after each retrace.
    Overlay {
        pixels: Vec<u32>,
        width: usize,
        x: usize,
        y: usize,
        stride: usize,
    },
}

struct Screen {
    console: Console<'static>,
    target: Target,
}

static SCREEN: Mutex<Option<Screen>> = Mutex::new(None);
/// Adapter that receives a copy of the text, and whether to wait for it.
static GECKO: IrqCell<Option<(Gecko, bool)>> = IrqCell::new(None);

impl Screen {
    fn draw<R>(&mut self, f: impl FnOnce(&mut Console<'static>, &mut Canvas<'_>) -> R) -> R {
        let mut canvas = match &mut self.target {
            Target::Direct { framebuffer, x, y } => framebuffer.canvas(*x, *y),
            Target::Overlay { pixels, width, .. } => Canvas {
                pixels,
                stride: *width,
            },
        };
        f(&mut self.console, &mut canvas)
    }
}

/// Shows text in a frame buffer. The console starts `x` pixels from the left and
/// `y` lines from the top, and fills the rest of the picture.
#[doc(alias = "CON_Init")]
#[doc(alias = "console_init")]
#[doc(alias = "consoleInit")]
pub fn init(mut framebuffer: Framebuffer, x: usize, y: usize) {
    framebuffer.clear(PixelPair::BLACK);
    let width = framebuffer.width().saturating_sub(x);
    let height = framebuffer.height().saturating_sub(y);
    let console = Console::new(width, height);
    let old = SCREEN.lock().replace(Screen {
        console,
        target: Target::Direct { framebuffer, x, y },
    });
    // The next lock may wait, so the old frame buffer goes first.
    drop(old);
}

/// Shows text on top of whatever frame buffer is on screen. The area is cut to
/// the size of the picture. This uses the callback after the retrace.
///
/// # Safety
///
/// All frame buffers that are shown must fit `mode`. While a retrace happens, no
/// reference to the pixels of the frame buffer on screen may be in use.
#[doc(alias = "CON_InitEx")]
#[doc(alias = "SYS_ConsoleInit")]
#[allow(unsafe_code)]
pub unsafe fn init_overlay(mode: &RenderMode, x: usize, y: usize, width: usize, height: usize) {
    let width = width.min(usize::from(mode.fb_width).saturating_sub(x));
    let height = height.min(usize::from(mode.xfb_height).saturating_sub(y));
    let console = Console::new(width, height);
    let (columns, rows) = console.size();
    let width = columns * CHAR_WIDTH / 2;
    let target = Target::Overlay {
        pixels: vec![PixelPair::BLACK.0; width * rows * CHAR_HEIGHT],
        width,
        x: x / 2,
        y,
        stride: mode.stride() / 4,
    };
    let old = SCREEN.lock().replace(Screen { console, target });
    drop(old);
    video::set_post_retrace_callback(Some(copy_overlay));
}

#[doc(alias = "__console_vipostcb")]
fn copy_overlay(_retraces: u32) {
    let Some(screen) = SCREEN.try_lock() else {
        return;
    };
    let Some(Screen {
        target:
            Target::Overlay {
                pixels,
                width,
                x,
                y,
                stride,
            },
        ..
    }) = &*screen
    else {
        return;
    };
    let Some(framebuffer) = video::current_framebuffer() else {
        return;
    };
    if *width == 0 {
        return;
    }
    let base = mem::physical_to_k1(framebuffer) as usize;
    for (row, line) in pixels.chunks(*width).enumerate() {
        let start = base + 4 * ((y + row) * stride + x);
        let target = core::ptr::with_exposed_provenance_mut::<u32>(start);
        // SAFETY: the area is inside of the picture, and the caller of
        // `init_overlay` promised that nothing else uses it now.
        #[allow(unsafe_code)]
        unsafe {
            core::ptr::copy_nonoverlapping(line.as_ptr(), target, line.len())
        };
    }
}

/// Ends the console and returns its frame buffer.
pub fn close() -> Option<Framebuffer> {
    match SCREEN.lock().take()?.target {
        Target::Direct { framebuffer, .. } => Some(framebuffer),
        Target::Overlay { .. } => {
            video::set_post_retrace_callback(None);
            None
        }
    }
}

/// Changes the settings of the console, such as its window or font. Returns
/// `None` without a console.
pub fn with<R>(f: impl FnOnce(&mut Console<'static>) -> R) -> Option<R> {
    SCREEN.lock().as_mut().map(|screen| f(&mut screen.console))
}

/// Goes on with another cursor, window, font and colors. Returns the old state,
/// or `None` without a console.
#[doc(alias = "consoleSelect")]
pub fn select(console: Console<'static>) -> Option<Console<'static>> {
    with(|current| core::mem::replace(current, console))
}

/// Clears the window of the console.
#[doc(alias = "consoleClear")]
pub fn clear() {
    if let Some(screen) = &mut *SCREEN.lock() {
        screen.draw(|console, canvas| console.clear(canvas));
    }
}

/// Sends a copy of all text to a USB Gecko. With `wait`, no text is lost when the
/// adapter is busy. Returns whether the slot has an adapter.
#[doc(alias = "CON_EnableGecko")]
pub fn mirror_to_gecko(slot: Option<Channel>, wait: bool) -> bool {
    let gecko = slot.and_then(Gecko::new);
    GECKO.with(|g| *g = gecko.map(|gecko| (gecko, wait)));
    gecko.is_some()
}

/// Sends text to the adapter that [`mirror_to_gecko`] chose.
fn send_to_gecko(text: &[u8]) {
    // A full buffer that nobody reads must not stop the program for good.
    const TRIES: usize = 0x10_0000;
    match GECKO.with(|g| *g) {
        Some((gecko, _)) if ogc_hw::interrupt::in_exception() => {
            gecko.try_send_all(text, Some(TRIES));
        }
        Some((gecko, true)) => {
            gecko.send_all(text, None);
        }
        Some((gecko, false)) => {
            gecko.send(text);
        }
        None => {}
    }
}

/// Writes text with escape sequences.
///
/// Text from an interrupt handler is lost when a thread is writing.
pub fn write(text: &[u8]) {
    send_to_gecko(text);
    let screen = if ogc_hw::interrupt::in_exception() {
        SCREEN.try_lock()
    } else {
        Some(SCREEN.lock())
    };
    let Some(mut screen) = screen else { return };
    if let Some(screen) = &mut *screen {
        screen.draw(|console, canvas| console.write(canvas, text));
    }
}

struct Output;

impl Write for Output {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        write(s.as_bytes());
        Ok(())
    }
}

/// Writes formatted text. Use the [`print!`](crate::print!) macro.
#[doc(hidden)]
pub fn print(text: fmt::Arguments<'_>) {
    // Formatting only fails when an argument reports an error of its own.
    let _ = Output.write_fmt(text);
}

/// Prints to the console.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::console::print(::core::format_args!($($arg)*))
    };
}

/// Prints to the console, with a line end.
#[macro_export]
macro_rules! println {
    () => {
        $crate::print!("\n")
    };
    ($($arg:tt)*) => {
        $crate::print!("{}\n", ::core::format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_reaches_the_frame_buffer() {
        init(Framebuffer::new(&RenderMode::NTSC_480_INT_DF), 32, 16);
        crate::println!("{}", 'A');
        assert_eq!(with(|c| (c.size(), c.position())), Some(((76, 29), (1, 2))));
        let framebuffer = close().unwrap();
        let words = framebuffer.words();
        let stride = framebuffer.stride();
        let used = |x: usize, y: usize| {
            (y..y + 16).any(|line| {
                let start = line * stride + x / 2;
                words[start..start + 4]
                    .iter()
                    .any(|w| *w != PixelPair::BLACK.0)
            })
        };
        assert!(used(32, 16));
        assert!(!used(24, 16) && !used(40, 16) && !used(32, 32));
        assert_eq!(with(|_| ()), None);
    }
}
