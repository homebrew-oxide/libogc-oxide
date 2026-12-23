// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008-2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan), Zarithya

use bitflags::bitflags;

use crate::{
    Calibration, ClassicButtons, ClassicKind, Contents, Expansion, Ir, Orientation, Vector,
};

bitflags! {
    /// Buttons of a remote in the lower half and those of its extension in the
    /// upper half. The extensions share the upper half.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct PadButtons: u32 {
        #[doc(alias = "WPAD_BUTTON_2")]
        const TWO = 0x0001;
        #[doc(alias = "WPAD_BUTTON_1")]
        const ONE = 0x0002;
        #[doc(alias = "WPAD_BUTTON_B")]
        const B = 0x0004;
        #[doc(alias = "WPAD_BUTTON_A")]
        const A = 0x0008;
        #[doc(alias = "WPAD_BUTTON_MINUS")]
        const MINUS = 0x0010;
        #[doc(alias = "WPAD_BUTTON_HOME")]
        const HOME = 0x0080;
        #[doc(alias = "WPAD_BUTTON_LEFT")]
        const LEFT = 0x0100;
        #[doc(alias = "WPAD_BUTTON_RIGHT")]
        const RIGHT = 0x0200;
        #[doc(alias = "WPAD_BUTTON_DOWN")]
        const DOWN = 0x0400;
        #[doc(alias = "WPAD_BUTTON_UP")]
        const UP = 0x0800;
        #[doc(alias = "WPAD_BUTTON_PLUS")]
        const PLUS = 0x1000;

        #[doc(alias = "WPAD_NUNCHUK_BUTTON_Z")]
        const NUNCHUK_Z = 0x0001 << 16;
        #[doc(alias = "WPAD_NUNCHUK_BUTTON_C")]
        const NUNCHUK_C = 0x0002 << 16;

        #[doc(alias = "WPAD_CLASSIC_BUTTON_UP")]
        const CLASSIC_UP = 0x0001 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_LEFT")]
        const CLASSIC_LEFT = 0x0002 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_ZR")]
        const CLASSIC_ZR = 0x0004 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_X")]
        const CLASSIC_X = 0x0008 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_A")]
        const CLASSIC_A = 0x0010 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_Y")]
        const CLASSIC_Y = 0x0020 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_B")]
        const CLASSIC_B = 0x0040 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_ZL")]
        const CLASSIC_ZL = 0x0080 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_FULL_R")]
        const CLASSIC_FULL_R = 0x0200 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_PLUS")]
        const CLASSIC_PLUS = 0x0400 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_HOME")]
        const CLASSIC_HOME = 0x0800 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_MINUS")]
        const CLASSIC_MINUS = 0x1000 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_FULL_L")]
        const CLASSIC_FULL_L = 0x2000 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_DOWN")]
        const CLASSIC_DOWN = 0x4000 << 16;
        #[doc(alias = "WPAD_CLASSIC_BUTTON_RIGHT")]
        const CLASSIC_RIGHT = 0x8000 << 16;

        /// Pressed right stick of a Wii U Pro Controller, which has no buttons in
        /// the lower half.
        #[doc(alias = "WPAD_WII_U_PRO_BUTTON_RSTICK")]
        const WII_U_PRO_RIGHT_STICK = 0x0001;
        /// Pressed left stick of a Wii U Pro Controller, which has no buttons in
        /// the lower half.
        #[doc(alias = "WPAD_WII_U_PRO_BUTTON_LSTICK")]
        const WII_U_PRO_LEFT_STICK = 0x0002;

        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_STRUM_UP")]
        const GUITAR_STRUM_UP = 0x0001 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_YELLOW")]
        const GUITAR_YELLOW = 0x0008 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_GREEN")]
        const GUITAR_GREEN = 0x0010 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_BLUE")]
        const GUITAR_BLUE = 0x0020 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_RED")]
        const GUITAR_RED = 0x0040 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_ORANGE")]
        const GUITAR_ORANGE = 0x0080 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_PLUS")]
        const GUITAR_PLUS = 0x0400 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_MINUS")]
        const GUITAR_MINUS = 0x1000 << 16;
        #[doc(alias = "WPAD_GUITAR_HERO_3_BUTTON_STRUM_DOWN")]
        const GUITAR_STRUM_DOWN = 0x4000 << 16;
    }
}

/// State of a pad after one of its reports.
#[doc(alias("WPADData", "_wpad_data"))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadData {
    /// What the report had. Everything else is from the report before, except
    /// for the position on the screen.
    pub contents: Contents,
    #[doc(alias = "WPAD_BatteryLevel")]
    pub battery_level: u8,
    #[doc(alias = "WPAD_ButtonsHeld")]
    pub held: PadButtons,
    /// Held before the report.
    pub last: PadButtons,
    /// Newly pressed.
    #[doc(alias = "WPAD_ButtonsDown")]
    pub down: PadButtons,
    /// Released.
    #[doc(alias = "WPAD_ButtonsUp")]
    pub up: PadButtons,
    #[doc(alias = "WPAD_IR")]
    pub ir: Ir,
    /// Acceleration as the sensor reports it.
    #[doc(alias = "WPAD_Accel")]
    pub accel: Vector<u16>,
    #[doc(alias = "WPAD_Orientation")]
    pub orientation: Orientation,
    /// Acceleration in units of gravity.
    #[doc(alias = "WPAD_GForce")]
    pub acceleration: Vector<f32>,
    #[doc(alias = "WPAD_Expansion")]
    pub expansion: Expansion,
}

impl PadData {
    /// Works out everything that depends on the calibration and on the state
    /// after the report before.
    pub(super) fn update(&mut self, before: &PadData, calibration: &mut Calibration, smooth: bool) {
        self.orientation = before.orientation;
        if self.contents.contains(Contents::ACCEL) {
            calibration.orient(self.accel, &mut self.orientation, smooth);
            self.acceleration = calibration.acceleration(self.accel);
        } else {
            self.accel = before.accel;
            self.acceleration = before.acceleration;
        }

        self.ir = self.ir.continue_from(&before.ir);
        if self.contents.contains(Contents::IR) {
            self.ir.update(&mut self.orientation);
        } else {
            self.ir.invalidate();
        }

        if self.contents.contains(Contents::EXPANSION) {
            self.expansion.update(&before.expansion, smooth);
            let upper = |bits: u32| PadButtons::from_bits_retain(bits << 16);
            match &self.expansion {
                Expansion::Nunchuk(nunchuk) => {
                    self.held |= upper(nunchuk.buttons.pressed.bits().into());
                }
                Expansion::Classic(classic) => {
                    let pressed = classic.buttons.pressed;
                    if classic.kind == ClassicKind::WiiU {
                        let sticks = pressed & ClassicButtons::WII_U_PRO;
                        self.held = PadButtons::from_bits_retain(sticks.bits() >> 16);
                    }
                    self.held |= upper((pressed & ClassicButtons::CLASSIC).bits());
                }
                Expansion::Guitar(guitar) => {
                    self.held |= upper(guitar.buttons.pressed.bits().into());
                }
                _ => {}
            }
        } else if self.expansion.kind() == before.expansion.kind() {
            self.expansion = before.expansion;
        }
        self.compare_buttons(before.held);
    }

    pub(super) fn compare_buttons(&mut self, last: PadButtons) {
        self.last = last;
        self.down = self.held.difference(last);
        self.up = last.difference(self.held);
    }
}

/// How much has to change until a pad counts as used. `None` ignores a value,
/// and zero takes any change.
#[doc(alias("WPAD_THRESH_IGNORE", "WPAD_THRESH_ANY"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thresholds {
    /// Whether buttons count.
    pub buttons: bool,
    pub ir: Option<u16>,
    pub accel: Option<u16>,
    pub joystick: Option<u16>,
    pub balance_board: Option<u16>,
    pub motion_plus: Option<u16>,
}

impl Default for Thresholds {
    #[doc(alias(
        "WPAD_THRESH_DEFAULT_BUTTONS",
        "WPAD_THRESH_DEFAULT_IR",
        "WPAD_THRESH_DEFAULT_ACCEL",
        "WPAD_THRESH_DEFAULT_JOYSTICK",
        "WPAD_THRESH_DEFAULT_BALANCEBOARD",
        "WPAD_THRESH_DEFAULT_MOTION_PLUS"
    ))]
    fn default() -> Thresholds {
        Thresholds {
            buttons: true,
            ir: None,
            accel: Some(20),
            joystick: Some(2),
            balance_board: Some(60),
            motion_plus: Some(100),
        }
    }
}

impl Thresholds {
    /// Compares what the report had with an older state.
    pub(super) fn are_exceeded(&self, new: &PadData, old: &PadData) -> bool {
        let far = |threshold: Option<u16>, a: i32, b: i32| {
            threshold.is_some_and(|threshold| a.abs_diff(b) > threshold.into())
        };
        let accel = |a: Vector<u16>, b: Vector<u16>| {
            [(a.x, b.x), (a.y, b.y), (a.z, b.z)]
                .into_iter()
                .any(|(a, b)| far(self.accel, a.into(), b.into()))
        };
        let has = |part| new.contents.contains(part);
        has(Contents::BUTTONS) && self.buttons && new.held != old.held
            || has(Contents::ACCEL) && accel(new.accel, old.accel)
            || has(Contents::IR)
                && new.ir.dots.iter().zip(&old.ir.dots).any(|(a, b)| {
                    self.ir.is_some() && a.visible != b.visible
                        || far(self.ir, a.x.into(), b.x.into())
                        || far(self.ir, a.y.into(), b.y.into())
                })
            || has(Contents::EXPANSION)
                && match (&new.expansion, &old.expansion) {
                    (Expansion::Nunchuk(a), Expansion::Nunchuk(b)) => {
                        self.buttons && a.buttons.pressed != b.buttons.pressed
                            || accel(a.accel, b.accel)
                            || self.has_moved([(a.joystick.position, b.joystick.position)])
                    }
                    (Expansion::Classic(a), Expansion::Classic(b)) => {
                        self.buttons && a.buttons.pressed != b.buttons.pressed
                            || self.has_moved([
                                (a.left_stick.position, b.left_stick.position),
                                (a.right_stick.position, b.right_stick.position),
                            ])
                            || [
                                (a.raw_left_trigger, b.raw_left_trigger),
                                (a.raw_right_trigger, b.raw_right_trigger),
                            ]
                            .into_iter()
                            .any(|(a, b)| far(self.joystick, a.into(), b.into()))
                    }
                    (Expansion::Guitar(a), Expansion::Guitar(b)) => {
                        self.buttons && a.buttons.pressed != b.buttons.pressed
                            || self.has_moved([(a.joystick.position, b.joystick.position)])
                            || far(
                                self.joystick,
                                a.raw_whammy_bar.into(),
                                b.raw_whammy_bar.into(),
                            )
                    }
                    (Expansion::BalanceBoard(a), Expansion::BalanceBoard(b)) => [
                        (a.raw.top_left, b.raw.top_left),
                        (a.raw.top_right, b.raw.top_right),
                        (a.raw.bottom_left, b.raw.bottom_left),
                        (a.raw.bottom_right, b.raw.bottom_right),
                    ]
                    .into_iter()
                    .any(|(a, b)| far(self.balance_board, a.into(), b.into())),
                    (Expansion::MotionPlus(a), Expansion::MotionPlus(b)) => {
                        [(a.x, b.x), (a.y, b.y), (a.z, b.z)]
                            .into_iter()
                            .any(|(a, b)| far(self.motion_plus, a.into(), b.into()))
                    }
                    (a, b) => a.kind() != b.kind(),
                }
    }

    fn has_moved<const N: usize>(&self, sticks: [(Point, Point); N]) -> bool {
        self.joystick.is_some_and(|threshold| {
            sticks.into_iter().any(|(a, b)| {
                u16::from(a.x.abs_diff(b.x)) > threshold || u16::from(a.y.abs_diff(b.y)) > threshold
            })
        })
    }
}

type Point = crate::Point<u8>;
