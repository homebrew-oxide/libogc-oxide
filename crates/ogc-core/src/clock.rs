// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Conversions between time base ticks and units of time.

/// Rate of a console's time base. It counts at a quarter of the bus clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub bus: u32,
    pub core: u32,
}

impl Clock {
    pub const GAMECUBE: Self = Self {
        bus: 162_000_000,
        core: 486_000_000,
    };
    pub const WII: Self = Self {
        bus: 243_000_000,
        core: 729_000_000,
    };

    /// Ticks per second.
    pub const fn timer(self) -> u32 {
        self.bus / 4
    }

    #[doc(alias = "PPCNsToTicks")]
    #[doc(alias = "nanosecs_to_ticks")]
    pub const fn ns_to_ticks(self, ns: u64) -> u64 {
        mul_div(ns, self.timer(), 1_000_000_000)
    }

    #[doc(alias = "PPCUsToTicks")]
    #[doc(alias = "microsecs_to_ticks")]
    pub const fn us_to_ticks(self, us: u64) -> u64 {
        mul_div(us, self.timer(), 1_000_000)
    }

    #[doc(alias = "PPCMsToTicks")]
    #[doc(alias = "millisecs_to_ticks")]
    pub const fn ms_to_ticks(self, ms: u64) -> u64 {
        mul_div(ms, self.timer(), 1000)
    }

    pub const fn secs_to_ticks(self, secs: u64) -> u64 {
        secs * self.timer() as u64
    }

    #[doc(alias = "PPCTicksToNs")]
    #[doc(alias = "ticks_to_nanosecs")]
    pub const fn ticks_to_ns(self, ticks: u64) -> u64 {
        mul_div(ticks, 1_000_000_000, self.timer())
    }

    #[doc(alias = "PPCTicksToUs")]
    #[doc(alias = "ticks_to_microsecs")]
    pub const fn ticks_to_us(self, ticks: u64) -> u64 {
        mul_div(ticks, 1_000_000, self.timer())
    }

    #[doc(alias = "PPCTicksToMs")]
    #[doc(alias = "ticks_to_millisecs")]
    pub const fn ticks_to_ms(self, ticks: u64) -> u64 {
        mul_div(ticks, 1000, self.timer())
    }

    pub const fn ticks_to_secs(self, ticks: u64) -> u64 {
        ticks / self.timer() as u64
    }

    /// Processor cycles that pass in a number of ticks.
    pub const fn ticks_to_cycles(self, ticks: u64) -> u64 {
        ticks * (self.core / self.timer()) as u64
    }

    /// Microseconds within the current second.
    #[doc(alias = "tick_microsecs")]
    pub const fn tick_us(self, ticks: u64) -> u32 {
        self.ticks_to_us(ticks % self.timer() as u64) as u32
    }

    /// Nanoseconds within the current second.
    #[doc(alias = "tick_nanosecs")]
    pub const fn tick_ns(self, ticks: u64) -> u32 {
        self.ticks_to_ns(ticks % self.timer() as u64) as u32
    }

    #[doc(alias = "timespec_to_ticks")]
    pub const fn duration_to_ticks(self, duration: core::time::Duration) -> u64 {
        self.secs_to_ticks(duration.as_secs()) + self.ns_to_ticks(duration.subsec_nanos() as u64)
    }

    pub const fn ticks_to_duration(self, ticks: u64) -> core::time::Duration {
        core::time::Duration::new(self.ticks_to_secs(ticks), self.tick_ns(ticks))
    }
}

#[doc(alias = "__PPCGcd")]
const fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Multiplies by a fraction. The fraction is reduced first, so the product stays
/// in 64 bits for any time span that a program can measure.
#[doc(alias = "__PPCMulDiv")]
const fn mul_div(value: u64, num: u32, den: u32) -> u64 {
    let gcd = gcd(num, den);
    value * (num / gcd) as u64 / (den / gcd) as u64
}

/// Ticks from `start` to `end`.
pub const fn diff_ticks(start: u64, end: u64) -> u64 {
    end.wrapping_sub(start)
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::*;

    #[test]
    fn conversions_match_upstream() {
        let (gc, wii) = (Clock::GAMECUBE, Clock::WII);
        assert_eq!((gc.timer(), wii.timer()), (40_500_000, 60_750_000));
        assert_eq!(gc.ns_to_ticks(1_000_000_000), 40_500_000);
        assert_eq!(wii.us_to_ticks(16_667), 1_012_520);
        assert_eq!(wii.ticks_to_ns(1), 16);
        assert_eq!(gc.ticks_to_ns(1), 24);
        assert_eq!(gc.ticks_to_us(81), 2);
        assert_eq!(wii.ms_to_ticks(10), 607_500);
        assert_eq!(wii.tick_us(60_750_000 * 7 + 6075), 100);
        assert_eq!(gc.ticks_to_cycles(2), 24);
        assert_eq!(
            gc.duration_to_ticks(Duration::from_millis(1500)),
            60_750_000
        );
        assert_eq!(
            wii.ticks_to_duration(91_125_000),
            Duration::from_millis(1500)
        );
    }

    #[test]
    fn long_spans_do_not_overflow() {
        let year = 365 * 24 * 3600;
        let ticks = Clock::WII.secs_to_ticks(20 * year);
        assert_eq!(Clock::WII.ticks_to_us(ticks), 20 * year * 1_000_000);
    }
}
