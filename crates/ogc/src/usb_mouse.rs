// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2009 Daryl Borth (Tantric)

//! USB mice.
//!
//! After [`init`] a thread looks for a mouse and collects its events.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub use ogc_core::mouse::Event;
use ogc_core::mouse::{Decoder, MAX_REPORT};
use ogc_hw::interrupt::IrqCell;

use crate::ipc::buffer;
use crate::sync::WaitQueue;
use crate::thread::{self, JoinHandle, Priority};
use crate::usb::{
    self, Device, ENDPOINT_INTERRUPT, Endpoint, Interface, Moved, Setup, class, request,
    request_type,
};

static THREAD: IrqCell<Option<JoinHandle<()>>> = IrqCell::new(None);
static EVENTS: IrqCell<VecDeque<Event>> = IrqCell::new(VecDeque::new());
static CONNECTED: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
/// Wakes the thread when something happens to the mouse.
static WAKE: WaitQueue = WaitQueue::new();

/// Connects to the USB services and starts to look for a mouse.
#[doc(alias = "MOUSE_Init")]
pub fn init() {
    usb::init();
    if THREAD.with(|thread| thread.is_some()) {
        return;
    }
    QUIT.store(false, Relaxed);
    let thread = thread::Builder::new()
        .priority(Priority::from_lwp(65))
        .spawn(run);
    THREAD.with(|t| *t = Some(thread));
}

/// Stops the thread and drops all events.
#[doc(alias = "MOUSE_Deinit")]
pub fn shut_down() {
    let Some(thread) = THREAD.with(Option::take) else {
        return;
    };
    QUIT.store(true, Relaxed);
    WAKE.broadcast();
    thread.join();
    flush_events();
}

/// Whether a mouse is attached.
#[doc(alias = "MOUSE_IsConnected")]
pub fn is_connected() -> bool {
    CONNECTED.load(Relaxed)
}

/// Takes the oldest event.
#[doc(alias = "MOUSE_GetEvent")]
pub fn next_event() -> Option<Event> {
    EVENTS.with(VecDeque::pop_front)
}

/// Drops all events and returns how many there were.
#[doc(alias = "MOUSE_FlushEvents")]
pub fn flush_events() -> usize {
    EVENTS.with(core::mem::take).len()
}

#[doc(alias = "_mouse_thread_func")]
fn run() {
    while !QUIT.load(Relaxed) {
        let Some(mut mouse) = Mouse::find() else {
            wait_for_devices();
            continue;
        };
        CONNECTED.store(true, Relaxed);
        while let Some(event) = mouse.read() {
            EVENTS.with(|events| events.push_back(event));
        }
        CONNECTED.store(false, Relaxed);
    }
}

fn wait_for_devices() {
    let changed = Arc::new(AtomicBool::new(false));
    let flag = changed.clone();
    let _ = usb::on_change(class::HID, move |_| {
        flag.store(true, Relaxed);
        WAKE.broadcast();
    });
    WAKE.wait_until(|| changed.load(Relaxed) || QUIT.load(Relaxed));
}

/// The endpoint for reports of a mouse that works without a driver of its own.
fn endpoint(interface: &Interface) -> Option<&Endpoint> {
    let kind = (interface.class, interface.subclass, interface.protocol);
    if kind != (class::HID, class::SUBCLASS_BOOT, class::PROTOCOL_MOUSE) {
        return None;
    }
    interface.endpoints.iter().find(|e| {
        e.attributes == ENDPOINT_INTERRUPT
            && e.is_to_host()
            && usize::from(e.max_packet_size) <= MAX_REPORT
    })
}

struct Mouse {
    device: Device,
    endpoint: Endpoint,
    decoder: Decoder,
    is_removed: Arc<AtomicBool>,
}

impl Mouse {
    #[doc(alias = "USBMouse_Open")]
    fn find() -> Option<Mouse> {
        let entries = usb::devices(class::HID).ok()?;
        entries
            .iter()
            .filter(|entry| entry.vendor != 0 && entry.product != 0)
            .find_map(|entry| {
                let device = Device::open(entry.id, entry.vendor, entry.product).ok()?;
                Self::new(device)
            })
    }

    fn new(device: Device) -> Option<Mouse> {
        let descriptor = device.descriptors().ok()?;
        let (interface, endpoint) = descriptor
            .configurations
            .iter()
            .flat_map(|c| &c.interfaces)
            .find_map(|i| Some((i.number, *endpoint(i)?)))?;

        let is_removed = Arc::new(AtomicBool::new(false));
        let flag = is_removed.clone();
        let notice = device.on_removal(move |_| {
            flag.store(true, Relaxed);
            WAKE.broadcast();
        });
        notice.ok()?;

        // Mice that refuse this use the simple reports anyway.
        let setup = Setup {
            request_type: request_type::INTERFACE_SET,
            request: request::SET_PROTOCOL,
            value: 0,
            index: interface.into(),
        };
        let _ = device.control(setup, buffer(0)).wait();
        Some(Mouse {
            device,
            endpoint,
            decoder: Decoder::default(),
            is_removed,
        })
    }

    /// Waits for a report. Returns `None` when the mouse is gone or the thread has
    /// to end.
    #[doc(alias = "_mouse_event_cb")]
    fn read(&mut self) -> Option<Event> {
        let answer = Arc::new(IrqCell::new(None));
        let shared = answer.clone();
        self.device
            .interrupt(
                self.endpoint.address,
                buffer(self.endpoint.max_packet_size.into()),
            )
            .then(move |result| {
                shared.with(|answer| *answer = Some(result));
                WAKE.broadcast();
            });
        let mut result: Option<crate::ipc::Result<Moved>> = None;
        WAKE.wait_until(|| {
            result = answer.with(Option::take);
            result.is_some() || self.is_removed.load(Relaxed) || QUIT.load(Relaxed)
        });
        let (moved, report) = result?.ok()?;
        self.decoder.decode(&report[..moved.min(report.len())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mice_have_an_endpoint_for_reports() {
        let report = Endpoint {
            address: 0x81,
            attributes: ENDPOINT_INTERRUPT,
            max_packet_size: 8,
            interval: 10,
        };
        let mut interface = Interface {
            class: 3,
            subclass: 1,
            protocol: 2,
            endpoints: alloc::vec![
                Endpoint {
                    address: 0x01,
                    ..report
                },
                Endpoint {
                    max_packet_size: 64,
                    ..report
                },
                report,
            ],
            ..Interface::default()
        };
        assert_eq!(endpoint(&interface), Some(&report));
        interface.protocol = 1;
        assert_eq!(endpoint(&interface), None);
    }
}
