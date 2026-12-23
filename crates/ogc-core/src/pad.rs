// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Input of GameCube controllers.

bitflags::bitflags! {
    /// Buttons of a controller.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Buttons: u16 {
        #[doc(alias = "PAD_BUTTON_LEFT")]
        const LEFT = 0x0001;
        #[doc(alias = "PAD_BUTTON_RIGHT")]
        const RIGHT = 0x0002;
        #[doc(alias = "PAD_BUTTON_DOWN")]
        const DOWN = 0x0004;
        #[doc(alias = "PAD_BUTTON_UP")]
        const UP = 0x0008;
        #[doc(alias = "PAD_TRIGGER_Z")]
        const Z = 0x0010;
        #[doc(alias = "PAD_TRIGGER_R")]
        const R = 0x0020;
        #[doc(alias = "PAD_TRIGGER_L")]
        const L = 0x0040;
        #[doc(alias = "PAD_BUTTON_A")]
        const A = 0x0100;
        #[doc(alias = "PAD_BUTTON_B")]
        const B = 0x0200;
        #[doc(alias = "PAD_BUTTON_X")]
        const X = 0x0400;
        #[doc(alias = "PAD_BUTTON_Y")]
        const Y = 0x0800;
        #[doc(alias = "PAD_BUTTON_START")]
        #[doc(alias = "PAD_BUTTON_MENU")]
        const START = 0x1000;
    }
}

/// What the rumble motor does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Motor {
    /// Runs out.
    #[doc(alias = "PAD_MOTOR_STOP")]
    Stop = 0,
    #[doc(alias = "PAD_MOTOR_RUMBLE")]
    Rumble = 1,
    /// Stops at once.
    #[doc(alias = "PAD_MOTOR_STOP_HARD")]
    StopHard = 2,
}

/// Data format of the controllers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spec {
    /// First development controllers.
    Zero,
    /// Second development controllers.
    One,
    /// Controllers that are recalibrated at each reset.
    Four,
    /// All controllers that were sold.
    Five,
}

/// Position of the sticks and triggers.
#[doc(alias = "PADStatus")]
#[doc(alias = "_padstatus")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
    /// Buttons that are held.
    pub buttons: Buttons,
    /// Main stick, positive is right and up.
    pub stick: (i8, i8),
    /// C stick.
    pub substick: (i8, i8),
    /// Left trigger, 0 to about 230.
    pub trigger_l: u8,
    /// Right trigger.
    pub trigger_r: u8,
}

/// Position of the sticks and triggers when the controller was plugged in, as
/// 10 bytes from the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    stick: (i8, i8),
    substick: (i8, i8),
    trigger_l: u8,
    trigger_r: u8,
}

fn centered(v: u32) -> i8 {
    (v as u8).wrapping_sub(128) as i8
}

impl Origin {
    /// A controller without any offset.
    pub const CENTER: Origin = Origin {
        stick: (0, 0),
        substick: (0, 0),
        trigger_l: 0,
        trigger_r: 0,
    };

    /// Parses the answer to the origin and calibration commands. The first
    /// controllers report a wrong position for the main stick, which
    /// `patch_stick` turns into the center.
    #[doc(alias = "__pad_updateorigin")]
    pub fn new(answer: &[u8; 10], patch_stick: bool) -> Origin {
        let at = |i: usize| centered(answer[i].into());
        let mut origin = Origin {
            stick: (at(2), at(3)),
            substick: (at(4), at(5)),
            trigger_l: answer[6],
            trigger_r: answer[7],
        };
        if patch_stick && origin.stick.0 > 64 {
            origin.stick.0 = 0;
        }
        origin
    }
}

/// Distance from the origin, without leaving the range of the stick.
fn relative(value: i8, origin: i8) -> i8 {
    let (v, o) = (i32::from(value), i32::from(origin));
    let v = match o {
        1.. => v.max(o - 128),
        0 => v,
        _ => v.min(o + 127),
    };
    (v - o) as i8
}

/// Why the input of a controller is not usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i8)]
pub enum Problem {
    /// Nothing is plugged in.
    #[doc(alias = "PAD_ERR_NO_CONTROLLER")]
    NoController = -1,
    /// The controller is being set up.
    #[doc(alias = "PAD_ERR_NOT_READY")]
    NotReady = -2,
    /// There is no new input yet.
    #[doc(alias = "PAD_ERR_TRANSFER")]
    Transfer = -3,
}

impl core::fmt::Display for Problem {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Problem::NoController => "no controller is plugged in",
            Problem::NotReady => "the controller is being set up",
            Problem::Transfer => "the controller sent no new input",
        })
    }
}

impl core::error::Error for Problem {}

impl Spec {
    /// Decodes the two words that a port received.
    #[doc(alias = "SPEC0_MakeStatus")]
    #[doc(alias = "SPEC1_MakeStatus")]
    #[doc(alias = "SPEC2_MakeStatus")]
    #[doc(alias = "SPECCallback")]
    pub fn decode(self, [first, second]: [u32; 2], origin: &Origin) -> Input {
        let early = match self {
            Spec::Zero => [
                0x0008_0000,
                0x0020_0000,
                0x0100_0000,
                0x0001_0000,
                0x0010_0000,
            ],
            Spec::One => [
                0x0080_0000,
                0x0100_0000,
                0x0020_0000,
                0x0010_0000,
                0x0200_0000,
            ],
            Spec::Four | Spec::Five => {
                return Input {
                    buttons: Buttons::from_bits_retain((first >> 16 & 0x3fff) as u16),
                    stick: (
                        relative(centered(first >> 8), origin.stick.0),
                        relative(centered(first), origin.stick.1),
                    ),
                    substick: (
                        relative(centered(second >> 24), origin.substick.0),
                        relative(centered(second >> 16), origin.substick.1),
                    ),
                    trigger_l: ((second >> 8) as u8).saturating_sub(origin.trigger_l),
                    trigger_r: (second as u8).saturating_sub(origin.trigger_r),
                };
            }
        };
        let mut buttons = Buttons::empty();
        for (mask, button) in early.into_iter().zip([
            Buttons::A,
            Buttons::B,
            Buttons::X,
            Buttons::Y,
            Buttons::START,
        ]) {
            buttons.set(button, first & mask != 0);
        }
        let (trigger_l, trigger_r) = ((first >> 8) as u8, first as u8);
        buttons.set(Buttons::L, trigger_l >= 0xaa);
        buttons.set(Buttons::R, trigger_r >= 0xaa);
        Input {
            buttons,
            stick: (centered(second >> 16), centered(second >> 24)),
            substick: (centered(second), centered(second >> 8)),
            trigger_l,
            trigger_r,
        }
    }
}

/// Dead zone and octagon of a stick: smallest value, largest value along an axis
/// and along the diagonal.
#[doc(alias = "__pad_clampstick")]
fn clamp_stick((x, y): (i8, i8), min: i32, max: i32, diagonal: i32) -> (i8, i8) {
    let reach = |v: i8| (i32::from(v).abs() - min).max(0);
    let (ax, ay) = (reach(x), reach(y));
    if ax == 0 && ay == 0 {
        return (0, 0);
    }
    let (long, short) = (ax.max(ay), ax.min(ay));
    let limit = max * diagonal;
    let distance = long * diagonal + short * (max - diagonal);
    let scale = |v: i32| {
        if limit < distance {
            v * limit / distance
        } else {
            v
        }
    };
    let signed = |v: i32, sign: i8| (if sign < 0 { -v } else { v }) as i8;
    (signed(scale(ax), x), signed(scale(ay), y))
}

fn clamp_trigger(value: u8) -> u8 {
    value.clamp(30, 180) - 30
}

impl Input {
    /// Removes the dead zone and limits the sticks to a regular octagon.
    #[doc(alias = "PAD_Clamp")]
    pub fn clamped(self) -> Input {
        Input {
            buttons: self.buttons,
            stick: clamp_stick(self.stick, 15, 72, 40),
            substick: clamp_stick(self.substick, 15, 59, 31),
            trigger_l: clamp_trigger(self.trigger_l),
            trigger_r: clamp_trigger(self.trigger_r),
        }
    }
}

/// Input of a controller together with the buttons that changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    /// Sticks, triggers and held buttons.
    pub input: Input,
    /// Buttons that were pressed since the last scan.
    #[doc(alias = "PAD_ButtonsDown")]
    pub pressed: Buttons,
    /// Buttons that were released since the last scan.
    #[doc(alias = "PAD_ButtonsUp")]
    pub released: Buttons,
}

impl Pad {
    /// Takes over new input.
    pub fn update(&mut self, input: Input) {
        let before = self.input.buttons;
        self.pressed = input.buttons.difference(before);
        self.released = before.difference(input.buttons);
        self.input = input;
    }

    /// Buttons that are held.
    #[doc(alias = "PAD_ButtonsHeld")]
    pub fn held(&self) -> Buttons {
        self.input.buttons
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_controllers() {
        let origin = Origin::new(&[0, 0, 130, 120, 128, 128, 20, 10, 0, 0], true);
        assert_eq!(origin.stick, (2, -8));
        let input = Spec::Five.decode([0x1108_ff00, 0x8080_1e05], &origin);
        assert_eq!(input.buttons, Buttons::START | Buttons::A | Buttons::UP);
        assert_eq!(input.stick, (125, -120));
        assert_eq!(input.substick, (0, 0));
        assert_eq!((input.trigger_l, input.trigger_r), (10, 0));
    }

    #[test]
    fn wrong_origins_become_the_center() {
        let answer = [0, 0, 0xff, 0x80, 0x80, 0x80, 0, 0, 0, 0];
        assert_eq!(Origin::new(&answer, true).stick, (0, 0));
        assert_eq!(Origin::new(&answer, false).stick, (127, 0));
    }

    #[test]
    fn development_controllers() {
        let input = Spec::Zero.decode([0x0008_aa10, 0x8090_8070], &Origin::CENTER);
        assert_eq!(input.buttons, Buttons::A | Buttons::L);
        assert_eq!((input.stick, input.substick), ((16, 0), (-16, 0)));
        let input = Spec::One.decode([0x0200_00ff, 0], &Origin::CENTER);
        assert_eq!(input.buttons, Buttons::START | Buttons::R);
    }

    #[test]
    fn clamping() {
        assert_eq!(clamp_stick((15, -15), 15, 72, 40), (0, 0));
        assert_eq!(clamp_stick((100, 0), 15, 72, 40), (72, 0));
        assert_eq!(clamp_stick((-100, 100), 15, 72, 40), (-40, 40));
        assert_eq!(clamp_stick((-128, 20), 15, 72, 40), (-69, 3));
        assert_eq!([10, 30, 100, 255].map(clamp_trigger), [0, 0, 70, 150]);
    }

    #[test]
    fn changes_between_scans() {
        let mut pad = Pad::default();
        pad.update(Input {
            buttons: Buttons::A | Buttons::B,
            ..Input::default()
        });
        pad.update(Input {
            buttons: Buttons::B | Buttons::X,
            ..Input::default()
        });
        assert_eq!((pad.pressed, pad.released), (Buttons::X, Buttons::A));
        assert_eq!(pad.held(), Buttons::B | Buttons::X);
    }
}
