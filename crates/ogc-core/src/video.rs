// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Television modes and the register values of the video interface.
//!
//! [`Encoder`] keeps the picture settings and turns them into register
//! values. The driver copies the registers that changed to the hardware
//! during the vertical retrace.

/// Bytes per pixel of the external frame buffer (YUYV, two bytes each).
#[doc(alias = "VI_DISPLAY_PIX_SZ")]
pub const BYTES_PER_PIXEL: usize = 2;

/// Number of 16 bit registers of the video interface.
pub const REGISTER_COUNT: usize = 60;

/// Widest picture any television standard shows.
#[doc(alias = "VI_MAX_WIDTH_NTSC")]
#[doc(alias = "VI_MAX_WIDTH_PAL")]
#[doc(alias = "VI_MAX_WIDTH_MPAL")]
#[doc(alias = "VI_MAX_WIDTH_EURGB60")]
#[doc(alias = "VI_MAX_WIDTH_DEBUG")]
pub const MAX_WIDTH: u16 = 720;

/// Color encoding and refresh rate of the television signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TvFormat {
    /// North America and Japan, 60 Hz.
    #[doc(alias = "VI_NTSC")]
    Ntsc = 0,
    /// Europe, 50 Hz.
    #[doc(alias = "VI_PAL")]
    Pal = 1,
    /// Brazil, 60 Hz.
    #[doc(alias = "VI_MPAL")]
    Mpal = 2,
    /// Debug mode for North America and Japan, needs a special decoder.
    #[doc(alias = "VI_DEBUG")]
    Debug = 3,
    /// Debug mode for Europe, needs a special decoder.
    #[doc(alias = "VI_DEBUG_PAL")]
    DebugPal = 4,
    /// Europe, RGB at 60 Hz with NTSC timing.
    #[doc(alias = "VI_EURGB60")]
    EuRgb60 = 5,
}

impl TvFormat {
    /// Tallest picture of the standard.
    #[doc(alias = "VI_MAX_HEIGHT_NTSC")]
    #[doc(alias = "VI_MAX_HEIGHT_PAL")]
    #[doc(alias = "VI_MAX_HEIGHT_MPAL")]
    #[doc(alias = "VI_MAX_HEIGHT_EURGB60")]
    #[doc(alias = "VI_MAX_HEIGHT_DEBUG")]
    pub const fn max_height(self) -> u16 {
        match self {
            TvFormat::Pal | TvFormat::DebugPal => 576,
            _ => 480,
        }
    }

    /// The format stored in the two format bits of the display register.
    pub const fn from_display_bits(bits: u16) -> TvFormat {
        match bits & 3 {
            0 => TvFormat::Ntsc,
            1 => TvFormat::Pal,
            2 => TvFormat::Mpal,
            _ => TvFormat::Debug,
        }
    }

    /// The standard a program has to care about: debug modes count as the
    /// standard they are derived from.
    pub const fn effective(self) -> TvFormat {
        match self {
            TvFormat::Debug => TvFormat::Ntsc,
            TvFormat::DebugPal => TvFormat::Pal,
            other => other,
        }
    }
}

/// How the lines of a frame are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ScanMode {
    /// Two fields with every other line.
    #[doc(alias = "VI_INTERLACE")]
    Interlaced = 0,
    /// The same lines in every field (double strike).
    #[doc(alias = "VI_NON_INTERLACE")]
    NonInterlaced = 1,
    /// All lines in every frame.
    #[doc(alias = "VI_PROGRESSIVE")]
    Progressive = 2,
}

/// Whether the frame buffer holds one field or a whole frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum XfbMode {
    /// One field, every line is shown in both fields.
    #[doc(alias = "VI_XFBMODE_SF")]
    Single = 0,
    /// Both fields, lines alternate.
    #[doc(alias = "VI_XFBMODE_DF")]
    Double = 1,
}

/// One of the two fields of an interlaced frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Field {
    /// Lower field.
    #[doc(alias = "VI_FIELD_BELOW")]
    Below = 0,
    /// Upper field.
    #[doc(alias = "VI_FIELD_ABOVE")]
    Above = 1,
}

/// Television standard together with the scan mode.
#[doc(alias = "VI_TVMODE")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TvMode {
    /// Television standard.
    pub format: TvFormat,
    /// Scan mode.
    pub scan: ScanMode,
}

macro_rules! tv_modes {
    ($($name:ident $alias:literal $format:ident $scan:ident;)*) => {
        impl TvMode {
            $(
                #[doc = concat!("Same as `", $alias, "`.")]
                #[doc(alias = $alias)]
                pub const $name: TvMode = TvMode::new(TvFormat::$format, ScanMode::$scan);
            )*
        }
    };
}

tv_modes! {
    NTSC_INT "VI_TVMODE_NTSC_INT" Ntsc Interlaced;
    NTSC_DS "VI_TVMODE_NTSC_DS" Ntsc NonInterlaced;
    NTSC_PROG "VI_TVMODE_NTSC_PROG" Ntsc Progressive;
    PAL_INT "VI_TVMODE_PAL_INT" Pal Interlaced;
    PAL_DS "VI_TVMODE_PAL_DS" Pal NonInterlaced;
    PAL_PROG "VI_TVMODE_PAL_PROG" Pal Progressive;
    EURGB60_INT "VI_TVMODE_EURGB60_INT" EuRgb60 Interlaced;
    EURGB60_DS "VI_TVMODE_EURGB60_DS" EuRgb60 NonInterlaced;
    EURGB60_PROG "VI_TVMODE_EURGB60_PROG" EuRgb60 Progressive;
    MPAL_INT "VI_TVMODE_MPAL_INT" Mpal Interlaced;
    MPAL_DS "VI_TVMODE_MPAL_DS" Mpal NonInterlaced;
    MPAL_PROG "VI_TVMODE_MPAL_PROG" Mpal Progressive;
    DEBUG_INT "VI_TVMODE_DEBUG_INT" Debug Interlaced;
    DEBUG_PROG "VI_TVMODE_DEBUG_PROG" Debug Progressive;
    DEBUG_PAL_INT "VI_TVMODE_DEBUG_PAL_INT" DebugPal Interlaced;
    DEBUG_PAL_DS "VI_TVMODE_DEBUG_PAL_DS" DebugPal NonInterlaced;
}

impl TvMode {
    /// Combines a standard with a scan mode.
    pub const fn new(format: TvFormat, scan: ScanMode) -> TvMode {
        TvMode { format, scan }
    }

    /// The mode number used by the C library: format times four plus scan
    /// mode.
    pub const fn code(self) -> u32 {
        ((self.format as u32) << 2) + self.scan as u32
    }

    /// Signal timing, or `None` when the hardware has no such mode.
    pub const fn timing(self) -> Option<&'static Timing> {
        use {ScanMode::*, TvFormat::*};
        let index = match (self.format, self.scan) {
            (Ntsc | EuRgb60, Interlaced) => 0,
            (Ntsc | EuRgb60, NonInterlaced) => 1,
            (Pal, Interlaced) => 2,
            (Pal, NonInterlaced) => 3,
            (Mpal, Interlaced) => 4,
            (Mpal, NonInterlaced) => 5,
            (Ntsc | EuRgb60 | Mpal | Debug, Progressive) => 6,
            (Pal, Progressive) => 7,
            _ => return None,
        };
        Some(&TIMINGS[index])
    }
}

/// Everything that describes a picture: television mode, frame buffer sizes,
/// position on screen and how the graphics processor filters the image.
#[doc(alias = "GXRModeObj")]
#[doc(alias = "_gx_rmodeobj")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderMode {
    /// Television mode.
    pub tv_mode: TvMode,
    /// Width of the frame buffers in pixels.
    pub fb_width: u16,
    /// Lines rendered by the graphics processor.
    pub efb_height: u16,
    /// Lines in the external frame buffer.
    pub xfb_height: u16,
    /// Horizontal position on screen.
    pub vi_x_origin: u16,
    /// Vertical position on screen.
    pub vi_y_origin: u16,
    /// Width on screen.
    pub vi_width: u16,
    /// Height on screen.
    pub vi_height: u16,
    /// Whether the external frame buffer holds a field or a frame.
    pub xfb_mode: XfbMode,
    /// Render only the lines of one field.
    pub field_rendering: bool,
    /// Antialiasing is on.
    pub antialias: bool,
    /// Sample positions for antialiasing, x and y in 1/12 pixels.
    pub sample_pattern: [[u8; 2]; 12],
    /// Weights of the vertical filter used when copying.
    pub vertical_filter: [u8; 7],
}

const CENTER: [[u8; 2]; 12] = [[6, 6]; 12];
const SPREAD: [[u8; 2]; 12] = [
    [3, 2],
    [9, 6],
    [3, 10],
    [3, 2],
    [9, 6],
    [3, 10],
    [9, 2],
    [3, 6],
    [9, 10],
    [9, 2],
    [3, 6],
    [9, 10],
];
const SHARP: [u8; 7] = [0, 0, 21, 22, 21, 0, 0];
const SOFT: [u8; 7] = [8, 8, 10, 12, 10, 8, 8];
const SMOOTH: [u8; 7] = [4, 8, 12, 16, 12, 8, 4];

macro_rules! render_modes {
    ($($name:ident $alias:literal: $format:ident $scan:ident
       [$fb:literal, $efb:literal, $xfb:literal, $x:literal, $y:literal, $w:literal, $h:literal]
       $mode:ident field=$field:literal aa=$aa:literal $filter:ident;)*) => {
        impl RenderMode {
            $(
                #[doc = concat!("Same as `", $alias, "`: ", $fb, " by ", $xfb, " frame buffer shown at ", $w, " by ", $h, ".")]
                #[doc(alias = $alias)]
                pub const $name: RenderMode = RenderMode {
                    tv_mode: TvMode::new(TvFormat::$format, ScanMode::$scan),
                    fb_width: $fb,
                    efb_height: $efb,
                    xfb_height: $xfb,
                    vi_x_origin: $x,
                    vi_y_origin: $y,
                    vi_width: $w,
                    vi_height: $h,
                    xfb_mode: XfbMode::$mode,
                    field_rendering: $field,
                    antialias: $aa,
                    sample_pattern: if $aa { SPREAD } else { CENTER },
                    vertical_filter: $filter,
                };
            )*
        }

        #[cfg(test)]
        const ALL_MODES: &[(&str, RenderMode)] = &[$(($alias, RenderMode::$name)),*];
    };
}

render_modes! {
    NTSC_240_DS "TVNtsc240Ds": Ntsc NonInterlaced [640, 240, 240, 40, 0, 640, 480] Single field=false aa=false SHARP;
    NTSC_240_DS_AA "TVNtsc240DsAa": Ntsc NonInterlaced [640, 240, 240, 40, 0, 640, 480] Single field=false aa=true SHARP;
    NTSC_240_INT "TVNtsc240Int": Ntsc Interlaced [640, 240, 240, 40, 0, 640, 480] Single field=true aa=false SHARP;
    NTSC_240_INT_AA "TVNtsc240IntAa": Ntsc Interlaced [640, 240, 240, 40, 0, 640, 480] Single field=true aa=true SHARP;
    NTSC_480_INT "TVNtsc480Int": Ntsc Interlaced [640, 480, 480, 40, 0, 640, 480] Double field=false aa=false SHARP;
    NTSC_480_INT_DF "TVNtsc480IntDf": Ntsc Interlaced [640, 480, 480, 40, 0, 640, 480] Double field=false aa=false SOFT;
    NTSC_480_INT_AA "TVNtsc480IntAa": Ntsc Interlaced [640, 242, 480, 40, 0, 640, 480] Double field=false aa=true SMOOTH;
    NTSC_480_PROG "TVNtsc480Prog": Ntsc Progressive [640, 480, 480, 40, 0, 640, 480] Single field=false aa=false SHARP;
    NTSC_480_PROG_SOFT "TVNtsc480ProgSoft": Ntsc Progressive [640, 480, 480, 40, 0, 640, 480] Single field=false aa=false SOFT;
    NTSC_480_PROG_AA "TVNtsc480ProgAa": Ntsc Progressive [640, 242, 480, 40, 0, 640, 480] Single field=false aa=true SMOOTH;
    MPAL_240_DS "TVMpal240Ds": Mpal NonInterlaced [640, 240, 240, 40, 0, 640, 480] Single field=false aa=false SHARP;
    MPAL_240_DS_AA "TVMpal240DsAa": Mpal NonInterlaced [640, 240, 240, 40, 0, 640, 480] Single field=false aa=true SHARP;
    MPAL_240_INT "TVMpal240Int": Mpal Interlaced [640, 240, 240, 40, 0, 640, 480] Single field=true aa=false SHARP;
    MPAL_240_INT_AA "TVMpal240IntAa": Mpal Interlaced [640, 240, 240, 40, 0, 640, 480] Single field=true aa=true SHARP;
    MPAL_480_INT "TVMpal480Int": Mpal Interlaced [640, 480, 480, 40, 0, 640, 480] Double field=false aa=false SHARP;
    MPAL_480_INT_DF "TVMpal480IntDf": Mpal Interlaced [640, 480, 480, 40, 0, 640, 480] Double field=false aa=false SOFT;
    MPAL_480_INT_AA "TVMpal480IntAa": Mpal Interlaced [640, 242, 480, 40, 0, 640, 480] Double field=false aa=true SMOOTH;
    MPAL_480_PROG "TVMpal480Prog": Mpal Progressive [640, 480, 480, 40, 0, 640, 480] Single field=false aa=false SHARP;
    MPAL_480_PROG_SOFT "TVMpal480ProgSoft": Mpal Progressive [640, 480, 480, 40, 0, 640, 480] Single field=false aa=false SOFT;
    MPAL_480_PROG_AA "TVMpal480ProgAa": Mpal Progressive [640, 242, 480, 40, 0, 640, 480] Single field=false aa=true SMOOTH;
    PAL_264_DS "TVPal264Ds": Pal NonInterlaced [640, 264, 264, 40, 12, 640, 528] Single field=false aa=false SHARP;
    PAL_264_DS_AA "TVPal264DsAa": Pal NonInterlaced [640, 264, 264, 40, 12, 640, 528] Single field=false aa=true SHARP;
    PAL_264_INT "TVPal264Int": Pal Interlaced [640, 264, 264, 40, 24, 640, 528] Single field=true aa=false SHARP;
    PAL_264_INT_AA "TVPal264IntAa": Pal Interlaced [640, 264, 264, 40, 24, 640, 528] Single field=true aa=true SHARP;
    PAL_528_INT "TVPal528Int": Pal Interlaced [640, 528, 528, 40, 24, 640, 528] Double field=false aa=false SHARP;
    PAL_528_INT_DF "TVPal528IntDf": Pal Interlaced [640, 528, 528, 40, 24, 640, 528] Double field=false aa=false SOFT;
    PAL_524_INT_AA "TVPal524IntAa": Pal Interlaced [640, 264, 524, 40, 24, 640, 524] Double field=false aa=true SMOOTH;
    PAL_576_INT_DF_SCALE "TVPal576IntDfScale": Pal Interlaced [640, 480, 576, 40, 0, 640, 576] Double field=false aa=false SOFT;
    PAL_528_PROG "TVPal528Prog": Pal Progressive [640, 528, 528, 40, 24, 640, 528] Single field=false aa=false SHARP;
    PAL_528_PROG_SOFT "TVPal528ProgSoft": Pal Progressive [640, 528, 528, 40, 24, 640, 528] Single field=false aa=false SOFT;
    PAL_524_PROG_AA "TVPal524ProgAa": Pal Progressive [640, 264, 524, 40, 24, 640, 524] Single field=false aa=true SMOOTH;
    PAL_576_PROG_SCALE "TVPal576ProgScale": Pal Progressive [640, 480, 576, 40, 0, 640, 576] Single field=false aa=false SHARP;
    EURGB60_240_DS "TVEurgb60Hz240Ds": EuRgb60 NonInterlaced [640, 240, 240, 40, 0, 640, 480] Single field=false aa=false SHARP;
    EURGB60_240_DS_AA "TVEurgb60Hz240DsAa": EuRgb60 NonInterlaced [640, 240, 240, 40, 0, 640, 480] Single field=false aa=true SHARP;
    EURGB60_240_INT "TVEurgb60Hz240Int": EuRgb60 Interlaced [640, 240, 240, 40, 0, 640, 480] Single field=true aa=false SHARP;
    EURGB60_240_INT_AA "TVEurgb60Hz240IntAa": EuRgb60 Interlaced [640, 240, 240, 40, 0, 640, 480] Single field=true aa=true SHARP;
    EURGB60_480_INT "TVEurgb60Hz480Int": EuRgb60 Interlaced [640, 480, 480, 40, 0, 640, 480] Double field=false aa=false SHARP;
    EURGB60_480_INT_DF "TVEurgb60Hz480IntDf": EuRgb60 Interlaced [640, 480, 480, 40, 0, 640, 480] Double field=false aa=false SOFT;
    EURGB60_480_INT_AA "TVEurgb60Hz480IntAa": EuRgb60 Interlaced [640, 242, 480, 40, 0, 640, 480] Double field=false aa=true SMOOTH;
    EURGB60_480_PROG "TVEurgb60Hz480Prog": EuRgb60 Progressive [640, 480, 480, 40, 0, 640, 480] Single field=false aa=false SHARP;
    EURGB60_480_PROG_SOFT "TVEurgb60Hz480ProgSoft": EuRgb60 Progressive [640, 480, 480, 40, 0, 640, 480] Single field=false aa=false SOFT;
    EURGB60_480_PROG_AA "TVEurgb60Hz480ProgAa": EuRgb60 Progressive [640, 242, 480, 40, 0, 640, 480] Single field=false aa=true SMOOTH;
}

impl RenderMode {
    /// The usual mode for a television standard.
    pub const fn preferred(format: TvFormat, progressive: bool) -> RenderMode {
        match (format.effective(), progressive) {
            (TvFormat::Pal, true) => RenderMode::PAL_576_PROG_SCALE,
            (TvFormat::Pal, false) => RenderMode::PAL_576_INT_DF_SCALE,
            (TvFormat::Mpal, true) => RenderMode::MPAL_480_PROG,
            (TvFormat::Mpal, false) => RenderMode::MPAL_480_INT_DF,
            (TvFormat::EuRgb60, true) => RenderMode::EURGB60_480_PROG,
            (TvFormat::EuRgb60, false) => RenderMode::EURGB60_480_INT_DF,
            (_, true) => RenderMode::NTSC_480_PROG,
            (_, false) => RenderMode::NTSC_480_INT_DF,
        }
    }

    /// Bytes per line of the external frame buffer.
    pub const fn stride(&self) -> usize {
        padded_width(self.fb_width) as usize * BYTES_PER_PIXEL
    }

    /// Bytes needed for the external frame buffer.
    #[doc(alias = "VIDEO_GetFrameBufferSize")]
    pub const fn framebuffer_size(&self) -> usize {
        // The copy hardware writes up to four lines more when antialiasing.
        let extra = if self.antialias { 4 } else { 0 };
        self.stride() * (self.xfb_height as usize + extra)
    }
}

/// Rounds a frame buffer width up to the multiple of 16 the hardware needs.
#[doc(alias = "VIDEO_PadFramebufferWidth")]
pub const fn padded_width(width: u16) -> u16 {
    width.wrapping_add(15) & !15
}

/// Signal timing of a television mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    equ: u16,
    acv: u16,
    prb: [u16; 2],
    psb: [u16; 2],
    bs: [u16; 4],
    be: [u16; 4],
    half_lines: u16,
    half_line_width: u16,
    hsy: u16,
    hcs: u16,
    hce: u16,
    hbe640: u16,
    hbs640: u16,
}

impl Timing {
    /// Half lines per field.
    pub const fn half_lines(&self) -> u16 {
        self.half_lines
    }

    /// Width of half a line in pixels.
    pub const fn half_line_width(&self) -> u16 {
        self.half_line_width
    }

    /// Visible lines per field.
    pub const fn active_lines(&self) -> u16 {
        self.acv
    }

    /// Half line at a beam position as the position registers report it.
    pub const fn half_line(&self, horizontal: u16, vertical: u16) -> u32 {
        let h = (horizontal as u32).wrapping_sub(1);
        let v = (vertical as u32).wrapping_sub(1) << 1;
        v.wrapping_add(h / self.half_line_width as u32)
    }

    /// Line inside the field for a half line of the frame.
    pub const fn line(&self, half_line: u32) -> u32 {
        let field = self.half_lines as u32;
        (if half_line >= field {
            half_line - field
        } else {
            half_line
        }) >> 1
    }
}

const fn timing(
    equ: u16,
    acv: u16,
    [prb_odd, prb_even, psb_odd, psb_even]: [u16; 4],
    bs: [u16; 4],
    be: [u16; 4],
    [half_lines, half_line_width]: [u16; 2],
    [hsy, hcs, hce, hbe640, hbs640]: [u16; 5],
) -> Timing {
    Timing {
        equ,
        acv,
        prb: [prb_odd, prb_even],
        psb: [psb_odd, psb_even],
        bs,
        be,
        half_lines,
        half_line_width,
        hsy,
        hcs,
        hce,
        hbe640,
        hbs640,
    }
}

const TIMINGS: [Timing; 8] = [
    timing(
        6,
        240,
        [0x18, 0x19, 3, 2],
        [0x0c, 0x0d, 0x0c, 0x0d],
        [0x208, 0x207, 0x208, 0x207],
        [0x20d, 0x1ad],
        [0x40, 0x47, 0x69, 0xa2, 0x175],
    ),
    timing(
        6,
        240,
        [0x18, 0x18, 4, 4],
        [0x0c; 4],
        [0x208; 4],
        [0x20e, 0x1ad],
        [0x40, 0x47, 0x69, 0xa2, 0x175],
    ),
    timing(
        5,
        288,
        [0x21, 0x22, 1, 0],
        [0x0d, 0x0c, 0x0b, 0x0a],
        [0x26b, 0x26a, 0x269, 0x26c],
        [0x271, 0x1b0],
        [0x40, 0x4b, 0x6a, 0xac, 0x17c],
    ),
    timing(
        5,
        288,
        [0x21, 0x21, 0, 0],
        [0x0d, 0x0b, 0x0d, 0x0b],
        [0x26b, 0x26d, 0x26b, 0x26d],
        [0x270, 0x1b0],
        [0x40, 0x4b, 0x6a, 0xac, 0x17c],
    ),
    timing(
        6,
        240,
        [0x18, 0x19, 3, 2],
        [0x10, 0x0f, 0x0e, 0x0d],
        [0x206, 0x205, 0x204, 0x207],
        [0x20d, 0x1ad],
        [0x40, 0x4e, 0x70, 0xa2, 0x175],
    ),
    timing(
        6,
        240,
        [0x18, 0x18, 4, 4],
        [0x10, 0x0e, 0x10, 0x0e],
        [0x206, 0x208, 0x206, 0x208],
        [0x20e, 0x1ad],
        [0x40, 0x4e, 0x70, 0xa2, 0x175],
    ),
    timing(
        12,
        480,
        [0x30, 0x30, 6, 6],
        [0x18; 4],
        [0x40e; 4],
        [0x41a, 0x1ad],
        [0x40, 0x47, 0x69, 0xa2, 0x175],
    ),
    timing(
        10,
        576,
        [0x44, 0x44, 0, 0],
        [0x14; 4],
        [0x4d8; 4],
        [0x4e2, 0x1b0],
        [0x40, 0x4b, 0x6a, 0xac, 0x17c],
    ),
];

/// Register writes for the antialiasing filter and the default width, sent
/// once at startup.
pub const FILTER_REGISTERS: [(usize, u16); 15] = {
    const TAPS: [u16; 25] = [
        0x1f0, 0x1dc, 0x1ae, 0x174, 0x129, 0x0db, 0x08e, 0x046, 0x00c, 0x0e2, 0x0cb, 0x0c0, 0x0c4,
        0x0cf, 0x0de, 0x0ec, 0x0fc, 0x008, 0x00f, 0x013, 0x013, 0x00f, 0x00c, 0x008, 0x001,
    ];
    const fn wide(i: usize) -> [u16; 2] {
        [
            (TAPS[i + 1] >> 6) | (TAPS[i + 2] << 4),
            TAPS[i] | ((TAPS[i + 1] & 0x3f) << 10),
        ]
    }
    const fn narrow(i: usize) -> u16 {
        TAPS[i] | (TAPS[i + 1] << 8)
    }
    [
        (38, wide(0)[0]),
        (39, wide(0)[1]),
        (40, wide(3)[0]),
        (41, wide(3)[1]),
        (42, wide(6)[0]),
        (43, wide(6)[1]),
        (44, narrow(11)),
        (45, narrow(9)),
        (46, narrow(15)),
        (47, narrow(13)),
        (48, narrow(19)),
        (49, narrow(17)),
        (50, narrow(23)),
        (51, narrow(21)),
        (56, 640),
    ]
};

/// Register values that bring up the interface with a black picture. The last
/// two entries turn the output on.
pub fn startup_registers(mode: TvMode) -> Option<[(usize, u16); 21]> {
    let tm = mode.timing()?;
    let format = match mode.format {
        TvFormat::DebugPal | TvFormat::EuRgb60 => 0,
        other => other as u16,
    };
    let progressive = mode.scan == ScanMode::Progressive;
    let non_interlaced = mode.scan != ScanMode::Interlaced;
    let blank = (tm.acv << 1) - 2;
    Some([
        (2, (tm.hcs << 8) | tm.hce),
        (3, tm.half_line_width),
        (4, tm.hbs640 << 1),
        (5, (tm.hbe640 << 7) | tm.hsy),
        (0, tm.equ),
        (6, tm.psb[0] + 2),
        (7, tm.prb[0] + blank),
        (8, tm.psb[1] + 2),
        (9, tm.prb[1] + blank),
        (10, (tm.be[2] << 5) | tm.bs[2]),
        (11, (tm.be[0] << 5) | tm.bs[0]),
        (12, (tm.be[3] << 5) | tm.bs[3]),
        (13, (tm.be[1] << 5) | tm.bs[1]),
        (24, 0x1000 | (tm.half_lines / 2 + 1)),
        (25, tm.half_line_width + 1),
        (26, 0x1001),
        (27, 0x0001),
        (36, 0x2828),
        (56, 640),
        (1, (format << 8) | (u16::from(non_interlaced) << 2) | 1),
        (54, u16::from(progressive)),
    ])
}

/// Picture settings and the register values that follow from them.
///
/// Changes are collected until [`Encoder::flush`]; the driver then takes them
/// with [`Encoder::take_pending`] at the next retrace.
#[doc(alias = "_horVer")]
#[derive(Clone, Debug)]
pub struct Encoder {
    regs: [u16; REGISTER_COUNT],
    changed: u64,
    pending: [u16; REGISTER_COUNT],
    pending_changed: u64,
    scan_changed: bool,
    pending_scan_changed: bool,
    flushed: bool,

    tv_mode: TvMode,
    timing: &'static Timing,
    y: u16,
    height: u16,
    shown_height: u16,
    words_per_line: u16,
    xfb_mode: XfbMode,
    black: bool,
    /// Physical address, once a frame buffer was set.
    framebuffer: Option<u32>,

    live_timing: &'static Timing,
    live_format: TvFormat,
}

impl Encoder {
    /// Takes over the mode the interface is in. `display` is the value of the
    /// display configuration register.
    pub fn new(display: u16) -> Encoder {
        let format = TvFormat::from_display_bits(display >> 8);
        let scan = if display & 4 != 0 {
            ScanMode::NonInterlaced
        } else {
            ScanMode::Interlaced
        };
        let lookup = match format {
            TvFormat::Debug => TvFormat::Ntsc,
            other => other,
        };
        let timing = match TvMode::new(lookup, scan).timing() {
            Some(timing) => timing,
            None => &TIMINGS[0],
        };
        let mut regs = [0; REGISTER_COUNT];
        regs[1] = display;
        Encoder {
            regs,
            changed: 0,
            pending: [0; REGISTER_COUNT],
            pending_changed: 0,
            scan_changed: false,
            pending_scan_changed: false,
            flushed: false,
            tv_mode: TvMode::new(format, scan),
            timing,
            y: 0,
            height: timing.acv << 1,
            shown_height: timing.acv << 1,
            words_per_line: 40,
            xfb_mode: XfbMode::Single,
            black: true,
            framebuffer: None,
            live_timing: timing,
            live_format: format,
        }
    }

    fn set(&mut self, register: usize, value: u16) {
        self.regs[register] = value;
        self.changed |= 1 << register;
    }

    /// Applies a render mode. `offset_x` is the horizontal position the owner
    /// chose in the console settings. Returns `false` and changes nothing when
    /// the television mode has no timing.
    pub fn configure(&mut self, mode: &RenderMode, offset_x: i8) -> bool {
        let Some(tm) = mode.tv_mode.timing() else {
            return false;
        };
        let scan = mode.tv_mode.scan;
        if scan != self.tv_mode.scan {
            self.scan_changed = true;
        }
        self.tv_mode = mode.tv_mode;
        self.timing = tm;
        self.xfb_mode = mode.xfb_mode;
        self.y = match scan {
            ScanMode::NonInterlaced => mode.vi_y_origin << 1,
            _ => mode.vi_y_origin,
        };
        self.height = match (scan, mode.xfb_mode) {
            (ScanMode::Progressive, _) | (_, XfbMode::Double) => mode.xfb_height,
            (_, XfbMode::Single) => mode.xfb_height << 1,
        };
        let odd = i32::from(self.y & 1);
        let below = i32::from(self.y) + i32::from(self.height) - (i32::from(tm.acv << 1) - odd);
        self.shown_height = self.height - below.max(0) as u16;

        let field = if tm.half_lines % 2 != 0 {
            tm.half_line_width
        } else {
            0
        };
        self.set(24, 0x1000 | (tm.half_lines / 2 + 1));
        self.set(25, field + 1);

        let progressive = scan == ScanMode::Progressive;
        let mut display = self.regs[1] & !0x030c;
        if scan != ScanMode::Interlaced {
            display |= 4;
        }
        if mode.tv_mode.format != TvFormat::EuRgb60 {
            display |= (mode.tv_mode.format as u16 & 3) << 8;
        }
        self.set(1, display);
        self.set(54, (self.regs[54] & !1) | u16::from(progressive));

        if mode.fb_width < mode.vi_width {
            let (from, to) = (u32::from(mode.fb_width), u32::from(mode.vi_width));
            self.set(37, 0x1000 | ((to + ((from << 8) - 1)) / to) as u16);
            self.set(56, mode.fb_width);
        } else {
            self.set(37, 0x100);
        }

        let last_x = i32::from(MAX_WIDTH) - i32::from(mode.vi_width);
        let x = (i32::from(mode.vi_x_origin) + i32::from(offset_x))
            .max(0)
            .min(last_x);
        self.set(2, (tm.hcs << 8) | tm.hce);
        self.set(3, tm.half_line_width);
        let start = (i32::from(tm.hbe640) + x - 40) as u32 & 0x1ff;
        let end = (i32::from(tm.hbs640) + x + 40 - last_x) as u32;
        self.set(4, (end << 1) as u16);
        self.set(5, (start << 7) as u16 | tm.hsy);

        self.set(10, (tm.be[2] << 5) | tm.bs[2]);
        self.set(11, (tm.be[0] << 5) | tm.bs[0]);
        self.set(12, (tm.be[3] << 5) | tm.bs[3]);
        self.set(13, (tm.be[1] << 5) | tm.bs[1]);

        self.words_per_line = (mode.fb_width.wrapping_add(15) / 16) & 0xff;
        let skip = match mode.xfb_mode {
            XfbMode::Single => self.words_per_line,
            XfbMode::Double => (self.words_per_line << 1) & 0xff,
        };
        self.set(36, (self.words_per_line << 8) | skip);

        if let Some(address) = self.framebuffer {
            self.set_framebuffer(address);
        }
        self.set_vertical(self.shown_height);
        true
    }

    /// Sets the frame buffer by its physical address.
    pub fn set_framebuffer(&mut self, physical: u32) {
        self.framebuffer = Some(physical);
        let line = (u32::from(self.words_per_line) << 5) & 0x1fe0;
        let mut fields = [physical, physical];
        if self.xfb_mode == XfbMode::Double {
            fields[1] += line;
        }
        if self.y % 2 != 0 {
            fields.swap(0, 1);
        }
        // Addresses beyond 16 MB only fit when counted in units of 32 bytes.
        let wide = fields.iter().any(|&f| f >= 0x0100_0000);
        if wide {
            fields = fields.map(|f| f >> 5);
        }
        let [top, bottom] = fields;
        self.set(14, (u16::from(wide) << 12) | (top >> 16) as u16 & 0xff);
        self.set(15, top as u16);
        self.set(18, (bottom >> 16) as u16 & 0xff);
        self.set(19, bottom as u16);
    }

    /// The four frame buffer registers, for a change that must not wait for
    /// the next retrace.
    pub fn framebuffer_registers(&self) -> [(usize, u16); 4] {
        [14, 15, 18, 19].map(|r| (r, self.regs[r]))
    }

    /// Blanks the picture or shows it again.
    pub fn set_black(&mut self, black: bool) {
        self.black = black;
        self.set_vertical(self.height);
    }

    fn set_vertical(&mut self, height: u16) {
        let tm = self.timing;
        let (fields, scale) = if tm.equ >= 10 { (1, 2) } else { (2, 1) };
        let (y, h) = (i32::from(self.y), i32::from(height));
        let before = scale * y;
        let after = scale * (i32::from(tm.acv) * fields - h - y);
        let (odd, even) = if self.y % 2 != 0 { (1, 0) } else { (0, 1) };

        let mut lines = h / fields;
        let mut prb = [odd, even].map(|f: usize| i32::from(tm.prb[f]) + before);
        let mut psb = [odd, even].map(|f: usize| i32::from(tm.psb[f]) + after);
        if self.black {
            prb = prb.map(|v| v + (lines << 1) - 2);
            psb = psb.map(|v| v + 2);
            lines = 0;
        }
        self.set(0, (lines << 4) as u16 | tm.equ);
        self.set(6, psb[0] as u16);
        self.set(7, prb[0] as u16);
        self.set(8, psb[1] as u16);
        self.set(9, prb[1] as u16);
    }

    /// Hands the collected changes over to the next retrace.
    pub fn flush(&mut self) {
        self.pending_scan_changed |= self.scan_changed;
        self.scan_changed = false;
        self.pending_changed |= self.changed;
        for register in bits(self.changed) {
            self.pending[register] = self.regs[register];
        }
        self.changed = 0;
        self.flushed = true;
    }

    /// Takes the register values to write now. A change of the scan mode has
    /// to wait for the upper field, so `None` means to try again at the next
    /// retrace. `None` also means that nothing was flushed.
    pub fn take_pending(
        &mut self,
        field: Field,
    ) -> Option<impl Iterator<Item = (usize, u16)> + use<>> {
        if !self.flushed || (self.pending_scan_changed && field != Field::Above) {
            return None;
        }
        self.flushed = false;
        self.pending_scan_changed = false;
        self.live_timing = self.timing;
        self.live_format = self.tv_mode.format;
        let (changed, values) = (self.pending_changed, self.pending);
        self.pending_changed = 0;
        Some(bits(changed).map(move |r| (r, values[r])))
    }

    /// Timing of the mode that is on screen.
    pub fn live_timing(&self) -> &'static Timing {
        self.live_timing
    }

    /// Television standard that is on screen.
    pub fn live_format(&self) -> TvFormat {
        self.live_format
    }

    /// Field shown at a beam position.
    pub fn field(&self, horizontal: u16, vertical: u16) -> Field {
        let half_line = self.live_timing.half_line(horizontal, vertical);
        if half_line < u32::from(self.live_timing.half_lines) {
            Field::Above
        } else {
            Field::Below
        }
    }

    /// Field that will be shown next. A picture that starts on an odd line has
    /// its fields swapped.
    pub fn next_field(&self, horizontal: u16, vertical: u16) -> Field {
        let next_is_above = self.field(horizontal, vertical) == Field::Below;
        if next_is_above != (self.y % 2 != 0) {
            Field::Above
        } else {
            Field::Below
        }
    }

    /// Physical address of the frame buffer set last.
    pub fn framebuffer(&self) -> Option<u32> {
        self.framebuffer
    }
}

fn bits(mut mask: u64) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        let bit = mask.trailing_zeros() as usize;
        mask &= mask.wrapping_sub(1);
        (bit < 64).then_some(bit)
    })
}

/// Register writes that set up the audio and video encoder chip of the Wii,
/// as `(first register, bytes)`.
pub const AV_ENCODER_SETUP: [(u8, &[u8]); 7] = [
    (0x00, &[0]),
    (0x71, &[0x8e, 0x8e]),
    (0x02, &[7]),
    (0x05, &[0, 0]),
    (0x08, &[0, 0]),
    (0x7a, &[0, 0, 0, 0]),
    (0x40, &[0; 26]),
];

/// Second half of the encoder setup: output mode and gamma table.
pub const AV_ENCODER_OUTPUT: [(u8, &[u8]); 4] = [
    (0x0a, &[0]),
    (0x03, &[1]),
    (
        0x10,
        &[
            0x10, 0x00, 0x10, 0x00, 0x10, 0x00, 0x10, 0x00, 0x10, 0x00, 0x10, 0x00, 0x10, 0x20,
            0x40, 0x60, 0x80, 0xa0, 0xeb, 0x10, 0x00, 0x20, 0x00, 0x40, 0x00, 0x60, 0x00, 0x80,
            0x00, 0xa0, 0x00, 0xeb, 0x00,
        ],
    ),
    (0x04, &[1]),
];

/// Value of the encoder's output selection register for a television standard
/// and the state of the component cable.
pub const fn av_encoder_output(format: TvFormat, component: bool) -> u8 {
    let region = match format {
        TvFormat::Pal | TvFormat::EuRgb60 => 2,
        TvFormat::Mpal => 1,
        _ => 0,
    };
    ((component as u8) << 5) | region
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn hash(regs: &[u16]) -> u32 {
        regs.iter().fold(2_166_136_261, |h, &r| {
            (h ^ u32::from(r)).wrapping_mul(16_777_619)
        })
    }

    /// Register hashes of the C library for every mode, in three setups:
    /// visible without frame buffer, black with a low buffer and an offset of
    /// 5, visible with a high buffer and an offset of -9.
    const EXPECTED: [[u32; 3]; 42] = [
        [0x8647_3964, 0x4036_33c6, 0x6b86_7bf2],
        [0x8647_3964, 0x4036_33c6, 0x6b86_7bf2],
        [0x9507_d792, 0x7f52_b16c, 0xd2ed_9878],
        [0x9507_d792, 0x7f52_b16c, 0xd2ed_9878],
        [0xd0b6_d66a, 0x2ddd_b914, 0x9f4c_f9e8],
        [0xd0b6_d66a, 0x2ddd_b914, 0x9f4c_f9e8],
        [0xd0b6_d66a, 0x2ddd_b914, 0x9f4c_f9e8],
        [0x98b2_c85d, 0x74c3_0fdf, 0x9c57_4c33],
        [0x98b2_c85d, 0x74c3_0fdf, 0x9c57_4c33],
        [0x98b2_c85d, 0x74c3_0fdf, 0x9c57_4c33],
        [0x5c12_e2d9, 0xf79d_93ab, 0xada8_bd47],
        [0x5c12_e2d9, 0xf79d_93ab, 0xada8_bd47],
        [0xa243_e1e7, 0x8ed5_6b69, 0x7995_f9bd],
        [0xa243_e1e7, 0x8ed5_6b69, 0x7995_f9bd],
        [0x3c2c_96df, 0x24d8_71d1, 0x0022_cc1d],
        [0x3c2c_96df, 0x24d8_71d1, 0x0022_cc1d],
        [0x3c2c_96df, 0x24d8_71d1, 0x0022_cc1d],
        [0x714a_525d, 0xbaad_91df, 0x312d_e633],
        [0x714a_525d, 0xbaad_91df, 0x312d_e633],
        [0x714a_525d, 0xbaad_91df, 0x312d_e633],
        [0x8f52_9ea8, 0xb502_1572, 0x57ff_4c0a],
        [0x8f52_9ea8, 0xb502_1572, 0x57ff_4c0a],
        [0xa0b9_ae1e, 0x9a9f_34a0, 0x36ef_5e2c],
        [0xa0b9_ae1e, 0x9a9f_34a0, 0x36ef_5e2c],
        [0xd616_a0e6, 0x4b35_96d8, 0x1a62_e5cc],
        [0xd616_a0e6, 0x4b35_96d8, 0x1a62_e5cc],
        [0xc994_eb56, 0x73d8_d930, 0x5ce4_0354],
        [0x5518_c0f6, 0x63b6_c0b8, 0xdba6_d47c],
        [0x1dbb_2059, 0x1997_7c4f, 0xf5d1_91bb],
        [0x1dbb_2059, 0x1997_7c4f, 0xf5d1_91bb],
        [0xc146_d639, 0x1fc3_484f, 0x39f4_df5b],
        [0x6e2c_b079, 0x00d2_4d4f, 0xa348_611b],
        [0x8647_3964, 0x4036_33c6, 0x6b86_7bf2],
        [0x8647_3964, 0x4036_33c6, 0x6b86_7bf2],
        [0x9507_d792, 0x7f52_b16c, 0xd2ed_9878],
        [0x9507_d792, 0x7f52_b16c, 0xd2ed_9878],
        [0xd0b6_d66a, 0x2ddd_b914, 0x9f4c_f9e8],
        [0xd0b6_d66a, 0x2ddd_b914, 0x9f4c_f9e8],
        [0xd0b6_d66a, 0x2ddd_b914, 0x9f4c_f9e8],
        [0x98b2_c85d, 0x74c3_0fdf, 0x9c57_4c33],
        [0x98b2_c85d, 0x74c3_0fdf, 0x9c57_4c33],
        [0x98b2_c85d, 0x74c3_0fdf, 0x9c57_4c33],
    ];

    #[test]
    fn registers_match_the_c_library() {
        for (i, (name, mode)) in ALL_MODES.iter().enumerate() {
            for (pass, &(black, fb, offset)) in [
                (false, None, 0),
                (true, Some(0x0045_6780), 5),
                (false, Some(0x1123_4560), -9),
            ]
            .iter()
            .enumerate()
            {
                let mut encoder = Encoder::new(0);
                encoder.black = black;
                encoder.framebuffer = fb;
                assert!(encoder.configure(mode, offset));
                assert_eq!(hash(&encoder.regs), EXPECTED[i][pass], "{name} pass {pass}");
            }
        }
    }

    #[test]
    fn flush_waits_for_the_upper_field_when_the_scan_mode_changes() {
        let mut encoder = Encoder::new(0);
        assert!(encoder.take_pending(Field::Above).is_none());
        encoder.configure(&RenderMode::NTSC_480_PROG, 0);
        encoder.flush();
        assert!(encoder.take_pending(Field::Below).is_none());
        let writes: Vec<_> = encoder.take_pending(Field::Above).unwrap().collect();
        assert!(writes.contains(&(54, 1)));
        assert!(writes.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(encoder.live_timing(), &TIMINGS[6]);
        assert!(encoder.take_pending(Field::Above).is_none());

        encoder.set_framebuffer(0x0010_0000);
        encoder.flush();
        let writes: Vec<_> = encoder.take_pending(Field::Below).unwrap().collect();
        assert_eq!(writes, [(14, 0x10), (15, 0), (18, 0x10), (19, 0)]);
    }

    #[test]
    fn beam_position() {
        let encoder = Encoder::new(0);
        assert_eq!(encoder.field(1, 1), Field::Above);
        assert_eq!(encoder.field(1, 263), Field::Above);
        assert_eq!(encoder.field(0x1ae, 263), Field::Below);
        assert_eq!(encoder.next_field(1, 1), Field::Below);
        assert_eq!(TIMINGS[0].line(TIMINGS[0].half_line(1, 100)), 99);
        assert_eq!(TIMINGS[0].line(0x20d + 9), 4);
    }

    #[test]
    fn sizes() {
        assert_eq!(padded_width(640), 640);
        assert_eq!(padded_width(641), 656);
        assert_eq!(
            RenderMode::NTSC_480_INT_DF.framebuffer_size(),
            640 * 480 * 2
        );
        assert_eq!(
            RenderMode::NTSC_480_INT_AA.framebuffer_size(),
            640 * 484 * 2
        );
        assert_eq!(TvMode::EURGB60_PROG.code(), 22);
        assert!(TvMode::DEBUG_INT.timing().is_none());
        let mode = RenderMode {
            tv_mode: TvMode::DEBUG_INT,
            ..RenderMode::NTSC_480_INT
        };
        assert!(!Encoder::new(0).configure(&mode, 0));
    }

    #[test]
    fn startup_values() {
        let regs = startup_registers(TvMode::NTSC_INT).unwrap();
        assert_eq!(regs[0], (2, 0x4769));
        assert_eq!(regs[19], (1, 1));
        assert_eq!(FILTER_REGISTERS[0], (38, 0x1ae7));
        assert_eq!(FILTER_REGISTERS[1], (39, 0x71f0));
        assert_eq!(FILTER_REGISTERS[6], (44, 0xc4c0));
        assert_eq!(av_encoder_output(TvFormat::Pal, true), 0x22);
    }
}
