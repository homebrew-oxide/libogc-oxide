// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use super::calibration_copy;
use crate::{Calibration, Joystick, Keys, NunchukButtons, Orientation, Point, Vector};

#[doc(alias = "nunchuk_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nunchuk {
    pub calibration: Calibration,
    pub joystick: Joystick,
    pub buttons: Keys<NunchukButtons>,
    /// Acceleration as the sensor reports it.
    pub accel: Vector<u16>,
    pub orientation: Orientation,
    /// Acceleration in units of gravity.
    pub acceleration: Vector<f32>,
}

impl Nunchuk {
    /// Decodes the calibration block. A Nunchuk without a calibration gets common
    /// values. `alpha` is the smoothing of the remote.
    pub(crate) fn new(block: &[u8], alpha: f32) -> Nunchuk {
        let data = calibration_copy::<14>(block).copied().unwrap_or_default();
        let or = |value: u8, default: u8| if value == 0 { default } else { value };
        let mut calibration = Calibration {
            alpha,
            ..Calibration::default()
        };
        calibration.set_from_bytes(data.first_chunk().expect("data has 14 bytes"));
        // Averages of five Nunchuks.
        for (value, default) in [
            (&mut calibration.zero.x, 499),
            (&mut calibration.zero.y, 509),
            (&mut calibration.zero.z, 507),
            (&mut calibration.gravity.x, 703),
            (&mut calibration.gravity.y, 709),
            (&mut calibration.gravity.z, 709),
        ] {
            if *value == 0 {
                *value = default;
            }
        }
        Nunchuk {
            calibration,
            joystick: Joystick {
                max: Point {
                    x: or(data[8], 223),
                    y: or(data[11], 222),
                },
                min: Point {
                    x: or(data[9], 27),
                    y: or(data[12], 30),
                },
                center: Point {
                    x: or(data[10], 126),
                    y: or(data[13], 131),
                },
                ..Joystick::default()
            },
            ..Nunchuk::default()
        }
    }

    pub(crate) fn read(&mut self, data: &[u8; 11]) {
        self.buttons
            .update(NunchukButtons::from_bits_truncate(!data[5]));
        let Joystick {
            max, min, position, ..
        } = &mut self.joystick;
        *position = Point {
            x: data[0],
            y: data[1],
        };
        // The stick can go further than the calibration says.
        min.x = min.x.min(position.x);
        max.x = max.x.max(position.x);
        min.y = min.y.min(position.y);
        max.y = max.y.max(position.y);

        let axis =
            |at: usize, shift: u8| u16::from(data[at]) << 2 | u16::from(data[5] >> shift & 3);
        self.accel = Vector {
            x: axis(2, 2),
            y: axis(3, 4),
            z: axis(4, 6),
        };
    }

    pub(crate) fn update(&mut self, smooth: bool) {
        self.joystick.update();
        self.calibration
            .orient(self.accel, &mut self.orientation, smooth);
        self.acceleration = self.calibration.acceleration(self.accel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_comes_from_the_copy_with_data() {
        let mut block = [0xff; 224];
        block[16..30].copy_from_slice(&[
            0x80, 0x81, 0x82, 0, 0xb3, 0xb4, 0xb5, 0, 220, 30, 128, 221, 31, 129,
        ]);
        let nunchuk = Nunchuk::new(&block, 0.3);
        assert_eq!(nunchuk.calibration.zero.y, 0x204);
        assert_eq!(nunchuk.calibration.gravity.z, 0xcc);
        assert_eq!(nunchuk.joystick.max, Point { x: 220, y: 221 });
        assert_eq!(nunchuk.joystick.min, Point { x: 30, y: 31 });
        assert_eq!(nunchuk.joystick.center, Point { x: 128, y: 129 });
        for empty in [[0; 224], [0xff; 224]] {
            let nunchuk = Nunchuk::new(&empty, 0.3);
            assert_eq!(nunchuk.calibration.gravity.x, 703);
            assert_eq!(nunchuk.joystick.center, Point { x: 126, y: 131 });
        }
    }

    #[test]
    fn reports_are_decoded() {
        let mut nunchuk = Nunchuk::new(&[0; 224], 0.3);
        nunchuk.read(&[230, 131, 0x80, 0x90, 0xa0, 0b11_01_10_01, 0, 0, 0, 0, 0]);
        assert_eq!(nunchuk.buttons.pressed, NunchukButtons::C);
        assert_eq!(
            nunchuk.accel,
            Vector {
                x: 0x202,
                y: 0x241,
                z: 0x283
            }
        );
        // The range grows with the stick.
        assert_eq!(nunchuk.joystick.max.x, 230);
        nunchuk.update(false);
        assert_eq!(
            (nunchuk.joystick.angle, nunchuk.joystick.magnitude),
            (90.0, 1.0)
        );
    }
}
