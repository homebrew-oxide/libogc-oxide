// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008, 2009 DAVY Guillaume, Brian Johnson, dhewg

use alloc::collections::VecDeque;

use bitflags::bitflags;

use crate::compose::compose;
use crate::report::{REPORT_LEN, Report};
use crate::{Group, Layout, Symbol};

/// Pressed keys whose symbol is remembered for their release.
const MAX_HELD: usize = 8;

bitflags! {
    /// Modifier keys that are pressed, and locks that are on.
    #[doc(alias("MOD_ONESET", "MOD_ALLSET"))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Modifiers: u16 {
        #[doc(alias = "MOD_SHIFT_L")]
        const LEFT_SHIFT = 1 << 0;
        #[doc(alias = "MOD_SHIFT_R")]
        const RIGHT_SHIFT = 1 << 1;
        #[doc(alias = "MOD_SHIFTLOCK")]
        const SHIFT_LOCK = 1 << 2;
        #[doc(alias = "MOD_CAPSLOCK")]
        const CAPS_LOCK = 1 << 3;
        #[doc(alias = "MOD_CONTROL_L")]
        const LEFT_CONTROL = 1 << 4;
        #[doc(alias = "MOD_CONTROL_R")]
        const RIGHT_CONTROL = 1 << 5;
        #[doc(alias = "MOD_META_L")]
        const LEFT_META = 1 << 6;
        #[doc(alias = "MOD_META_R")]
        const RIGHT_META = 1 << 7;
        /// AltGr.
        #[doc(alias = "MOD_MODESHIFT")]
        const MODE_SHIFT = 1 << 8;
        #[doc(alias = "MOD_NUMLOCK")]
        const NUM_LOCK = 1 << 9;
        /// The next keys are put together.
        #[doc(alias = "MOD_COMPOSE")]
        const COMPOSE = 1 << 10;
        /// Scroll lock.
        #[doc(alias = "MOD_HOLDSCREEN")]
        const HOLD_SCREEN = 1 << 11;
        #[doc(alias = "MOD_COMMAND")]
        const COMMAND = 1 << 12;
        #[doc(alias = "MOD_COMMAND1")]
        const COMMAND_1 = 1 << 13;
        #[doc(alias = "MOD_COMMAND2")]
        const COMMAND_2 = 1 << 14;
        #[doc(alias = "MOD_MODELOCK")]
        const MODE_LOCK = 1 << 15;

        #[doc(alias = "MOD_ANYSHIFT")]
        const ANY_SHIFT = Self::LEFT_SHIFT.bits() | Self::RIGHT_SHIFT.bits() | Self::SHIFT_LOCK.bits();
        #[doc(alias = "MOD_ANYCONTROL")]
        const ANY_CONTROL = Self::LEFT_CONTROL.bits() | Self::RIGHT_CONTROL.bits();
        #[doc(alias = "MOD_ANYMETA")]
        const ANY_META = Self::LEFT_META.bits() | Self::RIGHT_META.bits();
    }
}

bitflags! {
    /// Lights of a keyboard, with the bits of its output report.
    #[doc(alias = "USBKeyboard_led")]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Leds: u8 {
        #[doc(alias = "USBKEYBOARD_LEDNUM")]
        const NUM_LOCK = 1 << 0;
        #[doc(alias = "USBKEYBOARD_LEDCAPS")]
        const CAPS_LOCK = 1 << 1;
        #[doc(alias = "USBKEYBOARD_LEDSCROLL")]
        const SCROLL_LOCK = 1 << 2;
    }
}

/// Key that was pressed or released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// Modifiers after the change.
    pub modifiers: Modifiers,
    /// Code that USB gives to the place of the key.
    pub code: u8,
    /// The release of a key has the symbol from when it was pressed.
    pub symbol: Symbol,
}

/// Something that happened to a keyboard.
#[doc(alias("keyboard_event", "keyboard_event_type", "USBKeyboard_event"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    #[doc(alias = "KEYBOARD_CONNECTED")]
    Connected,
    #[doc(alias("KEYBOARD_DISCONNECTED", "USBKEYBOARD_DISCONNECTED"))]
    Disconnected,
    #[doc(alias("KEYBOARD_PRESSED", "USBKEYBOARD_PRESSED"))]
    Pressed(Key),
    #[doc(alias("KEYBOARD_RELEASED", "USBKEYBOARD_RELEASED"))]
    Released(Key),
}

/// Turns the reports of a keyboard into events.
#[derive(Clone, Debug)]
pub struct Keyboard {
    layout: Layout,
    report: Report,
    modifiers: Modifiers,
    /// Keys that are missing until a composed symbol is complete.
    missing: usize,
    composed: [Symbol; 2],
    held: [Option<(u8, Symbol)>; MAX_HELD],
    events: VecDeque<Event>,
}

impl Keyboard {
    /// Keyboard without pressed keys.
    #[doc(alias = "wskbd_load_keymap")]
    pub fn new(layout: Layout) -> Keyboard {
        Keyboard {
            layout,
            report: Report::default(),
            modifiers: Modifiers::empty(),
            missing: 0,
            composed: [Symbol::VOIDSYMBOL; 2],
            held: [None; MAX_HELD],
            events: VecDeque::new(),
        }
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Lights that should be on.
    pub fn leds(&self) -> Leds {
        let mut leds = Leds::empty();
        for (lock, led) in [
            (Modifiers::NUM_LOCK, Leds::NUM_LOCK),
            (Modifiers::CAPS_LOCK, Leds::CAPS_LOCK),
            (Modifiers::HOLD_SCREEN, Leds::SCROLL_LOCK),
        ] {
            leds.set(led, self.modifiers.contains(lock));
        }
        leds
    }

    /// Next event.
    #[doc(alias = "KEYBOARD_GetEvent")]
    pub fn poll_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Takes over a report of the boot protocol. The rest of a longer report is
    /// ignored. Returns `false` for a report that is too short.
    pub fn handle_report(&mut self, data: &[u8]) -> bool {
        let Some(data) = data.first_chunk::<REPORT_LEN>() else {
            return false;
        };
        if let Some(report) = Report::parse(data) {
            let before = core::mem::replace(&mut self.report, report);
            for (code, is_pressed) in report.changes(before) {
                self.change(code, is_pressed);
            }
        }
        true
    }

    #[doc(alias = "update_modifier")]
    fn update_modifiers(&mut self, symbol: Symbol, is_pressed: bool) {
        let modifier = match symbol {
            Symbol::SHIFT_L => Modifiers::LEFT_SHIFT,
            Symbol::SHIFT_R => Modifiers::RIGHT_SHIFT,
            Symbol::CONTROL_L => Modifiers::LEFT_CONTROL,
            Symbol::CONTROL_R => Modifiers::RIGHT_CONTROL,
            Symbol::ALT_L => Modifiers::LEFT_META,
            Symbol::ALT_R => Modifiers::RIGHT_META,
            Symbol::MODE_SWITCH => Modifiers::MODE_SHIFT,
            Symbol::SHIFT_LOCK => Modifiers::SHIFT_LOCK,
            Symbol::CAPS_LOCK => Modifiers::CAPS_LOCK,
            Symbol::MODE_LOCK => Modifiers::MODE_LOCK,
            Symbol::NUM_LOCK => Modifiers::NUM_LOCK,
            Symbol::HOLD_SCREEN => Modifiers::HOLD_SCREEN,
            _ => return,
        };
        let locks = Modifiers::SHIFT_LOCK
            | Modifiers::CAPS_LOCK
            | Modifiers::MODE_LOCK
            | Modifiers::NUM_LOCK
            | Modifiers::HOLD_SCREEN;
        if !locks.contains(modifier) {
            self.modifiers.set(modifier, is_pressed);
        } else if is_pressed {
            self.modifiers.toggle(modifier);
        }
    }

    fn change(&mut self, code: u8, is_pressed: bool) {
        let key = self.layout.key(code);
        self.update_modifiers(key.normal[0], is_pressed);

        let has = |modifiers| self.modifiers.intersects(modifiers);
        let is_alternate =
            has(Modifiers::MODE_SHIFT | Modifiers::MODE_LOCK) && !has(Modifiers::ANY_CONTROL);
        let symbols = match is_alternate {
            true => key.alternate,
            false => key.normal,
        };
        let is_shifted = has(Modifiers::ANY_SHIFT);
        let mut place = usize::from(is_shifted);
        let mut symbol = symbols[place];
        if has(Modifiers::NUM_LOCK) && symbols[1].group() == Group::Keypad {
            place = usize::from(!is_shifted);
            symbol = symbols[place];
        } else if has(Modifiers::CAPS_LOCK) && !is_shifted {
            symbol = symbol.to_uppercase();
        }

        match symbol.group() {
            // The release starts over, which drops the compose key itself.
            Group::Modifier if symbol == Symbol::MULTI_KEY => self.start_composing(2),
            Group::Dead if !is_pressed => return,
            Group::Dead if self.missing == 0 => {
                self.start_composing(1);
                self.composed[0] = symbol;
                return;
            }
            _ => {}
        }

        // A key can be both compose key and AltGr. With a symbol for AltGr it was
        // meant as that.
        if self.missing == 2 && is_pressed && is_alternate && key.normal[place] != symbols[place] {
            self.missing = 0;
        }
        if self.missing > 0 && is_pressed {
            self.composed[2 - self.missing] = symbol;
            self.missing -= 1;
            if self.missing > 0 {
                return;
            }
            symbol = compose(self.composed);
            self.modifiers.remove(Modifiers::COMPOSE);
        }

        if matches!(
            symbol.group(),
            Group::Character | Group::Keypad | Group::Function
        ) {
            let wanted = |slot: &&mut Option<(u8, Symbol)>| match slot {
                Some((held, _)) => !is_pressed && *held == code,
                None => is_pressed,
            };
            if let Some(slot) = self.held.iter_mut().find(wanted) {
                symbol = match slot.take() {
                    Some((_, held)) => held,
                    None => slot.insert((code, symbol)).1,
                };
            }
        }
        let key = Key {
            modifiers: self.modifiers,
            code,
            symbol,
        };
        self.events.push_back(match is_pressed {
            true => Event::Pressed(key),
            false => Event::Released(key),
        });
    }

    fn start_composing(&mut self, missing: usize) {
        self.modifiers.insert(Modifiers::COMPOSE);
        self.missing = missing;
    }
}
