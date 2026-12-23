// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Connects the scheduler and the timers to the processor.

use alloc::boxed::Box;
use alloc::vec::Vec;

use ogc_core::sched::{Match, Scheduler, State, ThreadId};
use ogc_core::timer::TimerQueue;
use ogc_hw::context::{self, Context};
use ogc_hw::exception::{self, Hooks};
use ogc_hw::interrupt::{self, Guard, IrqCell, in_exception};
use ogc_hw::spr;

/// Names a wait queue. Objects that threads wait for use their own address.
pub(crate) type Queue = usize;

/// Queues that do not belong to an object.
pub(crate) mod queue {
    use super::Queue;

    pub const JOIN: Queue = 1;
    pub const SLEEP: Queue = 2;
    pub const EXI: Queue = 3;
    pub const VIDEO: Queue = 4;
}

/// What a timer does when it runs out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timer {
    Timeslice,
    /// Ends the wait of a thread.
    Wake(ThreadId, Queue),
    Alarm(u32),
    /// Sends the packet that a controller port has to delay.
    Serial(ogc_core::si::Port),
}

/// Function that observes thread switches, see
/// [`set_switch_hook`](crate::thread::set_switch_hook).
pub(crate) type SwitchHook = fn(ThreadId);

struct Kernel {
    sched: Scheduler,
    timers: TimerQueue<Timer>,
    /// Registers of each thread by slot. The boxes are never freed, because the
    /// processor state refers to them.
    contexts: Vec<&'static IrqContext>,
    timeslice: u64,
    /// The timer that ended the last time slice already runs for the next one.
    slice_ended: bool,
    hook: Option<SwitchHook>,
}

/// Context that only the kernel and the switch code touch.
struct IrqContext(core::cell::UnsafeCell<Context>);

// SAFETY: accesses happen with interrupts off, on a console with one core.
unsafe impl Sync for IrqContext {}

static KERNEL: IrqCell<Option<Kernel>> = IrqCell::new(None);

fn with<R>(f: impl FnOnce(&mut Kernel) -> R) -> R {
    KERNEL.with(|k| f(k.get_or_insert_with(Kernel::new)))
}

impl Kernel {
    fn new() -> Kernel {
        let new = |ctx| &*Box::leak(Box::new(IrqContext(core::cell::UnsafeCell::new(ctx))));
        Kernel {
            sched: Scheduler::new(),
            timers: TimerQueue::new(),
            contexts: Vec::from([new(Context::zeroed()), new(Context::idle())]),
            timeslice: 0,
            slice_ended: false,
            hook: None,
        }
    }

    /// Makes `next` the running thread and returns its registers.
    fn start(&mut self, next: ThreadId) -> *mut Context {
        self.sched.set_current(next);
        if let Some(hook) = self.hook {
            hook(next);
        }
        if self.timeslice != 0 {
            if next == self.sched.idle() {
                self.timers.stop(Timer::Timeslice);
            } else if !core::mem::take(&mut self.slice_ended) {
                self.start_timer(Timer::Timeslice, self.timeslice, self.timeslice);
            }
        }
        self.contexts[next.slot()].0.get()
    }

    fn start_timer(&mut self, timer: Timer, delay: u64, period: u64) {
        self.timers.start(timer, spr::time_base(), delay, period);
        self.program_decrementer();
    }

    fn program_decrementer(&self) {
        let ticks = self.timers.decrementer(spr::time_base());
        // SAFETY: the decrementer exception has a handler that accepts surplus
        // calls.
        unsafe { spr::write::<{ spr::num::DEC }>(ticks.unwrap_or(i32::MAX as u32)) };
    }
}

/// Starts the kernel. The caller becomes the main thread.
#[doc(alias = "KThreadInit")]
#[cfg(target_arch = "powerpc")]
pub(crate) fn init() {
    let main = with(|k| k.contexts[0].0.get());
    // SAFETY: contexts are never freed, and only the switch code uses the one of
    // the running thread. The hook returns contexts of threads that can run.
    unsafe {
        context::adopt(main);
        install_hooks();
    }
}

/// # Safety
///
/// Contexts of all threads must be set up.
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
unsafe fn install_hooks() {
    let hooks = Hooks {
        decrementer: on_decrementer,
        reschedule: || {
            with(|k| match k.sched.take_pending() {
                Some(next) => k.start(next),
                None => core::ptr::null_mut(),
            })
        },
    };
    // SAFETY: only threads that can run and are not running become pending.
    unsafe { exception::set_hooks(hooks) };
}

#[doc(alias = "KTickTaskRun")]
fn on_decrementer() {
    while let Some(timer) = with(|k| k.timers.pop_due(spr::time_base())) {
        match timer {
            Timer::Timeslice => {
                with(|k| {
                    k.slice_ended = true;
                    k.sched.yield_now(true);
                });
            }
            Timer::Wake(thread, queue) => {
                with(|k| k.sched.cancel(queue, thread, true));
            }
            Timer::Alarm(alarm) => crate::time::ring(alarm),
            Timer::Serial(port) => crate::si::send_queued(port),
        }
    }
    with(|k| k.program_decrementer());
}

fn switch(next: ThreadId, interrupts_off: &Guard) {
    let context = with(|k| k.start(next));
    // SAFETY: the scheduler only picks threads that can run, whose contexts were
    // saved or prepared before. Operations that switch refuse to run in handlers.
    unsafe { context::switch(context, interrupts_off) };
}

/// Runs a scheduler operation and the switch that it asks for.
pub(crate) fn schedule(op: impl FnOnce(&mut Scheduler, bool) -> Option<ThreadId>) {
    let guard = interrupt::disable();
    if let Some(next) = with(|k| op(&mut k.sched, in_exception())) {
        switch(next, &guard);
    }
}

/// Reads scheduler state.
pub(crate) fn inspect<R>(f: impl FnOnce(&Scheduler) -> R) -> R {
    with(|k| f(&k.sched))
}

/// Registers that a thread had when it stopped running. Those of the running thread
/// are older, except for the floating point registers in the panic handler.
pub(crate) fn saved_context(slot: usize) -> Option<Context> {
    with(|k| {
        (k.sched.next_live(slot)? == slot).then_some(())?;
        // SAFETY: interrupts are off, so nothing else accesses contexts.
        k.contexts
            .get(slot)
            .map(|context| unsafe { (*context.0.get()).clone() })
    })
}

#[track_caller]
pub(crate) fn assert_can_block() {
    assert!(!in_exception(), "interrupt handlers must not block");
}

/// Puts the running thread to sleep. Returns what it was woken with, or zero when
/// the wait was canceled.
#[track_caller]
pub(crate) fn block(queue: Queue, token: usize, interrupts_off: &Guard) -> usize {
    assert_can_block();
    let next = with(|k| k.sched.block(queue, token));
    switch(next, interrupts_off);
    with(|k| k.sched.wait_result())
}

/// Same as [`block`], and cancels the wait after a number of ticks.
#[track_caller]
pub(crate) fn block_timeout(queue: Queue, token: usize, ticks: u64, guard: &Guard) -> usize {
    assert_can_block();
    let timer = with(|k| {
        let timer = Timer::Wake(k.sched.current(), queue);
        k.start_timer(timer, ticks, 0);
        timer
    });
    let result = block(queue, token, guard);
    stop_timer(timer);
    result
}

/// Wakes threads of a queue.
pub(crate) fn wake(queue: Queue, which: Match, limit: usize) {
    schedule(|s, in_exception| s.unblock(queue, which, limit, in_exception));
}

/// Wakes all threads of a queue.
pub(crate) fn wake_all(queue: Queue) {
    wake(queue, Match::Any, usize::MAX);
}

#[doc(alias = "KTickTaskStart")]
pub(crate) fn start_timer(timer: Timer, delay: u64, period: u64) {
    with(|k| k.start_timer(timer, delay, period));
}

#[doc(alias = "KTickTaskStop")]
pub(crate) fn stop_timer(timer: Timer) {
    with(|k| k.timers.stop(timer));
}

/// Adds a suspended thread that will enter `entry(arg)`.
pub(crate) fn prepare(
    priority: ogc_core::sched::Priority,
    entry: extern "C" fn(usize) -> !,
    arg: usize,
    stack: &mut [u8],
) -> ThreadId {
    let context = Context::for_entry(entry, arg, stack);
    with(|k| {
        let id = k.sched.spawn(priority);
        match k.contexts.get(id.slot()) {
            // SAFETY: the slot was free, so no thread uses this context.
            Some(slot) => unsafe { *slot.0.get() = context },
            None => k
                .contexts
                .push(Box::leak(Box::new(IrqContext(context.into())))),
        }
        id
    })
}

/// Ends the running thread. Its stack must stay valid until another thread
/// releases it.
pub(crate) fn exit() -> ! {
    let guard = interrupt::disable();
    let context = with(|k| {
        let current = k.sched.current();
        context::release_fpu(k.contexts[current.slot()].0.get(), &guard);
        k.sched.unblock(
            queue::JOIN,
            Match::Value(current.as_token()),
            usize::MAX,
            true,
        );
        k.sched.take_pending();
        let next = k.sched.exit();
        k.start(next)
    });
    // SAFETY: the scheduler picked a thread that can run.
    unsafe { context::jump(context, &guard) }
}

/// Frees the slot of a finished thread.
pub(crate) fn release(id: ThreadId) -> bool {
    with(|k| {
        let finished = k.sched.state(id) == Some(State::Finished);
        if finished {
            k.sched.release(id);
        }
        finished
    })
}

pub(crate) fn set_switch_hook(hook: Option<SwitchHook>) -> Option<SwitchHook> {
    with(|k| core::mem::replace(&mut k.hook, hook))
}

/// Length of a time slice in ticks, or zero for none.
pub(crate) fn set_timeslice(ticks: u64) {
    with(|k| {
        if k.timeslice != ticks {
            k.timeslice = ticks;
            if ticks == 0 {
                k.timers.stop(Timer::Timeslice);
            } else {
                k.start_timer(Timer::Timeslice, ticks, ticks);
            }
        }
    });
}

pub(crate) fn timeslice() -> u64 {
    with(|k| k.timeslice)
}
