// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Scheduling decisions: which thread runs next, who waits for what, and which
//! priority a thread has while others wait for its mutex.
//!
//! Nothing here switches threads. Operations return the thread to switch to, and
//! the caller does it.

use alloc::vec::Vec;

/// Priority of a thread. Lower values run first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Priority(u8);

impl Priority {
    #[doc(alias = "KTHR_MAX_PRIO")]
    pub const MAX: Self = Self(0);
    #[doc(alias = "KTHR_MAIN_PRIO")]
    pub const MAIN: Self = Self(0x3f);
    #[doc(alias = "KTHR_MIN_PRIO")]
    pub const MIN: Self = Self(0x7f);
    /// Only for the thread that runs when no other can.
    const IDLE: Self = Self(0x80);

    /// Priority from 0 (first) to 127 (last). Higher bits are ignored.
    pub const fn new(value: u8) -> Self {
        Self(value & Self::MIN.0)
    }

    /// Priority from the older scale, where 127 is first and 0 is last.
    pub const fn from_lwp(value: u8) -> Self {
        Self(Self::MIN.0 - (value & Self::MIN.0))
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Handle of a thread. It stays unique when the slot is used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThreadId {
    slot: u16,
    generation: u16,
}

impl ThreadId {
    pub const fn slot(self) -> usize {
        self.slot as usize
    }

    /// Number that identifies the thread, for wait tokens and messages.
    pub const fn as_token(self) -> usize {
        (self.generation as usize) << 16 | self.slot as usize
    }

    /// The thread that [`as_token`](Self::as_token) returned `token` for.
    pub const fn from_token(token: usize) -> Self {
        Self {
            slot: token as u16,
            generation: (token >> 16) as u16,
        }
    }
}

#[doc(alias = "KThrState")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Finished,
    /// Runs, or could run if no other thread was more important.
    Running,
    Waiting,
    WaitingMutex,
}

/// Where a thread waits. Queues are named by the address of the object that owns
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    Queue(usize),
    /// Mutex and its owner.
    Mutex(usize, u16),
}

/// Which waiting threads to wake up.
#[doc(alias = "KThrUnblockMode")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Any,
    /// Threads that wait with this token. Their wait returns 1.
    Value(usize),
    /// Threads whose token shares bits with the mask. Their wait returns those
    /// bits.
    Mask(usize),
}

#[derive(Debug)]
struct Thread {
    generation: u16,
    live: bool,
    state: State,
    suspend: u16,
    priority: Priority,
    base: Priority,
    wait: Option<Wait>,
    token: usize,
    /// Position among waiting threads of the same priority.
    order: u32,
}

/// State of all threads.
///
/// `Scheduler::new` starts with two threads: the running main thread in slot 0,
/// and the idle thread in slot 1, which is always able to run.
#[derive(Debug)]
pub struct Scheduler {
    threads: Vec<Thread>,
    /// Live threads by priority, then by the time they were added.
    run_order: Vec<u16>,
    current: u16,
    /// Thread to switch to when the exception handler returns.
    pending: Option<u16>,
    next_order: u32,
}

const MAIN: u16 = 0;
const IDLE: u16 = 1;

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    pub fn new() -> Self {
        let mut this = Self {
            threads: Vec::new(),
            run_order: Vec::new(),
            current: MAIN,
            pending: None,
            next_order: 0,
        };
        for priority in [Priority::MAIN, Priority::IDLE] {
            let id = this.spawn(priority);
            let thread = &mut this.threads[id.slot()];
            (thread.state, thread.suspend) = (State::Running, 0);
        }
        this
    }

    pub fn current(&self) -> ThreadId {
        self.id(self.current)
    }

    pub fn idle(&self) -> ThreadId {
        self.id(IDLE)
    }

    fn id(&self, slot: u16) -> ThreadId {
        ThreadId {
            slot,
            generation: self.threads[usize::from(slot)].generation,
        }
    }

    /// Slot of a handle that still names a thread.
    fn slot(&self, id: ThreadId) -> Option<u16> {
        self.threads
            .get(id.slot())
            .filter(|t| t.live && t.generation == id.generation)
            .map(|_| id.slot)
    }

    fn get(&self, slot: u16) -> &Thread {
        &self.threads[usize::from(slot)]
    }

    fn get_mut(&mut self, slot: u16) -> &mut Thread {
        &mut self.threads[usize::from(slot)]
    }

    fn enqueue(&mut self, slot: u16) {
        let priority = self.get(slot).priority;
        let at = self
            .run_order
            .iter()
            .take_while(|s| self.get(**s).priority <= priority)
            .count();
        self.run_order.insert(at, slot);
    }

    fn dequeue(&mut self, slot: u16) {
        self.run_order.retain(|s| *s != slot);
    }

    fn is_runnable(&self, slot: u16) -> bool {
        self.get(slot).state == State::Running
    }

    fn first_runnable(&self) -> u16 {
        self.run_order
            .iter()
            .copied()
            .find(|s| self.is_runnable(*s))
            .unwrap_or(IDLE)
    }

    /// Adds a thread. It does not run before [`resume`](Self::resume).
    #[doc(alias = "KThreadPrepare")]
    pub fn spawn(&mut self, priority: Priority) -> ThreadId {
        let slot = self
            .threads
            .iter()
            .position(|t| !t.live)
            .unwrap_or_else(|| {
                self.threads.push(Thread {
                    generation: 0,
                    live: false,
                    state: State::Finished,
                    suspend: 0,
                    priority,
                    base: priority,
                    wait: None,
                    token: 0,
                    order: 0,
                });
                self.threads.len() - 1
            });
        let thread = &mut self.threads[slot];
        *thread = Thread {
            generation: thread.generation.wrapping_add(1),
            live: true,
            state: State::Waiting,
            suspend: 1,
            priority,
            base: priority,
            wait: None,
            token: 0,
            order: 0,
        };
        let slot = u16::try_from(slot).expect("too many threads");
        self.enqueue(slot);
        self.id(slot)
    }

    /// Frees the slot of a finished thread.
    pub fn release(&mut self, id: ThreadId) {
        if let Some(slot) = self.slot(id)
            && self.get(slot).state == State::Finished
        {
            self.get_mut(slot).live = false;
        }
    }

    /// Slot of the first thread from `slot` on.
    pub fn next_live(&self, slot: usize) -> Option<usize> {
        (slot..self.threads.len()).find(|slot| self.threads[*slot].live)
    }

    pub fn state(&self, id: ThreadId) -> Option<State> {
        self.slot(id).map(|s| self.get(s).state)
    }

    /// Current priority, which may be higher than the one that was set.
    pub fn priority(&self, id: ThreadId) -> Option<Priority> {
        self.slot(id).map(|s| self.get(s).priority)
    }

    #[doc(alias = "LWP_ThreadIsSuspended")]
    pub fn is_suspended(&self, id: ThreadId) -> bool {
        self.slot(id).is_some_and(|s| self.get(s).suspend != 0)
    }

    /// Requests a switch. In an exception it happens when the handler returns, so
    /// the most important request wins.
    fn switch_to(&mut self, slot: u16, in_exception: bool) -> Option<ThreadId> {
        if !in_exception {
            return (slot != self.current).then(|| self.id(slot));
        }
        if self
            .pending
            .is_none_or(|p| self.get(slot).priority < self.get(p).priority)
        {
            self.pending = Some(slot);
        }
        None
    }

    fn reschedule(&mut self, slot: Option<u16>, in_exception: bool) -> Option<ThreadId> {
        let slot = slot.filter(|s| self.get(*s).priority < self.get(self.current).priority)?;
        self.switch_to(slot, in_exception)
    }

    /// Takes the switch that was requested during an exception.
    pub fn take_pending(&mut self) -> Option<ThreadId> {
        let slot = self.pending.take()?;
        (slot != self.current).then(|| self.id(slot))
    }

    /// Records that a switch to `id` happens now.
    pub fn set_current(&mut self, id: ThreadId) {
        debug_assert!(
            self.slot(id).is_some_and(|s| self.is_runnable(s)),
            "switch to a thread that cannot run"
        );
        self.current = id.slot;
    }

    /// Undoes one [`suspend`](Self::suspend).
    #[doc(alias = "KThreadResume")]
    pub fn resume(&mut self, id: ThreadId, in_exception: bool) -> Option<ThreadId> {
        let slot = self.slot(id)?;
        let thread = self.get_mut(slot);
        if thread.suspend == 0 {
            return None;
        }
        thread.suspend -= 1;
        if thread.suspend != 0 || thread.wait.is_some() || thread.state == State::Finished {
            return None;
        }
        thread.state = State::Running;

        if slot == self.current {
            // Suspended and resumed by the same exception handler.
            if self
                .pending
                .is_some_and(|p| self.get(slot).priority < self.get(p).priority)
            {
                self.pending = None;
            }
            return None;
        }
        self.reschedule(Some(slot), in_exception)
    }

    /// Keeps a thread from running until it is resumed as many times.
    #[doc(alias = "KThreadSuspend")]
    pub fn suspend(&mut self, id: ThreadId, in_exception: bool) -> Option<ThreadId> {
        let slot = self.slot(id)?;
        let thread = self.get_mut(slot);
        thread.suspend += 1;
        if thread.suspend != 1 || thread.state != State::Running {
            return None;
        }
        thread.state = State::Waiting;
        thread.wait = None;

        if slot == self.current {
            let next = self.first_runnable();
            return self.switch_to(next, in_exception);
        }
        if self.pending == Some(slot) {
            let next = self.first_runnable();
            self.pending = (next != self.current).then_some(next);
        }
        None
    }

    /// Changes the priority that a thread has on its own.
    #[doc(alias = "KThreadSetPrio")]
    pub fn set_priority(
        &mut self,
        id: ThreadId,
        priority: Priority,
        in_exception: bool,
    ) -> Option<ThreadId> {
        let slot = self.slot(id).filter(|s| *s != IDLE)?;
        let before = self.get(self.current).priority;
        self.get_mut(slot).base = priority;
        self.update_priority(slot);

        let next = if slot == self.current {
            (self.get(slot).priority > before).then(|| self.first_runnable())
        } else {
            self.is_runnable(slot).then_some(slot)
        };
        self.reschedule(next, in_exception)
    }

    /// Lets the next thread of the same priority run.
    #[doc(alias = "KThreadYield")]
    pub fn yield_now(&mut self, in_exception: bool) -> Option<ThreadId> {
        let priority = self.get(self.current).priority;
        let after = self
            .run_order
            .iter()
            .skip_while(|s| **s != self.current)
            .skip(1);
        let next = after
            .copied()
            .find(|s| self.is_runnable(*s))
            .filter(|s| self.get(*s).priority <= priority)
            .unwrap_or_else(|| self.first_runnable());
        if next == self.current {
            None
        } else {
            self.switch_to(next, in_exception)
        }
    }

    fn start_wait(&mut self, wait: Wait, state: State, token: usize) {
        let order = self.next_order;
        self.next_order = self.next_order.wrapping_add(1);
        let thread = self.get_mut(self.current);
        (thread.state, thread.wait, thread.token, thread.order) = (state, Some(wait), token, order);
    }

    /// Makes the running thread wait in a queue, and returns the thread to run
    /// instead. Read the result of the wait with [`wait_result`](Self::wait_result).
    #[doc(alias = "KThrQueueBlock")]
    pub fn block(&mut self, queue: usize, token: usize) -> ThreadId {
        self.start_wait(Wait::Queue(queue), State::Waiting, token);
        self.id(self.first_runnable())
    }

    /// What the last wait of the running thread ended with. Zero means that it was
    /// canceled.
    pub fn wait_result(&self) -> usize {
        self.get(self.current).token
    }

    /// First waiting thread that fits, by priority and then by arrival.
    fn first_waiter(&self, wants: impl Fn(&Thread) -> bool) -> Option<u16> {
        let waiting = self
            .run_order
            .iter()
            .copied()
            .filter(|s| wants(self.get(*s)));
        waiting.min_by_key(|s| {
            let thread = self.get(*s);
            (thread.priority, thread.order.wrapping_sub(self.next_order))
        })
    }

    /// Wakes up to `limit` threads of a queue.
    #[doc(alias = "KThrQueueUnblockOneByValue")]
    #[doc(alias = "KThrQueueUnblockOneByMask")]
    #[doc(alias = "KThrQueueUnblockAllByValue")]
    #[doc(alias = "KThrQueueUnblockAllByMask")]
    pub fn unblock(
        &mut self,
        queue: usize,
        which: Match,
        limit: usize,
        in_exception: bool,
    ) -> Option<ThreadId> {
        let mut first = None;
        for _ in 0..limit {
            let found = self.first_waiter(|t| {
                t.wait == Some(Wait::Queue(queue))
                    && match which {
                        Match::Any => true,
                        Match::Value(value) => t.token == value,
                        Match::Mask(mask) => t.token & mask != 0,
                    }
            });
            let Some(slot) = found else { break };
            let thread = self.get_mut(slot);
            thread.wait = None;
            thread.token = if let Match::Mask(mask) = which {
                thread.token & mask
            } else {
                1
            };
            if thread.suspend == 0 {
                thread.state = State::Running;
                first = first.or(Some(slot));
            }
        }
        self.reschedule(first, in_exception)
    }

    /// Ends the wait of one thread, whose result becomes zero.
    #[doc(alias = "KThrQueueCancel")]
    pub fn cancel(&mut self, queue: usize, id: ThreadId, in_exception: bool) -> Option<ThreadId> {
        let slot = self.slot(id)?;
        let thread = self.get_mut(slot);
        if thread.wait != Some(Wait::Queue(queue)) {
            return None;
        }
        (thread.wait, thread.token) = (None, 0);
        if thread.suspend != 0 {
            return None;
        }
        thread.state = State::Running;
        self.reschedule(Some(slot), in_exception)
    }

    /// Ends the running thread and returns the one to run next.
    #[doc(alias = "KThreadExit")]
    pub fn exit(&mut self) -> ThreadId {
        self.dequeue(self.current);
        self.get_mut(self.current).state = State::Finished;
        self.id(self.first_runnable())
    }

    /// Recomputes the priority of a thread from the threads that wait for it, and
    /// passes a change on along the chain of mutex owners.
    fn update_priority(&mut self, mut slot: u16) {
        loop {
            let waiters = self
                .threads
                .iter()
                .filter(|t| matches!(t.wait, Some(Wait::Mutex(_, owner)) if owner == slot));
            let inherited = waiters.map(|t| t.priority).min();
            let base = self.get(slot).base;
            let priority = inherited.map_or(base, |p| p.min(base));
            if self.get(slot).priority == priority {
                return;
            }
            self.dequeue(slot);
            self.get_mut(slot).priority = priority;
            self.enqueue(slot);
            match self.get(slot).wait {
                Some(Wait::Mutex(_, owner)) => slot = owner,
                _ => return,
            }
        }
    }

    /// Makes the running thread wait for a mutex that `owner` holds, and returns
    /// the thread to run instead.
    #[doc(alias = "KMutexLock")]
    pub fn wait_for_mutex(&mut self, mutex: usize, owner: ThreadId) -> ThreadId {
        self.start_wait(Wait::Mutex(mutex, owner.slot), State::WaitingMutex, mutex);
        if self.get(self.current).priority < self.get(owner.slot).priority {
            self.update_priority(owner.slot);
            if self.is_runnable(owner.slot) {
                return owner;
            }
        }
        self.id(self.first_runnable())
    }

    /// Passes a mutex of the running thread to the first thread that waits for it.
    /// Returns the new owner.
    pub fn hand_over_mutex(&mut self, mutex: usize) -> Option<ThreadId> {
        let old = self.current;
        let waits = |t: &Thread| t.wait == Some(Wait::Mutex(mutex, old));
        let new = self.first_waiter(waits)?;
        let thread = self.get_mut(new);
        thread.wait = None;
        thread.state = if thread.suspend == 0 {
            State::Running
        } else {
            State::Waiting
        };
        for thread in &mut self.threads {
            if thread.wait == Some(Wait::Mutex(mutex, old)) {
                thread.wait = Some(Wait::Mutex(mutex, new));
            }
        }
        self.update_priority(old);
        self.update_priority(new);
        Some(self.id(new))
    }

    /// Same as [`hand_over_mutex`](Self::hand_over_mutex), and also returns the
    /// thread to switch to when the running one lost its raised priority.
    #[doc(alias = "KMutexUnlock")]
    pub fn unlock_mutex(
        &mut self,
        mutex: usize,
        in_exception: bool,
    ) -> (Option<ThreadId>, Option<ThreadId>) {
        let before = self.get(self.current).priority;
        let owner = self.hand_over_mutex(mutex);
        let lowered = self.get(self.current).priority > before;
        let next = lowered.then(|| self.first_runnable());
        (owner, self.reschedule(next, in_exception))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const Q: usize = 0x1000;

    /// Runs the switch that an operation asked for.
    fn run(s: &mut Scheduler, next: Option<ThreadId>) {
        if let Some(next) = next {
            s.set_current(next);
        }
    }

    fn start(s: &mut Scheduler, priority: u8) -> ThreadId {
        let id = s.spawn(Priority::new(priority));
        let next = s.resume(id, false);
        run(s, next);
        id
    }

    fn block(s: &mut Scheduler, queue: usize, token: usize) {
        let next = s.block(queue, token);
        s.set_current(next);
    }

    #[test]
    fn more_important_threads_preempt() {
        let mut s = Scheduler::new();
        let main = s.current();
        let low = start(&mut s, 0x50);
        assert_eq!(s.current(), main);
        let high = start(&mut s, 0x10);
        assert_eq!(s.current(), high);
        let next = s.exit();
        s.set_current(next);
        assert_eq!(s.current(), main);
        assert_eq!(s.state(high), Some(State::Finished));
        block(&mut s, Q, 1);
        assert_eq!(s.current(), low);
        block(&mut s, Q, 1);
        assert_eq!(s.current(), s.idle());
    }

    #[test]
    fn yield_rotates_among_equals() {
        let mut s = Scheduler::new();
        let main = s.current();
        let a = start(&mut s, 0x3f);
        let b = start(&mut s, 0x3f);
        start(&mut s, 0x40);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let next = s.yield_now(false);
            run(&mut s, next);
            seen.push(s.current());
        }
        assert_eq!(seen, [a, b, main, a]);
    }

    #[test]
    fn queues_wake_by_priority_then_arrival() {
        let mut s = Scheduler::new();
        let main = s.current();
        let mut ids = Vec::new();
        for priority in [0x20, 0x10, 0x20] {
            ids.push(start(&mut s, priority));
            block(&mut s, Q, 7);
        }
        assert_eq!(s.current(), main);
        let mut woken = Vec::new();
        while let Some(next) = s.unblock(Q, Match::Value(7), 1, false) {
            s.set_current(next);
            woken.push(next);
            assert_eq!(s.wait_result(), 1);
            let next = s.exit();
            s.set_current(next);
        }
        assert_eq!(woken, [ids[1], ids[0], ids[2]]);
    }

    #[test]
    fn masks_return_the_matching_bits() {
        let mut s = Scheduler::new();
        let a = start(&mut s, 0x10);
        block(&mut s, Q, 0b0110);
        assert_eq!(s.unblock(Q, Match::Mask(0b1000), usize::MAX, false), None);
        assert_eq!(s.unblock(Q + 1, Match::Any, usize::MAX, false), None);
        let next = s.unblock(Q, Match::Mask(0b1100), usize::MAX, false);
        assert_eq!(next, Some(a));
        run(&mut s, next);
        assert_eq!(s.wait_result(), 0b0100);
    }

    #[test]
    fn exceptions_defer_to_the_most_important_request() {
        let mut s = Scheduler::new();
        let main = s.current();
        let a = start(&mut s, 0x20);
        block(&mut s, Q, 1);
        let b = start(&mut s, 0x10);
        block(&mut s, Q, 2);
        assert_eq!(s.unblock(Q, Match::Value(1), 1, true), None);
        assert_eq!(s.unblock(Q, Match::Value(2), 1, true), None);
        assert_eq!(s.current(), main);
        // A thread that is suspended before the switch does not run.
        assert_eq!(s.suspend(b, true), None);
        assert_eq!(s.take_pending(), Some(a));
        assert_eq!(s.take_pending(), None);
    }

    #[test]
    fn handler_can_suspend_and_resume_the_interrupted_thread() {
        let mut s = Scheduler::new();
        let main = s.current();
        s.suspend(main, true);
        s.resume(main, true);
        assert_eq!(s.take_pending(), None);
        s.suspend(main, true);
        assert_eq!(s.take_pending(), Some(s.idle()));
    }

    #[test]
    fn suspended_waiters_run_after_resume() {
        let mut s = Scheduler::new();
        let a = start(&mut s, 0x10);
        block(&mut s, Q, 1);
        s.suspend(a, false);
        s.suspend(a, false);
        assert!(s.is_suspended(a));
        assert_eq!(s.unblock(Q, Match::Any, 1, false), None);
        assert_eq!(s.resume(a, false), None);
        assert_eq!(s.resume(a, false), Some(a));
        assert_eq!(s.resume(a, false), None);
    }

    #[test]
    fn cancel_reports_zero() {
        let mut s = Scheduler::new();
        let a = start(&mut s, 0x10);
        block(&mut s, Q, 5);
        assert_eq!(s.cancel(Q + 8, a, false), None);
        let next = s.cancel(Q, a, false);
        run(&mut s, next);
        assert_eq!((s.current(), s.wait_result()), (a, 0));
    }

    #[test]
    fn mutex_owner_inherits_priority_through_a_chain() {
        let mut s = Scheduler::new();
        let main = s.current();
        let (m1, m2) = (0x10, 0x20);
        // `mid` holds m2 and waits for m1, which main holds.
        let mid = start(&mut s, 0x30);
        let next = s.wait_for_mutex(m1, main);
        assert_eq!(next, main);
        s.set_current(next);
        assert_eq!(s.priority(main), Some(Priority::new(0x30)));

        let high = start(&mut s, 0x05);
        let next = s.wait_for_mutex(m2, mid);
        s.set_current(next);
        assert_eq!(s.current(), main);
        assert_eq!(s.priority(mid), Some(Priority::new(0x05)));
        assert_eq!(s.priority(main), Some(Priority::new(0x05)));

        let (owner, next) = s.unlock_mutex(m1, false);
        assert_eq!((owner, next), (Some(mid), Some(mid)));
        assert_eq!(s.priority(main), Some(Priority::MAIN));
        run(&mut s, next);
        let (owner, next) = s.unlock_mutex(m2, false);
        assert_eq!((owner, next), (Some(high), Some(high)));
        assert_eq!(s.priority(mid), Some(Priority::new(0x30)));
    }

    #[test]
    fn remaining_waiters_follow_the_mutex() {
        let mut s = Scheduler::new();
        let main = s.current();
        let a = start(&mut s, 0x10);
        let next = s.wait_for_mutex(1, main);
        s.set_current(next);
        let b = start(&mut s, 0x08);
        let next = s.wait_for_mutex(1, main);
        s.set_current(next);
        let (owner, next) = s.unlock_mutex(1, false);
        assert_eq!((owner, next), (Some(b), Some(b)));
        run(&mut s, next);
        let (owner, next) = s.unlock_mutex(1, false);
        assert_eq!((owner, next), (Some(a), None));
    }

    #[test]
    fn stale_handles_do_nothing() {
        let mut s = Scheduler::new();
        let a = start(&mut s, 0x10);
        let next = s.exit();
        s.set_current(next);
        s.release(a);
        let b = s.spawn(Priority::MAIN);
        assert_eq!(a.slot(), b.slot());
        assert_ne!(a, b);
        assert_eq!(s.state(a), None);
        assert_eq!(s.resume(a, false), None);
        assert!(s.is_suspended(b));
    }

    #[test]
    fn lowering_the_running_thread_switches() {
        let mut s = Scheduler::new();
        let main = s.current();
        let a = start(&mut s, 0x40);
        assert_eq!(s.set_priority(main, Priority::new(0x50), false), Some(a));
        assert_eq!(Priority::from_lwp(127), Priority::MAX);
        assert_eq!(Priority::from_lwp(64), Priority::MAIN);
    }
}
