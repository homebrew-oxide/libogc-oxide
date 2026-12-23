// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

/// Gyroscope of a Wii Motion Plus.
#[doc(alias = "motion_plus_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MotionPlus {
    /// Speed of the pitch, with 14 bits.
    pub x: i16,
    /// Speed of the roll, with 14 bits.
    pub y: i16,
    /// Speed of the yaw, with 14 bits.
    pub z: i16,
    /// Bits 0 to 2 are set while pitch, yaw and roll are in slow mode.
    pub slow: u8,
    /// Whether another extension is connected.
    pub has_extension: bool,
}

impl MotionPlus {
    pub(crate) fn read(&mut self, data: &[u8; 11]) {
        let axis = |low: u8, high: u8| i16::from(high & 0xfc) << 6 | i16::from(low);
        *self = MotionPlus {
            x: axis(data[2], data[5]),
            y: axis(data[1], data[4]),
            z: axis(data[0], data[3]),
            slow: data[3] & 0x3 | (data[4] & 0x2) << 1,
            has_extension: data[4] & 0x1 != 0,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_have_fourteen_bits() {
        let mut motion_plus = MotionPlus::default();
        motion_plus.read(&[0x01, 0x02, 0x03, 0xfe, 0x83, 0x41, 0, 0, 0, 0, 0]);
        assert_eq!(
            motion_plus,
            MotionPlus {
                x: 0x1003,
                y: 0x2002,
                z: 0x3f01,
                slow: 0b110,
                has_extension: true
            }
        );
    }
}
