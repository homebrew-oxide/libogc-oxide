// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Clock and alarms.
//!
//! All times derive from the time base register. Startup sets it to the time of
//! the real time clock, counted from the year 2000.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::time::Duration;

use ogc_core::clock::Clock;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::lowmem::BOOT_TIME;
use ogc_hw::spr;

pub use ogc_core::clock::diff_ticks;

use crate::kernel::{self, Timer};

/// Clock rates of this console.
pub const CLOCK: Clock = if cfg!(feature = "wii") {
    Clock::WII
} else {
    Clock::GAMECUBE
};

/// Seconds from 1970 to 2000, where the console starts to count.
pub const UNIX_OFFSET: u64 = 946_684_800;

/// Time base in ticks.
#[doc(alias = "gettime")]
#[doc(alias = "PPCGetTickCount")]
#[inline]
pub fn ticks() -> u64 {
    spr::time_base()
}

/// Lower half of the time base, for short measurements.
#[doc(alias = "gettick")]
#[inline]
pub fn tick() -> u32 {
    spr::time_base_low()
}

/// Time since 2000 as set by the owner of the console. Only the difference of
/// two values is reliable when the clock is changed.
pub fn now() -> Duration {
    CLOCK.ticks_to_duration(ticks())
}

/// Time since 1970.
#[doc(alias = "gettimeofday")]
#[doc(alias = "__libogc_gettod_r")]
#[doc(alias = "time")]
pub fn unix_time() -> Duration {
    now() + Duration::from_secs(UNIX_OFFSET)
}

/// Time since the console was turned on, in ticks.
#[doc(alias = "SYS_Time")]
pub fn system_ticks() -> u64 {
    BOOT_TIME.read().wrapping_add(ticks())
}

/// Time between two values of [`ticks`].
#[doc(alias = "diff_sec")]
#[doc(alias = "diff_msec")]
#[doc(alias = "diff_usec")]
#[doc(alias = "diff_nsec")]
pub fn between(start: u64, end: u64) -> Duration {
    CLOCK.ticks_to_duration(end.wrapping_sub(start))
}

/// Sets the time base. Running timers keep their old targets.
#[doc(alias = "settime")]
pub fn set_ticks(ticks: u64) {
    spr::set_time_base(ticks);
}

/// Changes the clock without disturbing [`system_ticks`].
pub(crate) fn set_clock(ticks: u64) {
    let _guard = interrupt::disable();
    let past = self::ticks().wrapping_sub(ticks);
    BOOT_TIME.write(BOOT_TIME.read().wrapping_add(past));
    set_ticks(ticks);
}

/// Waits without giving up the processor.
#[doc(alias = "udelay")]
#[doc(alias = "PPCBusyWaitTicks")]
#[doc(alias = "PPCBusyWaitMs")]
#[doc(alias = "PPCBusyWaitUs")]
pub fn busy_wait(duration: Duration) {
    let (start, ticks) = (ticks(), CLOCK.duration_to_ticks(duration));
    while self::ticks().wrapping_sub(start) < ticks {
        core::hint::spin_loop();
    }
}

type Callback = Box<dyn FnMut() + Send>;

struct Alarms {
    next: u32,
    callbacks: Vec<(u32, Option<Callback>)>,
}

static ALARMS: IrqCell<Alarms> = IrqCell::new(Alarms {
    next: 0,
    callbacks: Vec::new(),
});

/// Calls a function at a set time. The function runs as an interrupt handler, so
/// it must be short and must not wait.
#[doc(alias = "syswd_t")]
#[doc(alias = "KTickTask")]
#[derive(Debug)]
pub struct Alarm(u32);

impl Alarm {
    /// Creates an alarm, which does not run yet.
    #[doc(alias = "SYS_CreateAlarm")]
    #[doc(alias = "alarmcallback")]
    #[doc(alias = "KTickTaskFn")]
    pub fn new(callback: impl FnMut() + Send + 'static) -> Alarm {
        let callback: Callback = Box::new(callback);
        ALARMS.with(|a| {
            let id = a.next;
            a.next += 1;
            a.callbacks.push((id, Some(callback)));
            Alarm(id)
        })
    }

    /// Rings once after the given time. This replaces an earlier setting.
    #[doc(alias = "SYS_SetAlarm")]
    pub fn set(&self, delay: Duration) {
        self.set_ticks(CLOCK.duration_to_ticks(delay), 0);
    }

    /// Rings after `delay` and then again after each `period`.
    #[doc(alias = "SYS_SetPeriodicAlarm")]
    pub fn set_periodic(&self, delay: Duration, period: Duration) {
        self.set_ticks(
            CLOCK.duration_to_ticks(delay),
            CLOCK.duration_to_ticks(period),
        );
    }

    /// Same as [`set_periodic`](Self::set_periodic) in time base ticks. A period
    /// of zero makes the alarm ring once.
    pub fn set_ticks(&self, delay: u64, period: u64) {
        kernel::start_timer(Timer::Alarm(self.0), delay, period);
    }

    /// Stops the alarm. It can be set again.
    #[doc(alias = "SYS_CancelAlarm")]
    pub fn cancel(&self) {
        kernel::stop_timer(Timer::Alarm(self.0));
    }
}

impl Drop for Alarm {
    #[doc(alias = "SYS_RemoveAlarm")]
    fn drop(&mut self) {
        self.cancel();
        let removed = ALARMS.with(|a| {
            let at = a.callbacks.iter().position(|(id, _)| *id == self.0);
            at.map(|at| a.callbacks.swap_remove(at))
        });
        // The callback may own something that uses alarms, so it is dropped here.
        drop(removed);
    }
}

/// Calls the function of an alarm.
pub(crate) fn ring(id: u32) {
    let slot = |a: &mut Alarms| a.callbacks.iter().position(|(other, _)| *other == id);
    let callback = ALARMS.with(|a| slot(a).and_then(|at| a.callbacks[at].1.take()));
    let Some(mut callback) = callback else { return };
    callback();
    // The function may have dropped its own alarm.
    let unused = ALARMS.with(|a| match slot(a) {
        Some(at) => a.callbacks[at].1.replace(callback),
        None => Some(callback),
    });
    drop(unused);
}

#[cfg(test)]
mod tests {
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::*;

    #[test]
    fn alarms_ring_until_they_are_dropped() {
        let count = Arc::new(AtomicU32::new(0));
        let alarm = Alarm::new({
            let count = count.clone();
            move || {
                count.fetch_add(1, Relaxed);
            }
        });
        let id = alarm.0;
        ring(id);
        ring(id);
        drop(alarm);
        ring(id);
        assert_eq!(count.load(Relaxed), 2);
        assert_eq!(Arc::strong_count(&count), 1);
    }
}
