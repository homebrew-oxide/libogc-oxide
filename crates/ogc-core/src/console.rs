// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Text console that draws into an external frame buffer and understands the
//! usual ANSI escape sequences.

use crate::color::PixelPair;
use crate::font;

/// Width of a character in pixels.
#[doc(alias = "FONT_XSIZE")]
pub const CHAR_WIDTH: usize = 8;
/// Height of a character in pixels.
#[doc(alias = "FONT_YSIZE")]
pub const CHAR_HEIGHT: usize = 16;

const WORDS_PER_CHAR: usize = CHAR_WIDTH / 2;

const PALETTE: [PixelPair; 24] = [
    PixelPair(0x1080_1080),
    PixelPair(0x3170_31b1),
    PixelPair(0x5160_5157),
    PixelPair(0x734f_7387),
    PixelPair(0x1cb1_1c79),
    PixelPair(0x3ea0_3ea9),
    PixelPair(0x5e90_5e4f),
    PixelPair(0xc080_c080),
    PixelPair(0x1080_1080),
    PixelPair(0x535f_53e2),
    PixelPair(0x9340_932e),
    PixelPair(0xd61e_d68f),
    PixelPair(0x29e2_2971),
    PixelPair(0x6cc0_6cd2),
    PixelPair(0xaca1_ac1e),
    PixelPair(0xf080_f080),
    PixelPair(0x1080_1080),
    PixelPair(0x2377_239c),
    PixelPair(0x356e_3569),
    PixelPair(0x4864_4884),
    PixelPair(0x179c_177c),
    PixelPair(0x2a92_2a97),
    PixelPair(0x3c89_3c64),
    PixelPair(0x7080_7080),
];

/// The eight basic text colors, numbered as in escape sequences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum TextColor {
    #[doc(alias = "CONSOLE_COLOR_BLACK")]
    Black = 0,
    #[doc(alias = "CONSOLE_COLOR_RED")]
    Red = 1,
    #[doc(alias = "CONSOLE_COLOR_GREEN")]
    Green = 2,
    #[doc(alias = "CONSOLE_COLOR_YELLOW")]
    Yellow = 3,
    #[doc(alias = "CONSOLE_COLOR_BLUE")]
    Blue = 4,
    #[doc(alias = "CONSOLE_COLOR_MAGENTA")]
    Magenta = 5,
    #[doc(alias = "CONSOLE_COLOR_CYAN")]
    Cyan = 6,
    #[doc(alias = "CONSOLE_COLOR_WHITE")]
    White = 7,
}

/// Escape sequences for text colors, ready to be used in format strings.
#[doc(alias = "CONSOLE_ESC")]
pub mod escape {
    macro_rules! escapes {
        ($($name:ident $alias:literal $value:literal;)*) => {
            $(
                #[doc = concat!("Same as `", $alias, "`.")]
                #[doc(alias = $alias)]
                pub const $name: &str = concat!("\x1b[", $value);
            )*
        };
    }

    escapes! {
        RESET "CONSOLE_RESET" "0m";
        BLACK "CONSOLE_BLACK" "30m";
        RED "CONSOLE_RED" "31;1m";
        GREEN "CONSOLE_GREEN" "32;1m";
        YELLOW "CONSOLE_YELLOW" "33;1m";
        BLUE "CONSOLE_BLUE" "34;1m";
        MAGENTA "CONSOLE_MAGENTA" "35;1m";
        CYAN "CONSOLE_CYAN" "36;1m";
        WHITE "CONSOLE_WHITE" "37;1m";
        BG_BLACK "CONSOLE_BG_BLACK" "40m";
        BG_RED "CONSOLE_BG_RED" "41;1m";
        BG_GREEN "CONSOLE_BG_GREEN" "42;1m";
        BG_YELLOW "CONSOLE_BG_YELLOW" "43;1m";
        BG_BLUE "CONSOLE_BG_BLUE" "44;1m";
        BG_MAGENTA "CONSOLE_BG_MAGENTA" "45;1m";
        BG_CYAN "CONSOLE_BG_CYAN" "46;1m";
        BG_WHITE "CONSOLE_BG_WHITE" "47;1m";
    }
}

bitflags::bitflags! {
    /// Text attributes. Italic, blinking and concealed text is remembered but
    /// drawn like normal text.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Style: u32 {
        #[doc(alias = "CONSOLE_COLOR_BOLD")]
        const BOLD = 1 << 0;
        #[doc(alias = "CONSOLE_COLOR_FAINT")]
        const FAINT = 1 << 1;
        #[doc(alias = "CONSOLE_ITALIC")]
        const ITALIC = 1 << 2;
        #[doc(alias = "CONSOLE_UNDERLINE")]
        const UNDERLINE = 1 << 3;
        #[doc(alias = "CONSOLE_BLINK_SLOW")]
        const BLINK_SLOW = 1 << 4;
        #[doc(alias = "CONSOLE_BLINK_FAST")]
        const BLINK_FAST = 1 << 5;
        #[doc(alias = "CONSOLE_COLOR_REVERSE")]
        const REVERSE = 1 << 6;
        #[doc(alias = "CONSOLE_CONCEAL")]
        const CONCEAL = 1 << 7;
        #[doc(alias = "CONSOLE_CROSSED_OUT")]
        const CROSSED_OUT = 1 << 8;
        #[doc(alias = "CONSOLE_COLOR_FG_BRIGHT")]
        const FG_BRIGHT = 1 << 11;
        #[doc(alias = "CONSOLE_COLOR_BG_BRIGHT")]
        const BG_BRIGHT = 1 << 12;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Palette(u8),
    #[doc(alias = "CONSOLE_FG_CUSTOM")]
    #[doc(alias = "CONSOLE_BG_CUSTOM")]
    Custom(PixelPair),
}

/// Glyphs for consecutive character codes.
#[doc(alias = "ConsoleFont")]
#[derive(Clone, Copy, Debug)]
pub struct Font<'a> {
    /// Rows from top to bottom, most significant bit on the left.
    pub glyphs: &'a [[u8; CHAR_HEIGHT]],
    /// Character code of the first glyph.
    pub first: u8,
}

impl Font<'static> {
    /// The built-in font with the printable ASCII characters.
    pub const DEFAULT: Font<'static> = Font {
        glyphs: &font::GLYPHS,
        first: font::FIRST,
    };
}

impl Font<'_> {
    /// The glyph for a character. Characters the font does not have use its
    /// last glyph.
    fn glyph(&self, c: u8) -> [u8; CHAR_HEIGHT] {
        c.checked_sub(self.first)
            .and_then(|i| self.glyphs.get(usize::from(i)))
            .or(self.glyphs.last())
            .copied()
            .unwrap_or_default()
    }
}

/// Memory a console draws into.
#[derive(Debug)]
pub struct Canvas<'a> {
    /// Pixel pairs, starting with the top left corner of the console.
    pub pixels: &'a mut [u32],
    /// Pixel pairs from one line to the next.
    pub stride: usize,
}

impl Canvas<'_> {
    fn row(&mut self, x: usize, y: usize, width: usize) -> &mut [u32] {
        let start = y * self.stride + x;
        self.pixels
            .get_mut(start..start + width)
            .unwrap_or_default()
    }
}

/// Part of the console that receives the text, in characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// First column, starting with 1.
    pub x: usize,
    /// First row, starting with 1.
    pub y: usize,
    /// Columns.
    pub width: usize,
    /// Rows.
    pub height: usize,
}

const MAX_ARGS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Parser {
    Text,
    Escape,
    Sequence {
        args: [u32; MAX_ARGS],
        count: usize,
        digits: bool,
    },
}

/// State of a text console.
#[doc(alias = "PrintConsole")]
#[derive(Clone, Debug)]
pub struct Console<'a> {
    font: Font<'a>,
    columns: usize,
    rows: usize,
    window: Window,
    /// Column and row, both starting with 1. The column may be one past the
    /// window, the next character then starts a new line.
    cursor: (usize, usize),
    saved: (usize, usize),
    tab_size: usize,
    foreground: Color,
    background: Color,
    style: Style,
    parser: Parser,
}

impl<'a> Console<'a> {
    /// A console of the given size in pixels. Partial characters at the edges
    /// stay unused.
    #[doc(alias = "consoleGetDefault")]
    pub fn new(width: usize, height: usize) -> Console<'a> {
        let (columns, rows) = (width / CHAR_WIDTH, height / CHAR_HEIGHT);
        Console {
            font: Font::DEFAULT,
            columns,
            rows,
            window: Window {
                x: 1,
                y: 1,
                width: columns,
                height: rows,
            },
            cursor: (1, 1),
            saved: (1, 1),
            tab_size: 3,
            foreground: Color::Palette(TextColor::White as u8),
            background: Color::Palette(TextColor::Black as u8),
            style: Style::empty(),
            parser: Parser::Text,
        }
    }

    /// Columns and rows of the whole console.
    #[doc(alias = "CON_GetMetrics")]
    pub fn size(&self) -> (usize, usize) {
        (self.columns, self.rows)
    }

    /// Column and row of the cursor in the window, both starting with 1.
    #[doc(alias = "CON_GetPosition")]
    pub fn position(&self) -> (usize, usize) {
        self.cursor
    }

    /// Uses other glyphs from now on.
    #[doc(alias = "consoleSetFont")]
    pub fn set_font(&mut self, font: Font<'a>) {
        self.font = font;
    }

    /// Sets the distance between tab stops.
    pub fn set_tab_size(&mut self, columns: usize) {
        self.tab_size = columns.max(1);
    }

    /// Limits the output to a part of the console and moves the cursor to its
    /// first character. A window that starts outside of the console is
    /// ignored, one that is too large is cut.
    #[doc(alias = "consoleSetWindow")]
    pub fn set_window(&mut self, window: Window) {
        let (x, y) = (window.x.max(1), window.y.max(1));
        if x >= self.columns || y >= self.rows {
            return;
        }
        self.window = Window {
            x,
            y,
            width: window.width.min(self.columns + 1 - x),
            height: window.height.min(self.rows + 1 - y),
        };
        self.cursor = (1, 1);
    }

    /// Fills the window with the background color and moves the cursor to the
    /// first character.
    #[doc(alias = "consoleClear")]
    pub fn clear(&mut self, canvas: &mut Canvas<'_>) {
        for row in 1..=self.window.height {
            self.clear_row(canvas, row, 1, self.window.width + 1);
        }
        self.cursor = (1, 1);
        self.saved = (1, 1);
    }

    fn origin(&self) -> (usize, usize) {
        (
            (self.window.x - 1) * WORDS_PER_CHAR,
            (self.window.y - 1) * CHAR_HEIGHT,
        )
    }

    fn clear_row(&self, canvas: &mut Canvas<'_>, row: usize, from: usize, to: usize) {
        let color = match self.background {
            Color::Palette(index) => PALETTE[usize::from(index)],
            Color::Custom(color) => color,
        };
        let (x, y) = self.origin();
        let x = x + (from - 1) * WORDS_PER_CHAR;
        let width = to.saturating_sub(from) * WORDS_PER_CHAR;
        for line in 0..CHAR_HEIGHT {
            canvas
                .row(x, y + (row - 1) * CHAR_HEIGHT + line, width)
                .fill(color.0);
        }
    }

    fn colors(&self) -> [PixelPair; 2] {
        let foreground = match self.foreground {
            Color::Custom(color) => color,
            Color::Palette(index) => {
                let shade = if self.style.intersects(Style::BOLD | Style::FG_BRIGHT) {
                    8
                } else if self.style.contains(Style::FAINT) {
                    16
                } else {
                    0
                };
                shaded(index, shade)
            }
        };
        let background = match self.background {
            Color::Custom(color) => color,
            Color::Palette(index) => shaded(
                index,
                if self.style.contains(Style::BG_BRIGHT) {
                    8
                } else {
                    0
                },
            ),
        };
        if self.style.contains(Style::REVERSE) {
            [foreground, background]
        } else {
            [background, foreground]
        }
    }

    fn draw(&self, canvas: &mut Canvas<'_>, c: u8) {
        let colors = self.colors();
        let (x, y) = self.origin();
        let x = x + (self.cursor.0 - 1) * WORDS_PER_CHAR;
        let y = y + (self.cursor.1 - 1) * CHAR_HEIGHT;
        for (line, mut bits) in self.font.glyph(c).into_iter().enumerate() {
            let crossed = self.style.contains(Style::CROSSED_OUT) && matches!(line, 7 | 8);
            let underlined = self.style.contains(Style::UNDERLINE) && line >= 14;
            if crossed || underlined {
                bits = 0xff;
            }
            for word in canvas.row(x, y + line, WORDS_PER_CHAR) {
                let left = colors[usize::from(bits >> 7)];
                let right = colors[usize::from(bits >> 6 & 1)];
                *word = PixelPair::join(left, right);
                bits <<= 2;
            }
        }
    }

    fn new_row(&mut self, canvas: &mut Canvas<'_>) {
        if self.cursor.1 < self.window.height {
            self.cursor.1 += 1;
            return;
        }
        let (x, y) = self.origin();
        let width = self.window.width * WORDS_PER_CHAR;
        for line in y..y + self.window.height.saturating_sub(1) * CHAR_HEIGHT {
            let from = (line + CHAR_HEIGHT) * canvas.stride + x;
            if from + width <= canvas.pixels.len() {
                canvas
                    .pixels
                    .copy_within(from..from + width, line * canvas.stride + x);
            }
        }
        self.clear_row(canvas, self.window.height, 1, self.window.width + 1);
        self.cursor.1 = self.window.height;
    }

    fn print(&mut self, canvas: &mut Canvas<'_>, c: u8) {
        match c {
            0 => {}
            0x08 => {
                if self.cursor.0 > 1 {
                    self.cursor.0 -= 1;
                } else if self.cursor.1 > 1 {
                    self.cursor = (self.window.width, self.cursor.1 - 1);
                }
                self.draw(canvas, b' ');
            }
            b'\t' => {
                let to_stop = self.tab_size - (self.cursor.0 - 1) % self.tab_size;
                let room = self.window.width.saturating_sub(self.cursor.0);
                for _ in 0..to_stop.min(room) {
                    self.print(canvas, b' ');
                }
            }
            b'\n' => {
                self.new_row(canvas);
                self.cursor.0 = 1;
            }
            b'\r' => self.cursor.0 = 1,
            _ => {
                if self.cursor.0 > self.window.width {
                    self.cursor.0 = 1;
                    self.new_row(canvas);
                }
                self.draw(canvas, c);
                self.cursor.0 += 1;
            }
        }
    }

    /// Prints text. Escape sequences may be split between calls.
    #[doc(alias = "__console_write")]
    pub fn write(&mut self, canvas: &mut Canvas<'_>, text: &[u8]) {
        for &c in text {
            match &mut self.parser {
                Parser::Text if c == 0x1b => self.parser = Parser::Escape,
                Parser::Text => self.print(canvas, c),
                Parser::Escape if c == b'[' => {
                    self.parser = Parser::Sequence {
                        args: [0; MAX_ARGS],
                        count: 0,
                        digits: false,
                    };
                }
                Parser::Escape => {
                    self.parser = Parser::Text;
                    self.print(canvas, 0x1b);
                    self.print(canvas, c);
                }
                Parser::Sequence {
                    args,
                    count,
                    digits,
                } => match c {
                    b'0'..=b'9' => {
                        *digits = true;
                        if let Some(arg) = args.get_mut(*count) {
                            *arg = arg.wrapping_mul(10).wrapping_add(u32::from(c - b'0'));
                        }
                    }
                    b';' => {
                        if *digits {
                            *count = (*count + 1).min(MAX_ARGS);
                        }
                        *digits = false;
                    }
                    _ => {
                        let args = *args;
                        let given = (*count + usize::from(*digits)).min(MAX_ARGS);
                        self.parser = Parser::Text;
                        self.command(canvas, c, &args, given);
                    }
                },
            }
        }
    }

    fn command(&mut self, canvas: &mut Canvas<'_>, c: u8, args: &[u32; MAX_ARGS], given: usize) {
        let steps = if given == 0 { 1 } else { args[0] as usize };
        let (column, row) = self.cursor;
        let Window { width, height, .. } = self.window;
        match c {
            b'A' => self.cursor.1 = row.saturating_sub(steps).max(1),
            b'B' => self.cursor.1 = row.saturating_add(steps).min(height),
            b'C' => self.cursor.0 = column.saturating_add(steps).min(width),
            b'D' => self.cursor.0 = column.saturating_sub(steps).max(1),
            b'H' | b'f' => {
                let limit = |value: u32, max: usize| (value as usize).max(1).min(max);
                self.cursor = (limit(args[1], width), limit(args[0], height));
            }
            b'J' => match args[0] {
                0 => {
                    self.clear_row(canvas, row, column, width + 1);
                    for below in row + 1..=height {
                        self.clear_row(canvas, below, 1, width + 1);
                    }
                }
                1 => {
                    self.clear_row(canvas, row, 1, column);
                    for above in 1..row {
                        self.clear_row(canvas, above, 1, width + 1);
                    }
                }
                2 | 3 => self.clear(canvas),
                _ => {}
            },
            b'K' => match args[0] {
                0 => self.clear_row(canvas, row, column, width + 1),
                1 => self.clear_row(canvas, row, 1, column),
                2 => self.clear_row(canvas, row, 1, width + 1),
                _ => {}
            },
            b's' => self.saved = self.cursor,
            b'u' => self.cursor = self.saved,
            b'm' => self.set_graphics(&args[..given.max(1)]),
            _ => {}
        }
    }

    fn set_graphics(&mut self, mut args: &[u32]) {
        while let [code, rest @ ..] = args {
            args = rest;
            let code = *code;
            match code {
                0 => {
                    self.style = Style::empty();
                    self.foreground = Color::Palette(TextColor::White as u8);
                    self.background = Color::Palette(TextColor::Black as u8);
                }
                1 => self.restyle(Style::FAINT, Style::BOLD),
                2 => self.restyle(Style::BOLD, Style::FAINT),
                3 => self.style |= Style::ITALIC,
                4 => self.style |= Style::UNDERLINE,
                5 => self.restyle(Style::BLINK_FAST, Style::BLINK_SLOW),
                6 => self.restyle(Style::BLINK_SLOW, Style::BLINK_FAST),
                7 => self.style |= Style::REVERSE,
                8 => self.style |= Style::CONCEAL,
                9 => self.style |= Style::CROSSED_OUT,
                21 => self.style -= Style::BOLD,
                22 => self.style -= Style::BOLD | Style::FAINT,
                23 => self.style -= Style::ITALIC,
                24 => self.style -= Style::UNDERLINE,
                25 => self.style -= Style::BLINK_SLOW | Style::BLINK_FAST,
                27 => self.style -= Style::REVERSE,
                28 => self.style -= Style::CONCEAL,
                29 => self.style -= Style::CROSSED_OUT,
                30..=37 => {
                    self.style -= Style::FG_BRIGHT;
                    self.foreground = Color::Palette((code - 30) as u8);
                }
                39 => {
                    self.style -= Style::FG_BRIGHT;
                    self.foreground = Color::Palette(TextColor::White as u8);
                }
                40..=47 => {
                    self.style -= Style::BG_BRIGHT;
                    self.background = Color::Palette((code - 40) as u8);
                }
                49 => {
                    self.style -= Style::BG_BRIGHT;
                    self.background = Color::Palette(TextColor::Black as u8);
                }
                90..=97 => {
                    self.restyle(Style::FAINT, Style::FG_BRIGHT);
                    self.foreground = Color::Palette((code - 90) as u8);
                }
                100..=107 => {
                    self.restyle(Style::FAINT, Style::BG_BRIGHT);
                    self.background = Color::Palette((code - 100) as u8);
                }
                38 | 48 => {
                    let color;
                    (color, args) = extended_color(args);
                    if let Some(color) = color {
                        if code == 38 {
                            self.foreground = color;
                        } else {
                            self.background = color;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn restyle(&mut self, remove: Style, add: Style) {
        self.style = self.style.difference(remove).union(add);
    }
}

fn shaded(index: u8, shade: u8) -> PixelPair {
    // Colors 8 to 15 are bright already.
    let index = if index >= 8 { index } else { index + shade };
    PALETTE[usize::from(index)]
}

/// Parses the arguments after 38 or 48: `5;n` or `2;r;g;b`.
fn extended_color(args: &[u32]) -> (Option<Color>, &[u32]) {
    let gray = |v: u8| Color::Custom(PixelPair::from_rgb(v, v, v));
    match *args {
        [5, n, ref rest @ ..] => {
            let color = match n {
                0..=15 => Some(Color::Palette(n as u8)),
                16..=231 => {
                    let level = |v: u32| [0x00, 0x5f, 0x87, 0xaf, 0xd7, 0xff][v as usize % 6];
                    let n = n - 16;
                    Some(Color::Custom(PixelPair::from_rgb(
                        level(n / 36),
                        level(n / 6),
                        level(n),
                    )))
                }
                232..=255 => Some(gray(8 + 10 * (n - 232) as u8)),
                _ => None,
            };
            (color, rest)
        }
        [2, r, g, b, ref rest @ ..] => {
            let color = PixelPair::from_rgb(r as u8, g as u8, b as u8);
            (Some(Color::Custom(color)), rest)
        }
        [2, ..] => (None, &[]),
        [_, ref rest @ ..] => (None, rest),
        [] => (None, args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIDE: usize = 40;

    struct Screen {
        pixels: [u32; STRIDE * 64],
        console: Console<'static>,
    }

    impl Screen {
        /// Ten columns and four rows.
        fn new() -> Screen {
            Screen {
                pixels: [0; STRIDE * 64],
                console: Console::new(80, 64),
            }
        }

        fn write(&mut self, text: &str) {
            let mut canvas = Canvas {
                pixels: &mut self.pixels,
                stride: STRIDE,
            };
            self.console.write(&mut canvas, text.as_bytes());
        }

        fn bits(&self, column: usize, row: usize) -> [u8; 16] {
            let x = (column - 1) * 4;
            core::array::from_fn(|line| {
                let start = ((row - 1) * 16 + line) * STRIDE + x;
                self.pixels[start..start + 4].iter().fold(0, |bits, word| {
                    let lit = |luma: u32| u8::from(luma & 0xff > 0x10);
                    bits << 2 | lit(word >> 24) << 1 | lit(word >> 8)
                })
            })
        }

        fn is(&self, column: usize, row: usize, c: u8) -> bool {
            self.bits(column, row) == Font::DEFAULT.glyph(c)
        }

        fn color(&self, column: usize, row: usize) -> u32 {
            // Second row of an underscore free cell is background.
            self.pixels[(row - 1) * 16 * STRIDE + (column - 1) * 4]
        }
    }

    #[test]
    fn prints_and_wraps() {
        let mut s = Screen::new();
        s.write("0123456789AB");
        assert!(s.is(1, 1, b'0') && s.is(10, 1, b'9') && s.is(1, 2, b'A'));
        assert_eq!(s.console.position(), (3, 2));
        s.write("\rx\ty\x08z");
        assert!(s.is(1, 2, b'x') && s.is(4, 2, b'z'));
        assert_eq!(s.console.position(), (5, 2));
    }

    #[test]
    fn scrolls_the_window() {
        let mut s = Screen::new();
        s.write("a\nb\nc\nd\ne");
        for (row, c) in (1..).zip(*b"bcde") {
            assert!(s.is(1, row, c));
        }
        s.console.set_window(Window {
            x: 9,
            y: 2,
            width: 9,
            height: 2,
        });
        s.write("123456");
        assert!(s.is(9, 2, b'3') && s.is(10, 3, b'6') && s.is(1, 2, b'c'));
    }

    #[test]
    fn moves_the_cursor() {
        let mut s = Screen::new();
        s.write("\x1b[3;5H");
        assert_eq!(s.console.position(), (5, 3));
        s.write("\x1b[A\x1b[2D\x1b[s\x1b[9B\x1b[99C");
        assert_eq!(s.console.position(), (10, 4));
        s.write("\x1b[u");
        assert_eq!(s.console.position(), (3, 2));
        s.write("\x1b");
        s.write("[0;0f");
        assert_eq!(s.console.position(), (1, 1));
    }

    #[test]
    fn clears_parts() {
        let mut s = Screen::new();
        s.write("aaa\nbbb\nccc\x1b[2;2H\x1b[K");
        assert!(s.is(1, 2, b'b') && s.is(2, 2, b' ') && s.is(3, 2, b' '));
        s.write("\x1b[1J");
        assert!(s.is(1, 1, b' ') && s.is(1, 2, b' ') && s.is(1, 3, b'c'));
        s.write("\x1b[J");
        assert!(s.is(1, 3, b' '));
        s.write("q\x1b[2J");
        assert_eq!(s.console.position(), (1, 1));
    }

    #[test]
    fn colors() {
        let mut s = Screen::new();
        s.write("\x1b[41m \x1b[101m \x1b[48;5;9m \x1b[48;2;255;255;255m \x1b[0m \x1b[7m ");
        assert_eq!(s.color(1, 1), PALETTE[1].0);
        assert_eq!(s.color(2, 1), PALETTE[9].0);
        assert_eq!(s.color(3, 1), PALETTE[9].0);
        assert_eq!(s.color(4, 1), 0xf080_f080);
        assert_eq!(s.color(5, 1), PALETTE[0].0);
        assert_eq!(s.color(6, 1), PALETTE[7].0);
        s.write("\x1b[0;38;5;196;7m \x1b[27;38;5;240;7m ");
        assert_eq!(s.color(7, 1), PixelPair::from_rgb(255, 0, 0).0);
        assert_eq!(s.color(8, 1), PixelPair::from_rgb(88, 88, 88).0);
        assert_eq!(escape::BG_RED, "\x1b[41;1m");
    }

    #[test]
    fn unknown_characters_and_too_many_arguments() {
        let mut s = Screen::new();
        s.write("\u{7f}\x1b[1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;4m_\x1b[5;z");
        assert_eq!(s.bits(1, 1)[0], 0x7c);
        assert_eq!(s.console.position(), (3, 1));
    }
}
