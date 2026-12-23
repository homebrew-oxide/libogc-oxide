// SPDX-License-Identifier: Zlib

//! Numbers that are hard to guess, made from times and device state.
//!
//! The consoles have no source of random numbers. This is good enough for port and
//! sequence numbers. It is not fit for cryptography.

/// Mixes values that are hard to guess into a state of 64 bits (SplitMix64).
#[derive(Clone, Debug)]
pub struct Noise(u64);

impl Noise {
    /// Starts without any entropy.
    pub const fn new() -> Noise {
        Noise(0)
    }

    /// Mixes a value in.
    pub fn add(&mut self, value: u64) {
        self.0 = mix(self.0 ^ value);
    }

    /// Mixes the time in and returns the next number.
    pub fn next(&mut self, time: u64) -> u32 {
        self.add(time);
        // The state is not visible, so earlier numbers do not tell the next one.
        (mix(!self.0) >> 32) as u32
    }
}

impl Default for Noise {
    fn default() -> Self {
        Self::new()
    }
}

fn mix(value: u64) -> u64 {
    let value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ value >> 31
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_matches_the_published_generator() {
        assert_eq!(mix(0), 0xe220_a839_7b1d_cdaf);
        assert_eq!(mix(0x9e37_79b9_7f4a_7c15), 0x6e78_9e6a_a1b9_65f4);
    }

    #[test]
    fn small_differences_change_everything() {
        let numbers = |seed: u64| {
            let mut noise = Noise::new();
            noise.add(seed);
            [0, 1, 1].map(|time| noise.next(time))
        };
        let (a, b) = (numbers(1), numbers(2));
        assert_ne!(a[1], a[2]);
        for (a, b) in a.into_iter().zip(b) {
            assert!((a ^ b).count_ones() > 4);
        }
        assert_eq!(numbers(1), a);
    }
}
