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

use super::{Error, PadEvent, Settings, Wpad};
use crate::speaker::CHUNK_INTERVAL;

/// Time for the controller to reset at the end.
const RESET_TIMEOUT: Duration = Duration::from_millis(500);

/// Above the main thread, so that packets do not wait for the program.
const PRIORITY: Priority = Priority::new(0x20);

struct Shared {
    wpad: Mutex<Wpad<Controller>>,
    is_stopping: AtomicBool,
}

/// The pads of the console, which a thread takes care of. The sensor bar is on
/// meanwhile.
///
/// Dropping the value turns all pads off.
pub struct Pads {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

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
        });
        system::set_sensor_bar(true);
        // Guests do not survive a crash.
        let _ = conf::set_pad_guests(&Default::default());
        let thread = Builder::new().priority(PRIORITY).spawn({
            let shared = shared.clone();
            move || run(&shared, &receiver)
        });
        Ok(Pads {
            shared,
            thread: Some(thread),
        })
    }

    /// Access to the pads. They stand still until the guard is dropped.
    pub fn lock(&self) -> MutexGuard<'_, Wpad<Controller>> {
        self.shared.wpad.lock()
    }

    /// Turns all pads off and saves the guests for the next program.
    pub fn shut_down(mut self) -> Result<(), Error> {
        self.stop()
    }

    fn stop(&mut self) -> Result<(), Error> {
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        let guests = self.lock().shut_down();
        let start = time::ticks();
        while guests.is_ok() && time::between(start, time::ticks()) < RESET_TIMEOUT {
            if self.lock().poll_event() == Some(PadEvent::ShutDown) {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        self.shared.is_stopping.store(true, Ordering::Relaxed);
        thread.join();
        system::set_sensor_bar(false);
        conf::set_pad_guests(&guests?)
            .and_then(|()| conf::save())
            .map_err(|_| Error::BadConfiguration)
    }
}

impl Drop for Pads {
    fn drop(&mut self) {
        let _ = self.stop();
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
        let devices = wpad.changed_devices().copied();
        drop(wpad);
        if let Some(devices) = devices {
            let _ = conf::set_pad_devices(&devices).and_then(|()| conf::save());
        }
    }
}
