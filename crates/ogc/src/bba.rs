// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Network of the GameCube through the broadband adapter.
//!
//! [`start`] returns the sockets of the program. They need an address first, see
//! [`Sockets::configure`].
//!
//! Port and sequence numbers come from the clock, the address of the adapter and
//! the time that the adapter takes for its answers. They are hard to guess, but
//! they are not fit for cryptography.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::time::Duration;

use ogc_core::noise::Noise;
use ogc_hw::interrupt::{self, in_exception};
use ogc_lwip::bba::{Adapter, Exi, LinkState};
use ogc_lwip::{Clock, Config, Error, InterfaceId, Link, Shared, Sockets, Stack, flush, pump};

use crate::exi::{self, Bus, Channel, Device, Speed};
use crate::sync::{Condvar, Mutex, WaitQueue};
use crate::thread::{self, Priority};
use crate::time::{self, CLOCK};

const CHANNEL: Channel = Channel::Zero;
const DEVICE: Device = Device::Two;
/// Channel whose interrupt the adapter uses.
const INTERRUPT_CHANNEL: Channel = Channel::Two;

/// Longest time between two looks at the cable, which has no interrupt.
const PAUSE: Duration = Duration::from_millis(100);

/// The connection to the adapter, which exists once.
#[derive(Debug)]
pub(crate) struct Port(());

static IS_IN_USE: AtomicBool = AtomicBool::new(false);

impl Port {
    pub(crate) fn take() -> Option<Port> {
        (!IS_IN_USE.swap(true, Relaxed)).then_some(Port(()))
    }

    /// The debugger runs in an exception handler and cannot wait for the bus.
    fn bus(&self) -> Option<Bus> {
        if in_exception() {
            exi::try_lock(CHANNEL, DEVICE)
        } else {
            Some(exi::lock(CHANNEL, DEVICE))
        }
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        IS_IN_USE.store(false, Relaxed);
    }
}

impl Exi for Port {
    fn device_id(&mut self) -> Option<u32> {
        exi::device_id(CHANNEL, DEVICE)
    }

    fn read(&mut self, header: &[u8], data: &mut [u8], hold: Duration) {
        if let Some(mut bus) = self.bus()
            && let Some(mut device) = bus.select(Speed::Mhz32)
        {
            device.write(header);
            device.read(data);
            time::busy_wait(hold);
        } else {
            data.fill(0);
        }
    }

    fn write(&mut self, header: &[u8], data: &[u8]) {
        if let Some(mut bus) = self.bus()
            && let Some(mut device) = bus.select(Speed::Mhz32)
        {
            device.write(header);
            device.write(data);
        }
    }

    fn delay(&mut self, duration: Duration) {
        if in_exception() {
            time::busy_wait(duration);
        } else {
            thread::sleep(duration);
        }
    }
}

/// Time since the console was turned on.
#[derive(Debug)]
pub(crate) struct Uptime;

impl Clock for Uptime {
    fn now(&self) -> Duration {
        CLOCK.ticks_to_duration(time::system_ticks())
    }
}

/// Starts the adapter and collects noise from it.
pub(crate) fn open(
    port: Port,
) -> Result<(Adapter<Port>, impl FnMut() -> u32 + Send + 'static), Error> {
    let mut adapter = Adapter::new(port)?;
    let mut noise = Noise::new();
    let mac = adapter.mac().0;
    noise.add(mac.iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte)));
    noise.add(time::ticks());
    for _ in 0..32 {
        adapter.link_state();
        noise.add(time::system_ticks());
    }
    Ok((adapter, move || noise.next(time::ticks())))
}

struct State {
    stack: Stack,
    adapter: Adapter<Port>,
    /// When the thread of the adapter runs the next time.
    deadline: Duration,
}

struct Inner {
    state: Mutex<State>,
    interface: InterfaceId,
    /// Something in the stack may have changed.
    changed: Condvar,
}

/// The stack of the program, which a thread connects to the adapter.
#[derive(Clone)]
pub struct Network(Arc<Inner>);

/// Wakes the thread of the adapter.
static WAKE: WaitQueue = WaitQueue::new();
static HAS_WORK: AtomicBool = AtomicBool::new(false);

fn wake() {
    HAS_WORK.store(true, Relaxed);
    WAKE.broadcast();
}

/// Starts the adapter and a thread that serves it.
///
/// Returns [`Error::Interface`] when there is no adapter, or when the network
/// was started before. Clone the [`Network`] to use it in several places.
#[doc(alias = "BBA_StartThread")]
pub fn start(config: Config, priority: Priority) -> Result<Sockets<Network>, Error> {
    let (adapter, random) = open(Port::take().ok_or(Error::Interface)?)?;
    let mut stack = Stack::new(config, random);
    let interface = stack.add_ethernet(adapter.mac());
    stack.set_default_interface(interface);
    stack.add_loopback();
    let network = Network(Arc::new(Inner {
        state: Mutex::new(State {
            stack,
            adapter,
            deadline: Duration::ZERO,
        }),
        interface,
        changed: Condvar::new(),
    }));
    let served = network.clone();
    thread::Builder::new()
        .priority(priority)
        .spawn(move || served.serve());
    Ok(Sockets::new(network))
}

impl Network {
    /// Speed and mode of the cable.
    pub fn link_state(&self) -> LinkState {
        self.0.state.lock().adapter.link_state()
    }

    /// Waits until the cable is connected. Returns whether it is.
    pub fn wait_for_link(&self, limit: Duration) -> bool {
        let end = self.now().saturating_add(limit);
        while self.link_state() == LinkState::Down {
            if self.now() >= end {
                return false;
            }
            thread::sleep(PAUSE);
        }
        true
    }

    fn serve(self) -> ! {
        exi::set_interrupt_handler(INTERRUPT_CHANNEL, Some(|_, _| wake()));
        loop {
            let deadline = {
                let state = &mut *self.0.state.lock();
                let now = self.now();
                pump(&mut state.stack, self.0.interface, &mut state.adapter, now);
                let next = state.stack.next_deadline().unwrap_or(Duration::MAX);
                state.deadline = next.min(now + PAUSE);
                state.deadline
            };
            self.0.changed.notify_all();
            let _guard = interrupt::disable();
            while !HAS_WORK.swap(false, Relaxed) {
                let left = deadline.saturating_sub(self.now());
                if left.is_zero() {
                    break;
                }
                WAKE.wait_timeout(left);
            }
        }
    }

    /// Sends new frames, and makes the thread look at new timers.
    fn finish(&self, state: &mut State) {
        flush(&mut state.stack, self.0.interface, &mut state.adapter);
        let next = state.stack.next_deadline();
        if next.is_some_and(|next| next < state.deadline) {
            state.deadline = Duration::ZERO;
            wake();
        }
    }
}

impl core::fmt::Debug for Network {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("Network").field(&self.0.interface).finish()
    }
}

impl Clock for Network {
    fn now(&self) -> Duration {
        Uptime.now()
    }
}

impl Shared for Network {
    /// `action` must not use the network itself.
    fn with<T>(&self, action: impl FnOnce(&mut Stack) -> T) -> T {
        let state = &mut *self.0.state.lock();
        let result = action(&mut state.stack);
        self.finish(state);
        result
    }

    /// `check` must not use the network itself.
    fn wait_for<T>(
        &self,
        limit: Option<Duration>,
        mut check: impl FnMut(&mut Stack) -> Option<T>,
    ) -> Option<T> {
        let end = limit.map(|limit| self.now().saturating_add(limit));
        let mut state = self.0.state.lock();
        loop {
            let result = check(&mut state.stack);
            self.finish(&mut state);
            if result.is_some() {
                return result;
            }
            state = match end {
                None => self.0.changed.wait(state),
                Some(end) => {
                    let left = end.saturating_sub(self.now());
                    if left.is_zero() {
                        return None;
                    }
                    self.0.changed.wait_timeout(state, left).0
                }
            };
        }
    }
}
