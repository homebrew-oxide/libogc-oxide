// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

mod board;
mod classic;
mod guitar;
mod motion_plus;
mod nunchuk;

pub use board::{BalanceBoard, Corners};
pub use classic::{Classic, ClassicKind};
pub use guitar::{Guitar, TouchBar};
pub use motion_plus::MotionPlus;
pub use nunchuk::Nunchuk;

use crate::Calibration;

/// Kind of an [`Expansion`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExpansionKind {
    #[doc(alias("EXP_NONE", "WPAD_EXP_NONE"))]
    #[default]
    None = 0,
    #[doc(alias("EXP_NUNCHUK", "WPAD_EXP_NUNCHUK"))]
    Nunchuk = 1,
    #[doc(alias("EXP_CLASSIC", "WPAD_EXP_CLASSIC"))]
    Classic = 2,
    #[doc(alias("EXP_GUITAR_HERO_3", "WPAD_EXP_GUITARHERO3"))]
    Guitar = 3,
    #[doc(alias("EXP_WII_BOARD", "WPAD_EXP_WIIBOARD"))]
    BalanceBoard = 4,
    #[doc(alias = "EXP_MOTION_PLUS")]
    MotionPlus = 5,
}

/// Device that is connected to a remote or built into it.
#[doc(alias = "expansion_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Expansion {
    #[default]
    None,
    Nunchuk(Nunchuk),
    Classic(Classic),
    Guitar(Guitar),
    BalanceBoard(BalanceBoard),
    MotionPlus(MotionPlus),
}

impl Expansion {
    pub fn kind(&self) -> ExpansionKind {
        match self {
            Expansion::None => ExpansionKind::None,
            Expansion::Nunchuk(_) => ExpansionKind::Nunchuk,
            Expansion::Classic(_) => ExpansionKind::Classic,
            Expansion::Guitar(_) => ExpansionKind::Guitar,
            Expansion::BalanceBoard(_) => ExpansionKind::BalanceBoard,
            Expansion::MotionPlus(_) => ExpansionKind::MotionPlus,
        }
    }

    /// Takes over the part of a report that belongs to the extension. Bytes that
    /// the report does not have are zero.
    pub(crate) fn read(&mut self, data: &[u8; 11]) {
        match self {
            Expansion::None => {}
            Expansion::Nunchuk(nunchuk) => nunchuk.read(data),
            Expansion::Classic(classic) => classic.read(data),
            Expansion::Guitar(guitar) => guitar.read(data),
            Expansion::BalanceBoard(board) => board.read(data),
            Expansion::MotionPlus(motion_plus) => motion_plus.read(data),
        }
    }

    /// Works out the values that depend on the calibration. `last` has the state
    /// after the report before.
    pub(crate) fn update(&mut self, last: &Expansion, smooth: bool) {
        match self {
            Expansion::None | Expansion::MotionPlus(_) => {}
            Expansion::Nunchuk(nunchuk) => {
                if let Expansion::Nunchuk(last) = last {
                    nunchuk.orientation = last.orientation;
                    nunchuk.calibration.continue_smoothing(&last.calibration);
                }
                nunchuk.update(smooth);
            }
            Expansion::Classic(classic) => classic.update(),
            Expansion::Guitar(guitar) => guitar.update(),
            Expansion::BalanceBoard(board) => board.update(),
        }
    }
}

/// First eight or more bytes of a calibration block, from the copy that has
/// data. `None` if both copies are empty.
fn calibration_copy<const N: usize>(block: &[u8]) -> Option<&[u8; N]> {
    let copy = |at: usize| block[at..].first_chunk().filter(|copy| copy[0] != 0xff);
    copy(0).or_else(|| copy(16))
}

impl Calibration {
    fn continue_smoothing(&mut self, last: &Calibration) {
        self.smooth_roll = last.smooth_roll;
        self.smooth_pitch = last.smooth_pitch;
    }
}
