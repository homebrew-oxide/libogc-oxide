// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use core::f32::consts::PI;

/// Values for the three axes.
#[doc(alias("vec3b_t", "vec3w_t", "vec3f_t", "gforce_t"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vector<T> {
    pub x: T,
    pub y: T,
    pub z: T,
}

#[doc(alias("vec2b_t", "fdot_t"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point<T> {
    pub x: T,
    pub y: T,
}

/// Angles in degrees.
#[doc(alias = "orient_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Orientation {
    pub roll: f32,
    pub pitch: f32,
    /// Known only while the remote sees the sensor bar.
    pub yaw: f32,
    /// Roll without smoothing.
    pub absolute_roll: f32,
    /// Pitch without smoothing.
    pub absolute_pitch: f32,
}

/// What an acceleration sensor reports at rest, and state of the smoothing.
#[doc(alias = "accel_t")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    /// Value without acceleration.
    pub zero: Vector<u16>,
    /// Difference that makes up the acceleration of gravity.
    pub gravity: Vector<u16>,
    pub(crate) smooth_roll: f32,
    pub(crate) smooth_pitch: f32,
    /// How much of a change goes through the smoothing, from 0 to 1.
    pub alpha: f32,
}

impl Default for Calibration {
    fn default() -> Calibration {
        Calibration {
            zero: Vector::default(),
            gravity: Vector::default(),
            smooth_roll: 0.0,
            smooth_pitch: 0.0,
            alpha: 0.3,
        }
    }
}

impl Calibration {
    /// Decodes the block of eight bytes that remotes and Nunchuks store.
    pub(crate) fn set_from_bytes(&mut self, data: &[u8; 8]) {
        let vector = |data: &[u8]| {
            let value =
                |axis: usize| u16::from(data[axis]) << 2 | u16::from(data[3] >> (4 - 2 * axis) & 3);
            Vector {
                x: value(0),
                y: value(1),
                z: value(2),
            }
        };
        let one = vector(&data[4..]);
        self.zero = vector(&data[..4]);
        self.gravity = Vector {
            x: one.x.wrapping_sub(self.zero.x),
            y: one.y.wrapping_sub(self.zero.y),
            z: one.z.wrapping_sub(self.zero.z),
        };
    }

    /// Acceleration in units of gravity.
    #[doc(alias = "calculate_gforce")]
    pub fn acceleration(&self, raw: Vector<u16>) -> Vector<f32> {
        let axis =
            |raw: u16, zero: u16, one: u16| (f32::from(raw) - f32::from(zero)) / f32::from(one);
        Vector {
            x: axis(raw.x, self.zero.x, self.gravity.x),
            y: axis(raw.y, self.zero.y, self.gravity.y),
            z: axis(raw.z, self.zero.z, self.gravity.z),
        }
    }

    /// Works out the roll and the pitch. An axis that shows more than gravity
    /// keeps its angle.
    #[doc(alias = "calculate_orientation")]
    pub fn orient(&mut self, raw: Vector<u16>, orientation: &mut Orientation, smooth: bool) {
        orientation.yaw = 0.0;
        // An axis without a calibration gives NaN, which clamping keeps.
        let Vector { x, y, z } = self.acceleration(raw);
        let (x, y, z) = (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0), z.clamp(-1.0, 1.0));

        let at_rest =
            |raw: u16, zero: u16, one: u16| i32::from(raw.abs_diff(zero)) <= i32::from(one) + 10;
        if at_rest(raw.x, self.zero.x, self.gravity.x) {
            let roll = degrees(libm::atan2f(x, z));
            if roll.is_finite() {
                orientation.roll = roll;
                orientation.absolute_roll = roll;
            }
        }
        if at_rest(raw.y, self.zero.y, self.gravity.y) {
            let pitch = degrees(libm::atan2f(y, z));
            if pitch.is_finite() {
                orientation.pitch = pitch;
                orientation.absolute_pitch = pitch;
            }
        }
        if smooth {
            self.smooth(orientation);
        }
    }

    /// Moves the angles towards their absolute values.
    #[doc(alias = "apply_smoothing")]
    pub fn smooth(&mut self, orientation: &mut Orientation) {
        let step = |state: &mut f32, angle: &mut f32, absolute: f32| {
            if !state.is_finite() {
                *state = 0.0;
            }
            let changed_side = *state < 0.0 && *angle > 0.0 || *state > 0.0 && *angle < 0.0;
            if !changed_side {
                *angle = *state + self.alpha * (absolute - *state);
            }
            *state = *angle;
        };
        let Orientation {
            roll,
            pitch,
            absolute_roll,
            absolute_pitch,
            ..
        } = orientation;
        step(&mut self.smooth_roll, roll, *absolute_roll);
        step(&mut self.smooth_pitch, pitch, *absolute_pitch);
    }
}

/// Analog stick.
#[doc(alias = "joystick_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Joystick {
    pub max: Point<u8>,
    pub min: Point<u8>,
    pub center: Point<u8>,
    /// Position as the device reports it.
    pub position: Point<u8>,
    /// Direction in degrees, clockwise from the top.
    pub angle: f32,
    /// Distance from the center. 1 is the end of an axis.
    pub magnitude: f32,
}

impl Joystick {
    /// Works out the angle and the magnitude.
    #[doc(alias = "calc_joystick_state")]
    pub(crate) fn update(&mut self) {
        let axis = |position: u8, min: u8, center: u8, max: u8| {
            let [position, min, center, max] = [position, min, center, max].map(f32::from);
            if position == center {
                0.0
            } else if position >= center {
                (position - center) / (max - center)
            } else {
                (position - min) / (center - min) - 1.0
            }
        };
        let x = axis(self.position.x, self.min.x, self.center.x, self.max.x);
        let y = axis(self.position.y, self.min.y, self.center.y, self.max.y);
        self.angle = degrees(libm::atan2f(x, y));
        self.magnitude = libm::hypotf(x, y);
    }
}

pub(crate) fn degrees(radians: f32) -> f32 {
    radians * 180.0 / PI
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calibration() -> Calibration {
        let mut calibration = Calibration::default();
        calibration.set_from_bytes(&[0x80, 0x80, 0x80, 0b01_10_11, 0x9a, 0x9a, 0x9a, 0]);
        calibration
    }

    #[test]
    fn calibration_has_ten_bits() {
        let calibration = calibration();
        assert_eq!(
            calibration.zero,
            Vector {
                x: 0x201,
                y: 0x202,
                z: 0x203
            }
        );
        assert_eq!(
            calibration.gravity,
            Vector {
                x: 0x67,
                y: 0x66,
                z: 0x65
            }
        );
    }

    #[test]
    fn angles_follow_gravity() {
        let mut calibration = calibration();
        let Vector { x, y, z } = calibration.zero;
        let flat = Vector { x, y, z: z + 0x65 };
        let mut orientation = Orientation::default();
        calibration.orient(flat, &mut orientation, false);
        assert_eq!((orientation.roll, orientation.pitch), (0.0, 0.0));
        let side = Vector { x: x + 0x67, y, z };
        calibration.orient(side, &mut orientation, false);
        assert_eq!(orientation.roll, 90.0);
        // The smoothing starts at zero.
        calibration.orient(side, &mut orientation, true);
        assert_eq!(orientation.roll, 90.0 * 0.3);
        assert_eq!(orientation.absolute_roll, 90.0);
        // More than gravity.
        let shaken = Vector { x: 0x3ff, y, z };
        calibration.orient(shaken, &mut orientation, false);
        assert_eq!(orientation.absolute_roll, 90.0);
        assert_eq!(calibration.acceleration(side).x, 1.0);
    }

    #[test]
    fn missing_calibration_leaves_the_angles_alone() {
        let mut calibration = Calibration::default();
        let mut orientation = Orientation::default();
        calibration.orient(Vector::default(), &mut orientation, true);
        assert_eq!(orientation, Orientation::default());
    }

    #[test]
    fn joysticks_have_an_angle_and_a_magnitude() {
        let mut stick = Joystick {
            max: Point { x: 60, y: 60 },
            min: Point { x: 4, y: 4 },
            center: Point { x: 32, y: 32 },
            ..Joystick::default()
        };
        for (x, y, angle, magnitude) in [
            (32, 32, 0.0, 0.0),
            (32, 60, 0.0, 1.0),
            (60, 32, 90.0, 1.0),
            (32, 18, 180.0, 0.5),
            (4, 32, -90.0, 1.0),
        ] {
            stick.position = Point { x, y };
            stick.update();
            assert_eq!((stick.angle, stick.magnitude), (angle, magnitude));
        }
    }
}
