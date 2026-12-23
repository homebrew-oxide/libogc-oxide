// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Queue of timers that share the decrementer.

use alloc::vec::Vec;

/// Whether `a` comes before `b` on the wrapping time base.
const fn is_before(a: u64, b: u64) -> bool {
    b.wrapping_sub(a) as i64 > 0
}

#[derive(Clone, Copy, Debug)]
struct Entry<K> {
    key: K,
    target: u64,
    period: u64,
}

/// Running timers, sorted by the time at which they fire.
#[derive(Debug)]
pub struct TimerQueue<K> {
    entries: Vec<Entry<K>>,
}

impl<K: Copy + PartialEq> Default for TimerQueue<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Copy + PartialEq> TimerQueue<K> {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Timers with the same target fire in the reverse order of their start, like
    /// upstream.
    fn insert(&mut self, entry: Entry<K>) {
        let at = self
            .entries
            .iter()
            .take_while(|e| is_before(e.target, entry.target))
            .count();
        self.entries.insert(at, entry);
    }

    /// Starts a timer, or restarts it when it is running. A period of zero means
    /// that it fires once.
    pub fn start(&mut self, key: K, now: u64, delay: u64, period: u64) {
        self.stop(key);
        self.insert(Entry {
            key,
            target: now.wrapping_add(delay),
            period,
        });
    }

    /// Stops a timer and returns whether it was running.
    pub fn stop(&mut self, key: K) -> bool {
        let at = self.entries.iter().position(|e| e.key == key);
        if let Some(at) = at {
            self.entries.remove(at);
        }
        at.is_some()
    }

    pub fn is_running(&self, key: K) -> bool {
        self.entries.iter().any(|e| e.key == key)
    }

    /// Takes the next timer that is due. Periodic timers stay in the queue.
    pub fn pop_due(&mut self, now: u64) -> Option<K> {
        if is_before(now, self.entries.first()?.target) {
            return None;
        }
        let mut entry = self.entries.remove(0);
        let key = entry.key;
        if entry.period != 0 {
            entry.target = entry.target.wrapping_add(entry.period);
            self.insert(entry);
        }
        Some(key)
    }

    /// Value for the decrementer, so that it fires when the next timer is due or
    /// when the counter runs out.
    pub fn decrementer(&self, now: u64) -> Option<u32> {
        let diff = self.entries.first()?.target.wrapping_sub(now) as i64;
        Some(diff.clamp(0, i64::from(i32::MAX)) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_fire_in_order() {
        let mut queue = TimerQueue::new();
        queue.start('b', 100, 20, 0);
        queue.start('a', 100, 10, 0);
        assert_eq!(queue.decrementer(105), Some(5));
        assert_eq!(queue.pop_due(109), None);
        assert_eq!(queue.pop_due(125), Some('a'));
        assert_eq!(queue.pop_due(125), Some('b'));
        assert_eq!(queue.pop_due(125), None);
        assert_eq!(queue.decrementer(125), None);
    }

    #[test]
    fn periodic_timers_keep_their_phase() {
        let mut queue = TimerQueue::new();
        queue.start(1, 0, 10, 5);
        assert_eq!(queue.pop_due(12), Some(1));
        assert_eq!(queue.decrementer(12), Some(3));
        assert_eq!(queue.pop_due(21), Some(1));
        assert_eq!(queue.pop_due(21), Some(1));
        assert_eq!(queue.pop_due(21), None);
        assert!(queue.stop(1));
        assert!(!queue.stop(1));
    }

    #[test]
    fn restart_replaces_the_target_and_time_wraps() {
        let mut queue = TimerQueue::new();
        queue.start(1, u64::MAX - 5, 10, 0);
        assert_eq!(queue.pop_due(u64::MAX), None);
        assert_eq!(queue.decrementer(u64::MAX), Some(5));
        queue.start(1, u64::MAX, u64::MAX / 4, 0);
        assert_eq!(queue.decrementer(0), Some(i32::MAX as u32));
        assert_eq!(queue.entries.len(), 1);
        queue.start(2, 50, 0, 0);
        assert_eq!(queue.decrementer(60), Some(0));
    }
}
