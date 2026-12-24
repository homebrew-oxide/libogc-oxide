// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008-2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan), Zarithya

//! Runs the pads against a simulated controller with simulated remotes.

mod common;

use std::collections::VecDeque;

use common::{BOARD, Device, block, nunchuk};
use ogc_bt::hci::{Opcode, Status};
use ogc_bt::l2cap::{self, Signal, code};
use ogc_bt::{Address, Transport};
use ogc_core::sysconf::{PadDevice, PadDevices, PadGuests, SensorBar};
use ogc_wiiuse::protocol::report;
use ogc_wiiuse::wpad::{
    Channel, DataFormat, Error, PadButtons, PadEvent, Settings, Thresholds, Wpad, WpadState,
    disconnect_reason,
};
use ogc_wiiuse::{Contents, ExpansionKind};

const REMOTE: &str = "Nintendo RVL-CNT-01";
const BALANCE_BOARD: &str = "Nintendo RVL-WBC-01";
const PSM: [u16; 2] = [0x11, 0x13];

#[derive(Default)]
struct Wire {
    commands: VecDeque<Vec<u8>>,
    data: VecDeque<Vec<u8>>,
}

impl Transport for Wire {
    fn send_command(&mut self, command: &[u8]) -> Result<(), ogc_bt::Error> {
        self.commands.push_back(command.to_vec());
        Ok(())
    }

    fn send_data(&mut self, packet: &[u8]) -> Result<(), ogc_bt::Error> {
        self.data.push_back(packet.to_vec());
        Ok(())
    }
}

struct Node {
    address: Address,
    name: &'static str,
    device: Device,
    /// Answers to inquiries.
    discoverable: bool,
    /// Started the connection.
    calls: bool,
    linked: bool,
    /// Numbers of the console for the two channels.
    channels: Vec<u16>,
}

struct World {
    wpad: Wpad<Wire>,
    nodes: Vec<Node>,
    opcodes: Vec<Opcode>,
}

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn address(last: u8) -> Address {
    Address([last, 2, 3, 4, 5, 6])
}

fn settings() -> Settings {
    Settings {
        devices: PadDevices::default(),
        guests: PadGuests::default(),
        sensor_bar: SensorBar::Top,
        ir_sensitivity: 3,
        patch: Some((vec![1, 2, 3], vec![4])),
    }
}

fn pad_device(address: Address, name: &str) -> PadDevice {
    let mut device = PadDevice {
        address: address.to_bytes(),
        name: [0; 64],
    };
    device.name[..name.len()].copy_from_slice(name.as_bytes());
    device
}

impl World {
    fn new(settings: Settings) -> World {
        World {
            wpad: Wpad::new(Wire::default(), settings).unwrap(),
            nodes: Vec::new(),
            opcodes: Vec::new(),
        }
    }

    fn ready(settings: Settings) -> World {
        let mut world = World::new(settings);
        world.run();
        assert_eq!(world.wpad.state(), WpadState::Enabled);
        assert_eq!(world.events(), [PadEvent::Enabled(Ok(()))]);
        world.opcodes.clear();
        world
    }

    /// World with a paired remote on the first channel.
    fn paired(device: Device) -> World {
        let mut world = World::ready(settings());
        world.add(1, REMOTE, device);
        world.wpad.start_pairing().unwrap();
        world.run();
        assert_eq!(world.events(), [PadEvent::Connected(Channel::One)]);
        world
    }

    fn add(&mut self, last: u8, name: &'static str, device: Device) {
        self.nodes.push(Node {
            address: address(last),
            name,
            device,
            discoverable: true,
            calls: false,
            linked: false,
            channels: Vec::new(),
        });
    }

    fn events(&mut self) -> Vec<PadEvent> {
        std::iter::from_fn(|| self.wpad.poll_event()).collect()
    }

    fn event(&mut self, code: u8, parameters: &[u8]) {
        let mut packet = vec![code, parameters.len() as u8];
        packet.extend(parameters);
        self.wpad.handle_event(&packet).unwrap();
    }

    fn event_for(&mut self, code: u8, before: &[u8], address: Address, after: &[u8]) {
        self.event(code, &[before, &address.0, after].concat());
    }

    fn node(&self, address: &[u8]) -> usize {
        let is_same = |node: &Node| node.address.0 == address;
        self.nodes.iter().position(is_same).unwrap()
    }

    fn packet(&mut self, node: usize, cid: u16, payload: &[u8]) {
        let packet = l2cap::packet(cid, payload);
        let mut data = words(&[(node as u16 + 0x10) | 2 << 12, packet.len() as u16]);
        data.extend(packet);
        self.wpad.handle_acl(&data).unwrap();
    }

    fn signal(&mut self, node: usize, code: u8, id: u8, data: &[u8]) {
        let mut payload = vec![code, id];
        payload.extend((data.len() as u16).to_le_bytes());
        payload.extend(data);
        self.packet(node, l2cap::SIGNAL_CID, &payload);
    }

    fn report(&mut self, node: usize, report: &[u8]) {
        let interrupt = self.nodes[node].channels[1];
        self.packet(node, interrupt, &[&[0xa1], report].concat());
    }

    /// Report of the buttons in the first bytes and the rest.
    fn input(&mut self, kind: u8, report: &[u8]) {
        let mut data = vec![kind];
        data.extend(report);
        data.resize(22, 0);
        self.report(0, &data);
    }

    fn link_up(&mut self, node: usize) {
        self.nodes[node].linked = true;
        let address = self.nodes[node].address;
        self.event_for(3, &[0, node as u8 + 0x10, 0], address, &[1, 0]);
    }

    fn link_down(&mut self, node: usize, reason: Status) {
        self.nodes[node].linked = false;
        self.nodes[node].channels.clear();
        self.event(5, &[0, node as u8 + 0x10, 0, reason.0]);
    }

    /// Wakes a device, which calls the console.
    fn call(&mut self, node: usize) {
        self.nodes[node].calls = true;
        let address = self.nodes[node].address;
        self.event_for(4, &[], address, &[0x04, 0x25, 0, 1]);
        self.run();
    }

    fn run(&mut self) {
        loop {
            let wire = self.wpad.transport();
            if let Some(command) = wire.commands.pop_front() {
                self.command(&command);
            } else if let Some(packet) = wire.data.pop_front() {
                let handle = packet[0];
                self.event(0x13, &[1, handle, 0, 1, 0]);
                self.data(usize::from(handle - 0x10), &packet[6..]);
            } else {
                break;
            }
        }
    }

    fn command(&mut self, command: &[u8]) {
        let opcode = Opcode(word(command, 0));
        self.opcodes.push(opcode);
        let mut answer = vec![1, command[0], command[1], 0];
        match opcode {
            Opcode::READ_BUFFER_SIZE => answer.extend([0x53, 0x01, 0x40, 0x0a, 0, 0, 0]),
            Opcode::READ_LOCAL_VERSION_INFORMATION => answer.extend([3, 0, 0, 4, 0x0f, 0, 0, 0]),
            Opcode::READ_LOCAL_FEATURES => answer.extend([0xff; 8]),
            Opcode::READ_DEVICE_ADDRESS => answer.extend([9; 6]),
            _ => {}
        }
        self.event(0x0e, &answer);

        match opcode {
            Opcode::INQUIRY | Opcode::PERIODIC_INQUIRY => {
                let found = self.nodes.iter().filter(|node| node.discoverable);
                for address in found.map(|node| node.address).collect::<Vec<_>>() {
                    self.event_for(2, &[1], address, &[2, 1, 0, 4, 0x25, 0, 0x34, 0x12]);
                }
                if self.nodes.iter().any(|node| node.discoverable) {
                    self.event(1, &[0]);
                }
            }
            Opcode::READ_REMOTE_NAME => {
                let node = self.node(&command[3..9]);
                let mut name = self.nodes[node].name.as_bytes().to_vec();
                name.resize(248, 0);
                self.event_for(7, &[0], self.nodes[node].address, &name);
            }
            Opcode::CREATE_CONNECTION => {
                let node = self.node(&command[3..9]);
                self.nodes[node].discoverable = false;
                self.link_up(node);
            }
            Opcode::ACCEPT_CONNECTION_REQUEST => {
                let node = self.node(&command[3..9]);
                self.link_up(node);
                self.signal(node, code::CONNECTION_REQUEST, 1, &words(&[PSM[0], 0x99]));
            }
            Opcode::AUTHENTICATION_REQUESTED => {
                let node = usize::from(command[3] - 0x10);
                self.event_for(0x17, &[], self.nodes[node].address, &[]);
                self.event(6, &[0, command[3], 0]);
            }
            Opcode::DISCONNECT => {
                let node = usize::from(command[3] - 0x10);
                self.link_down(node, disconnect_reason::IDLE_TIMEOUT);
            }
            _ => {}
        }
    }

    fn data(&mut self, node: usize, packet: &[u8]) {
        let (cid, payload) = (word(packet, 0), &packet[2..]);
        if cid != l2cap::SIGNAL_CID {
            assert_eq!(payload[0], 0xa2);
            for answer in self.nodes[node].device.answer(&payload[1..]) {
                self.report(node, &answer);
            }
            return;
        }
        let Signal { code, id, data } = Signal::take(&mut &*payload).unwrap();
        let calls = self.nodes[node].calls;
        match code {
            code::CONNECTION_REQUEST => {
                let local = word(data, 2);
                let answer = words(&[local + 0x100, local, 0, 0]);
                self.signal(node, code::CONNECTION_RESPONSE, id, &answer);
                self.nodes[node].channels.push(local);
            }
            code::CONNECTION_RESPONSE if word(data, 4) == 0 => {
                let local = word(data, 0);
                self.nodes[node].channels.push(local);
                self.signal(node, code::CONFIGURATION_REQUEST, 2, &words(&[local, 0]));
            }
            code::CONFIGURATION_REQUEST => {
                let local = *self.nodes[node].channels.last().unwrap();
                self.signal(
                    node,
                    code::CONFIGURATION_RESPONSE,
                    id,
                    &words(&[local, 0, 0]),
                );
                if !calls {
                    self.signal(node, code::CONFIGURATION_REQUEST, 2, &words(&[local, 0]));
                }
            }
            code::CONFIGURATION_RESPONSE => {
                if calls && self.nodes[node].channels.len() == 1 {
                    self.signal(node, code::CONNECTION_REQUEST, 3, &words(&[PSM[1], 0x9a]));
                }
            }
            code::DISCONNECTION_REQUEST => {
                self.signal(node, code::DISCONNECTION_RESPONSE, id, data);
            }
            code => panic!("unexpected signal {code}: {data:x?}"),
        }
    }
}

#[test]
fn setup_runs_in_the_upstream_order() {
    let mut world = World::new(settings());
    assert_eq!(world.wpad.state(), WpadState::Enabling);
    world.run();
    assert_eq!(world.wpad.state(), WpadState::Enabled);
    assert_eq!(world.events(), [PadEvent::Enabled(Ok(()))]);
    let at = |opcode| world.opcodes.iter().position(|&other| other == opcode);
    let steps = [
        Opcode::RESET,
        Opcode::READ_STORED_LINK_KEY,
        Opcode::VENDOR_PATCH_START,
        Opcode::WRITE_SCAN_ENABLE,
        Opcode::SET_EVENT_FILTER,
    ];
    assert!(steps.map(at).is_sorted() && steps.map(at).iter().all(Option::is_some));
    assert!(world.wpad.changed_devices().is_some());
    assert!(world.wpad.changed_devices().is_none());

    let mut bad = settings();
    bad.devices.registered_count = 11;
    assert_eq!(
        Wpad::new(Wire::default(), bad).err(),
        Some(Error::BadConfiguration)
    );
}

#[test]
fn sync_button_pairs_a_remote() {
    let mut world = World::ready(settings());
    world.add(1, REMOTE, Device::default());
    world.wpad.changed_devices();
    // Vendor event of the button.
    world.event(0xff, &[0x08]);
    world.run();
    assert_eq!(world.events(), [PadEvent::Connected(Channel::One)]);
    assert_eq!(world.nodes[0].device.leds, 0x10);
    assert_eq!(world.nodes[0].device.report_type, (report::BUTTONS, false));

    let key = [&address(1).0[..], &[7; 16]].concat();
    world.event(0x18, &key);
    world.run();
    assert!(world.opcodes.contains(&Opcode::WRITE_STORED_LINK_KEY));
    let devices = *world.wpad.changed_devices().unwrap();
    assert_eq!(devices.registered_count, 1);
    assert_eq!(devices.registered[0], pad_device(address(1), REMOTE));
    assert_eq!(devices.active[0].address, address(1).to_bytes());

    // The second one gets the next channel, a board its own.
    world.add(2, REMOTE, Device::default());
    world.wpad.start_pairing().unwrap();
    world.run();
    let board = Device {
        extension: Some(block(BOARD, &[])),
        ..Device::default()
    };
    world.add(3, BALANCE_BOARD, board);
    world.wpad.start_pairing().unwrap();
    world.run();
    assert_eq!(
        world.events(),
        [
            PadEvent::Connected(Channel::Two),
            PadEvent::Connected(Channel::BalanceBoard)
        ]
    );
    assert_eq!(world.nodes[1].device.leds, 0x20);
    assert_eq!(world.nodes[2].device.leds, 0x10);
    assert_eq!(
        world.wpad.probe(Channel::BalanceBoard),
        Ok(ExpansionKind::BalanceBoard)
    );
    let devices = world.wpad.changed_devices().unwrap();
    assert_eq!(devices.registered_count, 3);
    assert_eq!(devices.registered[2].address, address(1).to_bytes());
    assert_eq!(devices.balance_board.address, address(3).to_bytes());

    world.add(4, "Something else", Device::default());
    world.wpad.start_pairing().unwrap();
    world.run();
    assert!(!world.nodes[3].linked);
}

#[test]
fn programs_can_handle_the_sync_button() {
    let mut world = World::ready(settings());
    world.wpad.handles_sync_button = false;
    world.event(0xff, &[0x08]);
    world.event(0xff, &[0x09]);
    assert_eq!(
        world.events(),
        [
            PadEvent::SyncButton { held: false },
            PadEvent::SyncButton { held: true }
        ]
    );
    world.run();
    assert_eq!(world.opcodes, []);
}

#[test]
fn only_known_devices_may_call() {
    let mut settings = settings();
    settings.devices.registered_count = 2;
    settings.devices.registered[0] = pad_device(address(1), REMOTE);
    settings.devices.registered[1] = pad_device(address(2), BALANCE_BOARD);
    let mut world = World::ready(settings);
    world.add(1, REMOTE, Device::default());
    world.add(2, BALANCE_BOARD, Device::default());
    world.add(3, REMOTE, Device::default());
    world.call(2);
    assert_eq!(world.opcodes, [Opcode::REJECT_CONNECTION_REQUEST]);
    world.call(0);
    assert!(
        world
            .opcodes
            .contains(&Opcode::LINK_KEY_REQUEST_NEGATIVE_REPLY)
    );
    world.call(1);
    assert_eq!(
        world.events(),
        [
            PadEvent::Connected(Channel::One),
            PadEvent::Connected(Channel::BalanceBoard)
        ]
    );

    // The remote gets its channel back.
    world.link_down(0, disconnect_reason::POWER_OFF);
    assert_eq!(
        world.events(),
        [
            PadEvent::Closed(Channel::One),
            PadEvent::Disconnected {
                channel: Channel::One,
                reason: disconnect_reason::POWER_OFF
            }
        ]
    );
    assert_eq!(world.wpad.probe(Channel::One), Err(Error::NoController));
    world.call(0);
    assert_eq!(world.events(), [PadEvent::Connected(Channel::One)]);
}

#[test]
fn reports_add_up() {
    let mut world = World::paired(Device {
        extension: Some(nunchuk()),
        ..Device::default()
    });
    assert_eq!(world.wpad.probe(Channel::One), Ok(ExpansionKind::Nunchuk));
    let stick = [128, 130, 0x80, 0x80, 0x9a];
    for (buttons, nunchuk) in [([0, 8], 3), ([0, 0], 2), ([0, 4], 2)] {
        let mut data = buttons.to_vec();
        data.extend(stick);
        data.push(nunchuk);
        world.input(report::BUTTONS_EXPANSION, &data);
    }
    let mut seen = Vec::new();
    let count = world
        .wpad
        .read_pending(Channel::One, |data| seen.push((data.down, data.up)));
    assert_eq!(count, Ok(3));
    let (a, z) = (PadButtons::A, PadButtons::NUNCHUK_Z);
    let none = PadButtons::empty();
    assert_eq!(seen, [(a, none), (z, a), (PadButtons::B, none)]);
    // The short press of A is still there.
    let data = *world.wpad.data(Channel::One);
    assert_eq!(data.held, a | PadButtons::B | z);
    assert_eq!((data.down, data.up), (data.held, none));
    assert_eq!(data.contents, Contents::BUTTONS | Contents::EXPANSION);

    assert_eq!(world.wpad.scan(), 0);
    let data = world.wpad.data(Channel::One);
    assert_eq!((data.down, data.up), (none, none));
    let mut nothing = vec![0, 0];
    nothing.extend(stick);
    nothing.push(3);
    world.input(report::BUTTONS_EXPANSION, &nothing);
    assert_eq!(world.wpad.scan(), 1);
    let data = world.wpad.data(Channel::One);
    assert_eq!(data.held, none);
    assert_eq!(data.up, a | PadButtons::B | z);
}

#[test]
fn camera_shows_where_the_remote_points() {
    let mut world = World::paired(Device::default());
    world
        .wpad
        .set_data_format(Channel::One, DataFormat::ButtonsAccelIr)
        .unwrap();
    world.wpad.set_resolution(Channel::One, 640, 480).unwrap();
    world.run();
    let device = &world.nodes[0].device;
    assert_eq!(device.report_type, (report::BUTTONS_ACCEL_IR, true));

    // Two dots at 412 and 612, 300.
    let mut data = vec![0, 0, 0x80, 0x80, 0x9a];
    for x in [1023 - 412, 1023 - 612] {
        data.extend([x as u8, 300u16 as u8, 1 << 6 | ((x >> 8) << 4) as u8 | 3]);
    }
    data.extend([0xff; 6]);
    for _ in 0..12 {
        world.input(report::BUTTONS_ACCEL_IR, &data);
    }
    assert_eq!(world.wpad.scan(), 12);
    let data = world.wpad.data(Channel::One);
    assert_eq!(data.ir.raw.map(|raw| raw.x), Some(512.0));
    let position = data.ir.position.unwrap();
    assert!((position.x - 319.5).abs() < 10.0);
    assert!((data.acceleration.z - 1.0).abs() < 0.01);
    assert_eq!(data.orientation.roll, 0.0);

    world.input(report::BUTTONS, &[0, 0]);
    let data = world.wpad.read_event(Channel::One).unwrap();
    assert_eq!(data.ir.position, None);
    assert!((data.acceleration.z - 1.0).abs() < 0.01);
    assert_eq!(
        world.wpad.read_event(Channel::One).err(),
        Some(Error::QueueEmpty)
    );
}

#[test]
fn full_queues_lose_the_oldest_reports() {
    let mut world = World::paired(Device::default());
    for button in 0..20 {
        world.input(report::BUTTONS, &[0, button % 2]);
    }
    assert_eq!(world.wpad.take_dropped_reports(Channel::One), 4);
    assert_eq!(world.wpad.take_dropped_reports(Channel::One), 0);
    assert_eq!(world.wpad.discard_reports(Channel::One), Ok(16));
    world.wpad.set_queue_len(Channel::One, 2);
    for _ in 0..5 {
        world.input(report::BUTTONS, &[0, 0]);
    }
    assert_eq!(world.wpad.scan(), 2);
    assert_eq!(
        world.wpad.discard_reports(Channel::Two),
        Err(Error::NoController)
    );
}

#[test]
fn unused_pads_turn_off() {
    let mut world = World::paired(Device::default());
    world.wpad.set_idle_timeout(10);
    for second in 0..20 {
        world.input(report::BUTTONS, &[0, second & 1]);
        world.wpad.tick().unwrap();
    }
    assert_eq!(world.events(), []);
    let thresholds = Thresholds {
        buttons: false,
        ..Thresholds::default()
    };
    world.wpad.set_idle_thresholds(Channel::One, thresholds);
    for second in 0..10 {
        world.input(report::BUTTONS, &[0, second & 1]);
        world.wpad.tick().unwrap();
    }
    world.run();
    assert_eq!(
        world.events(),
        [
            PadEvent::Closed(Channel::One),
            PadEvent::Disconnected {
                channel: Channel::One,
                reason: disconnect_reason::IDLE_TIMEOUT
            }
        ]
    );
}

#[test]
fn sound_goes_out_in_parts() {
    let mut world = World::paired(Device::default());
    assert_eq!(
        world.wpad.play_sound(Channel::One, &[1; 50]),
        Err(Error::NotReady)
    );
    world.wpad.set_speaker(Channel::One, true).unwrap();
    world.run();
    assert!(world.wpad.is_speaker_enabled(Channel::One));
    world.wpad.play_sound(Channel::One, &[1; 50]).unwrap();
    for _ in 0..5 {
        world.wpad.tick_sound().unwrap();
        world.run();
    }
    assert!(!world.wpad.is_playing());
    let sound = &world.nodes[0].device.sound;
    assert_eq!(sound.len(), 60);
    assert_eq!(sound[..50], [1; 50]);
    assert_eq!(sound[50..], [0; 10]);
}

#[test]
fn status_tells_the_battery_level() {
    let mut world = World::paired(Device {
        battery: 5,
        ..Device::default()
    });
    world.wpad.set_rumble(Channel::One, true).unwrap();
    world.wpad.request_status(Channel::One).unwrap();
    assert_eq!(
        world.wpad.request_status(Channel::Two),
        Err(Error::NoController)
    );
    world.run();
    assert_eq!(world.events(), [PadEvent::Status(Channel::One)]);
    assert!(world.nodes[0].device.rumble);
    assert!(world.wpad.is_battery_critical(Channel::One));
    assert_eq!(world.wpad.remote(Channel::One).battery_level(), 5);
}

#[test]
fn guests_stay_until_the_next_search() {
    let mut world = World::ready(settings());
    world.add(1, REMOTE, Device::default());
    world.wpad.search().unwrap();
    // The controller asks for the key during the connection.
    world.event(0x18, &[&address(1).0[..], &[7; 16]].concat());
    world.run();
    assert_eq!(world.events(), [PadEvent::Connected(Channel::One)]);
    assert!(!world.opcodes.contains(&Opcode::WRITE_STORED_LINK_KEY));
    world.wpad.stop_search().unwrap();
    world.run();
    let guests = world.wpad.shut_down().unwrap();
    assert_eq!(guests.count, 1);
    assert_eq!(guests.guests[0].device, pad_device(address(1), REMOTE));
    assert_eq!(guests.guests[0].link_key, [7; 16]);
    world.run();
    assert_eq!(world.events(), [PadEvent::ShutDown]);
    assert_eq!(world.wpad.state(), WpadState::Disabled);
    assert_eq!(world.wpad.probe(Channel::One), Err(Error::NotReady));

    // The next program knows the guest.
    let mut next = settings();
    next.guests = guests;
    next.devices.active[0] = guests.guests[0].device;
    let mut world = World::ready(next);
    world.add(1, REMOTE, Device::default());
    world.call(0);
    assert!(world.opcodes.contains(&Opcode::LINK_KEY_REQUEST_REPLY));
    assert_eq!(world.events(), [PadEvent::Connected(Channel::One)]);
}

#[test]
fn a_console_that_turns_off_forgets_guests_only() {
    let mut world = World::ready(settings());
    world.add(1, REMOTE, Device::default());
    world.wpad.search().unwrap();
    world.event(0x18, &[&address(1).0[..], &[7; 16]].concat());
    world.run();
    let registered = settings().devices.registered_count;
    world.wpad.clear_active_list();
    let devices = world.wpad.changed_devices().unwrap();
    assert_eq!(devices.active, [PadDevice::default(); 4]);
    assert_eq!(devices.registered_count, registered);
    assert_eq!(world.wpad.shut_down().unwrap(), PadGuests::default());
}

#[test]
fn holding_the_sync_button_forgets_all_pads() {
    let mut world = World::paired(Device::default());
    world.wpad.changed_devices();
    world.event(0xff, &[0x09]);
    world.run();
    assert!(!world.nodes[0].linked);
    assert_eq!(world.wpad.changed_devices().unwrap().registered_count, 0);
    assert!(world.opcodes.contains(&Opcode::DELETE_STORED_LINK_KEY));
    world.call(0);
    assert_eq!(
        world.opcodes.last(),
        Some(&Opcode::REJECT_CONNECTION_REQUEST)
    );
}

#[test]
fn damaged_packets_are_safe() {
    let mut seed = 3u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as usize
    };
    for _ in 0..40 {
        let mut world = World::paired(Device {
            extension: Some(nunchuk()),
            ..Device::default()
        });
        for _ in 0..200 {
            let mut data: Vec<u8> = (0..random() % 40).map(|_| random() as u8).collect();
            if random() % 2 == 0 {
                data.insert(0, (data.len() as u8).min(random() as u8));
                data.insert(0, random() as u8 % 0x21);
                let _ = world.wpad.handle_event(&data);
            } else {
                let packet = l2cap::packet([1, 0x40, 0x41][random() % 3], &data);
                let mut acl = words(&[0x10 | 2 << 12, packet.len() as u16]);
                acl.extend(packet);
                let _ = world.wpad.handle_acl(&acl);
            }
            world.wpad.scan();
            let _ = world.wpad.tick();
            world.wpad.transport().commands.clear();
            world.wpad.transport().data.clear();
        }
    }
}
