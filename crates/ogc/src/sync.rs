// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Ways for threads to wait for each other and for interrupt handlers.
//!
//! Handlers may wake threads and use the `try_` functions, but must not wait.

use alloc::collections::VecDeque;
use core::cell::{Cell, UnsafeCell};
use core::fmt;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use core::time::Duration;

use ogc_core::sched::{Match, ThreadId};
use ogc_hw::interrupt::{self, Guard, IrqCell};

use crate::kernel::{self, Queue};
use crate::time::CLOCK;

fn address<T>(object: &T) -> Queue {
    core::ptr::from_ref(object).addr()
}

/// Threads that wait for something to happen.
#[doc(alias = "KThrQueue")]
#[doc(alias = "lwpq_t")]
#[doc(alias = "LWP_InitQueue")]
#[doc(alias = "LWP_CloseQueue")]
#[derive(Debug, Default)]
pub struct WaitQueue {
    // Gives each queue an address of its own.
    _unique: u8,
}

impl WaitQueue {
    /// An empty queue.
    pub const fn new() -> WaitQueue {
        WaitQueue { _unique: 0 }
    }

    /// Sleeps until another thread or a handler wakes the queue.
    ///
    /// A wake-up between checking a condition and this call is lost, unless
    /// interrupts are off during both. [`wait_until`](Self::wait_until) does that.
    #[doc(alias = "LWP_ThreadSleep")]
    #[track_caller]
    pub fn wait(&self) {
        kernel::block(address(self), 0, &interrupt::disable());
    }

    /// Same as [`wait`](Self::wait) for a limited time. Returns `false` when the
    /// time ran out.
    #[track_caller]
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let ticks = CLOCK.duration_to_ticks(timeout);
        kernel::block_timeout(address(self), 0, ticks, &interrupt::disable()) != 0
    }

    /// Sleeps until the condition holds. It is checked with interrupts off, once
    /// at the start and after each wake-up.
    #[track_caller]
    pub fn wait_until(&self, mut condition: impl FnMut() -> bool) {
        let guard = interrupt::disable();
        while !condition() {
            kernel::block(address(self), 0, &guard);
        }
    }

    /// Sleeps until the condition yields a value.
    #[track_caller]
    pub fn wait_for<T>(&self, mut condition: impl FnMut() -> Option<T>) -> T {
        let guard = interrupt::disable();
        loop {
            if let Some(value) = condition() {
                return value;
            }
            kernel::block(address(self), 0, &guard);
        }
    }

    /// Wakes the most important waiting thread.
    #[doc(alias = "LWP_ThreadSignal")]
    pub fn signal(&self) {
        kernel::wake(address(self), Match::Any, 1);
    }

    /// Wakes all waiting threads.
    #[doc(alias = "LWP_ThreadBroadcast")]
    pub fn broadcast(&self) {
        kernel::wake_all(address(self));
    }
}

/// Lock without data. It knows its owner, whose priority rises while a more
/// important thread waits.
#[doc(alias = "KMutex")]
#[derive(Debug)]
struct RawMutex {
    /// Token of the owner, or zero.
    owner: AtomicUsize,
}

impl RawMutex {
    const fn new() -> RawMutex {
        RawMutex {
            owner: AtomicUsize::new(0),
        }
    }

    fn me() -> usize {
        kernel::inspect(|s| s.current()).as_token()
    }

    #[doc(alias = "KMutexIsLockedByCurrentThread")]
    fn is_mine(&self) -> bool {
        self.owner.load(Relaxed) == Self::me()
    }

    #[doc(alias = "KMutexTryLock")]
    fn try_lock(&self) -> bool {
        self.owner
            .compare_exchange(0, Self::me(), Relaxed, Relaxed)
            .is_ok()
    }

    #[track_caller]
    fn lock(&self) {
        if self.try_lock() {
            return;
        }
        kernel::assert_can_block();
        let _guard = interrupt::disable();
        let owner = self.owner.load(Relaxed);
        if owner == 0 {
            self.owner.store(Self::me(), Relaxed);
            return;
        }
        assert!(owner != Self::me(), "the thread already holds this mutex");
        // The owner hands the mutex over before this thread runs again.
        kernel::schedule(|s, _| Some(s.wait_for_mutex(address(self), ThreadId::from_token(owner))));
    }

    fn unlock(&self) {
        kernel::schedule(|s, in_exception| {
            let (owner, next) = s.unlock_mutex(address(self), in_exception);
            self.owner
                .store(owner.map_or(0, ThreadId::as_token), Relaxed);
            next
        });
    }

    /// Unlocks without a switch, for a thread that goes to sleep next.
    fn hand_over(&self, _interrupts_off: &Guard) {
        kernel::schedule(|s, _| {
            let owner = s.hand_over_mutex(address(self));
            self.owner
                .store(owner.map_or(0, ThreadId::as_token), Relaxed);
            None
        });
    }
}

/// Data that one thread at a time can use.
///
/// Interrupt handlers can only use [`try_lock`](Self::try_lock). An
/// [`IrqCell`](ogc_hw::interrupt::IrqCell) always works there.
#[doc(alias = "mutex_t")]
#[doc(alias = "LWP_MutexInit")]
#[doc(alias = "LWP_MutexDestroy")]
pub struct Mutex<T: ?Sized> {
    raw: RawMutex,
    value: UnsafeCell<T>,
}

// SAFETY: the lock gives one thread at a time access to the value.
#[allow(unsafe_code)]
unsafe impl<T: ?Sized + Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    /// A free mutex around a value.
    pub const fn new(value: T) -> Mutex<T> {
        Mutex {
            raw: RawMutex::new(),
            value: UnsafeCell::new(value),
        }
    }

    /// Returns the value.
    pub fn into_inner(self) -> T {
        self.value.into_inner()
    }
}

impl<T: ?Sized> Mutex<T> {
    /// Waits until the mutex is free and locks it.
    ///
    /// # Panics
    ///
    /// Panics when the thread already holds the mutex, and in interrupt handlers.
    #[doc(alias = "LWP_MutexLock")]
    #[doc(alias = "KMutexLock")]
    #[track_caller]
    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.raw.lock();
        MutexGuard {
            mutex: self,
            not_send: core::marker::PhantomData,
        }
    }

    /// Locks the mutex if it is free.
    #[doc(alias = "LWP_MutexTryLock")]
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        self.raw.try_lock().then(|| MutexGuard {
            mutex: self,
            not_send: core::marker::PhantomData,
        })
    }

    /// Access without locking, which the exclusive reference makes safe.
    pub fn get_mut(&mut self) -> &mut T {
        self.value.get_mut()
    }
}

impl<T: ?Sized> fmt::Debug for Mutex<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mutex")
            .field("raw", &self.raw)
            .finish_non_exhaustive()
    }
}

/// Access to the value of a [`Mutex`], which is unlocked when this is dropped.
#[doc(alias = "LWP_MutexUnlock")]
#[doc(alias = "KMutexUnlock")]
#[must_use = "the mutex is unlocked when the guard is dropped"]
pub struct MutexGuard<'a, T: ?Sized> {
    mutex: &'a Mutex<T>,
    // The owner has to unlock the mutex.
    not_send: core::marker::PhantomData<*mut ()>,
}

impl<T: ?Sized> Deref for MutexGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this thread holds the lock.
        #[allow(unsafe_code)]
        unsafe {
            &*self.mutex.value.get()
        }
    }
}

impl<T: ?Sized> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this thread holds the lock.
        #[allow(unsafe_code)]
        unsafe {
            &mut *self.mutex.value.get()
        }
    }
}

impl<T: ?Sized> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        self.mutex.raw.unlock();
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for MutexGuard<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// Mutex that its owner can lock again. It only gives shared access.
#[doc(alias = "KRMutex")]
#[derive(Debug)]
pub struct ReentrantMutex<T> {
    raw: RawMutex,
    count: Cell<usize>,
    value: T,
}

// SAFETY: the lock gives one thread at a time access to the value and the count.
#[allow(unsafe_code)]
unsafe impl<T: Send> Sync for ReentrantMutex<T> {}

impl<T> ReentrantMutex<T> {
    /// A free mutex around a value.
    pub const fn new(value: T) -> ReentrantMutex<T> {
        ReentrantMutex {
            raw: RawMutex::new(),
            count: Cell::new(0),
            value,
        }
    }

    /// Waits until the mutex is free or already belongs to this thread.
    #[doc(alias = "KRMutexLock")]
    #[track_caller]
    pub fn lock(&self) -> ReentrantMutexGuard<'_, T> {
        kernel::assert_can_block();
        if !self.raw.is_mine() {
            self.raw.lock();
        }
        self.guard()
    }

    /// Locks the mutex if it is free or already belongs to this thread. Never
    /// succeeds in interrupt handlers, which are not a thread.
    #[doc(alias = "KRMutexTryLock")]
    pub fn try_lock(&self) -> Option<ReentrantMutexGuard<'_, T>> {
        let locked = !interrupt::in_exception() && (self.raw.is_mine() || self.raw.try_lock());
        locked.then(|| self.guard())
    }

    fn guard(&self) -> ReentrantMutexGuard<'_, T> {
        self.count.set(self.count.get() + 1);
        ReentrantMutexGuard {
            mutex: self,
            not_send: core::marker::PhantomData,
        }
    }
}

/// Access to the value of a [`ReentrantMutex`].
#[doc(alias = "KRMutexUnlock")]
#[must_use = "the mutex is unlocked when the last guard is dropped"]
#[derive(Debug)]
pub struct ReentrantMutexGuard<'a, T> {
    mutex: &'a ReentrantMutex<T>,
    not_send: core::marker::PhantomData<*mut ()>,
}

impl<T> Deref for ReentrantMutexGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.mutex.value
    }
}

impl<T> Drop for ReentrantMutexGuard<'_, T> {
    fn drop(&mut self) {
        let count = self.mutex.count.get() - 1;
        self.mutex.count.set(count);
        if count == 0 {
            self.mutex.raw.unlock();
        }
    }
}

/// Lets threads wait for a change of the data in a [`Mutex`].
#[doc(alias = "KCondVar")]
#[doc(alias = "cond_t")]
#[doc(alias = "LWP_CondInit")]
#[doc(alias = "LWP_CondDestroy")]
#[derive(Debug, Default)]
pub struct Condvar {
    waiting: WaitQueue,
}

impl Condvar {
    /// A condition that nobody waits for.
    pub const fn new() -> Condvar {
        Condvar {
            waiting: WaitQueue::new(),
        }
    }

    /// Unlocks the mutex, sleeps until another thread notifies, and locks again.
    #[doc(alias = "LWP_CondWait")]
    #[doc(alias = "KCondVarWait")]
    #[track_caller]
    pub fn wait<'a, T: ?Sized>(&self, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
        let off = interrupt::disable();
        guard.mutex.raw.hand_over(&off);
        kernel::block(address(&self.waiting), 0, &off);
        guard.mutex.raw.lock();
        guard
    }

    /// Same as [`wait`](Self::wait) for a limited time. The second value is
    /// `false` when the time ran out.
    #[doc(alias = "LWP_CondTimedWait")]
    #[doc(alias = "KCondVarWaitTimeoutTicks")]
    #[doc(alias = "KCondVarWaitNs")]
    #[doc(alias = "KCondVarWaitUs")]
    #[doc(alias = "KCondVarWaitMs")]
    #[track_caller]
    pub fn wait_timeout<'a, T: ?Sized>(
        &self,
        guard: MutexGuard<'a, T>,
        timeout: Duration,
    ) -> (MutexGuard<'a, T>, bool) {
        let ticks = CLOCK.duration_to_ticks(timeout);
        if ticks == 0 {
            return (guard, false);
        }
        let off = interrupt::disable();
        guard.mutex.raw.hand_over(&off);
        let notified = kernel::block_timeout(address(&self.waiting), 0, ticks, &off) != 0;
        guard.mutex.raw.lock();
        (guard, notified)
    }

    /// Wakes one waiting thread.
    #[doc(alias = "LWP_CondSignal")]
    #[doc(alias = "KCondVarSignal")]
    pub fn notify_one(&self) {
        self.waiting.signal();
    }

    /// Wakes all waiting threads.
    #[doc(alias = "LWP_CondBroadcast")]
    #[doc(alias = "KCondVarBroadcast")]
    pub fn notify_all(&self) {
        self.waiting.broadcast();
    }
}

/// Counter that threads can wait for.
#[doc(alias = "sem_t")]
#[doc(alias = "LWP_SemInit")]
#[doc(alias = "LWP_SemDestroy")]
pub struct Semaphore {
    count: IrqCell<u32>,
    max: u32,
    waiting: WaitQueue,
}

impl Semaphore {
    /// A semaphore with a start value and an upper limit.
    pub const fn new(count: u32, max: u32) -> Semaphore {
        Semaphore {
            count: IrqCell::new(count),
            max,
            waiting: WaitQueue::new(),
        }
    }

    /// Takes one, and waits for it if there is none.
    #[doc(alias = "LWP_SemWait")]
    #[track_caller]
    pub fn wait(&self) {
        self.waiting.wait_until(|| self.try_wait());
    }

    /// Takes one if there is one.
    pub fn try_wait(&self) -> bool {
        self.count.with(|c| match c.checked_sub(1) {
            Some(rest) => {
                *c = rest;
                true
            }
            None => false,
        })
    }

    /// Adds one. Returns `false` when the limit is reached.
    #[doc(alias = "LWP_SemPost")]
    pub fn post(&self) -> bool {
        let added = self.count.with(|c| {
            let room = *c < self.max;
            *c += u32::from(room);
            room
        });
        if added {
            self.waiting.signal();
        }
        added
    }

    /// Current count.
    #[doc(alias = "LWP_SemGetValue")]
    pub fn value(&self) -> u32 {
        self.count.with(|c| *c)
    }
}

impl fmt::Debug for Semaphore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Semaphore({} of {})", self.value(), self.max)
    }
}

/// Queue with a fixed capacity that passes values between threads. Handlers can
/// use the `try_` functions.
#[doc(alias = "KMailbox")]
#[doc(alias = "KMailboxPrepare")]
#[doc(alias = "mqbox_t")]
#[doc(alias = "MQ_Init")]
#[doc(alias = "MQ_Close")]
pub struct MessageQueue<T> {
    messages: IrqCell<VecDeque<T>>,
    capacity: usize,
    receivers: WaitQueue,
    senders: WaitQueue,
}

impl<T> MessageQueue<T> {
    /// An empty queue that holds up to `capacity` messages.
    pub const fn new(capacity: usize) -> MessageQueue<T> {
        MessageQueue {
            messages: IrqCell::new(VecDeque::new()),
            capacity,
            receivers: WaitQueue::new(),
            senders: WaitQueue::new(),
        }
    }

    /// Adds a message if there is room, or gives it back.
    #[doc(alias = "KMailboxTrySend")]
    #[doc(alias = "MQ_Send")]
    pub fn try_send(&self, message: T) -> Result<(), T> {
        self.messages.with(|m| {
            if m.len() >= self.capacity {
                return Err(message);
            }
            m.push_back(message);
            Ok(())
        })?;
        self.receivers.signal();
        Ok(())
    }

    /// Adds a message, and waits for room if the queue is full.
    #[track_caller]
    pub fn send(&self, message: T) {
        let mut message = Some(message);
        self.senders.wait_until(|| {
            if let Some(m) = message.take() {
                message = self.try_send(m).err();
            }
            message.is_none()
        });
    }

    /// Takes the oldest message, if there is one.
    #[doc(alias = "KMailboxTryRecv")]
    pub fn try_receive(&self) -> Option<T> {
        let message = self.messages.with(VecDeque::pop_front)?;
        self.senders.signal();
        Some(message)
    }

    /// Takes the oldest message, and waits for one if the queue is empty.
    #[doc(alias = "MQ_Receive")]
    #[doc(alias = "KMailboxRecv")]
    #[track_caller]
    pub fn receive(&self) -> T {
        self.receivers.wait_for(|| self.try_receive())
    }

    /// Number of waiting messages.
    pub fn len(&self) -> usize {
        self.messages.with(|m| m.len())
    }

    /// Whether no message waits.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<T> fmt::Debug for MessageQueue<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MessageQueue({} of {})", self.len(), self.capacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semaphore_counts_up_to_its_limit() {
        let s = Semaphore::new(1, 2);
        assert!(s.try_wait() && !s.try_wait());
        assert!(s.post() && s.post() && !s.post());
        s.wait();
        assert_eq!(s.value(), 1);
    }

    #[test]
    fn message_queue_keeps_order_and_capacity() {
        let q = MessageQueue::new(2);
        q.send(1);
        assert_eq!(q.try_send(2), Ok(()));
        assert_eq!(q.try_send(3), Err(3));
        assert_eq!(q.receive(), 1);
        assert_eq!((q.try_receive(), q.try_receive()), (Some(2), None));
        assert!(q.is_empty());
    }

    #[test]
    fn mutexes_lock_and_unlock() {
        let m = Mutex::new(1);
        {
            let mut guard = m.lock();
            *guard += 1;
            assert!(m.try_lock().is_none());
        }
        assert_eq!(*m.try_lock().unwrap(), 2);
        assert_eq!(m.into_inner(), 2);

        let r = ReentrantMutex::new(5);
        let first = r.lock();
        let second = r.try_lock().unwrap();
        assert_eq!(*first + *second, 10);
        drop(first);
        assert!(r.raw.is_mine());
        drop(second);
        assert!(!r.raw.is_mine());
    }
}
