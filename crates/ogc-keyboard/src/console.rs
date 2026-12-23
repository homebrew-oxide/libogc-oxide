// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008, 2009 DAVY Guillaume, Brian Johnson, dhewg

use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;

use ogc::hw::interrupt::{self, IrqCell};
use ogc::ipc::{self, Error, Result};
use ogc::sync::WaitQueue;
use ogc::thread::{self, Builder, JoinHandle};
use ogc::usb::{self, Device, Setup, class, report, request, request_type};
use ogc::{conf, fs};

use crate::{Encoding, Event, Keyboard, KeyboardInterface, Layout, Leds, REPORT_LEN};

/// Time between two searches for a keyboard.
const SEARCH_INTERVAL: Duration = Duration::from_secs(3);
/// Failures in a row after which a keyboard counts as gone.
const MAX_FAILURES: u32 = 8;

impl Layout {
    /// Layout that the C library uses: the one that the file `/wiikbd.map` names,
    /// or else the usual one for the language of the system menu.
    pub fn for_console() -> Layout {
        let file = fs::read("/wiikbd.map").ok();
        file.and_then(|data| Layout::from_file(&data))
            .unwrap_or_else(|| {
                let language = conf::language();
                language.map_or(Layout::new(Encoding::Us), Layout::for_language)
            })
    }
}

/// The keyboard of the console, which a thread takes care of. It can come and go
/// at any time.
pub struct Keyboards {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    is_stopping: AtomicBool,
    /// Wakes the thread.
    wake: WaitQueue,
    events: IrqCell<VecDeque<Event>>,
    /// Wakes a program that waits for an event.
    has_event: WaitQueue,
    /// Lights that should be on, or `None` without a keyboard.
    leds: IrqCell<Option<Leds>>,
}

impl Keyboards {
    /// Starts to look for a keyboard. The usual layout is
    /// [`Layout::for_console`].
    #[doc(alias("KEYBOARD_Init", "USBKeyboard_Initialize"))]
    pub fn start(layout: Layout) -> Keyboards {
        usb::init();
        let shared = Arc::new(Shared::new());
        let thread = Builder::new().spawn({
            let shared = shared.clone();
            move || {
                while !shared.is_stopping.load(Ordering::Relaxed) {
                    if let Some(connection) = Connection::open(&shared) {
                        shared.leds.with(|leds| *leds = Some(Leds::empty()));
                        shared.push(Event::Connected);
                        connection.serve(Keyboard::new(layout));
                        shared.leds.with(|leds| *leds = None);
                        shared.push(Event::Disconnected);
                    } else {
                        shared.wait(SEARCH_INTERVAL, || false);
                    }
                }
            }
        });
        Keyboards {
            shared,
            thread: Some(thread),
        }
    }

    /// Next event.
    pub fn poll_event(&self) -> Option<Event> {
        self.shared.events.with(VecDeque::pop_front)
    }

    /// Waits for the next event.
    pub fn wait_event(&self) -> Event {
        self.shared.has_event.wait_for(|| self.poll_event())
    }

    /// Reads typed text, which the C library offers as `stdin`. Waits for the
    /// first character, takes those that are there and returns how many. They are
    /// in Latin-1, and the enter key gives a carriage return.
    ///
    /// This drops all other events, also those of keys without a character.
    #[doc(alias("stdin", "_keyboardRead", "keyPressCallback"))]
    pub fn read(&self, buffer: &mut [u8]) -> usize {
        let mut len = 0;
        while len < buffer.len() {
            let event = match len {
                0 => self.wait_event(),
                _ => match self.poll_event() {
                    Some(event) => event,
                    None => break,
                },
            };
            if let Event::Pressed(key) = event
                && let Some(character) = key.symbol.to_char()
            {
                buffer[len] = character as u8;
                len += 1;
            }
        }
        len
    }

    #[doc(alias = "USBKeyboard_IsConnected")]
    pub fn is_connected(&self) -> bool {
        self.leds().is_some()
    }

    /// Lights that are on, or `None` without a keyboard.
    pub fn leds(&self) -> Option<Leds> {
        self.shared.leds.with(|leds| *leds)
    }

    /// Changes the lights. A lock key still changes its own light, and another
    /// keyboard starts with all of them off. Returns `false` without a keyboard.
    #[doc(alias("USBKeyboard_SetLed", "USBKeyboard_ToggleLed"))]
    pub fn set_leds(&self, leds: Leds) -> bool {
        let is_connected = self
            .shared
            .leds
            .with(|current| current.as_mut().map(|current| *current = leds).is_some());
        self.shared.wake.signal();
        is_connected
    }

    /// Drops all waiting events and returns how many there were.
    #[doc(alias = "KEYBOARD_FlushEvents")]
    pub fn discard_events(&self) -> usize {
        let events = self.shared.events.with(core::mem::take);
        events.len()
    }
}

impl Drop for Keyboards {
    #[doc(alias("KEYBOARD_Deinit", "USBKeyboard_Deinitialize"))]
    fn drop(&mut self) {
        self.shared.is_stopping.store(true, Ordering::Relaxed);
        self.shared.wake.signal();
        if let Some(thread) = self.thread.take() {
            thread.join();
        }
    }
}

impl Shared {
    fn new() -> Shared {
        Shared {
            is_stopping: AtomicBool::new(false),
            wake: WaitQueue::new(),
            events: IrqCell::new(VecDeque::new()),
            has_event: WaitQueue::new(),
            leds: IrqCell::new(None),
        }
    }

    fn push(&self, event: Event) {
        self.events.with(|events| events.push_back(event));
        self.has_event.signal();
    }

    /// Takes over the lights of the lock keys in `changed`.
    fn update_leds(&self, locks: Leds, changed: Leds) -> Leds {
        self.leds.with(|leds| {
            let others = leds.unwrap_or_default() - changed;
            *leds.insert(others | locks & changed)
        })
    }

    /// Sleeps until something happens, unless it already did.
    fn wait(&self, timeout: Duration, has_happened: impl FnOnce() -> bool) {
        let _guard = interrupt::disable();
        if !self.is_stopping.load(Ordering::Relaxed) && !has_happened() {
            self.wake.wait_timeout(timeout);
        }
    }
}

struct Input {
    shared: Arc<Shared>,
    device: Device,
    endpoint: u8,
    reports: IrqCell<VecDeque<[u8; REPORT_LEN]>>,
    is_removed: AtomicBool,
}

struct Connection {
    input: Arc<Input>,
    interface: u8,
}

impl Connection {
    #[doc(alias = "USBKeyboard_Open")]
    fn open(shared: &Arc<Shared>) -> Option<Connection> {
        let entries = usb::devices(class::HID).ok()?;
        let entries = entries.iter();
        let mut entries = entries.filter(|entry| entry.vendor != 0 && entry.product != 0);
        entries.find_map(|entry| {
            let device = Device::open(entry.id, entry.vendor, entry.product).ok()?;
            let interface = KeyboardInterface::find(&device.descriptors().ok()?)?;
            Connection::set_up(shared, device, interface).ok()
        })
    }

    fn set_up(
        shared: &Arc<Shared>,
        device: Device,
        interface: KeyboardInterface,
    ) -> Result<Connection> {
        if device.configuration()? != interface.configuration {
            device.set_configuration(interface.configuration)?;
        }
        if interface.alternate_setting != 0 {
            device.set_alternate_setting(interface.interface, interface.alternate_setting)?;
        }
        let connection = Connection {
            input: Arc::new(Input {
                shared: shared.clone(),
                device,
                endpoint: interface.endpoint,
                reports: IrqCell::new(VecDeque::new()),
                is_removed: AtomicBool::new(false),
            }),
            interface: interface.interface,
        };
        connection.use_boot_protocol()?;

        // A keyboard without lights works as well.
        let _ = connection.set_leds(Leds::all());
        thread::sleep(Duration::from_millis(200));
        let _ = connection.set_leds(Leds::empty());

        let weak = Arc::downgrade(&connection.input);
        connection.input.device.on_removal(move |_| {
            if let Some(input) = weak.upgrade() {
                input.remove();
            }
        })?;
        receive(&connection.input, 0);
        Ok(connection)
    }

    fn request(&self, request_type: u8, request: u8, value: u16) -> Setup {
        Setup {
            request_type,
            request,
            value,
            index: self.interface.into(),
        }
    }

    /// Protocol 0 has fixed reports, protocol 1 has a descriptor for them.
    fn protocol(&self) -> Result<u8> {
        let setup = self.request(request_type::INTERFACE_GET, request::GET_PROTOCOL, 0);
        let device = &self.input.device;
        let (_, data) = device.control(setup, ipc::buffer(1)).wait()?;
        Ok(data[0])
    }

    fn use_boot_protocol(&self) -> Result<()> {
        if self.protocol() == Ok(0) {
            return Ok(());
        }
        let setup = self.request(request_type::INTERFACE_SET, request::SET_PROTOCOL, 0);
        let device = &self.input.device;
        device.control(setup, ipc::buffer(0)).wait()?;
        match self.protocol() {
            Ok(1) => Err(Error::INVALID),
            // Not every keyboard can tell.
            _ => Ok(()),
        }
    }

    fn set_leds(&self, leds: Leds) -> Result<()> {
        let value = u16::from(report::OUTPUT) << 8;
        let setup = self.request(request_type::INTERFACE_SET, request::SET_REPORT, value);
        let data = ipc::buffer_of(&[leds.bits()]);
        self.input.device.control(setup, data).wait()?;
        Ok(())
    }

    /// Turns reports into events until the keyboard is gone.
    fn serve(&self, mut keyboard: Keyboard) {
        let Input {
            shared,
            reports,
            is_removed,
            ..
        } = &*self.input;
        let mut locks = keyboard.leds();
        let mut shown = Leds::empty();
        while !is_removed.load(Ordering::Relaxed) && !shared.is_stopping.load(Ordering::Relaxed) {
            while let Some(report) = reports.with(VecDeque::pop_front) {
                keyboard.handle_report(&report);
            }
            while let Some(event) = keyboard.poll_event() {
                shared.push(event);
            }
            let changed = locks ^ keyboard.leds();
            locks = keyboard.leds();
            let leds = shared.update_leds(locks, changed);
            if shown != leds {
                shown = leds;
                let _ = self.set_leds(leds);
            }
            shared.wait(SEARCH_INTERVAL, || {
                is_removed.load(Ordering::Relaxed)
                    || reports.with(|reports| !reports.is_empty())
                    || shared.leds.with(|leds| *leds != Some(shown))
            });
        }
    }
}

impl Drop for Connection {
    #[doc(alias = "USBKeyboard_Close")]
    fn drop(&mut self) {
        let _ = self.input.device.clear_halt(self.input.endpoint);
    }
}

impl Input {
    fn remove(&self) {
        self.is_removed.store(true, Ordering::Relaxed);
        self.shared.wake.signal();
    }
}

/// Asks for the next report. The answer asks for the one after it, as long as
/// somebody holds the keyboard.
fn receive(input: &Arc<Input>, failures: u32) {
    let request = input
        .device
        .interrupt(input.endpoint, ipc::buffer(REPORT_LEN));
    let weak: Weak<Input> = Arc::downgrade(input);
    request.then(move |answer| {
        let Some(input) = weak.upgrade() else {
            return;
        };
        let failures = match answer {
            Ok((len, buffer)) => {
                if let Some(report) = buffer[..len.min(buffer.len())].first_chunk() {
                    input.reports.with(|reports| reports.push_back(*report));
                    input.shared.wake.signal();
                }
                0
            }
            Err(_) => failures + 1,
        };
        if failures < MAX_FAILURES {
            receive(&input, failures);
        } else {
            input.remove();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Modifiers, Symbol};

    fn keyboards() -> Keyboards {
        Keyboards {
            shared: Arc::new(Shared::new()),
            thread: None,
        }
    }

    #[test]
    fn typed_text_can_be_read() {
        let keyboards = keyboards();
        let key = |symbol| Key {
            modifiers: Modifiers::empty(),
            code: 0,
            symbol,
        };
        keyboards.shared.push(Event::Connected);
        for symbol in [
            Symbol::SHIFT_L,
            Symbol::CAPITAL_A,
            Symbol::F1,
            Symbol::SMALL_EACUTE,
            Symbol::KP_7,
            Symbol::RETURN,
        ] {
            keyboards.shared.push(Event::Pressed(key(symbol)));
            keyboards.shared.push(Event::Released(key(symbol)));
        }
        let mut text = [0; 3];
        assert_eq!(keyboards.read(&mut text), 3);
        assert_eq!(text, [b'A', 0xe9, b'7']);
        assert_eq!(keyboards.read(&mut text), 1);
        assert_eq!(text[0], b'\r');
        assert_eq!(keyboards.read(&mut []), 0);
        assert_eq!(keyboards.poll_event(), None);
        keyboards.shared.push(Event::Disconnected);
        assert_eq!(keyboards.wait_event(), Event::Disconnected);
    }

    #[test]
    fn programs_and_lock_keys_share_the_lights() {
        let keyboards = keyboards();
        assert!(!keyboards.is_connected());
        assert!(!keyboards.set_leds(Leds::all()));
        let shared = &keyboards.shared;
        assert_eq!(
            shared.update_leds(Leds::empty(), Leds::empty()),
            Leds::empty()
        );
        assert!(keyboards.is_connected());
        assert!(keyboards.set_leds(Leds::SCROLL_LOCK | Leds::CAPS_LOCK));
        let leds = shared.update_leds(Leds::NUM_LOCK, Leds::NUM_LOCK | Leds::CAPS_LOCK);
        assert_eq!(leds, Leds::NUM_LOCK | Leds::SCROLL_LOCK);
        assert_eq!(keyboards.leds(), Some(leds));
    }
}
