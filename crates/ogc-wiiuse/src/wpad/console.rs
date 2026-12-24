// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008-2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan), Zarithya

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use ogc::sync::{Mutex, MutexGuard};
use ogc::thread::{self, Builder, JoinHandle, Priority};
use ogc::{conf, ipc, system, time, usb};
use ogc_bt::usb::{Controller, Packet, Receiver};

use super::{Error, PadEvent, Settings, Wpad, disconnect_reason};
use crate::speaker::CHUNK_INTERVAL;

/// Time for the controller to reset at the end.
const RESET_TIMEOUT: Duration = Duration::from_millis(500);

/// Time after the end of a connection that belongs to the button of the remote.
const POWER_BUTTON_PAUSE: Duration = Duration::from_millis(200);

/// Above the main thread, so that packets do not wait for the program.
const PRIORITY: Priority = Priority::new(0x20);

struct Shared {
    wpad: Mutex<Wpad<Controller>>,
    is_stopping: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// The pads that a reset has to turn off.
static RUNNING: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

/// The pads of the console, which a thread takes care of. The sensor bar is on
/// meanwhile.
///
/// Dropping the value turns all pads off, and so does the end of the program. When
/// the console turns off as well, it also forgets the guests.
pub struct Pads(Arc<Shared>);

impl Pads {
    /// Reads the system settings and starts the Bluetooth controller.
    /// [`PadEvent::Enabled`] tells when pads can connect.
    ///
    /// `patch` is the optional update for the firmware of the controller, see
    /// [`Settings::patch`].
    pub fn start(patch: Option<(Vec<u8>, Vec<u8>)>) -> Result<Pads, Error> {
        let settings = read_settings(patch).map_err(|_| Error::BadConfiguration)?;
        usb::init();
        let controller = Controller::open().map_err(|_| Error::Transfer)?;
        let receiver = controller.receiver();
        let shared = Arc::new(Shared {
            wpad: Mutex::new(Wpad::new(controller, settings)?),
            is_stopping: AtomicBool::new(false),
            thread: Mutex::new(None),
        });
        system::set_sensor_bar(true);
        // Guests do not survive a crash.
        let _ = conf::set_pad_guests(&Default::default());
        let thread = Builder::new().priority(PRIORITY).spawn({
            let shared = shared.clone();
            move || run(&shared, &receiver)
        });
        *shared.thread.lock() = Some(thread);
        *RUNNING.lock() = Some(shared.clone());
        system::remove_reset_function(on_reset);
        system::on_reset(127, on_reset);
        Ok(Pads(shared))
    }

    /// Access to the pads. They stand still until the guard is dropped.
    pub fn lock(&self) -> MutexGuard<'_, Wpad<Controller>> {
        self.0.wpad.lock()
    }

    /// Turns all pads off and saves the guests for the next program.
    pub fn shut_down(self) -> Result<(), Error> {
        self.stop()
    }

    fn stop(&self) -> Result<(), Error> {
        RUNNING.lock().take();
        self.0.stop()
    }
}

impl Drop for Pads {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

impl Shared {
    fn stop(&self) -> Result<(), Error> {
        let Some(thread) = self.thread.lock().take() else {
            return Ok(());
        };
        let guests = self.wpad.lock().shut_down();
        let start = time::ticks();
        while guests.is_ok() && time::between(start, time::ticks()) < RESET_TIMEOUT {
            if self.wpad.lock().poll_event() == Some(PadEvent::ShutDown) {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        self.is_stopping.store(true, Ordering::Relaxed);
        thread.join();
        system::set_sensor_bar(false);
        conf::set_pad_guests(&guests?)
            .and_then(|()| conf::save())
            .map_err(|_| Error::BadConfiguration)
    }
}

fn on_reset(last: bool) -> bool {
    if last {
        return true;
    }
    if let Some(shared) = RUNNING.lock().take()
        && wait_for_guard(&shared.wpad)
    {
        let _ = shared.stop();
    }
    if system::is_powering_off() {
        let _ = forget_connections();
    }
    true
}

/// Returns whether the pads are free. The program may end while it holds the guard
/// itself.
fn wait_for_guard(wpad: &Mutex<Wpad<Controller>>) -> bool {
    let start = time::ticks();
    while wpad.try_lock().is_none() {
        if time::between(start, time::ticks()) >= RESET_TIMEOUT {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
    true
}

/// Forgets which pads were connected and all guests. The next program after the
/// console was off starts without them, also when the pads stopped earlier.
fn forget_connections() -> ipc::Result<()> {
    let mut devices = conf::pad_devices()?;
    devices.active = Default::default();
    conf::set_pad_devices(&devices)?;
    conf::set_pad_guests(&Default::default())?;
    conf::save()
}

/// Tells the console about the end of a connection. A remote that is turned off
/// also presses the power button of the console for about a second.
fn follow_power_button(event: PadEvent, is_power_button: bool) {
    match event {
        PadEvent::Closed(_) => system::ignore_power_button(POWER_BUTTON_PAUSE),
        PadEvent::Disconnected {
            reason: disconnect_reason::POWER_OFF,
            ..
        } if is_power_button => system::press_power_button(),
        _ => {}
    }
}

fn read_settings(patch: Option<(Vec<u8>, Vec<u8>)>) -> ipc::Result<Settings> {
    conf::init()?;
    Ok(Settings {
        devices: conf::pad_devices()?,
        guests: conf::pad_guests()?,
        sensor_bar: conf::sensor_bar()?,
        ir_sensitivity: conf::ir_sensitivity()?.min(5) as u8,
        patch,
    })
}

fn run(shared: &Shared, receiver: &Receiver) {
    let chunk = Duration::from_nanos(CHUNK_INTERVAL.into());
    let second = Duration::from_secs(1);
    let mut last_chunk = time::ticks();
    let mut last_second = last_chunk;
    while !shared.is_stopping.load(Ordering::Relaxed) {
        let passed = time::between(last_chunk, time::ticks());
        let packet = receiver.receive(chunk.saturating_sub(passed));
        let mut wpad = shared.wpad.lock();
        let old_events = wpad.events.len();
        // A failure concerns one packet or one pad.
        let _ = match packet {
            Some(Packet::Event(packet)) => wpad.handle_event(&packet),
            Some(Packet::Data(packet)) => wpad.handle_acl(&packet),
            None => Ok(()),
        };
        let now = time::ticks();
        if time::between(last_chunk, now) >= chunk {
            last_chunk = now;
            let _ = wpad.tick_sound();
        }
        if time::between(last_second, now) >= second {
            last_second = now;
            let _ = wpad.tick();
        }
        let events: Vec<_> = wpad.events.iter().skip(old_events).copied().collect();
        let is_power_button = wpad.handles_power_button;
        let devices = wpad.changed_devices().copied();
        drop(wpad);
        for event in events {
            follow_power_button(event, is_power_button);
        }
        if let Some(devices) = devices {
            let _ = conf::set_pad_devices(&devices).and_then(|()| conf::save());
        }
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::AtomicU32;

    use ogc_bt::hci::Status;

    use super::*;
    use crate::wpad::Channel;

    static PRESSED: AtomicU32 = AtomicU32::new(0);

    #[test]
    fn remotes_press_the_power_button() {
        system::set_power_callback(Some(|| {
            PRESSED.fetch_add(1, Ordering::Relaxed);
        }));
        let ended = |reason: Status| PadEvent::Disconnected {
            channel: Channel::One,
            reason,
        };
        follow_power_button(ended(disconnect_reason::TIMEOUT), true);
        follow_power_button(ended(disconnect_reason::POWER_OFF), false);
        assert_eq!(PRESSED.load(Ordering::Relaxed), 0);
        follow_power_button(ended(disconnect_reason::POWER_OFF), true);
        assert_eq!(PRESSED.load(Ordering::Relaxed), 1);
        // The console reports the same button on its own.
        follow_power_button(PadEvent::Closed(Channel::One), true);
        system::press_power_button();
        assert_eq!(PRESSED.load(Ordering::Relaxed), 1);
        system::set_power_callback(None);
    }

    #[test]
    fn a_reset_without_pads_does_not_wait() {
        assert!(on_reset(false) && on_reset(true));
    }
}
