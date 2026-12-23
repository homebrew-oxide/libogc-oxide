// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Threads.
//!
//! The thread with the best [`Priority`] that can run always runs. Threads of
//! the same priority take turns, see [`set_timeslice`].

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;

use ogc_core::sched::{State, ThreadId};
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::{self, IrqCell};

pub use ogc_core::sched::Priority;

use crate::kernel::{self, queue};
use crate::time::CLOCK;

/// Stack size of threads that do not ask for another one.
pub const DEFAULT_STACK_SIZE: usize = 0x8000;

const DEFAULT_TIMESLICE: Duration = Duration::from_millis(10);

/// Names a thread. Operations on a thread that has ended do nothing.
#[doc(alias = "KThread")]
#[doc(alias = "lwp_t")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Thread(ThreadId);

/// The running thread. In an interrupt handler this is the interrupted one.
#[doc(alias = "KThreadGetSelf")]
#[doc(alias = "LWP_GetSelf")]
pub fn current() -> Thread {
    Thread(kernel::inspect(|s| s.current()))
}

impl Thread {
    /// Scheduler handle, which [`set_switch_hook`] reports.
    pub fn id(self) -> ThreadId {
        self.0
    }

    /// Whether the thread has returned.
    pub fn is_finished(self) -> bool {
        kernel::inspect(|s| matches!(s.state(self.0), None | Some(State::Finished)))
    }

    /// Keeps the thread from running until [`resume`](Self::resume) was called
    /// as often.
    #[doc(alias = "LWP_SuspendThread")]
    pub fn suspend(self) {
        kernel::schedule(|s, in_exception| s.suspend(self.0, in_exception));
    }

    /// Undoes one [`suspend`](Self::suspend).
    #[doc(alias = "LWP_ResumeThread")]
    pub fn resume(self) {
        kernel::schedule(|s, in_exception| s.resume(self.0, in_exception));
    }

    /// Whether the thread is suspended.
    pub fn is_suspended(self) -> bool {
        kernel::inspect(|s| s.is_suspended(self.0))
    }

    /// Current priority, which is better than the one that was set while a more
    /// important thread waits for a mutex of this one.
    pub fn priority(self) -> Option<Priority> {
        kernel::inspect(|s| s.priority(self.0))
    }

    /// Changes the priority.
    #[doc(alias = "LWP_SetThreadPriority")]
    pub fn set_priority(self, priority: Priority) {
        kernel::schedule(|s, in_exception| s.set_priority(self.0, priority, in_exception));
    }
}

/// Settings for a new thread.
#[derive(Clone, Debug)]
pub struct Builder {
    priority: Priority,
    stack_size: usize,
    suspended: bool,
    timeslice: bool,
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

impl Builder {
    /// Priority of the main thread, default stack, starts right away.
    pub const fn new() -> Builder {
        Builder {
            priority: Priority::MAIN,
            stack_size: DEFAULT_STACK_SIZE,
            suspended: false,
            timeslice: true,
        }
    }

    /// Sets the priority.
    pub const fn priority(mut self, priority: Priority) -> Builder {
        self.priority = priority;
        self
    }

    /// Sets the size of the stack in bytes.
    pub const fn stack_size(mut self, bytes: usize) -> Builder {
        self.stack_size = bytes;
        self
    }

    /// Leaves the thread suspended until someone calls [`Thread::resume`].
    pub const fn suspended(mut self) -> Builder {
        self.suspended = true;
        self
    }

    /// Does not turn time slices on, so that threads of the same priority only
    /// take turns when they wait or yield.
    pub const fn cooperative(mut self) -> Builder {
        self.timeslice = false;
        self
    }

    /// Starts a thread.
    #[doc(alias = "LWP_CreateThread")]
    pub fn spawn<F, T>(self, main: F) -> JoinHandle<T>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        reap();
        if self.timeslice && kernel::timeslice() == 0 {
            set_timeslice(Some(DEFAULT_TIMESLICE));
        }
        let result = Arc::new(IrqCell::new(None));
        let main: Main = {
            let result = result.clone();
            Box::new(move || {
                let value = main();
                result.with(|r| *r = Some(value));
            })
        };
        let arg = Box::into_raw(Box::new(main)).expose_provenance();
        let mut stack = DmaBuf::zeroed(self.stack_size.max(0x400).next_multiple_of(32));
        let thread = Thread(kernel::prepare(self.priority, enter, arg, &mut stack));
        if !self.suspended {
            thread.resume();
        }
        JoinHandle {
            thread,
            stack: Some(stack),
            result,
        }
    }
}

type Main = Box<dyn FnOnce() + Send>;

extern "C" fn enter(arg: usize) -> ! {
    // SAFETY: `spawn` leaked this box for the new thread, which runs once.
    #[allow(unsafe_code)]
    let main = unsafe { Box::from_raw(core::ptr::with_exposed_provenance_mut::<Main>(arg)) };
    main();
    kernel::exit()
}

/// Starts a thread with the default settings.
pub fn spawn<F, T>(main: F) -> JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    Builder::new().spawn(main)
}

/// Owns a thread. Dropping it lets the thread run on its own.
pub struct JoinHandle<T> {
    thread: Thread,
    stack: Option<DmaBuf>,
    result: Arc<IrqCell<Option<T>>>,
}

impl<T> JoinHandle<T> {
    /// The thread itself.
    pub fn thread(&self) -> Thread {
        self.thread
    }

    /// Whether [`join`](Self::join) would return right away.
    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    /// Waits until the thread returns.
    #[doc(alias = "LWP_JoinThread")]
    #[doc(alias = "KThreadJoin")]
    pub fn join(self) -> T {
        let id = self.thread.0;
        {
            let guard = interrupt::disable();
            while !self.thread.is_finished() {
                kernel::block(queue::JOIN, id.as_token(), &guard);
            }
        }
        self.result
            .with(Option::take)
            .expect("a finished thread leaves a result")
    }
}

impl<T> Drop for JoinHandle<T> {
    fn drop(&mut self) {
        if let Some(stack) = self.stack.take()
            && !kernel::release(self.thread.0)
        {
            DETACHED.with(|d| d.push((self.thread.0, stack)));
        }
    }
}

/// Stacks of threads that nobody waits for.
static DETACHED: IrqCell<Vec<(ThreadId, DmaBuf)>> = IrqCell::new(Vec::new());

/// Frees the stacks of detached threads that have ended.
fn reap() {
    let mut threads = DETACHED.with(core::mem::take);
    threads.retain(|(id, _)| !kernel::release(*id));
    DETACHED.with(|d| d.append(&mut threads));
}

/// Lets other threads of the same priority run.
#[doc(alias = "LWP_YieldThread")]
pub fn yield_now() {
    kernel::schedule(|s, in_exception| s.yield_now(in_exception));
}

/// Sleeps for at least the given time. Even without any time, other threads get a turn.
#[doc(alias = "KThreadSleepUs")]
#[doc(alias = "KThreadSleepMs")]
#[doc(alias = "__libogc_nanosleep")]
pub fn sleep(duration: Duration) {
    sleep_ticks(CLOCK.duration_to_ticks(duration));
}

/// Sleeps for a number of time base ticks.
#[doc(alias = "KThreadSleepTicks")]
pub fn sleep_ticks(ticks: u64) {
    let guard = interrupt::disable();
    kernel::block_timeout(queue::SLEEP, 0, ticks, &guard);
}

/// Sets how long threads of the same priority run in turn, or turns this off.
#[doc(alias = "SYS_SetTimeslice")]
pub fn set_timeslice(slice: Option<Duration>) {
    kernel::set_timeslice(slice.map_or(0, |s| CLOCK.duration_to_ticks(s).max(1)));
}

/// Calls a function at every thread switch and returns the function that was set
/// before. It runs with interrupts off and must not use threads, timers or wait
/// queues.
#[doc(alias = "KThreadSetSwitchCallback")]
#[doc(alias = "KThreadSwitchCb")]
pub fn set_switch_hook(hook: Option<fn(ThreadId)>) -> Option<fn(ThreadId)> {
    kernel::set_switch_hook(hook)
}
