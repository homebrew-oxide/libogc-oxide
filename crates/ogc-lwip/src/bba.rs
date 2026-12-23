// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Broadband adapter of the GameCube.
//!
//! [`Adapter`] drives the MX98730EC through an [`Exi`] bus and is a [`Link`]. The
//! adapter raises the EXI interrupt of channel 2 when it needs a call of
//! [`Link::poll`].

use alloc::collections::VecDeque;
use core::time::Duration;

use crate::addr::MacAddress;
use crate::{Error, Layer, Link, Packet};

/// ID that the adapter has on the EXI bus.
#[doc(alias = "BBA_EXI_CID")]
pub const EXI_ID: u32 = 0x0402_0200;

/// Connection to the adapter: channel 0, device 2, at 32 MHz.
pub trait Exi {
    /// ID of the device, or `None` if there is no device.
    fn device_id(&mut self) -> Option<u32>;

    /// Selects the device, sends `header`, receives `data`, waits for `hold`, and
    /// deselects the device.
    fn read(&mut self, header: &[u8], data: &mut [u8], hold: Duration);

    /// Selects the device, sends `header` and `data`, and deselects the device.
    fn write(&mut self, header: &[u8], data: &[u8]);

    /// Lets time pass.
    fn delay(&mut self, duration: Duration);
}

/// Registers of the EXI interface.
mod command {
    pub const REVISION: u8 = 0x01;
    pub const INTERRUPT_MASK: u8 = 0x02;
    pub const INTERRUPT_STATUS: u8 = 0x03;
    pub const DEVICE_ID: u8 = 0x04;
    pub const START: u8 = 0x05;
    pub const CHALLENGE: u8 = 0x08;
    pub const RESPONSE: u8 = 0x09;
    pub const INIT: u8 = 0x0f;
}

/// Registers of the Ethernet controller.
mod register {
    pub const NETWORK_CONTROL_A: u16 = 0x00;
    pub const NETWORK_CONTROL_B: u16 = 0x01;
    pub const RECEIVE_THRESHOLD: u16 = 0x03;
    pub const INTERRUPT_MASK: u16 = 0x08;
    pub const INTERRUPT_STATUS: u16 = 0x09;
    pub const BOUNDARY_PAGE: u16 = 0x0a;
    pub const TRANSMIT_LOW_BOUNDARY: u16 = 0x0c;
    pub const RECEIVE_INTERRUPT_TIMER: u16 = 0x14;
    pub const RECEIVE_WRITE_PAGE: u16 = 0x16;
    pub const RECEIVE_READ_PAGE: u16 = 0x18;
    pub const RECEIVE_HIGH_BOUNDARY: u16 = 0x1a;
    pub const MAC_ADDRESS: u16 = 0x20;
    pub const NWAY_STATUS: u16 = 0x31;
    pub const TRANSMIT_FIFO: u16 = 0x48;
    pub const MISC_2: u16 = 0x50;
    pub const UNKNOWN_5B: u16 = 0x5b;
    pub const NWAY_CONFIG: u16 = 0x5c;
    pub const NWAY_MODE: u16 = 0x5e;
    /// Modes that the other end of the cable has.
    pub const NWAY_PEER: u16 = 0x5f;
    pub const UNKNOWN_60: u16 = 0x60;
}

const RESET: u8 = 0x01;
const START_TRANSMIT_FIFO: u8 = 0x04;
const START_RECEIVE: u8 = 0x08;
/// Capture effect mode, multicast frames, broadcast frames, and an interrupt for
/// every second frame.
const RECEIVE_MODE: u8 = 0x02 | 0x04 | 0x10 | 0x40;
const AUTOMATIC_RECOVERY: u8 = 0x80;
const RECEIVE_ERROR_CONTROL: u16 = 0x08;
const DEVICE_ID: u16 = 0xd107;
const START_VALUE: u8 = 0x4e;

/// Interrupts of the EXI interface.
#[doc(alias = "BBA_IM_ALL")]
const ALL_INTERRUPTS: u8 = 0xf8;
const CONTROLLER_INTERRUPT: u8 = 0x80;
const CHALLENGE_INTERRUPT: u8 = 0x10;

/// Interrupts of the Ethernet controller.
const FRAME_RECEIVED: u8 = 0x02;
const FRAME_SENT: u8 = 0x04;
const SEND_FAILED: u8 = 0x10;
const RECEIVE_BUFFER_FULL: u8 = 0x80;

const PAGE: usize = 256;
const FIRST_RECEIVE_PAGE: u16 = 0x01;
const LAST_RECEIVE_PAGE: u16 = 0x0f;
const RECEIVE_END: usize = (LAST_RECEIVE_PAGE as usize + 1) * PAGE;
const DESCRIPTOR_LEN: usize = 4;
const CRC_LEN: usize = 4;
const MIN_FRAME: usize = 60;
const MAX_FRAME: usize = 1514;

/// Speed and mode of the cable. `Half` can only send or receive at a time.
#[doc(alias = "BbaLinkState")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LinkState {
    #[doc(alias = "BbaLinkState_Down")]
    Down = 0,
    #[doc(alias = "BbaLinkState_Up_10HD")]
    Half10 = 0x80,
    #[doc(alias = "BbaLinkState_Up_10FD")]
    Full10 = 0x40,
    #[doc(alias = "BbaLinkState_Up_100HD")]
    Half100 = 0x20,
    #[doc(alias = "BbaLinkState_Up_100FD")]
    Full100 = 0x10,
}

impl LinkState {
    const fn from_nway_status(status: u8) -> Self {
        if status & 3 == 0 {
            Self::Down
        } else if status & 4 != 0 {
            match status >> 4 {
                0 => Self::Down,
                modes if modes & 1 != 0 => Self::Full100,
                modes if modes & 2 != 0 => Self::Half100,
                modes if modes & 4 != 0 => Self::Full10,
                _ => Self::Half10,
            }
        } else if status & 2 != 0 {
            Self::Half100
        } else {
            Self::Half10
        }
    }
}

/// Answer to the question that the adapter asks to recognize a console.
const fn challenge_response(challenge: u32, revision: u8) -> u32 {
    let [id_0, id_1] = DEVICE_ID.to_be_bytes();
    let [i0, i1, i2, i3] = challenge.to_be_bytes();
    let c0 = i0
        .wrapping_add(i1.wrapping_mul(0xc1))
        .wrapping_add(0x18)
        .wrapping_add(revision)
        ^ i3.wrapping_mul(i2).wrapping_add(0x90);
    let c1 = i1.wrapping_add(i2).wrapping_add(0x90) ^ c0.wrapping_add(i0).wrapping_sub(0xc1);
    let c2 = i2.wrapping_add(0xc8)
        ^ c0.wrapping_add(id_0.wrapping_add(revision.wrapping_mul(0x23)) ^ 0x19);
    let c3 = i0.wrapping_add(0xc1) ^ i3.wrapping_add(id_1.wrapping_add(0xc8) ^ 0x90);
    u32::from_be_bytes([c0, c1, c2, c3])
}

/// Broadband adapter.
#[derive(Debug)]
pub struct Adapter<E> {
    exi: E,
    mac: MacAddress,
    revision: u8,
    interrupt_mask: u8,
    receive_buffer_was_full: bool,
    is_sending: bool,
    received: VecDeque<Packet>,
}

impl<E: Exi> Adapter<E> {
    /// Frames that wait for [`Link::receive`]. Further ones stay in the adapter.
    #[doc(alias = "BBA_NUM_BUFFERS")]
    const MAX_RECEIVED: usize = 32;

    /// Starts the adapter. Returns [`Error::Interface`] if there is none.
    #[doc(alias = "BBA_Init")]
    pub fn new(mut exi: E) -> Result<Self, Error> {
        if exi.device_id() != Some(EXI_ID) {
            return Err(Error::Interface);
        }
        let mut adapter = Self {
            exi,
            mac: MacAddress::default(),
            revision: 0,
            interrupt_mask: 0,
            receive_buffer_was_full: false,
            is_sending: false,
            received: VecDeque::new(),
        };
        adapter.start();
        Ok(adapter)
    }

    fn start(&mut self) {
        use register::*;
        let pause = Duration::from_millis(10);
        self.write_u8(UNKNOWN_60, 0x00);
        self.exi.delay(pause);
        self.exi
            .read(&[command::INIT, 0], &mut [0], Duration::from_micros(200));
        self.exi.delay(pause);
        self.write_u8(NETWORK_CONTROL_A, RESET);
        self.write_u8(NETWORK_CONTROL_A, 0);
        self.write_u8(UNKNOWN_60, 0x10);

        let mut mac = [0; 6];
        self.read(MAC_ADDRESS, &mut mac);
        self.mac = MacAddress(mac);
        self.revision = self.command_read(command::REVISION);
        self.command_write(command::DEVICE_ID, &DEVICE_ID.to_be_bytes());
        self.command_write(command::START, &[START_VALUE]);
        let value = self.read_u8(UNKNOWN_5B);
        self.write_u8(UNKNOWN_5B, value & !0x80);

        // Negotiate again if both ends can do better than the current mode.
        let mode = self.read_u8(NWAY_MODE);
        let peer = self.read_u8(NWAY_PEER);
        if (mode | peer) & 0x10 == 0 || peer & !mode & 0xf != 0 {
            self.write_u8(NWAY_MODE, 0x1f);
            let config = self.read_u8(NWAY_CONFIG);
            self.write_u8(NWAY_CONFIG, config | 4);
        }

        self.write_u8(NETWORK_CONTROL_B, RECEIVE_MODE);
        self.write_u8(RECEIVE_THRESHOLD, 0x2e);
        self.write_u8(MISC_2, AUTOMATIC_RECOVERY);
        self.write_u8(INTERRUPT_MASK, 0xff);
        self.set_interrupt_mask(ALL_INTERRUPTS);

        self.write_u16(TRANSMIT_LOW_BOUNDARY, 0);
        self.write_u16(BOUNDARY_PAGE, FIRST_RECEIVE_PAGE);
        self.write_u16(RECEIVE_WRITE_PAGE, FIRST_RECEIVE_PAGE);
        self.write_u16(RECEIVE_READ_PAGE, FIRST_RECEIVE_PAGE);
        self.write_u16(RECEIVE_HIGH_BOUNDARY, LAST_RECEIVE_PAGE);
        self.write_u16(RECEIVE_INTERRUPT_TIMER, RECEIVE_ERROR_CONTROL);
        self.write_u8(NETWORK_CONTROL_A, START_RECEIVE);
    }

    /// Speed and mode of the cable.
    #[doc(alias = "BBA_GetLinkState")]
    pub fn link_state(&mut self) -> LinkState {
        LinkState::from_nway_status(self.read_u8(register::NWAY_STATUS))
    }

    /// Waits until the cable is connected. Returns whether it is.
    #[doc(alias = "bba_init")]
    pub fn wait_for_link(&mut self, limit: Duration) -> bool {
        const PAUSE: Duration = Duration::from_millis(100);
        let mut waited = Duration::ZERO;
        while self.link_state() == LinkState::Down {
            if waited >= limit {
                return false;
            }
            self.exi.delay(PAUSE);
            waited += PAUSE;
        }
        true
    }

    fn command_read(&mut self, command: u8) -> u8 {
        let mut value = [0];
        self.exi.read(&[command, 0], &mut value, Duration::ZERO);
        value[0]
    }

    fn command_write(&mut self, command: u8, data: &[u8]) {
        self.exi.write(&[0x40 | command, 0], data);
    }

    fn read(&mut self, address: u16, data: &mut [u8]) {
        let header = 0x8000_0000 | u32::from(address) << 8;
        self.exi.read(&header.to_be_bytes(), data, Duration::ZERO);
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        let header = 0xc000_0000 | u32::from(address) << 8;
        self.exi.write(&header.to_be_bytes(), data);
    }

    fn read_u8(&mut self, address: u16) -> u8 {
        let mut value = [0];
        self.read(address, &mut value);
        value[0]
    }

    fn write_u8(&mut self, address: u16, value: u8) {
        self.write(address, &[value]);
    }

    /// Reads a page number.
    fn read_page(&mut self, address: u16) -> u16 {
        let mut value = [0; 2];
        self.read(address, &mut value);
        u16::from_le_bytes(value) & 0xfff
    }

    fn write_u16(&mut self, address: u16, value: u16) {
        self.write(address, &value.to_le_bytes());
    }

    fn set_interrupt_mask(&mut self, mask: u8) {
        self.interrupt_mask = mask;
        self.command_write(command::INTERRUPT_MASK, &[mask]);
    }

    /// Handles the most important interrupt of the EXI interface. Returns whether
    /// the Ethernet controller has some, too.
    fn check_interrupts(&mut self) -> bool {
        let status = self.command_read(command::INTERRUPT_STATUS) & self.interrupt_mask;
        if status == 0 {
            return false;
        }
        self.command_write(command::INTERRUPT_MASK, &[0]);
        let interrupt = 0x80 >> status.leading_zeros();
        if interrupt == CHALLENGE_INTERRUPT {
            self.command_write(command::START, &[START_VALUE]);
            let mut challenge = [0; 4];
            let header = [command::CHALLENGE, 0];
            self.exi.read(&header, &mut challenge, Duration::ZERO);
            let response = challenge_response(u32::from_be_bytes(challenge), self.revision);
            self.command_write(command::RESPONSE, &response.to_be_bytes());
        }
        self.command_write(command::INTERRUPT_STATUS, &[interrupt]);
        self.set_interrupt_mask(self.interrupt_mask);
        interrupt == CONTROLLER_INTERRUPT
    }

    fn handle_controller(&mut self) {
        let mask = self.read_u8(register::INTERRUPT_MASK);
        let mut status = self.read_u8(register::INTERRUPT_STATUS) & mask;
        if status & RECEIVE_BUFFER_FULL != 0 {
            self.write_u8(register::INTERRUPT_MASK, !RECEIVE_BUFFER_FULL);
            self.receive_buffer_was_full = true;
        }
        if status & FRAME_RECEIVED != 0 {
            self.receive_frames();
        }
        // `receive_frames` confirms these when it has all frames.
        status &= !(RECEIVE_BUFFER_FULL | FRAME_RECEIVED);
        if status & (FRAME_SENT | SEND_FAILED) != 0 {
            self.is_sending = false;
        }
        if status != 0 {
            self.write_u8(register::INTERRUPT_STATUS, status);
        }
        self.command_write(command::INTERRUPT_STATUS, &[CONTROLLER_INTERRUPT]);
        self.set_interrupt_mask(ALL_INTERRUPTS);
    }

    /// Takes frames out of the buffer of the adapter, which is a ring of pages.
    fn receive_frames(&mut self) {
        use register::*;
        loop {
            let mut read = self.read_page(RECEIVE_READ_PAGE);
            let mut write = self.read_page(RECEIVE_WRITE_PAGE);
            if read == write {
                break;
            }
            while read != write {
                if self.received.len() >= Self::MAX_RECEIVED {
                    self.write_u16(RECEIVE_READ_PAGE, read);
                    return;
                }
                // After a broken descriptor, nothing before `write` can be trusted.
                read = self.receive_frame(read).unwrap_or(write);
                write = self.read_page(RECEIVE_WRITE_PAGE);
            }
            self.write_u16(RECEIVE_READ_PAGE, read);
            self.write_u8(INTERRUPT_STATUS, FRAME_RECEIVED);
        }
        if self.receive_buffer_was_full {
            self.receive_buffer_was_full = false;
            self.write_u8(INTERRUPT_STATUS, RECEIVE_BUFFER_FULL);
            self.write_u8(INTERRUPT_MASK, 0xff);
        }
    }

    /// Reads the frame at a page and returns the page of the next one.
    fn receive_frame(&mut self, page: u16) -> Option<u16> {
        let pages = FIRST_RECEIVE_PAGE..=LAST_RECEIVE_PAGE;
        if !pages.contains(&page) {
            return None;
        }
        let start = usize::from(page) * PAGE;
        let mut descriptor = [0; DESCRIPTOR_LEN];
        self.read(start as u16, &mut descriptor);
        let descriptor = u32::from_le_bytes(descriptor);
        let next = (descriptor & 0xfff) as u16;
        let len = ((descriptor >> 12 & 0xfff) as usize).checked_sub(CRC_LEN)?;
        if !pages.contains(&next) || len > MAX_FRAME {
            return None;
        }
        let mut frame = Packet::new(Layer::Raw, len);
        let start = start + DESCRIPTOR_LEN;
        let (first, wrapped) = frame.split_at_mut(len.min(RECEIVE_END - start));
        self.read(start as u16, first);
        if !wrapped.is_empty() {
            self.read(FIRST_RECEIVE_PAGE * PAGE as u16, wrapped);
        }
        self.received.push_back(frame);
        Some(next)
    }
}

impl<E: Exi> Link for Adapter<E> {
    #[doc(alias = "g_bbaMac")]
    fn mac(&self) -> MacAddress {
        self.mac
    }

    fn is_up(&mut self) -> bool {
        self.link_state() != LinkState::Down
    }

    #[doc(alias = "BBA_Poll")]
    fn poll(&mut self) {
        if self.check_interrupts() {
            self.handle_controller();
        }
    }

    #[doc(alias = "BBA_OnRxBegin")]
    fn receive(&mut self) -> Option<Packet> {
        self.received.pop_front()
    }

    fn can_send(&self) -> bool {
        !self.is_sending
    }

    /// The frame is lost when the cable is not connected, or when the last one is
    /// still on its way.
    #[doc(alias = "BBA_TxEnqueue")]
    fn send(&mut self, frame: &[u8]) {
        if self.is_sending || frame.len() > MAX_FRAME || !self.is_up() {
            return;
        }
        if frame.len() < MIN_FRAME {
            let mut padded = [0; MIN_FRAME];
            padded[..frame.len()].copy_from_slice(frame);
            self.write(register::TRANSMIT_FIFO, &padded);
        } else {
            self.write(register::TRANSMIT_FIFO, frame);
        }
        let control = self.read_u8(register::NETWORK_CONTROL_A);
        self.write_u8(register::NETWORK_CONTROL_A, control | START_TRANSMIT_FIFO);
        self.is_sending = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// Adapter with its registers and receive buffer in one array.
    #[derive(Debug)]
    struct Chip {
        id: Option<u32>,
        memory: Vec<u8>,
        commands: [u8; 16],
        challenge: [u8; 4],
        response: Option<u32>,
        sent: Vec<Vec<u8>>,
        waited: Duration,
    }

    impl Chip {
        fn new() -> Self {
            let mut chip = Self {
                id: Some(EXI_ID),
                memory: vec![0; RECEIVE_END],
                commands: [0; 16],
                challenge: [0; 4],
                response: None,
                sent: Vec::new(),
                waited: Duration::ZERO,
            };
            chip.memory[0x20..0x26].copy_from_slice(&[0, 9, 0xbf, 1, 2, 3]);
            chip.memory[0x31] = 0x17;
            chip.commands[1] = 0xf0;
            chip
        }

        /// Puts a frame into the ring like the controller does.
        fn deliver(&mut self, frame: &[u8]) {
            let page = usize::from(self.memory[0x16]);
            let pages = (DESCRIPTOR_LEN + frame.len() + CRC_LEN).div_ceil(PAGE);
            let next = (page - 1 + pages) % 15 + 1;
            let descriptor = (frame.len() + CRC_LEN) << 12 | next;
            let bytes = (descriptor as u32).to_le_bytes();
            for (i, byte) in bytes.iter().chain(frame).enumerate() {
                let offset = (page - 1) * PAGE + i;
                self.memory[PAGE + offset % (15 * PAGE)] = *byte;
            }
            self.memory[0x16] = next as u8;
            self.raise(FRAME_RECEIVED);
        }

        fn raise(&mut self, interrupt: u8) {
            self.memory[0x09] |= interrupt;
            self.commands[3] |= CONTROLLER_INTERRUPT;
        }
    }

    impl Exi for Chip {
        fn device_id(&mut self) -> Option<u32> {
            self.id
        }

        fn read(&mut self, header: &[u8], data: &mut [u8], hold: Duration) {
            self.waited += hold;
            match *header {
                [command::CHALLENGE, 0] => data.copy_from_slice(&self.challenge),
                [command, 0] => data[0] = self.commands[usize::from(command)],
                [0x80, high, low, 0] => {
                    let address = usize::from(u16::from_be_bytes([high, low]));
                    data.copy_from_slice(&self.memory[address..][..data.len()]);
                }
                _ => panic!("bad header {header:x?}"),
            }
        }

        fn write(&mut self, header: &[u8], data: &[u8]) {
            match *header {
                [0x43, 0] => self.commands[3] &= !data[0],
                [0x49, 0] => {
                    self.response = Some(u32::from_be_bytes(data.try_into().unwrap()));
                }
                [command, 0] => self.commands[usize::from(command & 0xf)] = data[0],
                [0xc0, 0, 0x09, 0] => self.memory[0x09] &= !data[0],
                [0xc0, 0, 0x48, 0] => self.sent.push(data.to_vec()),
                [0xc0, high, low, 0] => {
                    let address = usize::from(u16::from_be_bytes([high, low]));
                    self.memory[address..][..data.len()].copy_from_slice(data);
                }
                _ => panic!("bad header {header:x?}"),
            }
        }

        fn delay(&mut self, duration: Duration) {
            self.waited += duration;
        }
    }

    fn adapter() -> Adapter<Chip> {
        Adapter::new(Chip::new()).unwrap()
    }

    #[test]
    fn starts_the_adapter() {
        let mut adapter = adapter();
        assert_eq!(adapter.mac(), MacAddress([0, 9, 0xbf, 1, 2, 3]));
        assert_eq!(adapter.link_state(), LinkState::Full100);
        assert_eq!(adapter.exi.memory[0x00..0x02], [START_RECEIVE, 0x56]);
        assert_eq!(adapter.exi.memory[0x0a..0x0e], [1, 0, 0, 0]);
        assert_eq!(adapter.exi.memory[0x14..0x1c], [8, 0, 1, 0, 1, 0, 0xf, 0]);
        assert_eq!(adapter.exi.memory[0x5e], 0x1f);
        assert_eq!(adapter.exi.commands[2], ALL_INTERRUPTS);
        assert_eq!(adapter.exi.waited, Duration::from_micros(20_200));
    }

    #[test]
    fn needs_the_right_device() {
        for id in [None, Some(0)] {
            let chip = Chip { id, ..Chip::new() };
            assert_eq!(Adapter::new(chip).err(), Some(Error::Interface));
        }
    }

    #[test]
    fn reads_the_link_state() {
        for (status, state) in [
            (0x00, LinkState::Down),
            (0xf4, LinkState::Down),
            (0x01, LinkState::Half10),
            (0x02, LinkState::Half100),
            (0x07, LinkState::Down),
            (0x15, LinkState::Full100),
            (0x26, LinkState::Half100),
            (0x47, LinkState::Full10),
            (0x87, LinkState::Half10),
        ] {
            assert_eq!(LinkState::from_nway_status(status), state, "{status:x}");
        }
        let mut adapter = adapter();
        adapter.exi.memory[0x31] = 0;
        assert!(!adapter.wait_for_link(Duration::from_secs(2)));
        assert_eq!(adapter.exi.waited, Duration::from_micros(2_020_200));
    }

    #[test]
    fn answers_challenges_like_the_original_driver() {
        for (revision, challenge, response) in [
            (0x00, 0x0000_0000, 0x8857_989e),
            (0x00, 0xffff_ffff, 0xc78b_489e),
            (0x00, 0xdead_beef, 0x9155_dfd1),
            (0x01, 0x1234_5678, 0xbf0a_b204),
            (0x01, 0x80ff_7f00, 0x4809_721e),
            (0xf0, 0x1234_5678, 0xaee5_7804),
            (0xf0, 0x0102_0304, 0x17c2_04a1),
        ] {
            assert_eq!(challenge_response(challenge, revision), response);
        }
        let mut adapter = adapter();
        adapter.exi.challenge = [0x12, 0x34, 0x56, 0x78];
        adapter.exi.commands[3] = CHALLENGE_INTERRUPT;
        adapter.poll();
        assert_eq!(adapter.exi.response, Some(0xaee5_7804));
        assert_eq!(adapter.exi.commands[2..4], [ALL_INTERRUPTS, 0]);
    }

    #[test]
    fn receives_frames_around_the_end_of_the_buffer() {
        let mut adapter = adapter();
        for round in 0..20u8 {
            let frames: Vec<Vec<u8>> = [60, 1514, 247, 248, 249]
                .iter()
                .map(|len| (0..*len).map(|i| i as u8 ^ round).collect())
                .collect();
            for frame in &frames {
                adapter.exi.deliver(frame);
            }
            adapter.poll();
            for frame in &frames {
                assert_eq!(adapter.receive().as_deref(), Some(&frame[..]));
            }
            assert_eq!(adapter.receive(), None);
            assert_eq!(adapter.exi.memory[0x18], adapter.exi.memory[0x16]);
            assert_eq!(adapter.exi.memory[0x09], 0);
        }
    }

    #[test]
    fn leaves_frames_in_the_adapter_when_nobody_takes_them() {
        let mut adapter = adapter();
        for i in 0..Adapter::<Chip>::MAX_RECEIVED {
            adapter.exi.deliver(&[i as u8; 60]);
            adapter.poll();
        }
        adapter.exi.deliver(&[0xff; 60]);
        adapter.poll();
        assert_eq!(adapter.received.len(), Adapter::<Chip>::MAX_RECEIVED);
        assert_ne!(adapter.exi.memory[0x18], adapter.exi.memory[0x16]);
        while adapter.receive().is_some() {}
        adapter.exi.raise(0);
        adapter.poll();
        assert_eq!(adapter.receive().as_deref(), Some(&[0xff; 60][..]));
    }

    #[test]
    fn skips_broken_descriptors() {
        for descriptor in [
            0u32,
            0xffff_ffff,
            64 << 12,
            64 << 12 | 0x10,
            0x800 << 12 | 2,
        ] {
            let mut adapter = adapter();
            adapter.exi.deliver(&[1; 60]);
            adapter.exi.memory[PAGE..PAGE + 4].copy_from_slice(&descriptor.to_le_bytes());
            adapter.poll();
            assert_eq!(adapter.receive(), None, "{descriptor:x}");
            adapter.exi.deliver(&[2; 60]);
            adapter.poll();
            assert_eq!(adapter.receive().as_deref(), Some(&[2; 60][..]));
        }
    }

    #[test]
    fn opens_the_full_buffer_again() {
        let mut adapter = adapter();
        adapter.exi.deliver(&[1; 60]);
        adapter.exi.raise(RECEIVE_BUFFER_FULL);
        adapter.poll();
        assert!(adapter.receive().is_some());
        assert_eq!(adapter.exi.memory[0x08..0x0a], [0xff, 0]);
    }

    #[test]
    fn sends_one_frame_after_the_other() {
        let mut adapter = adapter();
        adapter.send(&[7; 20]);
        assert!(!adapter.can_send());
        let mut padded = [0; 60];
        padded[..20].fill(7);
        assert_eq!(adapter.exi.sent, [padded]);
        assert_eq!(adapter.exi.memory[0], START_RECEIVE | START_TRANSMIT_FIFO);
        adapter.exi.raise(FRAME_SENT);
        adapter.poll();
        assert!(adapter.can_send());
        adapter.exi.memory[0x31] = 0;
        adapter.send(&[8; 100]);
        assert!(adapter.can_send());
        assert_eq!(adapter.exi.sent.len(), 1);
    }
}
