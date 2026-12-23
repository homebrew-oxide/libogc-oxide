// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008, 2009 DAVY Guillaume, Brian Johnson, dhewg

use ogc_keyboard::{Encoding, Event, Keyboard, Layout, Leds, Modifiers, Symbol};

const CONTROL: u8 = 0x01;
const SHIFT: u8 = 0x02;
const ALT_GR: u8 = 0x40;
const A: u8 = 4;
const E: u8 = 8;
const CAPS_LOCK: u8 = 57;
const NUM_LOCK: u8 = 83;

fn report(keyboard: &mut Keyboard, modifiers: u8, keys: &[u8]) -> Vec<Event> {
    let mut data = [0; 8];
    data[0] = modifiers;
    data[2..2 + keys.len()].copy_from_slice(keys);
    assert!(keyboard.handle_report(&data));
    std::iter::from_fn(|| keyboard.poll_event()).collect()
}

/// Presses and releases a key and returns the symbol from both events.
fn tap(keyboard: &mut Keyboard, modifiers: u8, key: u8) -> [Option<Symbol>; 2] {
    let pressed = report(keyboard, modifiers, &[key]);
    let released = report(keyboard, modifiers, &[]);
    [pressed, released].map(|events| {
        events.last().map(|event| match event {
            Event::Pressed(key) | Event::Released(key) => key.symbol,
            event => panic!("{event:?}"),
        })
    })
}

fn keyboard(name: &str) -> Keyboard {
    Keyboard::new(Layout::from_name(name).unwrap())
}

#[test]
fn releases_have_the_symbol_of_the_press() {
    let mut keyboard = keyboard("us");
    let events = report(&mut keyboard, SHIFT, &[A]);
    let [Event::Pressed(shift), Event::Pressed(key)] = events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((shift.code, shift.symbol), (225, Symbol::SHIFT_L));
    assert_eq!((key.code, key.symbol), (A, Symbol::CAPITAL_A));
    assert_eq!(key.modifiers, Modifiers::LEFT_SHIFT);
    assert_eq!(key.symbol.to_char(), Some('A'));

    let events = report(&mut keyboard, 0, &[A]);
    assert!(matches!(events[..], [Event::Released(key)] if key.symbol == Symbol::SHIFT_L));
    let events = report(&mut keyboard, 0, &[]);
    assert!(matches!(events[..], [Event::Released(key)] if key.symbol == Symbol::CAPITAL_A));
    assert!(!keyboard.handle_report(&[0; 7]));
}

#[test]
fn locks_stay_on() {
    let mut keyboard = keyboard("us");
    tap(&mut keyboard, 0, CAPS_LOCK);
    assert_eq!(keyboard.leds(), Leds::CAPS_LOCK);
    assert_eq!(tap(&mut keyboard, 0, A)[0], Some(Symbol::CAPITAL_A));
    // Digits stay digits, and shift wins.
    assert_eq!(tap(&mut keyboard, 0, 30)[0], Some(Symbol::DIGIT_1));
    assert_eq!(tap(&mut keyboard, SHIFT, 30)[0], Some(Symbol::EXCLAM));
    tap(&mut keyboard, 0, CAPS_LOCK);
    assert_eq!(keyboard.leds(), Leds::empty());

    assert_eq!(tap(&mut keyboard, 0, 95)[0], Some(Symbol::KP_HOME));
    tap(&mut keyboard, 0, NUM_LOCK);
    assert_eq!(keyboard.leds(), Leds::NUM_LOCK);
    let [pressed, _] = tap(&mut keyboard, 0, 95);
    assert_eq!(pressed, Some(Symbol::KP_7));
    assert_eq!(pressed.unwrap().to_char(), Some('7'));
    assert_eq!(tap(&mut keyboard, SHIFT, 95)[0], Some(Symbol::KP_HOME));
}

#[test]
fn alt_gr_selects_other_symbols() {
    let mut keyboard = keyboard("de");
    assert_eq!(tap(&mut keyboard, 0, 20)[0], Some(Symbol::SMALL_Q));
    assert_eq!(tap(&mut keyboard, ALT_GR, 20), [Some(Symbol::AT); 2]);
    let with_control = tap(&mut keyboard, ALT_GR | CONTROL, 20);
    assert_eq!(with_control, [Some(Symbol::SMALL_Q); 2]);
}

#[test]
fn accents_join_with_letters() {
    let mut keyboard = keyboard("de");
    let acute = 46;
    assert_eq!(tap(&mut keyboard, 0, acute), [None, None]);
    assert!(keyboard.modifiers().contains(Modifiers::COMPOSE));
    assert_eq!(tap(&mut keyboard, 0, E), [Some(Symbol::SMALL_EACUTE); 2]);
    assert!(keyboard.modifiers().is_empty());
    tap(&mut keyboard, 0, acute);
    assert_eq!(tap(&mut keyboard, 0, 45)[0], Some(Symbol::VOIDSYMBOL));
    let mut plain = self::keyboard("de-nodead");
    assert_eq!(tap(&mut plain, 0, acute)[0], Some(Symbol::APOSTROPHE));
}

#[test]
fn compose_key_joins_two_keys() {
    // Shift and AltGr are the compose key of this layout, if AltGr goes first.
    let mut keyboard = keyboard("de");
    report(&mut keyboard, SHIFT, &[]);
    report(&mut keyboard, SHIFT | ALT_GR, &[]);
    report(&mut keyboard, SHIFT, &[]);
    report(&mut keyboard, 0, &[]);
    let c = 6;
    let o = 18;
    assert_eq!(tap(&mut keyboard, 0, c)[0], None);
    assert_eq!(tap(&mut keyboard, 0, o)[0], Some(Symbol::COPYRIGHT));
}

#[test]
fn all_key_maps_match_upstream() {
    let hash = Layout::all()
        .flat_map(|layout| (0..=255).map(move |code| layout.key(code)))
        .flat_map(|key| {
            let ([a, b], [c, d]) = (key.normal, key.alternate);
            [key.command, a, b, c, d]
        })
        .flat_map(|symbol| symbol.0.to_be_bytes())
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
    assert_eq!(hash, 0xe6be_b8d5_8325_0027);
    assert_eq!(Layout::all().count(), 48);
}

#[test]
fn random_reports_are_safe() {
    let mut seed = 5u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as u8
    };
    let mut keyboard = Keyboard::new(Layout::new(Encoding::Fr));
    for _ in 0..20_000 {
        let data: Vec<u8> = (0..random() % 12).map(|_| random()).collect();
        assert_eq!(keyboard.handle_report(&data), data.len() >= 8);
        while keyboard.poll_event().is_some() {}
    }
}
