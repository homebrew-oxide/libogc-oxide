// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use bitflags::{Flags, bitflags};

bitflags! {
    /// Buttons of the remote.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[doc(alias = "WIIMOTE_BUTTON_ALL")]
    pub struct Buttons: u16 {
        #[doc(alias = "WIIMOTE_BUTTON_TWO")]
        const TWO = 0x0001;
        #[doc(alias = "WIIMOTE_BUTTON_ONE")]
        const ONE = 0x0002;
        #[doc(alias = "WIIMOTE_BUTTON_B")]
        const B = 0x0004;
        #[doc(alias = "WIIMOTE_BUTTON_A")]
        const A = 0x0008;
        #[doc(alias = "WIIMOTE_BUTTON_MINUS")]
        const MINUS = 0x0010;
        #[doc(alias = "WIIMOTE_BUTTON_HOME")]
        const HOME = 0x0080;
        #[doc(alias = "WIIMOTE_BUTTON_LEFT")]
        const LEFT = 0x0100;
        #[doc(alias = "WIIMOTE_BUTTON_RIGHT")]
        const RIGHT = 0x0200;
        #[doc(alias = "WIIMOTE_BUTTON_DOWN")]
        const DOWN = 0x0400;
        #[doc(alias = "WIIMOTE_BUTTON_UP")]
        const UP = 0x0800;
        #[doc(alias = "WIIMOTE_BUTTON_PLUS")]
        const PLUS = 0x1000;
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[doc(alias = "NUNCHUK_BUTTON_ALL")]
    pub struct NunchukButtons: u8 {
        #[doc(alias = "NUNCHUK_BUTTON_Z")]
        const Z = 0x01;
        #[doc(alias = "NUNCHUK_BUTTON_C")]
        const C = 0x02;
    }
}

bitflags! {
    /// Buttons of a Classic Controller or a Wii U Pro Controller.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct ClassicButtons: u32 {
        #[doc(alias = "CLASSIC_CTRL_BUTTON_UP")]
        const UP = 0x0001;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_LEFT")]
        const LEFT = 0x0002;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_ZR")]
        const ZR = 0x0004;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_X")]
        const X = 0x0008;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_A")]
        const A = 0x0010;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_Y")]
        const Y = 0x0020;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_B")]
        const B = 0x0040;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_ZL")]
        const ZL = 0x0080;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_FULL_R")]
        const FULL_R = 0x0200;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_PLUS")]
        const PLUS = 0x0400;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_HOME")]
        const HOME = 0x0800;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_MINUS")]
        const MINUS = 0x1000;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_FULL_L")]
        const FULL_L = 0x2000;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_DOWN")]
        const DOWN = 0x4000;
        #[doc(alias = "CLASSIC_CTRL_BUTTON_RIGHT")]
        const RIGHT = 0x8000;
        /// What a Classic Controller can report.
        #[doc(alias = "CLASSIC_CTRL_BUTTON_ALL")]
        const CLASSIC = 0xfeff;

        /// Pressed right stick of a Wii U Pro Controller.
        #[doc(alias = "WII_U_PRO_CTRL_BUTTON_RSTICK")]
        const RIGHT_STICK = 0x1_0000;
        /// Pressed left stick of a Wii U Pro Controller.
        #[doc(alias = "WII_U_PRO_CTRL_BUTTON_LSTICK")]
        const LEFT_STICK = 0x2_0000;
        /// What only a Wii U Pro Controller can report.
        #[doc(alias = "WII_U_PRO_CTRL_BUTTON_EXTRA")]
        const WII_U_PRO = 0x3_0000;
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct GuitarButtons: u16 {
        #[doc(alias = "GUITAR_HERO_3_BUTTON_STRUM_UP")]
        const STRUM_UP = 0x0001;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_YELLOW")]
        const YELLOW = 0x0008;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_GREEN")]
        const GREEN = 0x0010;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_BLUE")]
        const BLUE = 0x0020;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_RED")]
        const RED = 0x0040;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_ORANGE")]
        const ORANGE = 0x0080;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_PLUS")]
        const PLUS = 0x0400;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_MINUS")]
        const MINUS = 0x1000;
        #[doc(alias = "GUITAR_HERO_3_BUTTON_STRUM_DOWN")]
        const STRUM_DOWN = 0x4000;
        /// Keeps the bits without a name, as the C library does.
        #[doc(alias = "GUITAR_HERO_3_BUTTON_ALL")]
        const ALL = 0xfeff;
    }
}

/// Buttons of a device in the latest report and what changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys<B> {
    pub pressed: B,
    /// Pressed in the report before.
    pub last: B,
    /// Pressed in both reports.
    pub held: B,
    /// Pressed in the report before but not any more.
    pub released: B,
}

impl<B: Flags + Copy> Keys<B> {
    pub(crate) fn update(&mut self, now: B) {
        *self = Keys {
            pressed: now,
            last: self.pressed,
            held: self.pressed.intersection(now),
            released: self.pressed.difference(now),
        };
    }

    /// Whether all of the buttons are pressed.
    #[doc(alias = "IS_PRESSED")]
    pub fn is_pressed(&self, buttons: B) -> bool {
        self.pressed.contains(buttons)
    }

    /// Whether all of the buttons were already pressed before.
    #[doc(alias = "IS_HELD")]
    pub fn is_held(&self, buttons: B) -> bool {
        self.held.contains(buttons)
    }

    #[doc(alias = "IS_RELEASED")]
    pub fn is_released(&self, buttons: B) -> bool {
        self.released.contains(buttons)
    }

    #[doc(alias = "IS_JUST_PRESSED")]
    pub fn is_just_pressed(&self, buttons: B) -> bool {
        self.is_pressed(buttons) && !self.is_held(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_the_reports() {
        let mut keys = Keys::default();
        keys.update(Buttons::A);
        assert!(keys.is_just_pressed(Buttons::A));
        keys.update(Buttons::A | Buttons::B);
        assert!(keys.is_held(Buttons::A) && keys.is_just_pressed(Buttons::B));
        assert!(!keys.is_just_pressed(Buttons::A));
        keys.update(Buttons::B);
        assert!(keys.is_released(Buttons::A) && keys.is_held(Buttons::B));
        keys.update(Buttons::B);
        assert!(!keys.is_released(Buttons::A));
    }
}
