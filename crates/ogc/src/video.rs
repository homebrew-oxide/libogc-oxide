// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Video interface, which shows a frame buffer on the television.
//!
//! Changes take effect at the next retrace after [`flush`].

use ogc_core::console::Canvas;
use ogc_core::video as vi;
use ogc_hw::dma::UncachedBuf;
use ogc_hw::interrupt::IrqCell;
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

pub use ogc_core::color::PixelPair;
pub use ogc_core::video::{
    BYTES_PER_PIXEL, Field, MAX_WIDTH, RenderMode, ScanMode, TvFormat, TvMode, XfbMode,
    padded_width,
};

use crate::kernel::{self, queue};

// SAFETY: the interface only reads memory.
#[allow(unsafe_code)]
const VI: Block = unsafe { Block::new(mem::IO_VI) };

const DISPLAY: usize = 1;
const INTERRUPTS: [usize; 4] = [24, 26, 28, 30];
const INTERRUPT_PENDING: u16 = 0x8000;

const fn reg(index: usize) -> Reg<u16> {
    VI.half(2 * index as u32)
}

/// Function that is called at each retrace with the number of retraces so far.
/// It runs as an interrupt handler.
#[doc(alias = "VIRetraceCallback")]
pub type RetraceCallback = fn(u32);

struct State {
    encoder: vi::Encoder,
    retraces: u32,
    before: Option<RetraceCallback>,
    after: Option<RetraceCallback>,
    current: Option<u32>,
    next: Option<u32>,
}

static STATE: IrqCell<Option<State>> = IrqCell::new(None);

/// # Panics
///
/// Panics when [`init`] was not called.
#[track_caller]
fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(s.as_mut().expect("video::init was not called")))
}

/// Picture in main memory, two pixels per word.
///
/// The processor accesses it without the cache, so changes show up right away.
#[derive(Debug)]
pub struct Framebuffer {
    memory: UncachedBuf,
    width: usize,
    height: usize,
    stride: usize,
}

impl Framebuffer {
    /// Allocates a black frame buffer that fits the mode.
    #[doc(alias = "SYS_AllocateFramebuffer")]
    pub fn new(mode: &RenderMode) -> Framebuffer {
        let mut memory = UncachedBuf::zeroed(mode.framebuffer_size());
        memory.words_mut().fill(PixelPair::BLACK.0);
        Framebuffer {
            memory,
            width: usize::from(mode.fb_width),
            height: usize::from(mode.xfb_height),
            stride: mode.stride() / 4,
        }
    }

    /// Width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Height in lines.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Words from one line to the next.
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// All pixel pairs, line by line.
    pub fn words(&self) -> &[u32] {
        self.memory.words()
    }

    /// All pixel pairs, line by line.
    pub fn words_mut(&mut self) -> &mut [u32] {
        self.memory.words_mut()
    }

    /// Physical address, for copies by the graphics processor.
    pub fn physical(&self) -> u32 {
        self.memory.physical()
    }

    /// Part of the picture for a [`Console`](crate::console::Console), from the
    /// given pixel and line on.
    pub fn canvas(&mut self, x: usize, y: usize) -> Canvas<'_> {
        let stride = self.stride;
        let start = y * stride + x / 2;
        Canvas {
            pixels: self.words_mut().get_mut(start..).unwrap_or_default(),
            stride,
        }
    }

    /// Fills the picture with one color.
    #[doc(alias = "VIDEO_ClearFrameBuffer")]
    #[doc(alias = "__VIClearFramebuffer")]
    pub fn clear(&mut self, color: PixelPair) {
        self.words_mut().fill(color.0);
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        let physical = Some(self.physical());
        let shown = STATE.with(|s| {
            s.as_ref()
                .is_some_and(|s| [s.current, s.next, s.encoder.framebuffer()].contains(&physical))
        });
        if shown {
            // The interface keeps reading the memory, so it cannot be used again.
            let memory = core::mem::replace(&mut self.memory, UncachedBuf::zeroed(0));
            core::mem::forget(memory);
        }
    }
}

/// Takes over the video interface. The picture stays black until
/// [`set_black`]`(false)`.
#[doc(alias = "VIDEO_Init")]
#[doc(alias = "__VIInit")]
pub fn init() {
    let _guard = ogc_hw::interrupt::disable();
    if reg(DISPLAY).read() & 1 == 0 {
        reg(DISPLAY).write(2);
        for _ in 0..1000 {
            core::hint::spin_loop();
        }
        reg(DISPLAY).write(0);
        let startup = vi::startup_registers(TvMode::NTSC_INT);
        write(startup.into_iter().flatten());
    }
    write(vi::FILTER_REGISTERS);
    for index in &INTERRUPTS[..2] {
        reg(*index).modify(|v| v & !INTERRUPT_PENDING);
    }
    let encoder = vi::Encoder::new(reg(DISPLAY).read());
    STATE.with(|s| {
        *s = Some(State {
            encoder,
            retraces: 0,
            before: None,
            after: None,
            current: None,
            next: None,
        });
    });
    irq::set_handler(Irq::PiVi, Some(on_retrace));
    irq::enable(IrqMask::PI_VI);
    #[cfg(feature = "wii")]
    av_encoder::init();
}

fn write(registers: impl IntoIterator<Item = (usize, u16)>) {
    for (index, value) in registers {
        reg(index).write(value);
    }
}

/// Horizontal and vertical position of the beam.
#[doc(alias = "__getCurrentDisplayPosition")]
fn beam() -> (u16, u16) {
    let vertical = || reg(22).read() & 0x7ff;
    let mut before = vertical();
    loop {
        let horizontal = reg(23).read() & 0x7ff;
        let after = vertical();
        if after == before {
            return (horizontal, after);
        }
        before = after;
    }
}

#[doc(alias = "__VIRetraceHandler")]
fn on_retrace(_: Irq) {
    for index in INTERRUPTS {
        let value = reg(index).read();
        if value & INTERRUPT_PENDING != 0 {
            reg(index).write(value & !INTERRUPT_PENDING);
        }
    }
    let (count, before) = with(|s| {
        s.retraces = s.retraces.wrapping_add(1);
        (s.retraces, s.before)
    });
    if let Some(callback) = before {
        callback(count);
    }
    let changed = with(|s| {
        let (horizontal, vertical) = beam();
        let field = s.encoder.field(horizontal, vertical);
        let Some(registers) = s.encoder.take_pending(field) else {
            return false;
        };
        write(registers);
        s.current = s.next;
        true
    });
    if changed {
        crate::si::refresh_sampling_rate();
    }
    #[cfg(feature = "wii")]
    av_encoder::update();
    if let Some(callback) = with(|s| s.after) {
        callback(count);
    }
    kernel::wake_all(queue::VIDEO);
}

/// Applies a render mode.
///
/// # Panics
///
/// Panics when the hardware does not support the television mode.
#[doc(alias = "VIDEO_Configure")]
pub fn configure(mode: &RenderMode) {
    let offset = display_offset();
    let supported = with(|s| s.encoder.configure(mode, offset));
    assert!(
        supported,
        "the hardware does not support this television mode"
    );
}

#[doc(alias = "__importAdjustingValues")]
fn display_offset() -> i8 {
    #[cfg(feature = "wii")]
    return crate::conf::display_offset().unwrap_or(0);
    #[cfg(not(feature = "wii"))]
    crate::system::settings().display_offset()
}

/// Shows a frame buffer from the next retrace after [`flush`] on.
///
/// The memory of a frame buffer that is dropped while it is shown is lost.
#[doc(alias = "VIDEO_SetNextFramebuffer")]
pub fn set_next_framebuffer(framebuffer: &Framebuffer) {
    set_next(framebuffer.physical());
}

/// Same as [`set_next_framebuffer`] for memory that is managed elsewhere, by its
/// physical address.
///
/// # Safety
///
/// The memory must hold a picture for the current mode until another one is on
/// screen.
#[allow(unsafe_code)]
pub unsafe fn set_next_address(physical: u32) {
    set_next(physical);
}

fn set_next(physical: u32) {
    with(|s| s.encoder.set_framebuffer(physical));
}

/// Shows a frame buffer right away.
#[doc(alias = "VIDEO_SetFramebuffer")]
pub fn set_framebuffer(framebuffer: &Framebuffer) {
    with(|s| {
        s.encoder.set_framebuffer(framebuffer.physical());
        write(s.encoder.framebuffer_registers());
        s.current = Some(framebuffer.physical());
    });
}

/// Physical address of the frame buffer that is on screen.
#[doc(alias = "VIDEO_GetCurrentFramebuffer")]
pub fn current_framebuffer() -> Option<u32> {
    with(|s| s.current)
}

/// Physical address of the frame buffer that the last [`flush`] made ready.
#[doc(alias = "VIDEO_GetNextFramebuffer")]
pub fn next_framebuffer() -> Option<u32> {
    with(|s| s.next)
}

/// Makes all changes take effect at the next retrace.
#[doc(alias = "VIDEO_Flush")]
pub fn flush() {
    with(|s| {
        s.encoder.flush();
        s.next = s.encoder.framebuffer();
    });
}

/// Blanks the screen or shows the picture.
#[doc(alias = "VIDEO_SetBlack")]
pub fn set_black(black: bool) {
    with(|s| s.encoder.set_black(black));
}

/// Waits for the next retrace.
#[doc(alias = "VIDEO_WaitVSync")]
#[track_caller]
pub fn wait_vsync() {
    let guard = ogc_hw::interrupt::disable();
    let start = with(|s| s.retraces);
    while with(|s| s.retraces) == start {
        kernel::block(queue::VIDEO, 0, &guard);
    }
}

/// Number of retraces since [`init`].
pub fn retrace_count() -> u32 {
    with(|s| s.retraces)
}

/// Field that will be drawn after the next retrace.
#[doc(alias = "VIDEO_GetNextField")]
pub fn next_field() -> Field {
    with(|s| {
        let (horizontal, vertical) = beam();
        s.encoder.next_field(horizontal, vertical)
    })
}

/// Line that is being drawn.
#[doc(alias = "VIDEO_GetCurrentLine")]
pub fn current_line() -> u32 {
    with(|s| {
        let (horizontal, vertical) = beam();
        let timing = s.encoder.live_timing();
        timing.line(timing.half_line(horizontal, vertical))
    })
}

/// Television standard of the picture, or NTSC before [`init`]. Debug modes count
/// as the standard they derive from.
#[doc(alias = "VIDEO_GetCurrentTvMode")]
pub fn current_format() -> TvFormat {
    let live = STATE.with(|s| s.as_ref().map(|s| s.encoder.live_format()));
    live.unwrap_or(TvFormat::Ntsc).effective()
}

/// Scan mode the interface is in.
#[doc(alias = "VIDEO_GetVideoScanMode")]
pub fn scan_mode() -> ScanMode {
    if reg(54).read() & 1 != 0 {
        ScanMode::Progressive
    } else if reg(DISPLAY).read() & 4 != 0 {
        ScanMode::NonInterlaced
    } else {
        ScanMode::Interlaced
    }
}

/// Whether a component cable is plugged in, which progressive modes need.
#[doc(alias = "VIDEO_HaveComponentCable")]
pub fn has_component_cable() -> bool {
    reg(55).read() & 1 != 0
}

/// Best mode for the television and the settings of the console.
#[doc(alias = "VIDEO_GetPreferredMode")]
pub fn preferred_mode() -> RenderMode {
    #[cfg(feature = "wii")]
    {
        use crate::conf::{self, Video};
        let progressive = conf::progressive_scan().unwrap_or(false) && has_component_cable();
        let format = match conf::video() {
            Ok(Video::Pal) if conf::eurgb60().unwrap_or(false) => TvFormat::EuRgb60,
            Ok(Video::Pal) => TvFormat::Pal,
            Ok(Video::Mpal) => TvFormat::Mpal,
            _ => TvFormat::Ntsc,
        };
        RenderMode::preferred(format, progressive)
    }
    #[cfg(not(feature = "wii"))]
    RenderMode::preferred(current_format(), has_component_cable())
}

/// Sets the function that is called before the registers change, and returns the
/// one before.
#[doc(alias = "VIDEO_SetPreRetraceCallback")]
pub fn set_pre_retrace_callback(callback: Option<RetraceCallback>) -> Option<RetraceCallback> {
    with(|s| core::mem::replace(&mut s.before, callback))
}

/// Sets the function that is called after the registers changed, and returns the
/// one before.
#[doc(alias = "VIDEO_SetPostRetraceCallback")]
pub fn set_post_retrace_callback(callback: Option<RetraceCallback>) -> Option<RetraceCallback> {
    with(|s| core::mem::replace(&mut s.after, callback))
}

/// Shows a picture at a fixed address right away, after a crash.
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn show_after_crash(physical: u32) {
    let registers = STATE.with(|s| {
        let encoder = &mut s.as_mut()?.encoder;
        encoder.set_framebuffer(physical);
        Some(encoder.framebuffer_registers())
    });
    write(registers.into_iter().flatten());
}

/// Turns the video output off, before a reset.
#[cfg(all(target_arch = "powerpc", not(feature = "wii")))]
pub(crate) fn shut_down() {
    reg(DISPLAY).write(0);
}

/// Whether the console is a Japanese one, whose fonts have another encoding.
pub(crate) fn is_japanese() -> bool {
    current_format() == TvFormat::Ntsc && reg(55).read() & 2 != 0
}

/// The chip that produces the analog signals of the Wii. It is connected through
/// two pins that carry a serial protocol.
#[cfg(feature = "wii")]
mod av_encoder {
    use core::time::Duration;

    use ogc_core::video::{AV_ENCODER_OUTPUT, AV_ENCODER_SETUP, TvFormat, av_encoder_output};
    use ogc_hw::interrupt::{self, IrqCell};
    use ogc_hw::mem;
    use ogc_hw::mmio::{Block, Reg};

    use crate::time::busy_wait;

    // SAFETY: these pins cannot access memory.
    #[allow(unsafe_code)]
    const GPIO: Block = unsafe { Block::new(mem::IO_HOLLYWOOD_PPC) };
    const OUT: Reg<u32> = GPIO.word(0xc0);
    const DIRECTION: Reg<u32> = GPIO.word(0xc4);
    const IN: Reg<u32> = GPIO.word(0xc8);

    const SCL: u32 = 0x4000;
    const SDA: u32 = 0x8000;
    const ADDRESS: u8 = 0xe0;

    /// Whether a high level on the bus means one, which is found out once.
    static HIGH_IS_ONE: IrqCell<Option<bool>> = IrqCell::new(None);
    static LAST: IrqCell<Option<(TvFormat, bool)>> = IrqCell::new(None);

    #[doc(alias = "__viOpenI2C")]
    fn drive_data(on: bool) {
        DIRECTION.modify(|v| v & !SDA | SCL | if on { SDA } else { 0 });
    }

    #[doc(alias = "__viSetSCL")]
    fn clock(high: bool) {
        OUT.modify(|v| v & !SCL | if high { SCL } else { 0 });
    }

    #[doc(alias = "__viSetSDA")]
    fn data(high: bool) {
        OUT.modify(|v| v & !SDA | if high { SDA } else { 0 });
    }

    #[doc(alias = "__viGetSDA")]
    fn data_in() -> bool {
        IN.read() & SDA != 0
    }

    fn pause(us: u64) {
        busy_wait(Duration::from_micros(us));
    }

    fn send_bits(mut byte: u8, one: bool) {
        for _ in 0..8 {
            data((byte & 0x80 != 0) == one);
            pause(2);
            clock(true);
            pause(2);
            clock(false);
            byte <<= 1;
        }
    }

    fn acknowledged(one: bool) -> bool {
        drive_data(false);
        pause(2);
        clock(true);
        pause(2);
        let refused = one && data_in();
        if !refused {
            data(!one);
            drive_data(true);
            clock(false);
        }
        !refused
    }

    #[doc(alias = "__VISendI2CData")]
    fn send(bytes: &[u8]) {
        let one = match HIGH_IS_ONE.with(|v| *v) {
            Some(one) => one,
            None => {
                drive_data(false);
                pause(4);
                let one = data_in();
                HIGH_IS_ONE.with(|v| *v = Some(one));
                one
            }
        };
        let _guard = interrupt::disable();
        drive_data(true);
        clock(true);
        data(one);
        pause(4);
        // The start condition pulls the data line while the clock is high.
        data(!one);
        pause(2);
        clock(false);
        for byte in core::iter::once(&ADDRESS).chain(bytes) {
            send_bits(*byte, one);
            if !acknowledged(one) {
                return;
            }
        }
        drive_data(true);
        data(!one);
        pause(2);
        data(one);
    }

    #[doc(alias = "__VIWriteI2CRegister8")]
    #[doc(alias = "__VIWriteI2CRegister16")]
    #[doc(alias = "__VIWriteI2CRegister32")]
    #[doc(alias = "__VIWriteI2CRegisterBuf")]
    fn write(register: u8, values: &[u8]) {
        let mut message = [0; 40];
        message[0] = register;
        message[1..=values.len()].copy_from_slice(values);
        send(&message[..=values.len()]);
        pause(2);
    }

    fn state() -> (TvFormat, bool) {
        (super::current_format(), super::has_component_cable())
    }

    #[doc(alias = "__VISetYUVSEL")]
    fn select_output(format: TvFormat, component: bool) {
        write(0x01, &[av_encoder_output(format, component)]);
    }

    #[doc(alias = "__VISetFilterEURGB60")]
    fn set_filter(format: TvFormat) {
        write(0x6e, &[u8::from(format == TvFormat::EuRgb60)]);
    }

    #[doc(alias = "__VISetupEncoder")]
    pub fn init() {
        let (format, component) = state();
        write(0x6a, &[1]);
        write(0x65, &[3]);
        select_output(format, component);
        for (register, values) in AV_ENCODER_SETUP.iter().chain(&AV_ENCODER_OUTPUT) {
            write(*register, values);
        }
        set_filter(format);
        LAST.with(|l| *l = Some((format, component)));
    }

    /// Follows changes of the television standard and the cable.
    pub fn update() {
        let now = state();
        let Some(before) = LAST.with(|l| l.replace(now)) else {
            return;
        };
        if now != before {
            select_output(now.0, now.1);
        }
        if now.0 != before.0 {
            set_filter(now.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flushed_mode_reaches_the_registers() {
        init();
        configure(&RenderMode::NTSC_480_PROG);
        set_next(0x0012_3440);
        set_black(false);
        flush();
        assert_eq!(current_framebuffer(), None);
        // The scan mode only changes while the upper field is drawn.
        reg(22).write(1);
        reg(23).write(1);
        on_retrace(Irq::PiVi);
        assert_eq!(current_framebuffer(), Some(0x0012_3440));
        assert_eq!(scan_mode(), ScanMode::Progressive);
        assert_eq!((reg(14).read(), reg(15).read()), (0x12, 0x3440));
        assert_eq!(retrace_count(), 1);

        // Another choice without a flush does not get on screen.
        set_next(0x0020_0000);
        flush();
        set_next(0x0030_0000);
        on_retrace(Irq::PiVi);
        assert_eq!(current_framebuffer(), Some(0x0020_0000));
        assert_eq!(next_framebuffer(), Some(0x0020_0000));
        assert_eq!((reg(14).read(), reg(15).read()), (0x20, 0));
    }
}
