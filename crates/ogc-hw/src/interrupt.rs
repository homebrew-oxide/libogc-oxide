// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Turning external interrupts off and on, and data shared with handlers.

use core::cell::{Cell, UnsafeCell};
use core::marker::PhantomData;

use crate::spr::{self, Msr};

/// Keeps interrupts off until it is dropped, then restores the earlier state.
///
/// Guards must be dropped in the reverse order of their creation.
#[doc(alias = "PPCIrqState")]
#[must_use = "interrupts come back on when the guard is dropped"]
pub struct Guard {
    was_enabled: bool,
    // The interrupt flag belongs to the thread that turned it off.
    not_send: PhantomData<*mut ()>,
}

impl Guard {
    /// Whether interrupts come back on when this guard is dropped.
    pub fn was_enabled(&self) -> bool {
        self.was_enabled
    }
}

/// Turns interrupts off.
///
/// Floating point is turned off too, like upstream does. The next use of a
/// floating point register brings it back through the lazy switch.
#[doc(alias = "PPCIrqLockByMsr")]
#[doc(alias = "IRQ_Disable")]
#[inline]
pub fn disable() -> Guard {
    let msr = spr::msr();
    // SAFETY: turning off interrupts and floating point keeps code running. The
    // floating point exception restores the latter on demand.
    unsafe { spr::set_msr(msr & !(Msr::EE | Msr::FP)) };
    spr::compiler_barrier();
    Guard {
        was_enabled: msr.contains(Msr::EE),
        not_send: PhantomData,
    }
}

impl Drop for Guard {
    #[doc(alias = "PPCIrqUnlockByMsr")]
    #[doc(alias = "IRQ_Restore")]
    #[inline]
    fn drop(&mut self) {
        spr::compiler_barrier();
        let msr = spr::msr() & !Msr::EE;
        let enable = if self.was_enabled {
            Msr::EE
        } else {
            Msr::empty()
        };
        // SAFETY: this returns to the state from before `disable`.
        unsafe { spr::set_msr(msr | enable) };
    }
}

/// Runs a closure with interrupts off.
#[inline]
pub fn free<R>(f: impl FnOnce() -> R) -> R {
    let _guard = disable();
    f()
}

/// Whether the processor is handling an exception, such as an interrupt.
#[doc(alias = "PPCIsInExcpt")]
#[inline]
pub fn in_exception() -> bool {
    !spr::msr().contains(Msr::RI)
}

/// Data that threads share with interrupt handlers.
///
/// Access happens with interrupts off, so it is exclusive on the single core of
/// these consoles.
pub struct IrqCell<T> {
    #[cfg(not(target_arch = "powerpc"))]
    host_lock: core::sync::atomic::AtomicBool,
    borrowed: Cell<bool>,
    value: UnsafeCell<T>,
}

// SAFETY: `with` hands out one exclusive reference at a time. On the console no
// other code runs while interrupts are off, and on the host a spin lock takes
// that role.
unsafe impl<T: Send> Sync for IrqCell<T> {}

impl<T> IrqCell<T> {
    pub const fn new(value: T) -> Self {
        Self {
            #[cfg(not(target_arch = "powerpc"))]
            host_lock: core::sync::atomic::AtomicBool::new(false),
            borrowed: Cell::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// Gives exclusive access to the data with interrupts off.
    ///
    /// # Panics
    ///
    /// Panics on a nested call for the same cell. The closure must not switch
    /// threads either, because another thread would then hit this check.
    #[inline]
    #[track_caller]
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        struct Release<'a>(&'a Cell<bool>);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }

        let _guard = disable();
        #[cfg(not(target_arch = "powerpc"))]
        let _host = host::lock(&self.host_lock);
        assert!(
            !self.borrowed.replace(true),
            "nested access to interrupt data"
        );
        let _release = Release(&self.borrowed);
        // SAFETY: `borrowed` was clear, so no other reference exists, and nothing
        // can preempt this code until the guard is dropped.
        f(unsafe { &mut *self.value.get() })
    }
}

#[cfg(not(target_arch = "powerpc"))]
mod host {
    use core::sync::atomic::{AtomicBool, Ordering};

    pub struct Lock<'a>(&'a AtomicBool);

    pub fn lock(flag: &AtomicBool) -> Lock<'_> {
        while flag.swap(true, Ordering::Acquire) {
            core::hint::spin_loop();
        }
        Lock(flag)
    }

    impl Drop for Lock<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_gives_access_again_after_use() {
        static CELL: IrqCell<u32> = IrqCell::new(1);
        CELL.with(|v| *v += 1);
        assert_eq!(CELL.with(|v| *v), 2);
    }
}
