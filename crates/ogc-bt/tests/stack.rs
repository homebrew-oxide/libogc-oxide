// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

//! Runs the stack against a simulated controller and a simulated remote.

use std::collections::VecDeque;

use ogc_bt::hci::{Command, EventFilter, Features, LinkKey, Opcode, Status, StoredLinkKey};
use ogc_bt::l2cap::{self, Signal, code};
use ogc_bt::{
    Address, Channel, ConnectionId, Error, Event, FirmwarePatch, Operation, Options, PairMode,
    Stack, Transport,
};

const REMOTE: Address = Address([1, 2, 3, 4, 5, 6]);
const CONSOLE: Address = Address([9, 8, 7, 6, 5, 4]);
const HANDLE: u16 = 0x0b;

#[derive(Default)]
struct Wire {
    commands: VecDeque<Vec<u8>>,
    data: VecDeque<Vec<u8>>,
    broken: bool,
}

impl Transport for Wire {
    fn send_command(&mut self, command: &[u8]) -> Result<(), Error> {
        assert_eq!(usize::from(command[2]), command.len() - 3);
        self.commands.push_back(command.to_vec());
        Ok(())
    }

    fn send_data(&mut self, packet: &[u8]) -> Result<(), Error> {
        if self.broken {
            return Err(Error::Interface);
        }
        assert_eq!(usize::from(word(packet, 2)), packet.len() - 4);
        self.data.push_back(packet.to_vec());
        Ok(())
    }
}

type Bluetooth = Stack<Wire>;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn event(code: u8, parameters: &[u8]) -> Vec<u8> {
    let mut packet = vec![code, parameters.len() as u8];
    packet.extend(parameters);
    packet
}

fn complete(opcode: Opcode, status: Status, values: &[u8]) -> Vec<u8> {
    let mut parameters = vec![1];
    parameters.extend(opcode.0.to_le_bytes());
    parameters.push(status.0);
    parameters.extend(values);
    event(0x0e, &parameters)
}

/// Answers every command like the controller and returns the opcodes.
fn run_commands(stack: &mut Bluetooth) -> Vec<Opcode> {
    let mut opcodes = Vec::new();
    while let Some(command) = stack.transport().commands.pop_front() {
        let opcode = Opcode(word(&command, 0));
        let values: &[u8] = match opcode {
            Opcode::READ_BUFFER_SIZE => &[0x53, 0x01, 0x40, 0x0a, 0x00, 0x00, 0x00],
            Opcode::READ_LOCAL_VERSION_INFORMATION => &[3, 0x34, 0x12, 4, 0x0f, 0, 0x78, 0x56],
            Opcode::READ_LOCAL_FEATURES => &[0xff, 0xff, 0x8d, 0xfe, 0x9b, 0xf9, 0, 0x80],
            Opcode::READ_DEVICE_ADDRESS => &CONSOLE.0,
            _ => &[],
        };
        stack
            .handle_event(&complete(opcode, Status::SUCCESS, values))
            .unwrap();
        opcodes.push(opcode);
    }
    opcodes
}

fn ready(options: Options) -> Bluetooth {
    let mut stack = Stack::with_options(Wire::default(), options);
    stack.init_core().unwrap();
    run_commands(&mut stack);
    assert!(stack.is_ready());
    assert!(stack.poll_event().is_some());
    stack
}

fn events(stack: &mut Bluetooth) -> Vec<Event> {
    std::iter::from_fn(|| stack.poll_event()).collect()
}

fn commands(stack: &mut Bluetooth) -> Vec<Vec<u8>> {
    stack.transport().commands.drain(..).collect()
}

fn encoded(command: Command) -> Vec<u8> {
    command.encode().unwrap()
}

/// Data packet with a whole L2CAP packet.
fn acl(cid: u16, payload: &[u8]) -> Vec<u8> {
    let packet = l2cap::packet(cid, payload);
    let mut data = words(&[HANDLE | 2 << 12, packet.len() as u16]);
    data.extend(packet);
    data
}

fn signal(code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let mut payload = vec![code, id];
    payload.extend((data.len() as u16).to_le_bytes());
    payload.extend(data);
    acl(l2cap::SIGNAL_CID, &payload)
}

/// Takes a packet that the stack sent, which makes room in the controller.
fn sent(stack: &mut Bluetooth) -> Option<Vec<u8>> {
    let packet = stack.transport().data.pop_front()?;
    completed(stack, 1);
    Some(packet)
}

fn completed(stack: &mut Bluetooth, count: u8) {
    let parameters = [1, HANDLE as u8, 0, count, 0];
    stack.handle_event(&event(0x13, &parameters)).unwrap();
}

/// Takes a signal that the stack sent: code, identifier and data.
fn sent_signal(stack: &mut Bluetooth) -> Option<(u8, u8, Vec<u8>)> {
    let packet = sent(stack)?;
    assert_eq!(word(&packet, 0), HANDLE | 2 << 12);
    assert_eq!(word(&packet, 6), l2cap::SIGNAL_CID);
    let signal = Signal::take(&mut &packet[8..]).unwrap();
    Some((signal.code, signal.id, signal.data.to_vec()))
}

/// Remote that agrees to everything. Its channels have the numbers of the stack
/// plus 0x100.
fn run_remote(stack: &mut Bluetooth) {
    while let Some((code, id, data)) = sent_signal(stack) {
        let packets = match code {
            code::CONNECTION_REQUEST => {
                let local = word(&data, 2);
                vec![signal(
                    code::CONNECTION_RESPONSE,
                    id,
                    &words(&[local + 0x100, local, 0, 0]),
                )]
            }
            code::CONFIGURATION_REQUEST => {
                let local = word(&data, 0) - 0x100;
                assert_eq!(data[4..8], [1, 2, 0xa1, 0x02]);
                let mut request = words(&[local, 0]);
                request.extend([1, 2, 185, 0]);
                vec![
                    signal(code::CONFIGURATION_RESPONSE, id, &words(&[local, 0, 0])),
                    signal(code::CONFIGURATION_REQUEST, 0x70, &request),
                ]
            }
            code::DISCONNECTION_REQUEST => vec![signal(code::DISCONNECTION_RESPONSE, id, &data)],
            code::CONFIGURATION_RESPONSE => {
                assert_eq!(word(&data, 4), 0);
                vec![]
            }
            code => panic!("unexpected signal {code}"),
        };
        for packet in packets {
            stack.handle_acl(&packet).unwrap();
        }
    }
}

fn link_up(stack: &mut Bluetooth) {
    let mut parameters = vec![0, HANDLE as u8, 0];
    parameters.extend(REMOTE.0);
    parameters.extend([1, 0]);
    stack.handle_event(&event(0x03, &parameters)).unwrap();
}

fn link_down(stack: &mut Bluetooth, reason: Status) {
    let parameters = [0, HANDLE as u8, 0, reason.0];
    stack.handle_event(&event(0x05, &parameters)).unwrap();
}

fn open(connection: ConnectionId, channel: Channel) -> Event {
    Event::ChannelOpen {
        connection,
        channel,
        result: Ok(()),
    }
}

/// Stack with an open connection. The control channel is 0x40, the interrupt
/// channel is 0x41.
fn connected(options: Options) -> (Bluetooth, ConnectionId) {
    let mut stack = ready(options);
    let id = stack.connect(REMOTE).unwrap();
    commands(&mut stack);
    link_up(&mut stack);
    run_remote(&mut stack);
    stack.connect_interrupt(id).unwrap();
    run_remote(&mut stack);
    assert_eq!(
        events(&mut stack),
        [open(id, Channel::Control), open(id, Channel::Interrupt)]
    );
    commands(&mut stack);
    (stack, id)
}

#[test]
fn setup_runs_in_the_upstream_order() {
    let mut stack = Stack::new(Wire::default());
    stack.init_core().unwrap();
    // An unrelated answer does not count.
    stack
        .handle_event(&complete(Opcode::INQUIRY, Status::SUCCESS, &[]))
        .unwrap();
    assert_eq!(
        run_commands(&mut stack),
        [
            Opcode::RESET,
            Opcode::READ_BUFFER_SIZE,
            Opcode::WRITE_CLASS_OF_DEVICE,
            Opcode::WRITE_LOCAL_NAME,
            Opcode::WRITE_PIN_TYPE,
            Opcode::HOST_BUFFER_SIZE,
            Opcode::READ_LOCAL_VERSION_INFORMATION,
            Opcode::READ_DEVICE_ADDRESS,
            Opcode::READ_LOCAL_FEATURES,
            Opcode::WRITE_INQUIRY_MODE,
            Opcode::WRITE_PAGE_SCAN_TYPE,
            Opcode::WRITE_INQUIRY_SCAN_TYPE,
            Opcode::WRITE_CLASS_OF_DEVICE,
            Opcode::WRITE_PAGE_TIMEOUT,
        ]
    );
    assert_eq!(
        events(&mut stack),
        [Event::Completed {
            operation: Operation::InitCore,
            result: Ok(()),
        }]
    );
    assert_eq!(stack.address(), CONSOLE);
    assert_eq!(stack.version().hci_revision, 0x1234);
    assert_eq!(stack.version().lmp_subversion, 0x5678);
    assert!(
        stack
            .features()
            .contains(Features::FIVE_SLOT | Features::HV3)
    );

    stack
        .apply_patch(FirmwarePatch {
            body: &[1, 2, 3],
            end: &[4],
        })
        .unwrap();
    let patch = run_commands(&mut stack);
    assert_eq!(
        patch[..4],
        [
            Opcode::VENDOR_PATCH_START,
            Opcode::VENDOR_PATCH_CONTINUE,
            Opcode::VENDOR_PATCH_END,
            Opcode::RESET,
        ]
    );
    assert_eq!(patch.len(), 12);

    stack.init_sub().unwrap();
    assert_eq!(
        *run_commands(&mut stack).last().unwrap(),
        Opcode::WRITE_SCAN_ENABLE
    );
    stack.set_event_filter(EventFilter::ClearAll).unwrap();
    run_commands(&mut stack);
    stack.read_address().unwrap();
    run_commands(&mut stack);
    stack.shutdown().unwrap();
    assert_eq!(run_commands(&mut stack), [Opcode::RESET]);
    assert!(!stack.is_ready());
    let operations = events(&mut stack).into_iter().map(|event| match event {
        Event::Completed {
            operation,
            result: Ok(()),
        } => operation,
        event => panic!("{event:?}"),
    });
    assert_eq!(
        operations.collect::<Vec<_>>(),
        [
            Operation::ApplyPatch,
            Operation::InitSub,
            Operation::SetEventFilter,
            Operation::ReadAddress,
            Operation::Shutdown,
        ]
    );
}

#[test]
fn failed_commands_end_an_operation() {
    let mut stack = Stack::new(Wire::default());
    stack.init_core().unwrap();
    let failure = complete(Opcode::RESET, Status::HARDWARE_FAILURE, &[]);
    stack.handle_event(&failure).unwrap();
    assert_eq!(
        stack.poll_event(),
        Some(Event::Completed {
            operation: Operation::InitCore,
            result: Err(Error::NotConnected),
        })
    );
    assert!(!stack.is_ready());

    stack.read_address().unwrap();
    // Too short for an address.
    let short = complete(Opcode::READ_DEVICE_ADDRESS, Status::SUCCESS, &[1, 2]);
    assert_eq!(stack.handle_event(&short), Err(Error::PacketSize));
    assert_eq!(
        stack.poll_event(),
        Some(Event::Completed {
            operation: Operation::ReadAddress,
            result: Err(Error::BadValue),
        })
    );

    stack.read_address().unwrap();
    stack.cancel();
    stack
        .handle_event(&complete(
            Opcode::READ_DEVICE_ADDRESS,
            Status::SUCCESS,
            &REMOTE.0,
        ))
        .unwrap();
    assert_eq!(stack.poll_event(), None);
    assert_eq!(stack.address(), REMOTE);
}

#[test]
fn link_keys_go_to_and_from_the_controller() {
    let mut stack = ready(Options::default());
    let key = StoredLinkKey {
        address: REMOTE,
        key: LinkKey([7; 16]),
    };
    stack.read_stored_link_keys().unwrap();
    let mut parameters = vec![1];
    parameters.extend(REMOTE.0);
    parameters.extend([7; 16]);
    stack.handle_event(&event(0x15, &parameters)).unwrap();
    run_commands(&mut stack);
    assert_eq!(stack.stored_link_keys(), [key]);

    stack.handle_event(&event(0x18, &parameters[1..])).unwrap();
    stack.handle_event(&event(0x17, &REMOTE.0)).unwrap();
    assert_eq!(
        events(&mut stack)[1..],
        [
            Event::LinkKeyNotification(key),
            Event::LinkKeyRequest(REMOTE)
        ]
    );
    stack.reply_link_key(REMOTE, Some(key.key)).unwrap();
    stack.reply_link_key(REMOTE, None).unwrap();
    stack.write_stored_link_key(key).unwrap();
    stack.delete_stored_link_key(REMOTE).unwrap();
    stack.clear_stored_link_keys().unwrap();
    assert_eq!(
        run_commands(&mut stack),
        [
            Opcode::LINK_KEY_REQUEST_REPLY,
            Opcode::LINK_KEY_REQUEST_NEGATIVE_REPLY,
            Opcode::WRITE_STORED_LINK_KEY,
            Opcode::DELETE_STORED_LINK_KEY,
            Opcode::DELETE_STORED_LINK_KEY,
        ]
    );
}

fn inquiry_result(stack: &mut Bluetooth) {
    let mut parameters = vec![1];
    parameters.extend(REMOTE.0);
    parameters.extend([2, 1, 0, 0x04, 0x25, 0, 0x34, 0x12]);
    stack.handle_event(&event(0x02, &parameters)).unwrap();
}

#[test]
fn inquiries_repeat_until_a_device_answers() {
    let mut stack = ready(Options::default());
    stack.start_inquiry(4, false).unwrap();
    let inquiry = vec![0x01, 0x04, 5, 0x00, 0x8b, 0x9e, 3, 4];
    assert_eq!(commands(&mut stack), std::slice::from_ref(&inquiry));
    stack.handle_event(&event(0x01, &[0])).unwrap();
    assert_eq!(commands(&mut stack), [inquiry]);
    assert_eq!(stack.poll_event(), None);

    inquiry_result(&mut stack);
    assert!(stack.inquiry_results().is_empty());
    stack.handle_event(&event(0x01, &[0])).unwrap();
    assert_eq!(events(&mut stack), [Event::InquiryComplete]);
    assert_eq!(stack.inquiry_results()[0].address, REMOTE);
    // The old results stay unless told otherwise.
    stack.start_inquiry(4, false).unwrap();
    assert!(commands(&mut stack).is_empty());

    // Page parameters come from the inquiry.
    stack.connect(REMOTE).unwrap();
    assert_eq!(
        commands(&mut stack),
        [vec![
            0x05, 0x04, 13, 1, 2, 3, 4, 5, 6, 0xc0, 0xcc, 2, 1, 0x34, 0x12, 1
        ]]
    );

    stack.start_periodic_inquiry(4, true).unwrap();
    assert_eq!(stack.pair_mode(), PairMode::Temporary);
    commands(&mut stack);
    stack.handle_event(&event(0x01, &[0])).unwrap();
    assert!(commands(&mut stack).is_empty());
    // Guests pair with their own address, others with that of the console.
    for address in [REMOTE, CONSOLE] {
        stack.handle_event(&event(0x16, &REMOTE.0)).unwrap();
        let reply = Command::PinCodeReply {
            address: REMOTE,
            code: &address.0,
        };
        assert_eq!(commands(&mut stack), [encoded(reply)]);
        stack.stop_periodic_inquiry().unwrap();
        commands(&mut stack);
    }
}

#[test]
fn reports_messages_and_disconnection() {
    let (mut stack, id) = connected(Options::default());
    assert_eq!(stack.connect(REMOTE), Err(Error::InUse));

    stack.send_data(id, &[0x15, 0x00]).unwrap();
    let data = sent(&mut stack).unwrap();
    assert_eq!(data[4..], [3, 0, 0x41, 0x01, 0xa2, 0x15, 0x00]);
    // The device takes 185 bytes.
    assert_eq!(stack.send_data(id, &[0; 185]), Err(Error::Buffer));
    let data = sent(&mut stack).unwrap();
    assert_eq!(data.len(), 8 + 185);
    assert_eq!(stack.send_data(id, &[]), Err(Error::BadValue));

    stack.send_message(id, &[0x11, 0x10]).unwrap();
    stack.send_message(id, &[0x12, 0x00]).unwrap();
    let first = sent(&mut stack).unwrap();
    assert_eq!(first[4..], [3, 0, 0x40, 0x01, 0x52, 0x11, 0x10]);
    assert!(stack.transport().data.is_empty());
    stack.handle_acl(&acl(0x40, &[0x00])).unwrap();
    let second = sent(&mut stack).unwrap();
    assert_eq!(second[8..], [0x52, 0x12, 0x00]);
    stack.handle_acl(&acl(0x40, &[0x03])).unwrap();
    // A handshake without a message means nothing.
    stack.handle_acl(&acl(0x40, &[0x00])).unwrap();
    stack.handle_acl(&acl(0x41, &[0xa1, 0x30, 1, 2])).unwrap();
    stack.handle_acl(&acl(0x41, &[])).unwrap();
    assert_eq!(
        events(&mut stack),
        [
            Event::MessageSent {
                connection: id,
                result: Ok(())
            },
            Event::MessageSent {
                connection: id,
                result: Err(Error::BadValue)
            },
            Event::Report {
                connection: id,
                data: vec![0x30, 1, 2]
            },
        ]
    );

    stack.send_message(id, &[0x15]).unwrap();
    sent(&mut stack).unwrap();
    stack.disconnect(id).unwrap();
    assert_eq!(stack.send_data(id, &[1]), Err(Error::Closed));
    run_remote(&mut stack);
    assert_eq!(
        events(&mut stack),
        [
            Event::MessageSent {
                connection: id,
                result: Err(Error::Closed)
            },
            Event::Disconnected { connection: id }
        ]
    );
    assert_eq!(commands(&mut stack), [vec![0x06, 0x04, 3, 0x0b, 0, 0x13]]);
    link_down(&mut stack, Status::CONNECTION_TERMINATED_BY_LOCAL_HOST);
    assert_eq!(
        events(&mut stack),
        [Event::LinkLost {
            address: REMOTE,
            reason: Status::CONNECTION_TERMINATED_BY_LOCAL_HOST
        }]
    );
    assert_eq!(stack.send_data(id, &[1]), Err(Error::NotConnected));
    assert!(stack.connect(REMOTE).is_ok());
}

#[test]
fn devices_can_connect_on_their_own() {
    let mut stack = ready(Options::default());
    let mut request = REMOTE.0.to_vec();
    request.extend([0x04, 0x25, 0, 1]);
    stack.handle_event(&event(0x04, &request)).unwrap();
    assert_eq!(
        events(&mut stack),
        [Event::ConnectionRequest {
            address: REMOTE,
            class: [0x04, 0x25, 0],
            link_type: 1
        }]
    );
    let id = stack.listen(REMOTE).unwrap();
    stack.accept(REMOTE).unwrap();
    link_up(&mut stack);
    stack
        .handle_event(&event(0x06, &[0, HANDLE as u8, 0]))
        .unwrap();
    assert_eq!(
        run_commands(&mut stack),
        [
            Opcode::ACCEPT_CONNECTION_REQUEST,
            Opcode::AUTHENTICATION_REQUESTED,
            Opcode::WRITE_LINK_POLICY,
        ]
    );

    for (channel, psm, local) in [
        (Channel::Control, 0x11, 0x40),
        (Channel::Interrupt, 0x13, 0x41),
    ] {
        if channel == Channel::Interrupt {
            // Nobody listens yet.
            stack
                .handle_acl(&signal(2, 1, &words(&[psm, 0x77])))
                .unwrap();
            assert_eq!(
                sent_signal(&mut stack),
                Some((3, 1, words(&[0, 0x77, 2, 0])))
            );
            stack.listen_interrupt(id).unwrap();
        }
        stack
            .handle_acl(&signal(2, 5, &words(&[psm, 0x99])))
            .unwrap();
        assert_eq!(
            sent_signal(&mut stack),
            Some((3, 5, words(&[local, 0x99, 0, 0])))
        );
        stack
            .handle_acl(&signal(4, 6, &words(&[local, 0])))
            .unwrap();
        let (code, own_id, data) = sent_signal(&mut stack).unwrap();
        assert_eq!((code, &data[..4]), (4, &words(&[0x99, 0])[..]));
        assert_eq!(sent_signal(&mut stack), Some((5, 6, words(&[0x99, 0, 0]))));
        assert_eq!(stack.poll_event(), None);
        stack
            .handle_acl(&signal(5, own_id, &words(&[local, 0, 0])))
            .unwrap();
        assert_eq!(events(&mut stack), [open(id, channel)]);
    }

    // The device closes both channels before the link.
    for (local, rest) in [(0x41, 0), (0x40, 1)] {
        stack
            .handle_acl(&signal(6, 9, &words(&[local, 0x99])))
            .unwrap();
        assert_eq!(sent_signal(&mut stack), Some((7, 9, words(&[local, 0x99]))));
        assert_eq!(events(&mut stack).len(), rest);
    }
    assert!(stack.is_connected(REMOTE));
    assert!(commands(&mut stack).is_empty());
}

#[test]
fn packets_are_split_and_wait_for_room() {
    let (mut stack, id) = connected(Options::default());
    for _ in 0..12 {
        stack.send_data(id, &[0x55; 100]).unwrap();
    }
    assert_eq!(stack.transport().data.len(), 10);
    completed(&mut stack, 1);
    assert_eq!(stack.transport().data.len(), 11);
    // More than the controller holds does not add credits.
    completed(&mut stack, 200);
    assert_eq!(stack.transport().data.len(), 12);
    for _ in 0..12 {
        stack.send_data(id, &[0x55; 100]).unwrap();
    }
    assert_eq!(stack.transport().data.len(), 21);
    // The queue has an end.
    assert!((0..20).any(|_| stack.send_data(id, &[1]) == Err(Error::OutOfMemory)));
    for _ in 0..3 {
        completed(&mut stack, 200);
    }

    // A long signal comes in parts and gets its answer.
    let whole = signal(code::ECHO_REQUEST, 0x33, &[0xee; 50]);
    let (start, rest) = whole[4..].split_at(9);
    stack.transport().data.clear();
    for (flag, part) in [(2, start), (1, &rest[..20]), (1, &rest[20..])] {
        assert!(stack.transport().data.is_empty());
        let mut packet = words(&[HANDLE | flag << 12, part.len() as u16]);
        packet.extend(part);
        stack.handle_acl(&packet).unwrap();
    }
    assert_eq!(sent_signal(&mut stack), Some((9, 0x33, vec![])));

    // Parts without a start and parts that are too long are dropped.
    let mut packet = words(&[HANDLE | 1 << 12, 2]);
    packet.extend([1, 2]);
    assert_eq!(stack.handle_acl(&packet), Err(Error::BadValue));
    let mut packet = words(&[HANDLE | 2 << 12, 5]);
    packet.extend([2, 0, 1, 0, 9]);
    stack.handle_acl(&packet).unwrap();
    let mut packet = words(&[HANDLE | 1 << 12, 2]);
    packet.extend([1, 2]);
    assert_eq!(stack.handle_acl(&packet), Err(Error::PacketSize));
}

#[test]
fn small_controller_buffers_split_packets() {
    let mut stack = ready(Options::default());
    stack.read_address().unwrap();
    let sizes = [27, 0, 0, 100, 0, 0, 0];
    stack
        .handle_event(&complete(Opcode::READ_BUFFER_SIZE, Status::SUCCESS, &sizes))
        .unwrap();
    stack.connect(REMOTE).unwrap();
    link_up(&mut stack);
    run_remote(&mut stack);
    let id = match events(&mut stack).as_slice() {
        [Event::ChannelOpen { connection, .. }] => *connection,
        events => panic!("{events:?}"),
    };
    stack.send_message(id, &[0x16; 40]).unwrap();
    let parts: Vec<_> = stack.transport().data.drain(..).collect();
    let heads: Vec<_> = parts.iter().map(|p| (word(p, 0) >> 12, p.len())).collect();
    assert_eq!(heads, [(2, 31), (1, 22)]);
}

#[test]
fn lost_links_end_connections() {
    let (mut stack, id) = connected(Options::default());
    stack.ping(REMOTE).unwrap();
    let (_, echo, _) = sent_signal(&mut stack).unwrap();
    stack.handle_acl(&signal(9, echo, &[])).unwrap();
    assert_eq!(events(&mut stack), [Event::Pong(REMOTE)]);

    link_down(&mut stack, Status::CONNECTION_TIMEOUT);
    assert_eq!(
        events(&mut stack),
        [
            Event::Disconnected { connection: id },
            Event::LinkLost {
                address: REMOTE,
                reason: Status::CONNECTION_TIMEOUT
            }
        ]
    );

    // The device does not answer the call.
    let id = stack.connect(REMOTE).unwrap();
    let mut parameters = vec![Status::PAGE_TIMEOUT.0, 0, 0];
    parameters.extend(REMOTE.0);
    parameters.extend([1, 0]);
    stack.handle_event(&event(0x03, &parameters)).unwrap();
    let failed = Event::ChannelOpen {
        connection: id,
        channel: Channel::Control,
        result: Err(Error::NotConnected),
    };
    assert_eq!(
        events(&mut stack),
        [failed, Event::Disconnected { connection: id }]
    );
    assert!(!stack.is_connected(REMOTE));

    // The program changes its mind before the link is up.
    let id = stack.connect(REMOTE).unwrap();
    stack.disconnect(id).unwrap();
    assert_eq!(events(&mut stack), [Event::Disconnected { connection: id }]);
    commands(&mut stack);
    link_up(&mut stack);
    assert_eq!(commands(&mut stack), [vec![0x06, 0x04, 3, 0x0b, 0, 0x13]]);
}

/// Connection whose control channel waits for its configuration.
fn configuring(options: Options) -> (Bluetooth, ConnectionId, u8) {
    let mut stack = ready(options);
    let id = stack.connect(REMOTE).unwrap();
    link_up(&mut stack);
    let (_, request, _) = sent_signal(&mut stack).unwrap();
    let pending = words(&[0, 0x40, 1, 0]);
    stack.handle_acl(&signal(3, request, &pending)).unwrap();
    assert_eq!(sent_signal(&mut stack), None);
    let accepted = words(&[0x140, 0x40, 0, 0]);
    stack.handle_acl(&signal(3, request, &accepted)).unwrap();
    let (code, request, _) = sent_signal(&mut stack).unwrap();
    assert_eq!(code, code::CONFIGURATION_REQUEST);
    commands(&mut stack);
    (stack, id, request)
}

#[test]
fn configurations_are_negotiated() {
    let (mut stack, id, request) = configuring(Options::default());
    // Unknown options are named in the answer, hints are not.
    let mut options = words(&[0x40, 0]);
    options.extend([0x07, 1, 0xaa, 0x87, 0, 0x01, 2, 100, 0]);
    stack.handle_acl(&signal(4, 1, &options)).unwrap();
    let mut answer = words(&[0x140, 0, 3]);
    answer.extend([0x07, 1, 0xaa]);
    assert_eq!(sent_signal(&mut stack), Some((5, 1, answer)));

    // Guaranteed service comes back, also from a request in two parts.
    let service = [3, 4, 0, 2, 0, 0];
    let mut options = words(&[0x40, 1]);
    options.extend(service);
    stack.handle_acl(&signal(4, 2, &options)).unwrap();
    assert_eq!(sent_signal(&mut stack), Some((5, 2, words(&[0x140, 0, 0]))));
    stack.handle_acl(&signal(4, 3, &words(&[0x40, 0]))).unwrap();
    let mut answer = words(&[0x140, 0, 0]);
    answer.extend(service);
    assert_eq!(sent_signal(&mut stack), Some((5, 3, answer)));

    // The device wants shorter packets.
    let mut refusal = words(&[0x40, 0, 1]);
    refusal.extend([1, 2, 48, 0]);
    stack.handle_acl(&signal(5, request, &refusal)).unwrap();
    let (_, request, data) = sent_signal(&mut stack).unwrap();
    assert_eq!(data[4..], [1, 2, 48, 0]);
    // More of the answer follows.
    stack
        .handle_acl(&signal(5, request, &words(&[0x40, 1, 0])))
        .unwrap();
    assert_eq!(events(&mut stack), [open(id, Channel::Control)]);
    let (code, request, data) = sent_signal(&mut stack).unwrap();
    assert_eq!((code, data), (4, words(&[0x140, 0])));
    stack
        .handle_acl(&signal(5, request, &words(&[0x40, 0, 0])))
        .unwrap();
    assert_eq!(stack.poll_event(), None);
}

#[test]
fn refused_configurations_end_the_connection() {
    let mut refusals = vec![words(&[0x40, 0, 2]), words(&[0x40, 0, 3])];
    for option in [&[1, 2, 0xff, 0xff][..], &[3, 2, 0, 2], &[1, 9]] {
        let mut refusal = words(&[0x40, 0, 1]);
        refusal.extend(option);
        refusals.push(refusal);
    }
    for refusal in refusals {
        let (mut stack, id, request) = configuring(Options::default());
        stack.handle_acl(&signal(5, request, &refusal)).unwrap();
        run_remote(&mut stack);
        assert!(matches!(
            events(&mut stack)[..],
            [
                Event::ChannelOpen { result: Err(_), .. },
                Event::Disconnected { connection }
            ] if connection == id
        ));
        assert_eq!(commands(&mut stack).len(), 1);
    }
}

#[test]
fn silent_devices_time_out() {
    let (mut stack, id, _) = configuring(Options::default());
    for second in 0..30 {
        assert_eq!(stack.poll_event(), None, "after {second} seconds");
        stack.tick().unwrap();
    }
    assert_eq!(
        events(&mut stack),
        [Event::ChannelOpen {
            connection: id,
            channel: Channel::Control,
            result: Err(Error::NotConnected)
        }]
    );
    run_remote(&mut stack);
    assert_eq!(events(&mut stack), [Event::Disconnected { connection: id }]);

    let options = Options {
        flush_timeout: 100,
        max_retransmissions: 1,
    };
    let mut stack = ready(options);
    let id = stack.connect(REMOTE).unwrap();
    link_up(&mut stack);
    let first = sent(&mut stack).unwrap();
    for _ in 0..60 {
        assert!(stack.transport().data.is_empty());
        stack.tick().unwrap();
    }
    assert_eq!(sent(&mut stack), Some(first));
    commands(&mut stack);
    for _ in 0..120 {
        assert_eq!(stack.poll_event(), None);
        stack.tick().unwrap();
    }
    assert_eq!(
        events(&mut stack).last(),
        Some(&Event::Disconnected { connection: id })
    );
    assert_eq!(commands(&mut stack).len(), 1);
}

#[test]
fn bad_signals_are_rejected() {
    let (mut stack, _) = connected(Options::default());
    for (packet, answer) in [
        (signal(0x0a, 1, &[1, 0]), words(&[0])),
        (signal(0x06, 2, &words(&[0x55, 1])), words(&[2, 0x55, 0])),
        (signal(0x04, 3, &words(&[0x55, 0])), words(&[2, 0x55, 0])),
        (signal(0x08, 4, &[0; 700]), words(&[1, 673])),
        (acl(0x50, &[1]), words(&[2, 0x50, 0])),
    ] {
        stack.handle_acl(&packet).unwrap();
        let (code, _, data) = sent_signal(&mut stack).unwrap();
        assert_eq!((code, data), (code::COMMAND_REJECT, answer));
    }
    // Answers to nothing.
    for code in [1, 3, 5, 7, 9] {
        stack.handle_acl(&signal(code, 0xcc, &[0; 8])).unwrap();
    }
    assert_eq!(sent_signal(&mut stack), None);
    assert!(events(&mut stack).is_empty());
}

#[test]
fn broken_transports_do_not_block_the_end() {
    let (mut stack, id) = connected(Options::default());
    stack.transport().broken = true;
    assert_eq!(stack.send_message(id, &[1]), Err(Error::Interface));
    stack.disconnect(id).unwrap();
    assert_eq!(events(&mut stack), [Event::Disconnected { connection: id }]);
}

/// Sends damaged versions of everything a device and the controller can say.
#[test]
fn damaged_packets_do_no_harm() {
    let mut seed = 0x2545_f491_u32;
    let mut random = move |limit: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % limit
    };
    let mut from_device = vec![
        acl(0x40, &[0x00]),
        acl(0x41, &[0xa1, 0x30, 0, 0]),
        signal(2, 1, &words(&[0x11, 0x77])),
        signal(4, 2, &[0x40, 0, 0, 0, 1, 2, 0, 1, 3, 2, 0, 2, 9, 1, 1]),
        signal(6, 3, &words(&[0x41, 0x141])),
    ];
    for code in 0..12 {
        for id in 1..10 {
            from_device.push(signal(code, id, &words(&[0x40, 0, 0, 0])));
        }
    }
    let from_controller: Vec<_> = (0..=0x23)
        .chain([0xff])
        .map(|code| event(code, &[1, HANDLE as u8, 0, 1, 2, 3, 4, 5, 6, 0, 0, 0, 0, 0]))
        .collect();

    for round in 0..3000 {
        let options = Options {
            flush_timeout: if round % 2 == 0 { 0xffff } else { 100 },
            max_retransmissions: 2,
        };
        let (mut stack, id) = connected(options);
        for _ in 0..12 {
            let events = random(8) == 0;
            let packets = if events {
                &from_controller
            } else {
                &from_device
            };
            let mut packet = packets[random(packets.len())].clone();
            for _ in 0..random(3) {
                let at = random(packet.len());
                packet[at] = random(256) as u8;
            }
            if random(4) == 0 {
                packet.truncate(random(packet.len()));
            }
            let _ = match events {
                true => stack.handle_event(&packet),
                false => stack.handle_acl(&packet),
            };
            let _ = match random(6) {
                0 => stack.send_message(id, &[1, 2]),
                1 => stack.send_data(id, &[1, 2]),
                2 => stack.tick(),
                3 => stack.disconnect(id),
                _ => Ok(()),
            };
        }
        // The stack still works.
        stack.transport().data.clear();
        stack.transport().commands.clear();
        stack.init_core().unwrap();
        run_commands(&mut stack);
        assert!(stack.is_ready());
        assert!(stack.connect(REMOTE).is_ok());
    }
}
