// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Serial interface of the controller ports.
//!
//! The hardware reads polled devices on its own. Other devices, such as a Game
//! Boy Advance, exchange packets with [`transfer`] or [`exchange`].

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;

use ogc_core::si::sampling;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

pub use ogc_core::si::{DeviceType, Errors, PORTS, Port, PortSet, Type};

use crate::kernel::{self, Timer};
use crate::sync::WaitQueue;
use crate::time::{CLOCK, system_ticks};
use crate::{system, video};

// SAFETY: the interface has no access to memory.
#[allow(unsafe_code)]
const SI: Block = unsafe { Block::new(mem::IO_SI) };
const POLL: Reg<u32> = SI.word(0x30);
const CONTROL: Reg<u32> = SI.word(0x34);
const STATUS: Reg<u32> = SI.word(0x38);
const EXI_CLOCK_LOCK: Reg<u32> = SI.word(0x3c);

const fn buffer(word: usize) -> Reg<u32> {
    SI.word(0x80 + 4 * word as u32)
}

#[doc(alias = "SICOMCSR_TCINT")]
const DONE: u32 = 1 << 31;
#[doc(alias = "SICOMCSR_TCINT_ENABLE")]
const DONE_ENABLE: u32 = 1 << 30;
#[doc(alias = "SICOMCSR_COMERR")]
const FAILED: u32 = 1 << 29;
#[doc(alias = "SICOMCSR_RDSTINT")]
const INPUT: u32 = 1 << 28;
#[doc(alias = "SICOMCSR_RDSTINT_ENABLE")]
const INPUT_ENABLE: u32 = 1 << 27;
#[doc(alias = "SICOMCSR_TSTART")]
const START: u32 = 1 << 0;

/// Longest packet in bytes.
pub const MAX_PACKET: usize = 128;

/// Answer to a packet.
#[derive(Clone, Copy, Debug)]
pub struct Reply<'a> {
    /// Problems, empty after a good transfer.
    pub errors: Errors,
    /// Received bytes. They are only meaningful after a good transfer.
    pub data: &'a [u8],
}

/// Function that receives the answer. It runs as an interrupt handler.
#[doc(alias = "SICallback")]
pub type Callback = Box<dyn FnOnce(Port, Reply<'_>) + Send>;

struct Packet {
    out: Vec<u8>,
    in_len: usize,
    callback: Callback,
}

#[derive(Default)]
struct PortState {
    kind: Option<Type>,
    kind_time: u64,
    last_transfer: u64,
    /// Packet that waits for the bus, and the earliest time to send it.
    queued: Option<(Packet, u64)>,
    on_type: Vec<fn(Port, Type)>,
    input: Option<[u32; 2]>,
    input_line: u32,
}

impl PortState {
    fn kind(&self) -> Type {
        self.kind.unwrap_or(Type::NO_RESPONSE)
    }
}

struct State {
    ports: [PortState; PORTS],
    active: Option<(Port, usize, Callback)>,
    poll: u32,
    rate: usize,
    handlers: Vec<fn()>,
}

const NEW_PORT: PortState = PortState {
    kind: None,
    kind_time: 0,
    last_transfer: 0,
    queued: None,
    on_type: Vec::new(),
    input: None,
    input_line: 0,
};

static STATE: IrqCell<State> = IrqCell::new(State {
    ports: [NEW_PORT; PORTS],
    active: None,
    poll: 0,
    rate: 0,
    handlers: Vec::new(),
});

const fn error_mask(port: Port) -> u32 {
    0x0f00_0000 >> (8 * port as u32)
}

impl State {
    fn port(&mut self, port: Port) -> &mut PortState {
        &mut self.ports[port as usize]
    }

    #[doc(alias = "__si_transfer")]
    fn start(&mut self, port: Port, packet: Packet) {
        // Writing the error bits back clears them.
        STATUS.modify(|v| v & error_mask(port));
        for (i, chunk) in packet.out.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            buffer(i).write(u32::from_be_bytes(word));
        }
        // A length of 128 is stored as zero.
        let (out_len, in_len) = (packet.out.len() as u32 & 0x7f, packet.in_len as u32 & 0x7f);
        CONTROL.modify(|v| {
            v & INPUT_ENABLE
                | DONE
                | DONE_ENABLE
                | out_len << 16
                | in_len << 8
                | (port as u32) << 1
                | START
        });
        self.active = Some((port, packet.in_len, packet.callback));
    }

    /// Sends the next packet whose time has come.
    #[doc(alias = "__si_transfernext")]
    fn start_next(&mut self, after: Port) {
        let now = system_ticks();
        for i in 1..=PORTS {
            let port = Port::ALL[(after as usize + i) % PORTS];
            let queued = &mut self.port(port).queued;
            if let Some((packet, _)) = queued.take_if(|(_, at)| now.wrapping_sub(*at) as i64 >= 0) {
                kernel::stop_timer(Timer::Serial(port));
                self.start(port, packet);
                return;
            }
        }
    }

    fn update_status(&mut self, port: Port) -> Errors {
        let status = Errors::from_bits_truncate(STATUS.read() >> (8 * (3 - port as u32)) & 0x3f);
        let state = self.port(port);
        if status.contains(Errors::NO_RESPONSE) && !state.kind().errors().contains(Errors::BUSY) {
            state.kind = Some(Type::NO_RESPONSE);
        }
        status
    }

    #[doc(alias = "SI_GetResponseRaw")]
    fn latch_input(&mut self, port: Port) -> bool {
        let ready = self.update_status(port).contains(Errors::INPUT_READY);
        if ready {
            let first = 12 * port as u32 + 4;
            self.port(port).input = Some([SI.word(first).read(), SI.word(first + 4).read()]);
        }
        ready
    }

    #[doc(alias = "SI_SetXY")]
    fn update_rate(&mut self) {
        let progressive = video::scan_mode() == video::ScanMode::Progressive;
        let (lines, count) = sampling(video::current_format(), progressive, self.rate);
        self.poll = self.poll & !0x03ff_ff00 | u32::from(lines) << 16 | u32::from(count) << 8;
        POLL.write(self.poll);
    }
}

/// Sends a packet and calls a function with the answer. `delay` is the time to
/// leave between the last transfer of this port and this one. Fails while the
/// port already has a packet to send.
///
/// # Panics
///
/// Panics when a length is zero or more than [`MAX_PACKET`].
#[doc(alias = "SI_Transfer")]
pub fn transfer(port: Port, out: &[u8], in_len: usize, delay: Duration, done: Callback) -> bool {
    let valid = 1..=MAX_PACKET;
    assert!(
        valid.contains(&out.len()) && valid.contains(&in_len),
        "packet length out of range"
    );
    let packet = Packet {
        out: Vec::from(out),
        in_len,
        callback: done,
    };
    STATE.with(|s| {
        if s.is_busy(port) {
            return false;
        }
        let now = system_ticks();
        let earliest = if delay.is_zero() {
            now
        } else {
            s.port(port)
                .last_transfer
                .wrapping_add(CLOCK.duration_to_ticks(delay))
        };
        let wait = earliest.wrapping_sub(now) as i64;
        if wait <= 0 && s.active.is_none() {
            s.start(port, packet);
        } else {
            s.port(port).queued = Some((packet, earliest));
            if wait > 0 {
                kernel::start_timer(Timer::Serial(port), wait as u64, 0);
            }
        }
        true
    })
}

impl State {
    fn is_busy(&self, port: Port) -> bool {
        self.ports[port as usize].queued.is_some()
            || self
                .active
                .as_ref()
                .is_some_and(|(active, ..)| *active == port)
    }
}

/// Sends a packet and waits for the answer, which fills `reply`.
///
/// # Panics
///
/// Panics in interrupt handlers, and for the same lengths as [`transfer`].
#[doc(alias = "SI_Sync")]
pub fn exchange(port: Port, out: &[u8], reply: &mut [u8], delay: Duration) -> Result<(), Errors> {
    kernel::assert_can_block();
    type Answer = IrqCell<Option<(Errors, Vec<u8>)>>;
    let shared: Arc<(WaitQueue, Answer)> = Arc::new((WaitQueue::new(), IrqCell::new(None)));
    let sender = shared.clone();
    let callback: Callback = Box::new(move |_, answer| {
        sender
            .1
            .with(|a| *a = Some((answer.errors, Vec::from(answer.data))));
        sender.0.broadcast();
    });
    if !transfer(port, out, reply.len(), delay, callback) {
        return Err(Errors::BUSY);
    }
    let (errors, data) = shared.0.wait_for(|| shared.1.with(Option::take));
    if !errors.is_empty() {
        return Err(errors);
    }
    reply.copy_from_slice(&data);
    Ok(())
}

/// Sends the packet of a port when its delay is over.
#[doc(alias = "__si_alarmhandler")]
pub(crate) fn send_queued(port: Port) {
    STATE.with(|s| {
        if s.active.is_none()
            && let Some((packet, _)) = s.port(port).queued.take()
        {
            s.start(port, packet);
        }
    });
}

#[doc(alias = "__si_completetransfer")]
fn on_transfer_done() {
    let mut data = [0; MAX_PACKET];
    let done = STATE.with(|s| {
        let status = STATUS.read();
        let failed = CONTROL.read() & FAILED != 0;
        CONTROL.modify(|v| (v | DONE) & !START);
        let (port, len, callback) = s.active.take()?;
        for (i, chunk) in data[..len].chunks_mut(4).enumerate() {
            chunk.copy_from_slice(&buffer(i).read().to_be_bytes()[..chunk.len()]);
        }
        let state = s.port(port);
        let now = system_ticks();
        state.last_transfer = now;
        let mut errors = Errors::empty();
        if failed {
            errors = Errors::from_bits_retain(status >> (8 * (3 - port as u32)) & 0x0f);
            if errors.contains(Errors::NO_RESPONSE) && !state.kind().errors().contains(Errors::BUSY)
            {
                state.kind = Some(Type::NO_RESPONSE);
            }
            if errors.is_empty() {
                errors = Errors::COLLISION;
            }
        } else {
            state.kind_time = now;
        }
        s.start_next(port);
        Some((port, len, callback, errors))
    });
    let Some((port, len, callback, errors)) = done else {
        return;
    };
    callback(
        port,
        Reply {
            errors,
            data: &data[..len],
        },
    );

    STATUS.modify(|v| v & error_mask(port));
    if STATE.with(|s| s.port(port).kind() == Type::BUSY && !s.is_busy(port)) {
        request_type(port);
    }
}

fn on_input() {
    let ready = STATE.with(|s| {
        let line = video::current_line() + 1;
        for port in Port::ALL {
            if s.latch_input(port) {
                s.port(port).input_line = line;
            }
        }
        // The devices answer one after another. Wait until all input of this
        // poll is there.
        let tolerance = s.poll >> 16 & 0x3ff;
        let complete = Port::ALL.into_iter().all(|port| {
            let polled = s.poll & 0x80 >> port as u32 != 0;
            let seen = s.ports[port as usize].input_line;
            !polled || seen != 0 && tolerance / 2 + seen >= line
        });
        if complete {
            for port in &mut s.ports {
                port.input_line = 0;
            }
        }
        complete.then(|| s.handlers.clone())
    });
    for handler in ready.into_iter().flatten() {
        handler();
    }
}

#[doc(alias = "__si_interrupthandler")]
fn on_irq(_: Irq) {
    let control = CONTROL.read();
    if control & DONE != 0 && control & DONE_ENABLE != 0 {
        on_transfer_done();
    }
    if control & INPUT != 0 && control & INPUT_ENABLE != 0 {
        on_input();
    }
}

/// Whether a transfer is in progress.
#[doc(alias = "SI_Busy")]
pub fn is_busy() -> bool {
    STATE.with(|s| s.active.is_some())
}

/// Whether a port has a packet to send or waits for the answer.
#[doc(alias = "SI_IsChanBusy")]
pub fn is_port_busy(port: Port) -> bool {
    STATE.with(|s| s.is_busy(port))
}

/// Lets the hardware read the given ports regularly.
#[doc(alias = "SI_EnablePolling")]
pub fn enable_polling(ports: PortSet) {
    STATE.with(|s| {
        let enable = ports.bits() >> 24 & 0xf0;
        s.poll = s.poll & !(enable >> 4) | enable;
        send_commands();
        POLL.write(s.poll);
    });
}

/// Stops the regular reads.
#[doc(alias = "SI_DisablePolling")]
pub fn disable_polling(ports: PortSet) {
    STATE.with(|s| {
        s.poll &= !(ports.bits() >> 24 & 0xf0);
        POLL.write(s.poll);
    });
}

/// Sets the command that the hardware sends to a polled device.
#[doc(alias = "SI_SetCommand")]
pub fn set_command(port: Port, command: u32) {
    SI.word(12 * port as u32).write(command);
}

/// Command that was set last.
#[doc(alias = "SI_GetCommand")]
pub fn command(port: Port) -> u32 {
    SI.word(12 * port as u32).read()
}

/// Makes changed commands take effect.
#[doc(alias = "SI_TransferCommands")]
pub fn send_commands() {
    STATUS.write(0x8000_0000);
}

/// Status of a port.
#[doc(alias = "SI_GetStatus")]
pub fn status(port: Port) -> Errors {
    STATE.with(|s| s.update_status(port))
}

/// Takes the newest input of a polled device, if there is any.
#[doc(alias = "SI_GetResponse")]
pub fn take_input(port: Port) -> Option<[u32; 2]> {
    STATE.with(|s| {
        s.latch_input(port);
        s.port(port).input.take()
    })
}

/// Sets how often devices are read, from 0 (once per field) to 11 (most often).
#[doc(alias = "SI_SetSamplingRate")]
pub fn set_sampling_rate(rate: usize) {
    STATE.with(|s| {
        s.rate = rate.min(11);
        s.update_rate();
    });
}

/// Adapts the sampling to the current video mode.
#[doc(alias = "SI_RefreshSamplingRate")]
pub fn refresh_sampling_rate() {
    STATE.with(State::update_rate);
}

/// Calls a function whenever all polled devices have sent input. It runs as an
/// interrupt handler.
#[doc(alias = "SI_RegisterPollingHandler")]
#[doc(alias = "RDSTHandler")]
pub fn add_input_handler(handler: fn()) {
    STATE.with(|s| {
        if !s
            .handlers
            .iter()
            .any(|h| core::ptr::fn_addr_eq(*h, handler))
        {
            s.handlers.push(handler);
        }
        s.set_input_interrupt(true);
    });
}

/// Undoes [`add_input_handler`].
#[doc(alias = "SI_UnregisterPollingHandler")]
pub fn remove_input_handler(handler: fn()) {
    STATE.with(|s| {
        s.handlers.retain(|h| !core::ptr::fn_addr_eq(*h, handler));
        if s.handlers.is_empty() {
            s.set_input_interrupt(false);
        }
    });
}

impl State {
    #[doc(alias = "SI_EnablePollingInterrupt")]
    fn set_input_interrupt(&mut self, on: bool) {
        for port in &mut self.ports {
            port.input_line = 0;
        }
        let enable = if on { INPUT_ENABLE } else { 0 };
        CONTROL.modify(|v| v & !(INPUT_ENABLE | DONE | START) | enable);
    }
}

fn request_type(port: Port) {
    transfer(port, &[0], 3, Duration::from_micros(65), Box::new(on_type));
}

fn type_from(reply: Reply<'_>) -> Type {
    let mut bytes = [0; 4];
    bytes[..3].copy_from_slice(&reply.data[..3]);
    Type::from_bits_retain(u32::from_be_bytes(bytes) | reply.errors.bits())
}

/// Receives the type of a device, and binds wireless receivers to their
/// controller.
#[doc(alias = "__si_gettypecallback")]
fn on_type(port: Port, reply: Reply<'_>) {
    let kind = type_from(reply);
    STATE.with(|s| {
        let state = s.port(port);
        state.kind = Some(kind);
        state.kind_time = system_ticks();
    });

    let failed = kind.errors().intersects(Errors::FAILURE);
    let wireless = kind.contains(Type::WIRELESS) && !kind.contains(Type::INFRARED);
    let own = kind.intersection(Type::WIRELESS_TYPE_ID).bits();
    let mut remembered = 0;
    if !failed && kind.is_gamecube() && wireless {
        let saved = u32::from(system::settings().wireless_id(port as usize)) << 8;
        let bound = saved & Type::ID_FIXED.bits() != 0;
        if kind.contains(Type::ID_FIXED) {
            if saved & Type::WIRELESS_TYPE_ID.bits() == own {
                return type_known(port, kind);
            }
            remembered = if bound {
                saved
            } else {
                Type::ID_FIXED.bits() | own
            };
        } else if kind.contains(Type::RECEIVED) {
            remembered = Type::ID_FIXED.bits() | own;
        }
    }
    system::update_settings(|s| s.set_wireless_id(port as usize, (remembered >> 8) as u16));
    if remembered == 0 {
        return type_known(port, kind);
    }
    STATE.with(|s| s.port(port).kind = Some(Type::BUSY));
    let [_, a, b, _] = remembered.to_be_bytes();
    transfer(port, &[0x4e, a, b], 3, Duration::ZERO, Box::new(on_type));
}

#[doc(alias = "__si_calltypandstatuscallback")]
fn type_known(port: Port, kind: Type) {
    for callback in STATE.with(|s| core::mem::take(&mut s.port(port).on_type)) {
        callback(port, kind);
    }
}

/// Type of the device in a port. The device is asked again when the last answer
/// is too old, and the type is [`Type::BUSY`] until it answers.
#[doc(alias = "SI_GetType")]
pub fn device_type(port: Port) -> Type {
    const RECENT: Duration = Duration::from_millis(50);
    const OLD: Duration = Duration::from_millis(75);
    let _guard = interrupt::disable();
    let (kind, ask) = STATE.with(|s| {
        let now = system_ticks();
        let polled = s.poll & 0x80 >> port as u32 != 0;
        let state = s.port(port);
        let kind = state.kind.unwrap_or(Type::NO_RESPONSE);
        let age = now.wrapping_sub(state.kind_time);
        let answered = kind != Type::NO_RESPONSE;
        if polled && answered {
            state.kind_time = now;
            return (kind, false);
        }
        if !polled && answered && age <= CLOCK.duration_to_ticks(RECENT) {
            return (kind, false);
        }
        state.kind = Some(Type::BUSY);
        state.kind_time = now;
        let usable = !polled && age <= CLOCK.duration_to_ticks(OLD);
        (if usable { kind } else { Type::BUSY }, true)
    });
    if ask {
        request_type(port);
    }
    kind
}

/// Calls a function with the type of the device in a port as soon as it is
/// known.
#[doc(alias = "SI_GetTypeAsync")]
pub fn when_type_known(port: Port, callback: fn(Port, Type)) {
    let _guard = interrupt::disable();
    let kind = device_type(port);
    let waits = STATE.with(|s| {
        let state = s.port(port);
        let busy = state.kind().errors().contains(Errors::BUSY);
        if busy {
            state.on_type.push(callback);
        }
        busy
    });
    if !waits {
        callback(port, kind);
    }
}

/// Finds out what is plugged into a port.
#[doc(alias = "SI_Probe")]
pub fn probe(port: Port) -> Result<DeviceType, Errors> {
    DeviceType::decode(device_type(port))
}

/// Resets the interface and asks all ports for their devices.
#[doc(alias = "__si_init")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn init() {
    STATE.with(|s| s.poll = 0);
    set_sampling_rate(0);
    while CONTROL.read() & START != 0 {}
    CONTROL.write(DONE);
    // Lets the EXI bus run at 32 MHz.
    EXI_CLOCK_LOCK.modify(|v| v & !0x8000_0000);
    irq::set_handler(Irq::PiSi, Some(on_irq));
    irq::enable(IrqMask::PI_SI);
    for port in Port::ALL {
        device_type(port);
    }
}
