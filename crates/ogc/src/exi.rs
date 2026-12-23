// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Expansion interface: the serial bus of memory cards, the real time clock and
//! the adapters in the memory card slots and serial ports.
//!
//! Lock a device with [`lock`], select it with [`Bus::select`], and transfer data
//! with the [`Selected`] device.

use alloc::vec::Vec;
use core::time::Duration;

use ogc_core::sched::Match;
use ogc_hw::interrupt::{self, IrqCell, in_exception};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mmio::{Block, Reg};
use ogc_hw::{cache, mem};

use crate::kernel::{self, queue};
use crate::time::{self, CLOCK};

/// One of the three buses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Channel {
    /// Memory card slot A and the devices inside of the console.
    #[doc(alias = "EXI_CHANNEL_0")]
    Zero = 0,
    /// Memory card slot B.
    #[doc(alias = "EXI_CHANNEL_1")]
    One = 1,
    /// Serial port 2.
    #[doc(alias = "EXI_CHANNEL_2")]
    Two = 2,
}

/// Number of buses.
#[doc(alias = "EXI_CHANNEL_MAX")]
#[doc(alias = "EXI_MAX_CHANNELS")]
pub const CHANNELS: usize = 3;

/// Number of devices per bus.
#[doc(alias = "EXI_DEVICE_MAX")]
#[doc(alias = "EXI_MAX_DEVICES")]
pub const DEVICES: usize = 3;

impl Channel {
    /// All buses in order.
    pub const ALL: [Channel; CHANNELS] = [Channel::Zero, Channel::One, Channel::Two];

    const fn regs(self) -> Regs {
        // SAFETY: transfers only touch buffers that callers lend until the end of
        // the transfer.
        #[allow(unsafe_code)]
        let block = unsafe { Block::new(mem::IO_EXI + 0x14 * self as u32) };
        Regs {
            status: block.word(0),
            address: block.word(4),
            length: block.word(8),
            control: block.word(12),
            data: block.word(16),
        }
    }

    const fn irq(self, first: IrqMask) -> IrqMask {
        IrqMask::from_bits_truncate(first.bits() >> (3 * self as u32))
    }
}

/// Chip select line of a bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Device {
    /// Whatever is in the memory card slot.
    #[doc(alias = "EXI_DEVICE_0")]
    Zero = 0,
    /// On the first bus, the chip with the clock, the settings and the fonts.
    #[doc(alias = "EXI_DEVICE_1")]
    One = 1,
    /// On the first bus, the device in serial port 1.
    #[doc(alias = "EXI_DEVICE_2")]
    Two = 2,
}

/// Clock rate of a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Speed {
    #[doc(alias = "EXI_SPEED1MHZ")]
    Mhz1 = 0,
    #[doc(alias = "EXI_SPEED2MHZ")]
    Mhz2 = 1,
    #[doc(alias = "EXI_SPEED4MHZ")]
    Mhz4 = 2,
    #[doc(alias = "EXI_SPEED8MHZ")]
    Mhz8 = 3,
    #[doc(alias = "EXI_SPEED16MHZ")]
    Mhz16 = 4,
    #[doc(alias = "EXI_SPEED32MHZ")]
    Mhz32 = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Mode {
    #[doc(alias = "EXI_READ")]
    Read = 0,
    #[doc(alias = "EXI_WRITE")]
    Write = 1,
    #[doc(alias = "EXI_READWRITE")]
    Exchange = 2,
}

/// Identifiers that official memory cards report, by size.
pub mod id {
    /// 59 blocks.
    #[doc(alias = "EXI_MEMCARD59")]
    pub const MEMORY_CARD_59: u32 = 0x04;
    /// 123 blocks.
    #[doc(alias = "EXI_MEMCARD123")]
    pub const MEMORY_CARD_123: u32 = 0x08;
    /// 251 blocks.
    #[doc(alias = "EXI_MEMCARD251")]
    pub const MEMORY_CARD_251: u32 = 0x10;
    /// 507 blocks.
    #[doc(alias = "EXI_MEMCARD507")]
    pub const MEMORY_CARD_507: u32 = 0x20;
    /// 1019 blocks.
    #[doc(alias = "EXI_MEMCARD1019")]
    pub const MEMORY_CARD_1019: u32 = 0x40;
    /// 2043 blocks.
    #[doc(alias = "EXI_MEMCARD2043")]
    pub const MEMORY_CARD_2043: u32 = 0x80;
}

/// Function that is called about a device. It may run as an interrupt handler.
#[doc(alias = "EXICallback")]
pub type Callback = fn(Channel, Device);

struct Regs {
    status: Reg<u32>,
    address: Reg<u32>,
    length: Reg<u32>,
    control: Reg<u32>,
    data: Reg<u32>,
}

#[doc(alias = "EXI_EXI_IRQ")]
const STATUS_EXI: u32 = 0x0002;
#[doc(alias = "EXI_TC_IRQ")]
const STATUS_TC: u32 = 0x0008;
#[doc(alias = "EXI_EXT_IRQ")]
const STATUS_EXT: u32 = 0x0800;
#[doc(alias = "EXI_EXT_BIT")]
const STATUS_INSERTED: u32 = 0x1000;
const STATUS_KEEP: u32 = 0x0405;

impl Regs {
    #[doc(alias = "__exi_clearirqs")]
    fn acknowledge(&self, cause: u32) {
        self.status
            .modify(|v| v & !(STATUS_EXI | STATUS_TC | STATUS_EXT) | cause);
    }

    fn is_busy(&self) -> bool {
        self.control.read() & 1 != 0
    }

    fn selected(&self) -> Device {
        match self.status.read() >> 7 & 7 {
            4 => Device::Two,
            2 => Device::One,
            _ => Device::Zero,
        }
    }
}

/// Time to wait after a card was inserted.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy)]
struct State {
    owner: Option<Device>,
    selected: bool,
    /// Someone wants to know when the card is removed.
    attached: bool,
    on_interrupt: Option<Callback>,
    on_removal: Option<Callback>,
    /// Identifier of the card, and `inserted` at the time it was read.
    id: Option<(u32, u64)>,
    /// Time at which the card showed up.
    inserted: Option<u64>,
}

struct Shared {
    channels: [State; CHANNELS],
    waiting: Vec<(Channel, Device, Callback)>,
    serial_port_1: Option<u32>,
}

static STATE: IrqCell<Shared> = IrqCell::new(Shared {
    channels: [State {
        owner: None,
        selected: false,
        attached: false,
        on_interrupt: None,
        on_removal: None,
        id: None,
        inserted: None,
    }; CHANNELS],
    waiting: Vec::new(),
    serial_port_1: None,
});

impl Shared {
    fn channel(&mut self, channel: Channel) -> &mut State {
        &mut self.channels[channel as usize]
    }

    /// Device interrupts only get through while the bus is free.
    #[doc(alias = "__exi_setinterrupts")]
    fn update_mask(&mut self, channel: Channel) {
        let [zero, one, two] = &self.channels;
        let (mask, wanted) = match channel {
            // The device in serial port 2 raises its interrupt on the first bus.
            Channel::Zero | Channel::Two => (
                IrqMask::EXI0_EXI | IrqMask::EXI2_EXI,
                zero.owner.is_none() && (zero.on_interrupt.or(two.on_interrupt)).is_some(),
            ),
            Channel::One => (
                IrqMask::EXI1_EXI,
                one.owner.is_none() && one.on_interrupt.is_some(),
            ),
        };
        if wanted {
            irq::enable(mask);
        } else {
            irq::mask(mask);
        }
        if channel == Channel::Two {
            if two.owner.is_none() && irq::handler(Irq::PiDebug).is_some() {
                irq::enable(IrqMask::PI_DEBUG);
            } else {
                irq::mask(IrqMask::PI_DEBUG);
            }
        }
    }

    /// Whether a card is in the slot and had time to settle.
    #[doc(alias = "__exi_probe")]
    fn probe(&mut self, channel: Channel) -> bool {
        if channel == Channel::Two {
            return true;
        }
        let regs = channel.regs();
        let state = self.channel(channel);
        let status = regs.status.read();
        if state.attached {
            let present = status & STATUS_INSERTED != 0 && status & STATUS_EXT == 0;
            if !present {
                (state.id, state.inserted) = (None, None);
            }
            return present;
        }
        if status & STATUS_EXT != 0 {
            regs.acknowledge(STATUS_EXT);
            (state.id, state.inserted) = (None, None);
        }
        if status & STATUS_INSERTED == 0 {
            (state.id, state.inserted) = (None, None);
            return false;
        }
        let now = time::ticks();
        let inserted = *state.inserted.get_or_insert(now);
        now.wrapping_sub(inserted) as i64 >= CLOCK.duration_to_ticks(SETTLE) as i64
    }

    fn attach(&mut self, channel: Channel, on_removal: Option<Callback>) -> bool {
        if self.channel(channel).attached || !self.probe(channel) {
            return false;
        }
        channel.regs().acknowledge(STATUS_EXI);
        let state = self.channel(channel);
        state.on_removal = on_removal;
        state.attached = true;
        if channel != Channel::Two {
            irq::enable(channel.irq(IrqMask::EXI0_EXT));
        }
        true
    }
}

/// Exclusive use of a device. Dropping it releases the bus.
#[doc(alias = "EXI_FLAG_LOCKED")]
#[must_use = "the bus is released when this is dropped"]
#[derive(Debug)]
pub struct Bus {
    channel: Channel,
    device: Device,
}

/// Waits until the bus is free and locks it.
///
/// # Panics
///
/// Panics in interrupt handlers, which can use [`try_lock`].
#[doc(alias = "EXI_LockSync")]
#[track_caller]
pub fn lock(channel: Channel, device: Device) -> Bus {
    kernel::assert_can_block();
    let guard = interrupt::disable();
    loop {
        if let Some(bus) = try_lock(channel, device) {
            return bus;
        }
        kernel::block(queue::EXI, channel as usize, &guard);
    }
}

/// Locks the bus if it is free.
pub fn try_lock(channel: Channel, device: Device) -> Option<Bus> {
    STATE.with(|s| {
        let state = s.channel(channel);
        if state.owner.is_some() {
            return None;
        }
        state.owner = Some(device);
        s.update_mask(channel);
        Some(Bus { channel, device })
    })
}

/// Same as [`try_lock`], and calls a function once when the bus is released if it
/// is not free now. The function runs with interrupts off.
#[doc(alias = "EXI_Lock")]
pub fn try_lock_or_notify(channel: Channel, device: Device, released: Callback) -> Option<Bus> {
    let _guard = interrupt::disable();
    let bus = try_lock(channel, device);
    if bus.is_none() {
        STATE.with(|s| s.waiting.push((channel, device, released)));
    }
    bus
}

impl Drop for Bus {
    #[doc(alias = "EXI_Unlock")]
    fn drop(&mut self) {
        let _guard = interrupt::disable();
        let next = STATE.with(|s| {
            s.channel(self.channel).owner = None;
            s.update_mask(self.channel);
            let at = s
                .waiting
                .iter()
                .position(|(channel, ..)| *channel == self.channel)?;
            Some(s.waiting.remove(at))
        });
        if let Some((channel, device, released)) = next {
            released(channel, device);
        }
        kernel::wake(queue::EXI, Match::Value(self.channel as usize), usize::MAX);
    }
}

impl Bus {
    /// Bus of the device.
    pub fn channel(&self) -> Channel {
        self.channel
    }

    /// The device that this lock is for.
    pub fn device(&self) -> Device {
        self.device
    }

    /// Selects the device. Fails when the memory card slot is empty.
    #[doc(alias = "EXI_Select")]
    pub fn select(&mut self, speed: Speed) -> Option<Selected<'_>> {
        self.start(speed, 0x80 << self.device as u32)
    }

    /// Prepares the clock without selecting the device, which SD cards need while
    /// they start up.
    #[doc(alias = "EXI_SelectSD")]
    pub fn select_none(&mut self, speed: Speed) -> Option<Selected<'_>> {
        self.start(speed, 0)
    }

    fn start(&mut self, speed: Speed, chip: u32) -> Option<Selected<'_>> {
        STATE.with(|s| {
            let slot = self.channel != Channel::Two && self.device == Device::Zero;
            if slot && !s.channel(self.channel).attached && !s.probe(self.channel) {
                return None;
            }
            let state = s.channel(self.channel);
            state.selected = true;
            let status = self.channel.regs().status;
            status.modify(|v| v & STATUS_KEEP | chip | (speed as u32) << 4);
            if state.attached && self.channel != Channel::Two {
                irq::mask(self.channel.irq(IrqMask::EXI0_EXT));
            }
            Some(Selected { bus: self })
        })
    }
}

/// Error for a transfer to a memory card that was removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Removed;

impl core::fmt::Display for Removed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the device was removed")
    }
}

impl core::error::Error for Removed {}

/// Selected device, ready for transfers. Dropping it ends the selection.
#[doc(alias = "EXI_FLAG_SELECT")]
#[derive(Debug)]
pub struct Selected<'a> {
    bus: &'a mut Bus,
}

impl Selected<'_> {
    #[doc(alias = "EXI_Imm")]
    #[doc(alias = "EXI_Sync")]
    fn immediate(&mut self, bytes: &mut [u8], mode: Mode) {
        let regs = self.bus.channel.regs();
        let mut word = [if mode == Mode::Read { 0xff } else { 0 }; 4];
        if mode != Mode::Read {
            word[..bytes.len()].copy_from_slice(bytes);
        }
        regs.data.write(u32::from_be_bytes(word));
        regs.control
            .write((bytes.len() as u32 - 1) << 4 | (mode as u32) << 2 | 1);
        while regs.is_busy() {
            core::hint::spin_loop();
        }
        if mode != Mode::Write {
            bytes.copy_from_slice(&regs.data.read().to_be_bytes()[..bytes.len()]);
        }
    }

    /// Transfers whole cache lines. The thread sleeps in the meantime.
    #[doc(alias = "EXI_Dma")]
    fn dma(&mut self, address: u32, len: usize, mode: Mode) {
        let regs = self.bus.channel.regs();
        let guard = interrupt::disable();
        let sleep = !in_exception();
        if sleep {
            regs.acknowledge(STATUS_TC);
            irq::enable(tc_mask(self.bus.channel));
        }
        regs.address.write(address);
        regs.length.write(len as u32);
        regs.control.write((mode as u32) << 2 | 3);
        while regs.is_busy() {
            if sleep {
                kernel::block(queue::EXI, DMA_TOKEN | self.bus.channel as usize, &guard);
            }
        }
    }

    /// Sends bytes.
    #[doc(alias = "EXI_ImmEx")]
    #[doc(alias = "EXI_Transfer")]
    pub fn write(&mut self, data: &[u8]) {
        let (head, lines, tail) = split(data.as_ptr().addr(), data.len());
        self.write_small(&data[..head]);
        let middle = &data[head..head + lines];
        if !middle.is_empty() {
            cache::store_slice(middle);
            self.dma(mem::physical_address(middle.as_ptr()), lines, Mode::Write);
        }
        self.write_small(&data[data.len() - tail..]);
    }

    fn write_small(&mut self, data: &[u8]) {
        for chunk in data.chunks(4) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            self.immediate(&mut word[..chunk.len()], Mode::Write);
        }
    }

    /// Receives bytes.
    pub fn read(&mut self, data: &mut [u8]) {
        let (head, lines, tail) = split(data.as_ptr().addr(), data.len());
        let (first, rest) = data.split_at_mut(head);
        let (middle, last) = rest.split_at_mut(lines);
        debug_assert_eq!(last.len(), tail);
        for chunk in first.chunks_mut(4) {
            self.immediate(chunk, Mode::Read);
        }
        if !middle.is_empty() {
            cache::invalidate(middle);
            self.dma(mem::physical_address(middle.as_ptr()), lines, Mode::Read);
        }
        for chunk in last.chunks_mut(4) {
            self.immediate(chunk, Mode::Read);
        }
    }

    /// Sends bytes and replaces them with the ones received at the same time.
    pub fn exchange(&mut self, data: &mut [u8]) {
        for chunk in data.chunks_mut(4) {
            self.immediate(chunk, Mode::Exchange);
        }
    }

    /// Sends a 32-bit command, most significant byte first.
    pub fn command(&mut self, command: u32) {
        self.write_small(&command.to_be_bytes());
    }

    /// Receives a 32-bit value.
    pub fn read_word(&mut self) -> u32 {
        let mut word = [0; 4];
        self.immediate(&mut word, Mode::Read);
        u32::from_be_bytes(word)
    }

    /// Ends the selection and reports whether the device is still there.
    #[doc(alias = "EXI_Deselect")]
    pub fn finish(self) -> Result<(), Removed> {
        let channel = self.bus.channel;
        let slot = channel != Channel::Two && self.bus.device == Device::Zero;
        drop(self);
        if !slot || STATE.with(|s| s.probe(channel)) {
            Ok(())
        } else {
            Err(Removed)
        }
    }
}

impl Drop for Selected<'_> {
    fn drop(&mut self) {
        STATE.with(|s| {
            let channel = self.bus.channel;
            let state = s.channel(channel);
            state.selected = false;
            channel.regs().status.modify(|v| v & STATUS_KEEP);
            if state.attached && channel != Channel::Two {
                irq::enable(channel.irq(IrqMask::EXI0_EXT));
            }
        });
    }
}

/// Splits a buffer into bytes before the first full cache line, full lines, and
/// bytes after them. Short buffers have no lines, because the setup of a DMA
/// transfer takes longer.
fn split(address: usize, len: usize) -> (usize, usize, usize) {
    let head = address.wrapping_neg() % cache::LINE;
    if len < head + cache::LINE {
        return (len, 0, 0);
    }
    let lines = (len - head) / cache::LINE * cache::LINE;
    (head, lines, len - head - lines)
}

const DMA_TOKEN: usize = 0x100;

const fn tc_mask(channel: Channel) -> IrqMask {
    match channel {
        Channel::Zero => IrqMask::EXI0_TC,
        Channel::One => IrqMask::EXI1_TC,
        Channel::Two => IrqMask::EXI2_TC,
    }
}

bitflags::bitflags! {
    /// What a bus is doing.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Flags: u32 {
        /// A device is selected.
        const SELECTED = 0x04;
        /// Someone watches for the removal of the card.
        #[doc(alias = "EXI_FLAG_ATTACH")]
        const ATTACHED = 0x08;
        /// The bus is locked.
        const LOCKED = 0x10;
    }
}

/// State of a bus.
#[doc(alias = "EXI_GetState")]
pub fn state(channel: Channel) -> Flags {
    STATE.with(|s| {
        let state = s.channel(channel);
        let mut flags = Flags::empty();
        flags.set(Flags::SELECTED, state.selected);
        flags.set(Flags::ATTACHED, state.attached);
        flags.set(Flags::LOCKED, state.owner.is_some());
        flags
    })
}

/// Asks a device for its identifier. Fails when the slot is empty or the bus is
/// in use.
#[doc(alias = "EXI_GetID")]
pub fn device_id(channel: Channel, device: Device) -> Option<u32> {
    if channel == Channel::Zero
        && device == Device::Two
        && let Some(id) = STATE.with(|s| s.serial_port_1)
    {
        return Some(id);
    }
    if channel == Channel::Two || device != Device::Zero {
        return read_id(channel, device);
    }

    let inserted = STATE.with(|s| {
        if !s.probe(channel) {
            return Err(None);
        }
        let state = s.channel(channel);
        let inserted = state.inserted;
        if let Some((id, at)) = state.id
            && Some(at) == inserted
        {
            return Err(Some(id));
        }
        if s.attach(channel, None) {
            Ok(inserted)
        } else {
            Err(None)
        }
    });
    let inserted = match inserted {
        Ok(inserted) => inserted,
        Err(known) => return known,
    };
    let id = read_id(channel, device);
    detach(channel);
    STATE.with(|s| {
        let state = s.channel(channel);
        let id = id.filter(|_| state.inserted == inserted)?;
        state.id = inserted.map(|at| (id, at));
        Some(id)
    })
}

fn read_id(channel: Channel, device: Device) -> Option<u32> {
    let mut bus = try_lock(channel, device)?;
    let mut selected = bus.select(Speed::Mhz1)?;
    selected.write(&[0, 0]);
    Some(selected.read_word())
}

/// Result of [`probe`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// A device is ready.
    Ready,
    /// A device was just inserted, or its bus is in use. Try again later.
    Busy,
    /// The slot is empty.
    Empty,
}

/// Checks a memory card slot.
#[doc(alias = "EXI_Probe")]
#[doc(alias = "EXI_ProbeEx")]
pub fn probe(channel: Channel) -> Presence {
    let (settled, known) = STATE.with(|s| (s.probe(channel), s.channel(channel).id.is_some()));
    if settled && (known || channel == Channel::Two || device_id(channel, Device::Zero).is_some()) {
        Presence::Ready
    } else if STATE.with(|s| s.channel(channel).inserted.is_some()) {
        Presence::Busy
    } else {
        Presence::Empty
    }
}

/// Forgets what is known about the memory card slots and checks them again.
#[doc(alias = "EXI_ProbeReset")]
pub fn reset_probe() {
    STATE.with(|s| {
        for channel in [Channel::Zero, Channel::One] {
            let state = s.channel(channel);
            (state.id, state.inserted) = (None, None);
            s.probe(channel);
            // Cards that were there before the program started have settled.
            let settle = CLOCK.duration_to_ticks(SETTLE);
            let state = s.channel(channel);
            state.inserted = state.inserted.map(|at| at.wrapping_sub(settle));
        }
    });
}

/// Calls a function when the device is removed from its slot. Fails when no
/// device is ready or someone else does this.
#[doc(alias = "EXI_Attach")]
pub fn attach(channel: Channel, removed: Option<Callback>) -> bool {
    probe(channel);
    STATE.with(|s| s.channel(channel).id.is_some() && s.attach(channel, removed))
}

/// Undoes [`attach`]. Fails while the device is locked.
#[doc(alias = "EXI_Detach")]
pub fn detach(channel: Channel) -> bool {
    STATE.with(|s| {
        let state = s.channel(channel);
        if state.attached {
            if state.owner == Some(Device::Zero) {
                return false;
            }
            state.attached = false;
            if channel != Channel::Two {
                irq::mask(channel.irq(IrqMask::EXI0_EXI | IrqMask::EXI0_EXT));
            }
        }
        true
    })
}

/// Sets the function that serves interrupts of the devices on a bus, and returns
/// the one before.
#[doc(alias = "EXI_RegisterEXICallback")]
pub fn set_interrupt_handler(channel: Channel, handler: Option<Callback>) -> Option<Callback> {
    STATE.with(|s| {
        let old = core::mem::replace(&mut s.channel(channel).on_interrupt, handler);
        let masked = if channel == Channel::Two {
            Channel::Zero
        } else {
            channel
        };
        s.update_mask(masked);
        old
    })
}

fn channel_of(irq: Irq) -> Channel {
    Channel::ALL[irq.exi_channel().unwrap_or(0)]
}

fn on_interrupt(irq: Irq) {
    let channel = channel_of(irq);
    let device = channel.regs().selected();
    channel.regs().acknowledge(STATUS_EXI);
    if let Some(handler) = STATE.with(|s| s.channel(channel).on_interrupt) {
        handler(channel, device);
    }
}

fn on_transfer_complete(irq: Irq) {
    let channel = channel_of(irq);
    irq::mask(irq.mask());
    channel.regs().acknowledge(STATUS_TC);
    kernel::wake(queue::EXI, Match::Value(DMA_TOKEN | channel as usize), 1);
}

fn on_removal(irq: Irq) {
    let channel = channel_of(irq);
    let device = channel.regs().selected();
    irq::mask(channel.irq(IrqMask::EXI0_EXI | IrqMask::EXI0_EXT));
    channel.regs().acknowledge(STATUS_EXT);
    let handler = STATE.with(|s| {
        let state = s.channel(channel);
        state.attached = false;
        state.on_removal.take()
    });
    if let Some(handler) = handler {
        handler(channel, device);
    }
}

/// Resets the buses and takes over their interrupts.
#[doc(alias = "__exi_init")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
pub(crate) fn init() {
    for channel in Channel::ALL {
        while channel.regs().is_busy() {}
    }
    irq::mask(IrqMask::EXI);
    for channel in Channel::ALL {
        channel.regs().status.write(0);
    }
    Channel::Zero.regs().status.write(0x2000);
    for (irq, handler) in [
        (Irq::Exi0Exi, on_interrupt as irq::Handler),
        (Irq::Exi0Tc, on_transfer_complete),
        (Irq::Exi0Ext, on_removal),
        (Irq::Exi1Exi, on_interrupt),
        (Irq::Exi1Tc, on_transfer_complete),
        (Irq::Exi1Ext, on_removal),
        (Irq::Exi2Exi, on_interrupt),
        (Irq::Exi2Tc, on_transfer_complete),
    ] {
        irq::set_handler(irq, Some(handler));
    }
    let id = device_id(Channel::Zero, Device::Two);
    STATE.with(|s| s.serial_port_1 = id.filter(|id| *id != 0));
    reset_probe();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_split_at_cache_lines() {
        assert_eq!(split(0x1000, 64), (0, 64, 0));
        assert_eq!(split(0x1000, 31), (31, 0, 0));
        assert_eq!(split(0x1010, 40), (40, 0, 0));
        assert_eq!(split(0x1010, 100), (16, 64, 20));
        assert_eq!(split(0x101f, 33), (1, 32, 0));
    }

    #[test]
    fn a_bus_has_one_owner() {
        fn released(_: Channel, _: Device) {}
        let bus = try_lock(Channel::Two, Device::One).unwrap();
        assert!(try_lock(Channel::Two, Device::Zero).is_none());
        assert!(try_lock_or_notify(Channel::Two, Device::Zero, released).is_none());
        assert_eq!(state(Channel::Two), Flags::LOCKED);
        drop(bus);
        assert_eq!(state(Channel::Two), Flags::empty());
        assert!(try_lock(Channel::Two, Device::Zero).is_some());
    }
}
