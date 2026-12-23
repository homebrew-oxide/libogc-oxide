// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use core::cell::RefCell;
use core::time::Duration;

use crate::addr::MacAddress;
use crate::{InterfaceId, Packet, Stack};

/// Clock that never goes back.
pub trait Clock {
    /// Time since any fixed point.
    #[doc(alias = "sys_now")]
    fn now(&self) -> Duration;
}

/// Source of random numbers.
///
/// Sequence numbers, ports and transaction ids come from it. Other hosts must not
/// be able to guess them, or they can disturb connections.
pub trait Random {
    fn next_u32(&mut self) -> u32;
}

impl<F: FnMut() -> u32> Random for F {
    fn next_u32(&mut self) -> u32 {
        self()
    }
}

/// Way to let time pass.
pub trait Sleep {
    #[doc(alias = "sys_msleep")]
    fn sleep(&self, duration: Duration);
}

/// Ethernet device.
pub trait Link {
    fn mac(&self) -> MacAddress;

    /// Whether the cable is connected.
    fn is_up(&mut self) -> bool;

    /// Handles what happened in the device since the last call.
    fn poll(&mut self);

    /// Takes the next received frame. It has no checksum at the end.
    fn receive(&mut self) -> Option<Packet>;

    /// Whether [`send`](Self::send) can take a frame.
    fn can_send(&self) -> bool;

    /// Sends a frame without its checksum.
    fn send(&mut self, frame: &[u8]);
}

/// Stack that several calls use one after the other.
///
/// In a program with threads, the implementation holds the stack in a mutex, and a
/// thread runs [`pump`] whenever the device has an interrupt or
/// [`Stack::next_deadline`] is reached.
pub trait Shared: Clock {
    /// Runs `action`. Frames that it creates go out soon after.
    fn with<T>(&self, action: impl FnOnce(&mut Stack) -> T) -> T;

    /// Runs `check` now and whenever something may have changed, until it returns
    /// a value. Returns `None` when `limit` has passed before.
    fn wait_for<T>(
        &self,
        limit: Option<Duration>,
        check: impl FnMut(&mut Stack) -> Option<T>,
    ) -> Option<T>;
}

/// Moves frames between a stack and its device, and runs the timers.
pub fn pump(stack: &mut Stack, id: InterfaceId, link: &mut impl Link, now: Duration) {
    link.poll();
    stack.set_link_up(id, link.is_up());
    while let Some(frame) = link.receive() {
        // The statistics have the reason.
        let _ = stack.receive(id, frame);
    }
    stack.poll(now);
    flush(stack, id, link);
}

/// Sends the frames that wait in the stack, as far as the device takes them.
pub fn flush(stack: &mut Stack, id: InterfaceId, link: &mut impl Link) {
    while link.can_send()
        && let Some(frame) = stack.next_frame(id)
    {
        link.send(&frame);
    }
}

/// Stack for programs that use the network from a single thread.
///
/// The network only makes progress inside of calls. A program that does other work
/// for a long time has to call [`Local::poll`] in between.
#[derive(Debug)]
pub struct Local<L, P> {
    network: RefCell<(Stack, L)>,
    interface: InterfaceId,
    platform: P,
}

impl<L: Link, P: Clock + Sleep> Local<L, P> {
    /// Time between two looks at the device while a call waits.
    const PAUSE: Duration = Duration::from_millis(1);

    /// Adds interfaces for the device and for loopback to the stack.
    pub fn new(mut stack: Stack, link: L, platform: P) -> Self {
        let interface = stack.add_ethernet(link.mac());
        stack.set_default_interface(interface);
        stack.add_loopback();
        Self {
            network: RefCell::new((stack, link)),
            interface,
            platform,
        }
    }

    /// Interface of the device.
    pub fn interface(&self) -> InterfaceId {
        self.interface
    }

    /// Handles received frames and timers.
    pub fn poll(&self) {
        let (stack, link) = &mut *self.network.borrow_mut();
        pump(stack, self.interface, link, self.platform.now());
    }
}

impl<L, P: Clock> Clock for Local<L, P> {
    fn now(&self) -> Duration {
        self.platform.now()
    }
}

impl<L: Link, P: Clock + Sleep> Shared for Local<L, P> {
    /// # Panics
    ///
    /// Panics if `action` uses the same `Local`.
    fn with<T>(&self, action: impl FnOnce(&mut Stack) -> T) -> T {
        let (stack, link) = &mut *self.network.borrow_mut();
        pump(stack, self.interface, link, self.platform.now());
        let result = action(stack);
        flush(stack, self.interface, link);
        result
    }

    /// # Panics
    ///
    /// Panics if `check` uses the same `Local`.
    fn wait_for<T>(
        &self,
        limit: Option<Duration>,
        mut check: impl FnMut(&mut Stack) -> Option<T>,
    ) -> Option<T> {
        let deadline = limit.map(|limit| self.now().saturating_add(limit));
        loop {
            if let Some(result) = self.with(&mut check) {
                return Some(result);
            }
            if deadline.is_some_and(|deadline| self.now() >= deadline) {
                return None;
            }
            self.platform.sleep(Self::PAUSE);
        }
    }
}
