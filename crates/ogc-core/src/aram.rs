// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Transfers to and from audio memory, and its allocation.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Largest piece of an unimportant transfer, unless changed.
#[doc(alias = "ARQ_DEF_CHUNK_SIZE")]
pub const CHUNK_SIZE: u32 = 4096;

/// Which way data goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    #[doc(alias = "AR_MRAMTOARAM")]
    #[doc(alias = "ARQ_MRAMTOARAM")]
    ToAram = 0,
    #[doc(alias = "AR_ARAMTOMRAM")]
    #[doc(alias = "ARQ_ARAMTOMRAM")]
    ToMain = 1,
}

/// Order of transfers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// Moves in pieces, between which important transfers run.
    #[doc(alias = "ARQ_PRIO_LO")]
    #[default]
    Low = 0,
    /// Moves in one piece.
    #[doc(alias = "ARQ_PRIO_HI")]
    High = 1,
}

/// How far a transfer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(alias = "ARQ_TASK_STATE")]
pub enum State {
    #[doc(alias = "ARQ_TASK_READY")]
    Waiting,
    #[doc(alias = "ARQ_TASK_RUNNING")]
    Running,
    /// Finished or canceled.
    #[doc(alias = "ARQ_TASK_FINISHED")]
    Finished,
}

/// One transfer, in bytes. Addresses and length are multiples of 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub direction: Direction,
    /// Physical address in main memory.
    pub memory: u32,
    pub aram: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    id: u32,
    owner: u32,
    rest: Transfer,
}

#[derive(Clone, Copy, Debug)]
struct Running {
    id: u32,
    is_last: bool,
    is_canceled: bool,
}

/// End of a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    pub id: u32,
    /// The hardware is done with the memory, but not all data moved.
    pub is_canceled: bool,
}

/// What [`Queue::cancel`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canceled {
    /// The transfer left the queue.
    Now,
    /// The transfer ends with the piece that is moving.
    Soon,
    /// It is too late, or there is no such transfer.
    No,
}

/// Transfers that share the one channel of the hardware.
#[derive(Debug)]
pub struct Queue {
    chunk_size: u32,
    last_id: u32,
    low: VecDeque<Entry>,
    high: VecDeque<Entry>,
    /// Unimportant transfer that has moved in part.
    partial: Option<Entry>,
    running: Option<Running>,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    pub const fn new() -> Self {
        Self {
            chunk_size: CHUNK_SIZE,
            last_id: 0,
            low: VecDeque::new(),
            high: VecDeque::new(),
            partial: None,
            running: None,
        }
    }

    pub fn chunk_size(&self) -> u32 {
        self.chunk_size
    }

    /// Sets the largest piece of unimportant transfers, rounded up to 32 bytes.
    pub fn set_chunk_size(&mut self, size: u32) {
        self.chunk_size = size.clamp(1, 1 << 31).next_multiple_of(32);
    }

    /// Adds a transfer and names it.
    pub fn push(&mut self, transfer: Transfer, priority: Priority, owner: u32) -> u32 {
        self.last_id = self.last_id.wrapping_add(1);
        let entry = Entry {
            id: self.last_id,
            owner,
            rest: transfer,
        };
        match priority {
            Priority::Low => self.low.push_back(entry),
            Priority::High => self.high.push_back(entry),
        }
        entry.id
    }

    /// Picks what the hardware moves next, unless it is busy.
    #[doc(alias = "__ARQPopTaskQueueHi")]
    #[doc(alias = "__ARQServiceQueueLo")]
    pub fn start(&mut self) -> Option<Transfer> {
        if self.running.is_some() {
            return None;
        }
        if let Some(entry) = self.high.pop_front() {
            self.run(entry.id, true);
            return Some(entry.rest);
        }
        let mut entry = self.partial.take().or_else(|| self.low.pop_front())?;
        let is_last = entry.rest.len <= self.chunk_size;
        let mut piece = entry.rest;
        if !is_last {
            piece.len = self.chunk_size;
            entry.rest.len -= piece.len;
            entry.rest.memory += piece.len;
            entry.rest.aram += piece.len;
            self.partial = Some(entry);
        }
        self.run(entry.id, is_last);
        Some(piece)
    }

    fn run(&mut self, id: u32, is_last: bool) {
        self.running = Some(Running {
            id,
            is_last,
            is_canceled: false,
        });
    }

    /// The hardware finished what [`start`](Self::start) returned. This is the
    /// transfer that ended with it.
    pub fn finish(&mut self) -> Option<Finished> {
        let running = self.running.take()?;
        (running.is_last || running.is_canceled).then_some(Finished {
            id: running.id,
            is_canceled: running.is_canceled,
        })
    }

    pub fn state(&self, id: u32) -> State {
        let is = |e: &Entry| e.id == id;
        if self.running.is_some_and(|r| r.id == id) || self.partial.as_ref().is_some_and(is) {
            State::Running
        } else if self.low.iter().chain(&self.high).any(is) {
            State::Waiting
        } else {
            State::Finished
        }
    }

    /// Takes a transfer out of the queue. One whose last piece is moving goes on.
    pub fn cancel(&mut self, id: u32) -> Canceled {
        for queue in [&mut self.high, &mut self.low] {
            if let Some(at) = queue.iter().position(|e| e.id == id) {
                queue.remove(at);
                return Canceled::Now;
            }
        }
        if self.partial.take_if(|e| e.id == id).is_none() {
            return Canceled::No;
        }
        match &mut self.running {
            Some(running) if running.id == id => {
                running.is_canceled = true;
                Canceled::Soon
            }
            _ => Canceled::Now,
        }
    }

    /// Names of all transfers that wait, or that moved in part, for one owner or
    /// for all.
    pub fn waiting(&self, owner: Option<u32>) -> Vec<u32> {
        self.high
            .iter()
            .chain(&self.partial)
            .chain(&self.low)
            .filter(|e| owner.is_none_or(|owner| e.owner == owner))
            .map(|e| e.id)
            .collect()
    }
}

/// Memory that is handed out from the bottom and given back in reverse order.
#[derive(Clone, Debug)]
pub struct Stack {
    end: u32,
    /// Start of each block, and of the free memory at the end.
    starts: Vec<u32>,
}

impl Stack {
    pub fn new(base: u32, len: u32) -> Self {
        Self {
            end: base + len,
            starts: Vec::from([base]),
        }
    }

    /// Start of the free memory.
    pub fn top(&self) -> u32 {
        self.starts[self.starts.len() - 1]
    }

    pub fn free_len(&self) -> u32 {
        self.end - self.top()
    }

    /// Number of blocks.
    pub fn len(&self) -> usize {
        self.starts.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Takes a block, rounded up to 32 bytes. Returns its address.
    pub fn push(&mut self, len: u32) -> Option<u32> {
        let start = self.top();
        let len = len.checked_next_multiple_of(32)?;
        if len > self.free_len() {
            return None;
        }
        self.starts.push(start + len);
        Some(start)
    }

    /// Gives the last block back. Returns its size.
    pub fn pop(&mut self) -> Option<u32> {
        if self.is_empty() {
            return None;
        }
        let end = self.starts.pop()?;
        Some(end - self.top())
    }
}

/// Size of the memory in the expansion slot and the value for the size register.
///
/// A marker is written to the start of the expansion. `reads_marker` tells
/// whether it also shows up at other addresses, which means that the memory
/// repeats there.
#[doc(alias = "__ARCheckSize")]
pub fn expansion_size(mut reads_marker: impl FnMut(u32) -> bool) -> Option<(u32, u16)> {
    if !reads_marker(0x100_0000) {
        return None;
    }
    Some(if reads_marker(0x120_0000) {
        (0x20_0000, 0x03)
    } else if reads_marker(0x200_0000) {
        (0x40_0000, 0x0b)
    } else if reads_marker(0x140_0000) {
        (0x100_0000, 0x1b)
    } else {
        (0x200_0000, 0x23)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transfer(aram: u32, len: u32) -> Transfer {
        Transfer {
            direction: Direction::ToAram,
            memory: 0x1000,
            aram,
            len,
        }
    }

    #[test]
    fn important_transfers_run_between_pieces() {
        let mut queue = Queue::new();
        queue.set_chunk_size(33);
        assert_eq!(queue.chunk_size(), 64);
        let low = queue.push(transfer(0, 160), Priority::Low, 1);
        assert_eq!(queue.state(low), State::Waiting);
        assert_eq!(queue.start(), Some(transfer(0, 64)));
        assert_eq!(queue.start(), None);
        let high = queue.push(transfer(0x4000, 160), Priority::High, 2);
        assert_eq!(queue.finish(), None);
        assert_eq!(queue.state(low), State::Running);
        assert_eq!(queue.start(), Some(transfer(0x4000, 160)));
        let done = |id| {
            Some(Finished {
                id,
                is_canceled: false,
            })
        };
        assert_eq!(queue.finish(), done(high));
        let mut piece = transfer(64, 64);
        piece.memory += 64;
        assert_eq!(queue.start(), Some(piece));
        assert_eq!(queue.finish(), None);
        assert_eq!(queue.start().unwrap().len, 32);
        assert_eq!(queue.cancel(low), Canceled::No);
        assert_eq!(queue.finish(), done(low));
        assert_eq!(queue.state(low), State::Finished);
        assert_eq!((queue.start(), queue.finish()), (None, None));
    }

    #[test]
    fn transfers_can_be_canceled() {
        let mut queue = Queue::new();
        let long = queue.push(transfer(0, 0x2000), Priority::Low, 1);
        let short = queue.push(transfer(0, 32), Priority::Low, 2);
        let high = queue.push(transfer(0, 32), Priority::High, 1);
        assert_eq!(queue.waiting(None), [high, long, short]);
        assert_eq!(queue.waiting(Some(1)), [high, long]);
        assert_eq!(queue.cancel(high), Canceled::Now);
        queue.start();
        assert_eq!(queue.cancel(long), Canceled::Soon);
        assert_eq!(
            queue.finish(),
            Some(Finished {
                id: long,
                is_canceled: true
            })
        );
        assert_eq!(queue.start(), Some(transfer(0, 32)));
        assert_eq!(queue.cancel(long), Canceled::No);
    }

    #[test]
    fn stack_gives_memory_back_in_reverse() {
        let mut stack = Stack::new(0x4000, 0x100);
        assert_eq!(stack.push(33), Some(0x4000));
        assert_eq!(stack.push(0xa0), Some(0x4040));
        assert_eq!(stack.free_len(), 0x20);
        assert_eq!(stack.push(0x40), None);
        assert_eq!(stack.push(u32::MAX), None);
        assert_eq!(stack.pop(), Some(0xa0));
        assert_eq!(stack.pop(), Some(0x40));
        assert_eq!(stack.pop(), None);
        assert_eq!(stack.top(), 0x4000);
    }

    #[test]
    fn expansion_repeats_after_its_size() {
        // Addresses beyond 16 MB wrap around at the size of the expansion.
        let probe = |size: u32| expansion_size(|address| (address - 0x100_0000) % size == 0);
        assert_eq!(probe(0x20_0000), Some((0x20_0000, 0x03)));
        assert_eq!(probe(0x100_0000), Some((0x40_0000, 0x0b)));
        assert_eq!(expansion_size(|_| false), None);
        assert_eq!(
            expansion_size(|a| a == 0x100_0000 || a == 0x140_0000),
            Some((0x100_0000, 0x1b))
        );
        assert_eq!(
            expansion_size(|a| a == 0x100_0000),
            Some((0x200_0000, 0x23))
        );
    }
}
