// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! GameCube controllers.
//!
//! Call [`init`] once and [`scan`] once per frame, then read each controller with
//! [`pad`].

use alloc::boxed::Box;
use core::time::Duration;

use ogc_core::pad::Origin;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::lowmem::PAD_RECALIBRATE;

pub use ogc_core::pad::{Buttons, Input, Motor, Pad, Problem, Spec};
pub use ogc_core::si::{PORTS, Port, PortSet};

use crate::si::{self, Errors, Reply, Type};
use crate::system;

/// Asks for buttons and all axes with 8 bits.
const READ_INPUT: u32 = 0x0040_0300;
const READ_ORIGIN: [u8; 1] = [0x41];
const CALIBRATE: [u8; 3] = [0x42, 0, 0];

/// Identifies this program to wireless receivers.
#[doc(alias = "PAD_PRODPADS")]
const PRODUCT: u32 = 6;

struct State {
    ready: bool,
    spec: Spec,
    enabled: PortSet,
    /// Ports that wait for their setup.
    resetting: PortSet,
    recalibrate: PortSet,
    /// Wireless receivers that have not heard from their controller.
    waiting: PortSet,
    /// Ports whose setup could not start.
    pending: PortSet,
    /// Ports that stopped to answer.
    checking: PortSet,
    /// Port that is being set up.
    current: Option<Port>,
    origins: [Origin; PORTS],
    pads: [Option<Pad>; PORTS],
    on_input: Option<fn()>,
}

static STATE: IrqCell<State> = IrqCell::new(State {
    ready: false,
    spec: Spec::Five,
    enabled: PortSet::empty(),
    resetting: PortSet::empty(),
    recalibrate: PortSet::empty(),
    waiting: PortSet::empty(),
    pending: PortSet::empty(),
    checking: PortSet::empty(),
    current: None,
    origins: [Origin::CENTER; PORTS],
    pads: [None; PORTS],
    on_input: None,
});

/// Starts to read the controllers.
#[doc(alias = "PAD_Init")]
pub fn init() {
    let first = STATE.with(|s| !core::mem::replace(&mut s.ready, true));
    if first {
        STATE.with(|s| s.recalibrate = PortSet::all());
        si::refresh_sampling_rate();
        system::on_reset(127, |last| {
            set_input_callback(None);
            last || is_idle()
        });
        reset(PortSet::all());
    }
}

/// Selects the data format of development controllers. Has no effect after
/// [`init`].
#[doc(alias = "PAD_SetSpec")]
pub fn set_spec(spec: Spec) {
    STATE.with(|s| {
        if !s.ready {
            s.spec = spec;
        }
    });
}

/// Sets up the controllers in the given ports again.
#[doc(alias = "PAD_Reset")]
pub fn reset(ports: PortSet) {
    let _guard = interrupt::disable();
    let (stop, idle) = STATE.with(|s| {
        let ports = (core::mem::take(&mut s.pending) | ports) - (s.waiting | s.checking);
        s.resetting |= ports;
        let stop = s.resetting & s.enabled;
        s.enabled -= ports;
        if s.spec == Spec::Four {
            s.recalibrate |= ports;
        }
        (stop, s.current.is_none())
    });
    si::disable_polling(stop);
    if idle {
        set_up_next();
    }
}

/// Whether no controller is being set up.
#[doc(alias = "PAD_Sync")]
pub fn is_idle() -> bool {
    STATE.with(|s| s.resetting.is_empty() && s.current.is_none()) && !si::is_busy()
}

/// Reads the raw input of all controllers. [`scan`] is easier to use.
///
/// The second value has the ports whose controllers can rumble.
#[doc(alias = "PAD_Read")]
pub fn read() -> ([Result<Input, Problem>; PORTS], PortSet) {
    let mut motors = PortSet::empty();
    let _guard = interrupt::disable();
    let inputs = Port::ALL.map(|port| read_port(port, &mut motors));
    (inputs, motors)
}

fn read_port(port: Port, motors: &mut PortSet) -> Result<Input, Problem> {
    let set = port.set();
    let (pending, busy, enabled, waiting) = STATE.with(|s| {
        (
            s.pending.contains(set),
            s.resetting.contains(set) || s.current == Some(port),
            s.enabled.contains(set),
            s.waiting.contains(set),
        )
    });
    if pending {
        reset(PortSet::empty());
        return Err(Problem::NotReady);
    }
    if busy {
        return Err(Problem::NotReady);
    }
    if !enabled {
        return Err(Problem::NoController);
    }
    if si::is_port_busy(port) {
        return Err(Problem::Transfer);
    }
    if si::status(port).contains(Errors::NO_RESPONSE) {
        si::take_input(port);
        if waiting {
            disable(port);
            return Err(Problem::NoController);
        }
        let checked = STATE.with(|s| {
            let checked = s.checking.contains(set);
            s.checking |= set;
            checked
        });
        if !checked {
            si::when_type_known(port, on_check);
        }
        return Ok(Input::default());
    }
    if !si::device_type(port).contains(Type::STATE_FIXED) {
        *motors |= set;
    }
    let words = si::take_input(port)
        .filter(|w| w[0] & 0x8000_0000 == 0)
        .ok_or(Problem::Transfer)?;
    if words[0] & 0x2000_0000 != 0 {
        // The controller was recalibrated by its user.
        si::transfer(
            port,
            &READ_ORIGIN,
            10,
            Duration::ZERO,
            Box::new(on_new_origin),
        );
        return Err(Problem::Transfer);
    }
    STATE.with(|s| {
        let mut input = s.spec.decode(words, &s.origins[port as usize]);
        // The controller always sets this bit.
        input.buttons = Buttons::from_bits_truncate(input.buttons.bits());
        Ok(input)
    })
}

/// Reads all controllers and returns the ports that have one.
#[doc(alias = "PAD_ScanPads")]
pub fn scan() -> PortSet {
    let (inputs, _) = read();
    let (mut connected, mut missing) = (PortSet::empty(), PortSet::empty());
    STATE.with(|s| {
        for (port, input) in Port::ALL.into_iter().zip(inputs) {
            let pad = &mut s.pads[port as usize];
            match input {
                Ok(input) => {
                    pad.get_or_insert_default().update(input);
                    connected |= port.set();
                }
                Err(Problem::NoController) => {
                    *pad = None;
                    missing |= port.set();
                }
                Err(_) => {}
            }
        }
    });
    if !missing.is_empty() {
        reset(missing);
    }
    connected
}

/// Input of a controller at the last [`scan`], or `None` if there is none.
#[doc(alias = "PAD_StickX")]
#[doc(alias = "PAD_StickY")]
#[doc(alias = "PAD_SubStickX")]
#[doc(alias = "PAD_SubStickY")]
#[doc(alias = "PAD_TriggerL")]
#[doc(alias = "PAD_TriggerR")]
pub fn pad(port: Port) -> Option<Pad> {
    STATE.with(|s| s.pads[port as usize])
}

/// Controls the rumble motor.
#[doc(alias = "PAD_ControlMotor")]
pub fn set_motor(port: Port, motor: Motor) {
    let _guard = interrupt::disable();
    let (enabled, spec) = STATE.with(|s| (s.enabled.contains(port.set()), s.spec));
    if !enabled || si::device_type(port).contains(Type::NO_MOTOR) {
        return;
    }
    let early = matches!(spec, Spec::Zero | Spec::One);
    let motor = if early && motor == Motor::StopHard {
        Motor::Stop
    } else {
        motor
    };
    si::set_command(port, READ_INPUT | motor as u32);
    si::send_commands();
}

/// Sets the function that is called when all controllers have sent new input,
/// and returns the one before. It runs as an interrupt handler.
#[doc(alias = "PAD_SetSamplingCallback")]
#[doc(alias = "sampling_callback")]
pub fn set_input_callback(callback: Option<fn()>) -> Option<fn()> {
    let old = STATE.with(|s| core::mem::replace(&mut s.on_input, callback));
    if let Some(old) = old {
        si::remove_input_handler(old);
    }
    if let Some(callback) = callback {
        si::add_input_handler(callback);
    }
    old
}

/// Keeps the next program from recalibrating the controllers. Returns the
/// setting before.
#[doc(alias = "__PADDisableRecalibration")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn disable_recalibration(disable: bool) -> bool {
    interrupt::free(|| {
        let flags = PAD_RECALIBRATE.read();
        PAD_RECALIBRATE.write(flags & !0x40 | if disable { 0x40 } else { 0 });
        flags & 0x40 != 0
    })
}

#[doc(alias = "__pad_enable")]
fn enable(port: Port) {
    let enabled = STATE.with(|s| {
        s.enabled |= port.set();
        s.enabled
    });
    si::take_input(port);
    si::set_command(port, READ_INPUT);
    si::enable_polling(enabled);
}

#[doc(alias = "__pad_disable")]
fn disable(port: Port) {
    let set = port.set();
    si::disable_polling(set);
    STATE.with(|s| {
        s.enabled -= set;
        s.waiting -= set;
        s.pending -= set;
        s.checking -= set;
    });
    system::update_settings(|s| s.set_wireless_id(port as usize, 0));
}

#[doc(alias = "__pad_doreset")]
fn set_up_next() {
    let next = STATE.with(|s| {
        s.current = s.resetting.first();
        if let Some(port) = s.current {
            s.resetting -= port.set();
            s.origins[port as usize] = Origin::CENTER;
        }
        s.current
    });
    if let Some(port) = next {
        si::when_type_known(port, on_type);
    }
}

fn set_origin(port: Port, data: &[u8]) {
    let Some(answer) = data.first_chunk() else {
        return;
    };
    // Only the first standard controllers need the correction.
    let kind = si::device_type(port).bits() & !0xffff;
    STATE.with(|s| s.origins[port as usize] = Origin::new(answer, kind & !0x09ff_ffff == 0));
}

#[doc(alias = "__pad_typeandstatuscallback")]
fn on_type(port: Port, kind: Type) {
    let (recalibrate, spec) = STATE.with(|s| {
        let recalibrate = s.recalibrate.contains(port.set());
        s.recalibrate -= port.set();
        (recalibrate, s.spec)
    });
    let usable = kind.is_gamecube() && kind.contains(Type::STANDARD);
    if kind.errors().intersects(Errors::FAILURE) || !usable {
        return set_up_next();
    }
    if matches!(spec, Spec::Zero | Spec::One) {
        enable(port);
        return set_up_next();
    }
    let send =
        |out: &[u8], len, done: si::Callback| si::transfer(port, out, len, Duration::ZERO, done);
    let started = if !kind.contains(Type::WIRELESS) || kind.contains(Type::INFRARED) {
        let command = if recalibrate {
            &CALIBRATE[..]
        } else {
            &READ_ORIGIN
        };
        send(command, 10, Box::new(on_origin))
    } else if kind.contains(Type::ID_FIXED) && !kind.intersects(Type::NOT_CONTROLLER | Type::LITE) {
        if kind.contains(Type::RECEIVED) {
            send(&READ_ORIGIN, 10, Box::new(on_origin))
        } else {
            let probe = 0x4d00_0000 | (port as u32) << 22 | PRODUCT << 8;
            send(&probe.to_be_bytes()[..3], 8, Box::new(on_probe))
        }
    } else {
        false
    };
    if !started {
        STATE.with(|s| s.pending |= port.set());
        set_up_next();
    }
}

#[doc(alias = "__pad_origincallback")]
fn on_origin(port: Port, reply: Reply<'_>) {
    if reply.errors.is_empty() {
        set_origin(port, reply.data);
        enable(port);
    }
    set_up_next();
}

#[doc(alias = "__pad_probecallback")]
fn on_probe(port: Port, reply: Reply<'_>) {
    if reply.errors.is_empty() {
        enable(port);
        STATE.with(|s| s.waiting |= port.set());
    }
    set_up_next();
}

#[doc(alias = "__pad_originupdatecallback")]
fn on_new_origin(port: Port, reply: Reply<'_>) {
    if !STATE.with(|s| s.enabled.contains(port.set())) {
        return;
    }
    if reply.errors.is_empty() {
        set_origin(port, reply.data);
    } else if reply.errors.contains(Errors::NO_RESPONSE) {
        disable(port);
    }
}

#[doc(alias = "__pad_receivecheckcallback")]
fn on_check(port: Port, kind: Type) {
    let enabled = STATE.with(|s| {
        let enabled = s.enabled.contains(port.set());
        if enabled {
            s.waiting -= port.set();
            s.checking -= port.set();
        }
        enabled
    });
    if !enabled {
        return;
    }
    let present = kind.contains(Type::WIRELESS | Type::RECEIVED | Type::ID_FIXED)
        && !kind.intersects(Type::INFRARED | Type::NOT_CONTROLLER | Type::LITE)
        && !kind.errors().intersects(Errors::FAILURE);
    if present {
        si::transfer(
            port,
            &READ_ORIGIN,
            10,
            Duration::ZERO,
            Box::new(on_new_origin),
        );
    } else {
        disable(port);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_start_calibrates() {
        STATE.with(|s| s.ready = true);
        init();
        assert!(STATE.with(|s| s.recalibrate.is_empty()));
    }
}
