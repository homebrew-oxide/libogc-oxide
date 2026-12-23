// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use bitflags::bitflags;

use crate::{GuitarButtons, Joystick, Keys, Point};

bitflags! {
    /// Touched frets on the neck of a World Tour guitar.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct TouchBar: u16 {
        /// The guitar has a touch bar. Guitars without one report nothing at all.
        #[doc(alias = "GUITAR_HERO_3_TOUCH_AVAILABLE")]
        const AVAILABLE = 0x1000;
        #[doc(alias = "GUITAR_HERO_3_TOUCH_GREEN")]
        const GREEN = 0x1001;
        #[doc(alias = "GUITAR_HERO_3_TOUCH_RED")]
        const RED = 0x1002;
        #[doc(alias = "GUITAR_HERO_3_TOUCH_YELLOW")]
        const YELLOW = 0x1004;
        #[doc(alias = "GUITAR_HERO_3_TOUCH_BLUE")]
        const BLUE = 0x1008;
        #[doc(alias = "GUITAR_HERO_3_TOUCH_ORANGE")]
        const ORANGE = 0x1010;
    }
}

/// Guitar Hero controller.
#[doc(alias = "guitar_hero_3_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guitar {
    pub buttons: Keys<GuitarButtons>,
    /// Whammy bar from 0 to 31.
    pub raw_whammy_bar: u8,
    /// Whammy bar from 0 to 1. Goes a bit beyond if the bar does.
    pub whammy_bar: f32,
    /// Touch bar from 0 to 31.
    pub raw_touch_bar: u8,
    pub touch_bar: TouchBar,
    pub joystick: Joystick,
}

impl Guitar {
    const WHAMMY_BAR_MIN: u8 = 0x0f;
    const WHAMMY_BAR_MAX: u8 = 0x1a;

    /// Guitars have no calibration.
    pub(crate) fn new() -> Guitar {
        Guitar {
            joystick: Joystick {
                max: Point { x: 0x3c, y: 0x3a },
                min: Point { x: 0x05, y: 0x05 },
                center: Point { x: 0x20, y: 0x20 },
                ..Joystick::default()
            },
            ..Guitar::default()
        }
    }

    pub(crate) fn read(&mut self, data: &[u8; 11]) {
        let bits = u16::from_be_bytes([data[4], data[5]]);
        self.buttons
            .update(GuitarButtons::from_bits_truncate(!bits));
        self.joystick.position = Point {
            x: data[0] & 0x3f,
            y: data[1] & 0x3f,
        };
        self.raw_touch_bar = data[2] & 0x1f;
        self.raw_whammy_bar = data[3] & 0x1f;
    }

    pub(crate) fn update(&mut self) {
        self.touch_bar = match self.raw_touch_bar {
            0x00..=0x02 => TouchBar::empty(),
            0x03..=0x05 => TouchBar::GREEN,
            0x06..=0x08 => TouchBar::RED | TouchBar::GREEN,
            0x09..=0x0b => TouchBar::RED,
            0x0c..=0x0d => TouchBar::YELLOW | TouchBar::RED,
            0x0e..=0x10 => TouchBar::AVAILABLE,
            0x11..=0x13 => TouchBar::YELLOW,
            0x14..=0x15 => TouchBar::BLUE | TouchBar::YELLOW,
            0x16..=0x18 => TouchBar::BLUE,
            0x19..=0x1b => TouchBar::ORANGE | TouchBar::BLUE,
            _ => TouchBar::ORANGE,
        };
        self.whammy_bar = (f32::from(self.raw_whammy_bar) - f32::from(Self::WHAMMY_BAR_MIN))
            / f32::from(Self::WHAMMY_BAR_MAX - Self::WHAMMY_BAR_MIN);
        self.joystick.update();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_decoded() {
        let mut guitar = Guitar::new();
        guitar.read(&[
            0xc0 | 0x3c,
            0x20,
            0x04,
            0xe0 | 0x1a,
            0xbf,
            0xef,
            0,
            0,
            0,
            0,
            0,
        ]);
        guitar.update();
        assert_eq!(
            guitar.buttons.pressed,
            GuitarButtons::STRUM_DOWN | GuitarButtons::GREEN
        );
        assert_eq!(guitar.touch_bar, TouchBar::GREEN);
        assert_eq!(guitar.whammy_bar, 1.0);
        assert_eq!(
            (guitar.joystick.angle, guitar.joystick.magnitude),
            (90.0, 1.0)
        );
    }
}
