// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use core::ops::{Add, AddAssign, Mul, Neg};

/// Exact time in a stream, which can be negative.
#[doc(alias = "mad_timer_t")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timer {
    /// Whole seconds, rounded down.
    seconds: i32,
    /// The rest in steps of 1 / [`Timer::RESOLUTION`] seconds.
    fraction: u32,
}

/// What to count in.
#[doc(alias = "mad_units")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Unit {
    #[doc(alias = "MAD_UNITS_HOURS")]
    Hours = -2,
    #[doc(alias = "MAD_UNITS_MINUTES")]
    Minutes = -1,
    #[doc(alias = "MAD_UNITS_SECONDS")]
    Seconds = 0,

    #[doc(alias = "MAD_UNITS_DECISECONDS")]
    Deciseconds = 10,
    #[doc(alias = "MAD_UNITS_CENTISECONDS")]
    Centiseconds = 100,
    #[doc(alias = "MAD_UNITS_MILLISECONDS")]
    Milliseconds = 1000,

    /// Samples at 8 kHz.
    #[doc(alias = "MAD_UNITS_8000_HZ")]
    Hz8000 = 8000,
    #[doc(alias = "MAD_UNITS_11025_HZ")]
    Hz11025 = 11025,
    #[doc(alias = "MAD_UNITS_12000_HZ")]
    Hz12000 = 12000,
    #[doc(alias = "MAD_UNITS_16000_HZ")]
    Hz16000 = 16000,
    #[doc(alias = "MAD_UNITS_22050_HZ")]
    Hz22050 = 22050,
    #[doc(alias = "MAD_UNITS_24000_HZ")]
    Hz24000 = 24000,
    #[doc(alias = "MAD_UNITS_32000_HZ")]
    Hz32000 = 32000,
    #[doc(alias = "MAD_UNITS_44100_HZ")]
    Hz44100 = 44100,
    #[doc(alias = "MAD_UNITS_48000_HZ")]
    Hz48000 = 48000,

    /// Video frames at 24 per second.
    #[doc(alias = "MAD_UNITS_24_FPS")]
    Fps24 = 24,
    #[doc(alias = "MAD_UNITS_25_FPS")]
    Fps25 = 25,
    #[doc(alias = "MAD_UNITS_30_FPS")]
    Fps30 = 30,
    #[doc(alias = "MAD_UNITS_48_FPS")]
    Fps48 = 48,
    #[doc(alias = "MAD_UNITS_50_FPS")]
    Fps50 = 50,
    #[doc(alias = "MAD_UNITS_60_FPS")]
    Fps60 = 60,
    /// Sectors of an audio CD.
    #[doc(alias = "MAD_UNITS_75_FPS")]
    Fps75 = 75,

    /// Video frames at 24 / 1.001 per second. The time codes of these rates skip
    /// numbers.
    #[doc(alias = "MAD_UNITS_23_976_FPS")]
    Fps23_976 = -24,
    #[doc(alias = "MAD_UNITS_24_975_FPS")]
    Fps24_975 = -25,
    #[doc(alias = "MAD_UNITS_29_97_FPS")]
    Fps29_97 = -30,
    #[doc(alias = "MAD_UNITS_47_952_FPS")]
    Fps47_952 = -48,
    #[doc(alias = "MAD_UNITS_49_95_FPS")]
    Fps49_95 = -50,
    #[doc(alias = "MAD_UNITS_59_94_FPS")]
    Fps59_94 = -60,
}

/// A time that is split for display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeCode {
    pub hours: u32,
    /// Minutes from 0 to 59.
    pub minutes: u32,
    /// Seconds from 0 to 59.
    pub seconds: u32,
    /// Rest in the unit that was asked for.
    pub fraction: u32,
    /// Rest of the fraction.
    pub subparts: u32,
}

const fn scale(numerator: u32, denominator: u32, scale: u32) -> u32 {
    (numerator as u64 * scale as u64 / denominator as u64) as u32
}

impl Timer {
    #[doc(alias = "mad_timer_zero")]
    #[doc(alias = "mad_timer_reset")]
    pub const ZERO: Timer = Timer {
        seconds: 0,
        fraction: 0,
    };

    /// Smallest steps per second. All sample rates divide it.
    #[doc(alias = "MAD_TIMER_RESOLUTION")]
    pub const RESOLUTION: u32 = 352_800_000;

    /// `seconds + numerator / denominator` seconds. A denominator of zero stands
    /// for no fraction.
    #[doc(alias = "mad_timer_set")]
    pub const fn new(seconds: u32, numerator: u32, denominator: u32) -> Timer {
        if denominator == 0 {
            return Timer {
                seconds: seconds as i32,
                fraction: 0,
            };
        }
        Timer {
            seconds: seconds.wrapping_add(numerator / denominator) as i32,
            fraction: scale(numerator % denominator, denominator, Timer::RESOLUTION),
        }
    }

    const fn from_steps(steps: i64) -> Timer {
        Timer {
            seconds: steps.div_euclid(Timer::RESOLUTION as i64) as i32,
            fraction: steps.rem_euclid(Timer::RESOLUTION as i64) as u32,
        }
    }

    const fn steps(self) -> i64 {
        self.seconds as i64 * Timer::RESOLUTION as i64 + self.fraction as i64
    }

    #[doc(alias = "mad_timer_abs")]
    pub const fn abs(self) -> Timer {
        Timer::from_steps(self.steps().abs())
    }

    /// -1 for negative times, 0 for zero and 1 for positive times.
    #[doc(alias = "mad_timer_sign")]
    pub const fn signum(self) -> i32 {
        self.steps().signum() as i32
    }

    /// Number of whole units.
    #[doc(alias = "mad_timer_count")]
    pub const fn count(self, unit: Unit) -> i64 {
        let per_second = unit as i64;
        match unit {
            Unit::Hours => self.seconds as i64 / 3600,
            Unit::Minutes => self.seconds as i64 / 60,
            Unit::Seconds => self.seconds as i64,
            _ if per_second < 0 => (self.count_at(-per_second) + 1) * 1000 / 1001,
            _ => self.count_at(per_second),
        }
    }

    const fn count_at(self, per_second: i64) -> i64 {
        let rest = scale(self.fraction, Timer::RESOLUTION, per_second as u32);
        self.seconds as i64 * per_second + rest as i64
    }

    /// The part after the seconds in steps of 1 / `denominator` seconds. With a
    /// denominator of zero it returns the denominator of the closest fraction
    /// `1 / n` instead. The sign does not count.
    #[doc(alias = "mad_timer_fraction")]
    pub const fn fraction(self, denominator: u32) -> u32 {
        let fraction = self.abs().fraction;
        match denominator {
            0 if fraction == 0 => Timer::RESOLUTION + 1,
            0 => Timer::RESOLUTION / fraction,
            _ => scale(fraction, Timer::RESOLUTION, denominator),
        }
    }

    /// Splits the time for display. The rest after the seconds counts in `unit`,
    /// and what is left of it in steps of 1 / `subparts`. The sign does not count.
    ///
    /// ```
    /// use ogc_mad::{Timer, Unit};
    ///
    /// let t = Timer::new(3725, 3, 4).split(Unit::Milliseconds, 0);
    /// let text = format!("{}:{:02}:{:02}.{:03}", t.hours, t.minutes, t.seconds, t.fraction);
    /// assert_eq!(text, "1:02:05.750");
    /// ```
    #[doc(alias = "mad_timer_string")]
    pub const fn split(self, unit: Unit, subparts: u32) -> TimeCode {
        let time = self.abs();
        let per_second = unit as i32;
        let mut seconds = time.seconds as u32;
        let mut fraction = 0;
        let mut rest = 0;
        match unit {
            Unit::Hours | Unit::Minutes | Unit::Seconds => {}
            _ if per_second < 0 => {
                let rate = per_second.unsigned_abs() as u64;
                // Two numbers are left out each minute, except every tenth.
                let cycle = rate * 600 - 18;
                let count = time.count(unit).unsigned_abs();
                let mut frame = count + 18 * (count / cycle);
                if count % cycle > 2 {
                    frame += 2 * ((count % cycle - 2) / (cycle / 10));
                }
                fraction = (frame % rate) as u32;
                seconds = (frame / rate) as u32;
            }
            _ => {
                let len = Timer::RESOLUTION / per_second as u32;
                fraction = time.fraction / len;
                rest = scale(time.fraction % len, len, subparts);
            }
        }
        TimeCode {
            hours: seconds / 3600,
            minutes: seconds / 60 % 60,
            seconds: seconds % 60,
            fraction,
            subparts: rest,
        }
    }
}

impl Add for Timer {
    type Output = Timer;

    #[doc(alias = "mad_timer_add")]
    fn add(self, other: Timer) -> Timer {
        Timer::from_steps(self.steps() + other.steps())
    }
}

impl AddAssign for Timer {
    fn add_assign(&mut self, other: Timer) {
        *self = *self + other;
    }
}

impl Neg for Timer {
    type Output = Timer;

    #[doc(alias = "mad_timer_negate")]
    fn neg(self) -> Timer {
        Timer::from_steps(-self.steps())
    }
}

impl Mul<i32> for Timer {
    type Output = Timer;

    #[doc(alias = "mad_timer_multiply")]
    fn mul(self, factor: i32) -> Timer {
        Timer::from_steps(self.steps().wrapping_mul(i64::from(factor)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_with_negative_times() {
        let time = Timer::new(1, 5, 4);
        assert_eq!(time, Timer::new(2, 1, 4));
        assert_eq!(-time + time, Timer::ZERO);
        assert_eq!((-time).abs(), time);
        assert_eq!(time * -4, -Timer::new(9, 0, 0));
        assert!(-time < Timer::ZERO && Timer::ZERO < time);
        assert_eq!((-time).signum(), -1);
        assert_eq!(Timer::new(7, 1, 0), Timer::new(7, 0, 1));
        let _ = Timer::new(u32::MAX, u32::MAX, 1) * i32::MIN;
    }

    // The expected values come from upstream.
    #[test]
    fn counts() {
        let time = Timer::new(4000, 12345, 44100);
        let counts = [
            (Unit::Hours, 1),
            (Unit::Minutes, 66),
            (Unit::Seconds, 4000),
            (Unit::Milliseconds, 4_000_279),
            (Unit::Hz44100, 176_412_345),
            (Unit::Fps75, 300_020),
            (Unit::Fps29_97, 119_889),
            (Unit::Fps59_94, 239_777),
        ];
        for (unit, count) in counts {
            assert_eq!(time.count(unit), count, "{unit:?}");
        }
        assert_eq!(time.fraction(44100), 12345);
        assert_eq!(time.fraction(0), 3);
        assert_eq!(Timer::ZERO.fraction(0), Timer::RESOLUTION + 1);
        assert_eq!((-Timer::new(0, 1, 4)).fraction(100), 25);
    }

    #[test]
    fn splits() {
        let time = Timer::new(4000, 12345, 44100);
        let split = |unit, subparts| {
            let code = time.split(unit, subparts);
            assert_eq!((code.hours, code.minutes), (1, 6));
            (code.seconds, code.fraction, code.subparts)
        };
        assert_eq!(split(Unit::Seconds, 10), (40, 0, 0));
        assert_eq!(split(Unit::Fps25, 100), (40, 6, 99));
        assert_eq!(split(Unit::Fps29_97, 100), (40, 9, 0));
    }
}
