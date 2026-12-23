// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Bookkeeping for audio output.

use alloc::collections::VecDeque;

use crate::clock::Clock;

/// How long to wait after measuring the time of one sample at each rate, before
/// the sample rate converter can be used. `None` means to measure again.
pub fn converter_delay(clock: Clock, sample: u64) -> Option<u64> {
    let ticks = |ns| clock.ns_to_ticks(ns);
    let tolerance = ticks(3000);
    let (short, long) = (ticks(31524), ticks(42024));
    if sample <= short - tolerance || sample >= short + tolerance {
        Some(ticks(42000))
    } else if sample < long - tolerance {
        Some(ticks(63000))
    } else {
        None
    }
}

/// Blocks of sound that the hardware plays one after another.
///
/// At the end of a block the hardware takes the one in its registers. It keeps
/// playing the same one until the registers change.
#[derive(Debug)]
pub struct Blocks<B> {
    playing: Option<B>,
    /// In the registers, not played yet.
    next: Option<B>,
    finished: VecDeque<B>,
    /// A change of blocks was noticed before its interrupt was served.
    is_ahead: bool,
}

impl<B> Default for Blocks<B> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B> Blocks<B> {
    pub const fn new() -> Self {
        Self {
            playing: None,
            next: None,
            finished: VecDeque::new(),
            is_ahead: false,
        }
    }

    fn advance(&mut self) {
        if let Some(next) = self.next.take() {
            self.finished.extend(self.playing.replace(next));
        }
    }

    /// The interrupt for a change of blocks is served.
    pub fn on_interrupt(&mut self) {
        if !core::mem::take(&mut self.is_ahead) {
            self.advance();
        }
    }

    /// Notes the block that goes into the registers. `is_pending` tells whether
    /// an interrupt for a change of blocks waits to be served.
    pub fn submit(&mut self, block: B, is_pending: bool) {
        if is_pending && !self.is_ahead {
            self.advance();
            self.is_ahead = true;
        }
        self.finished.extend(self.next.replace(block));
    }

    /// Takes the block that finished first.
    pub fn reclaim(&mut self) -> Option<B> {
        self.finished.pop_front()
    }

    /// The hardware stopped and its registers are clear.
    pub fn stop(&mut self) {
        self.finished.extend(self.playing.take());
        self.finished.extend(self.next.take());
        self.is_ahead = false;
    }

    /// Whether the registers hold a block.
    pub fn is_empty(&self) -> bool {
        self.playing.is_none() && self.next.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converter_waits_depend_on_the_measured_time() {
        let clock = Clock::GAMECUBE;
        let ticks = |ns| clock.ns_to_ticks(ns);
        assert_eq!(converter_delay(clock, ticks(20000)), Some(ticks(42000)));
        assert_eq!(converter_delay(clock, ticks(31524)), Some(ticks(63000)));
        assert_eq!(converter_delay(clock, ticks(42024)), Some(ticks(42000)));
    }

    #[test]
    fn two_blocks_alternate() {
        let mut blocks = Blocks::new();
        assert!(blocks.is_empty());
        blocks.submit('a', false);
        blocks.on_interrupt();
        assert_eq!(blocks.reclaim(), None);
        blocks.submit('b', false);
        assert_eq!(blocks.reclaim(), None);
        blocks.on_interrupt();
        assert_eq!(blocks.reclaim(), Some('a'));
        // Nothing new, so `b` repeats.
        blocks.on_interrupt();
        assert_eq!(blocks.reclaim(), None);
        blocks.submit('a', false);
        blocks.stop();
        assert_eq!(blocks.reclaim(), Some('b'));
        assert_eq!(blocks.reclaim(), Some('a'));
        assert!(blocks.is_empty());
    }

    #[test]
    fn late_interrupts_do_not_advance_twice() {
        let mut blocks = Blocks::new();
        blocks.submit('a', false);
        blocks.on_interrupt();
        blocks.submit('b', false);
        // The hardware already plays `b`, but nobody served the interrupt.
        blocks.submit('c', true);
        assert_eq!(blocks.reclaim(), Some('a'));
        blocks.submit('d', true);
        assert_eq!(blocks.reclaim(), Some('c'));
        blocks.on_interrupt();
        assert_eq!(blocks.reclaim(), None);
        blocks.on_interrupt();
        assert_eq!(blocks.reclaim(), Some('b'));
    }
}
