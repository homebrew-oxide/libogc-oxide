// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use super::calibration_copy;
use crate::{ClassicButtons, Joystick, Keys, Point};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ClassicKind {
    /// First Classic Controller, with analog triggers.
    #[doc(alias = "CLASSIC_TYPE_ORIG")]
    #[default]
    Original = 0,
    /// Classic Controller Pro.
    #[doc(alias = "CLASSIC_TYPE_PRO")]
    Pro = 1,
    /// Wii U Pro Controller, which connects like a remote.
    #[doc(alias = "CLASSIC_TYPE_WIIU")]
    WiiU = 2,
}

/// Classic Controller or Wii U Pro Controller.
#[doc(alias = "classic_ctrl_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Classic {
    pub kind: ClassicKind,
    pub buttons: Keys<ClassicButtons>,
    /// Triggers from 0 to 31.
    pub raw_left_trigger: u8,
    pub raw_right_trigger: u8,
    /// Triggers from 0 to 1.
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_stick: Joystick,
    pub right_stick: Joystick,
    /// Whether a Wii U Pro Controller charges its battery.
    pub charging: bool,
    /// Whether a Wii U Pro Controller has a cable.
    pub wired: bool,
    /// Battery level of a Wii U Pro Controller, from 0 to 4.
    pub battery: u8,
}

impl Classic {
    #[doc(alias = "WII_U_PRO_CTRL_CHARGING")]
    const CHARGING: u8 = 0x04;
    #[doc(alias = "WII_U_PRO_CTRL_WIRED")]
    const WIRED: u8 = 0x08;
    #[doc(alias = "WII_U_PRO_CTRL_BATTERY")]
    const BATTERY: u8 = 0x70;

    /// Decodes the block with the calibration and the identifier.
    pub(crate) fn new(block: &[u8; 224]) -> Classic {
        if block[223] == 0x20 {
            let point = |both| Point { x: both, y: both };
            let stick = Joystick {
                max: point(208),
                min: point(48),
                center: point(0x80),
                ..Joystick::default()
            };
            return Classic {
                kind: ClassicKind::WiiU,
                left_stick: stick,
                right_stick: stick,
                ..Classic::default()
            };
        }
        let kind = match block[218] {
            0 => ClassicKind::Original,
            _ => ClassicKind::Pro,
        };
        let data: [u8; 12] = calibration_copy(block).copied().unwrap_or([0xff; 12]);
        Classic {
            kind,
            left_stick: stick(data.first_chunk().expect("data has 12 bytes"), 64),
            right_stick: stick(data.last_chunk().expect("data has 12 bytes"), 32),
            ..Classic::default()
        }
    }

    pub(crate) fn read(&mut self, data: &[u8; 11]) {
        if self.kind == ClassicKind::WiiU {
            let bits = u32::from_be_bytes([0, data[10], data[8], data[9]]);
            self.buttons
                .update(ClassicButtons::from_bits_truncate(!bits));
            // Twelve bits, of which the sticks use the upper eight.
            let axis = |at: usize| data[at] >> 4 | data[at + 1] << 4;
            self.left_stick.position = Point {
                x: axis(0),
                y: axis(4),
            };
            self.right_stick.position = Point {
                x: axis(2),
                y: axis(6),
            };
            let trigger = |button| {
                if self.buttons.is_pressed(button) {
                    0x1f
                } else {
                    0
                }
            };
            self.raw_left_trigger = trigger(ClassicButtons::FULL_L);
            self.raw_right_trigger = trigger(ClassicButtons::FULL_R);
            self.charging = data[10] & Self::CHARGING == 0;
            self.wired = data[10] & Self::WIRED == 0;
            self.battery = (data[10] & Self::BATTERY) >> 4;
            return;
        }
        let bits = u32::from_be_bytes([0, 0, data[4], data[5]]);
        self.buttons
            .update(ClassicButtons::from_bits_truncate(!bits) & ClassicButtons::CLASSIC);
        self.raw_left_trigger = (data[2] & 0x60) >> 2 | data[3] >> 5;
        self.raw_right_trigger = data[3] & 0x1f;
        self.left_stick.position = Point {
            x: data[0] & 0x3f,
            y: data[1] & 0x3f,
        };
        self.right_stick.position = Point {
            x: (data[0] & 0xc0) >> 3 | (data[1] & 0xc0) >> 5 | data[2] >> 7,
            y: data[2] & 0x1f,
        };
    }

    pub(crate) fn update(&mut self) {
        self.left_trigger = f32::from(self.raw_left_trigger) / 31.0;
        self.right_trigger = f32::from(self.raw_right_trigger) / 31.0;
        self.left_stick.update();
        self.right_stick.update();
    }
}

/// Decodes the calibration of a stick that reports values below `range`.
fn stick(data: &[u8; 6], range: u8) -> Joystick {
    let divisor = if range == 64 { 4 } else { 8 };
    let axis = |data: &[u8]| {
        let or = |value: u8, default: u8| if value == 0 { default } else { value };
        let max = or(data[0] / divisor, range);
        let min = data[1] / divisor;
        let center = or(data[2] / divisor, range / 2);
        if min < center && center < max {
            (max, min, center)
        } else {
            (range, 0, range / 2)
        }
    };
    let (x, y) = (axis(&data[..3]), axis(&data[3..]));
    Joystick {
        max: Point { x: x.0, y: y.0 },
        min: Point { x: x.1, y: y.1 },
        center: Point { x: x.2, y: y.2 },
        ..Joystick::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_depends_on_the_kind() {
        let mut block = [0; 224];
        let calibration = [240, 16, 128, 244, 20, 132, 232, 24, 136, 224, 32, 0];
        block[..12].copy_from_slice(&calibration);
        block[218] = 1;
        let classic = Classic::new(&block);
        assert_eq!(classic.kind, ClassicKind::Pro);
        assert_eq!(classic.left_stick.max, Point { x: 60, y: 61 });
        assert_eq!(classic.left_stick.center, Point { x: 32, y: 33 });
        assert_eq!(classic.right_stick.min, Point { x: 3, y: 4 });
        // No center on the last axis.
        assert_eq!(classic.right_stick.center.y, 16);
        // Values out of order.
        let broken = Classic::new(&[0xff; 224]);
        assert_eq!(broken.left_stick.max, Point { x: 64, y: 64 });
        assert_eq!(broken.right_stick.center, Point { x: 16, y: 16 });
        block[223] = 0x20;
        assert_eq!(Classic::new(&block).kind, ClassicKind::WiiU);
    }

    #[test]
    fn classic_reports_pack_their_bits() {
        let mut classic = Classic::new(&[0; 224]);
        classic.read(&[
            0b10_100001,
            0b01_010010,
            0b1_10_01101,
            0b101_10011,
            0xef,
            0xff,
            0,
            0,
            0,
            0,
            0,
        ]);
        assert_eq!(classic.left_stick.position, Point { x: 33, y: 18 });
        assert_eq!(
            classic.right_stick.position,
            Point {
                x: 0b10_01_1,
                y: 13
            }
        );
        assert_eq!(classic.raw_left_trigger, 0b10_101);
        assert_eq!(classic.raw_right_trigger, 0b10011);
        assert_eq!(classic.buttons.pressed, ClassicButtons::MINUS);
        classic.update();
        assert_eq!(classic.right_trigger, 19.0 / 31.0);
    }

    #[test]
    fn wii_u_reports_have_more_buttons() {
        let mut block = [0; 224];
        block[223] = 0x20;
        let mut classic = Classic::new(&block);
        let data = [
            0x00, 0x08, 0x50, 0x03, 0xf0, 0x0c, 0x00, 0x01, 0xdf, 0xef, 0x4a,
        ];
        classic.read(&data);
        assert_eq!(classic.left_stick.position, Point { x: 0x80, y: 0xcf });
        assert_eq!(classic.right_stick.position, Point { x: 0x35, y: 0x10 });
        assert_eq!(
            classic.buttons.pressed,
            ClassicButtons::FULL_L | ClassicButtons::A | ClassicButtons::RIGHT_STICK
        );
        assert_eq!(
            (classic.raw_left_trigger, classic.raw_right_trigger),
            (31, 0)
        );
        assert!(classic.charging && !classic.wired);
        assert_eq!(classic.battery, 4);
    }
}
