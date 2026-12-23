// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use super::calibration_copy;

/// Values for the four sensors of a board, as seen by a person on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corners<T> {
    pub top_left: T,
    pub top_right: T,
    pub bottom_left: T,
    pub bottom_right: T,
}

/// Wii Balance Board.
#[doc(alias = "wii_board_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BalanceBoard {
    /// Weight in kilograms.
    pub weight: Corners<f32>,
    pub raw: Corners<i16>,
    /// What the sensors report for 0, 17 and 34 kilograms.
    pub calibration: [Corners<i16>; 3],
    /// Center of the weight in kilograms, to the right.
    pub x: f32,
    /// Center of the weight in kilograms, to the back.
    pub y: f32,
}

impl BalanceBoard {
    /// Decodes the calibration block, which has to be there.
    pub(crate) fn new(block: &[u8]) -> Option<BalanceBoard> {
        let data = calibration_copy::<28>(block)?;
        let row = |at: usize| corners(&data[at..]);
        Some(BalanceBoard {
            calibration: [row(4), row(12), row(20)],
            ..BalanceBoard::default()
        })
    }

    pub(crate) fn read(&mut self, data: &[u8; 11]) {
        self.raw = corners(data);
    }

    #[doc(alias = "calc_balanceboard_state")]
    pub(crate) fn update(&mut self) {
        let [none, half, full] = &self.calibration;
        let weight = |corner: fn(&Corners<i16>) -> i16| {
            let [raw, none, half, full] =
                [&self.raw, none, half, full].map(|corners| i32::from(corner(corners)));
            if raw < half {
                17.0 * (raw - none) as f32 / (half - none) as f32
            } else {
                17.0 * (raw - half) as f32 / (full - half) as f32 + 17.0
            }
        };
        let Corners {
            top_left,
            top_right,
            bottom_left,
            bottom_right,
        } = Corners {
            top_left: weight(|corners| corners.top_left),
            top_right: weight(|corners| corners.top_right),
            bottom_left: weight(|corners| corners.bottom_left),
            bottom_right: weight(|corners| corners.bottom_right),
        };
        self.x = ((top_right + bottom_right) - (top_left + bottom_left)) / 2.0;
        self.y = ((bottom_left + bottom_right) - (top_left + top_right)) / 2.0;
        self.weight = Corners {
            top_left,
            top_right,
            bottom_left,
            bottom_right,
        };
    }
}

/// Decodes one value for each sensor.
fn corners(data: &[u8]) -> Corners<i16> {
    let value = |at: usize| i16::from_be_bytes([data[at], data[at + 1]]);
    Corners {
        top_right: value(0),
        bottom_right: value(2),
        top_left: value(4),
        bottom_left: value(6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_are_interpolated() {
        assert_eq!(BalanceBoard::new(&[0xff; 224]), None);
        let mut block = [0; 224];
        for (row, value) in [1000_i16, 3000, 5000].into_iter().enumerate() {
            for sensor in 0..4 {
                let at = 4 + 8 * row + 2 * sensor;
                block[at..at + 2].copy_from_slice(&value.to_be_bytes());
            }
        }
        let mut board = BalanceBoard::new(&block).unwrap();
        // 2000, 3000, 1000 and 4000 for the sensors in their order.
        board.read(&[0x07, 0xd0, 0x0b, 0xb8, 0x03, 0xe8, 0x0f, 0xa0, 0, 0, 0]);
        board.update();
        assert_eq!(
            board.weight,
            Corners {
                top_right: 8.5,
                bottom_right: 17.0,
                top_left: 0.0,
                bottom_left: 25.5
            }
        );
        assert_eq!((board.x, board.y), (0.0, 17.0));
    }
}
