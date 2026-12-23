// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Colors of the external frame buffer.

/// Two neighboring pixels of the external frame buffer: luma, blue
/// difference, luma, red difference from the most significant byte down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct PixelPair(pub u32);

macro_rules! colors {
    ($($name:ident $alias:literal $value:literal;)*) => {
        impl PixelPair {
            $(
                #[doc = concat!("Same as `", $alias, "`.")]
                #[doc(alias = $alias)]
                pub const $name: PixelPair = PixelPair($value);
            )*
        }
    };
}

colors! {
    BLACK "COLOR_BLACK" 0x1080_1080;
    MAROON "COLOR_MAROON" 0x316d_31b8;
    GREEN "COLOR_GREEN" 0x515b_5151;
    OLIVE "COLOR_OLIVE" 0x7148_7189;
    NAVY "COLOR_NAVY" 0x1db8_1d77;
    PURPLE "COLOR_PURPLE" 0x3da5_3daf;
    TEAL "COLOR_TEAL" 0x5d93_5d48;
    GRAY "COLOR_GRAY" 0x7e80_7e80;
    SILVER "COLOR_SILVER" 0xb580_b580;
    RED "COLOR_RED" 0x515a_51f0;
    LIME "COLOR_LIME" 0x9136_9122;
    YELLOW "COLOR_YELLOW" 0xd210_d292;
    BLUE "COLOR_BLUE" 0x29f0_296e;
    FUCHSIA "COLOR_FUCHSIA" 0x6aca_6ade;
    AQUA "COLOR_AQUA" 0xaaa6_aa10;
    WHITE "COLOR_WHITE" 0xeb80_eb80;
    MONEY_GREEN "COLOR_MONEYGREEN" 0xc378_c376;
    SKY_BLUE "COLOR_SKYBLUE" 0xb896_b86d;
    CREAM "COLOR_CREAM" 0xe87b_e883;
    MEDIUM_GRAY "COLOR_MEDGRAY" 0x9a82_9a80;
}

impl PixelPair {
    /// Converts one color for both pixels.
    pub fn from_rgb(red: u8, green: u8, blue: u8) -> PixelPair {
        PixelPair::from_rgb_pair([red, green, blue], [red, green, blue])
    }

    /// Converts two pixels, which share their color difference.
    pub fn from_rgb_pair(first: [u8; 3], second: [u8; 3]) -> PixelPair {
        let limit = |c: [u8; 3]| c.map(|v| i32::from(v.clamp(16, 240)));
        let ([r1, g1, b1], [r2, g2, b2]) = (limit(first), limit(second));
        let y1 = (77 * r1 + 150 * g1 + 29 * b1) / 256;
        let y2 = (77 * r2 + 150 * g2 + 29 * b2) / 256;
        let cb = (112 * (b1 + b2) - 74 * (g1 + g2) - 38 * (r1 + r2)) / 512 + 128;
        let cr = (112 * (r1 + r2) - 94 * (g1 + g2) - 18 * (b1 + b2)) / 512 + 128;
        PixelPair(u32::from_be_bytes([y1, cb, y2, cr].map(|v| v as u8)))
    }

    /// Left pixel of `left` next to the right pixel of `right`, with the color
    /// difference of the left one.
    pub(crate) const fn join(left: PixelPair, right: PixelPair) -> u32 {
        left.0 & 0xffff_00ff | right.0 & 0x0000_ff00
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion() {
        assert_eq!(PixelPair::from_rgb(0, 0, 0), PixelPair(0x1080_1080));
        assert_eq!(PixelPair::from_rgb(255, 255, 255), PixelPair(0xf080_f080));
        assert_eq!(
            PixelPair::from_rgb(0x87, 0x5f, 0xff).0,
            PixelPair::from_rgb(0x87, 0x5f, 0xf0).0
        );
    }
}
