// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

mod common;

use std::cell::Cell;
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::time::Duration;

use common::{A, B, Cable, address, read_all, segment};
use ogc_lwip::checksum::checksum;
use ogc_lwip::socket::SocketOptions;
use ogc_lwip::tcp::{TcpPriority, TcpState};
use ogc_lwip::wire::{
    ArpMessage, EthernetHeader, IcmpHeader, Ipv4Header, TcpFlags, Unreachable, protocol,
};
use ogc_lwip::{Config, Error, UdpFlags};

const SECOND: Duration = Duration::from_secs(1);

fn ping(sequence: u16, len: usize) -> Vec<u8> {
    let header = IcmpHeader {
        kind: IcmpHeader::ECHO,
        code: 0,
        checksum: 0,
        rest: 0x1234_0000 | u32::from(sequence),
    };
    let mut message = header.to_bytes().to_vec();
    message.extend((0..len).map(|i| i as u8));
    let sum = checksum(&message);
    message[2..4].copy_from_slice(&sum.to_be_bytes());
    message
}

#[test]
fn asks_for_the_hardware_address_once_and_pings() {
    let mut cable = Cable::new();
    let raw = cable.a.raw_open(protocol::ICMP).unwrap();
    for sequence in 0..3 {
        let request = ping(sequence, 56);
        cable.a.raw_send_to(raw, &request, B).unwrap();
        cable.run(SECOND);
        let (reply, source) = cable.a.raw_receive(raw).unwrap();
        assert_eq!(source, B);
        let ip = Ipv4Header::parse(&reply).unwrap();
        let reply = &reply[ip.header_len..];
        assert_eq!(checksum(reply), 0);
        assert_eq!(reply[0], IcmpHeader::ECHO_REPLY);
        assert_eq!(reply[4..], request[4..]);
    }
    let arp: Vec<ArpMessage> = cable
        .log
        .iter()
        .filter(|(_, frame)| frame[12..14] == [8, 6])
        .map(|(_, frame)| ArpMessage::parse(&frame[EthernetHeader::LEN..]).unwrap())
        .collect();
    assert_eq!(arp.len(), 2);
    assert_eq!((arp[0].operation, arp[0].target_ip), (1, B));
    assert_eq!((arp[1].operation, arp[1].sender_mac), (2, common::mac(2)));
    assert_eq!(cable.log.len(), 2 + 6);
}

#[test]
fn a_ping_can_be_larger_than_a_frame() {
    let mut cable = Cable::new();
    let raw = cable.a.raw_open(protocol::ICMP).unwrap();
    // The first packet for a host only waits for its address in one piece.
    cable.a.raw_send_to(raw, &ping(0, 8), B).unwrap();
    cable.run(SECOND);
    cable.a.raw_receive(raw).unwrap();
    let request = ping(1, 5000);
    cable.a.raw_send_to(raw, &request, B).unwrap();
    cable.run(SECOND);
    let (reply, _) = cable.a.raw_receive(raw).unwrap();
    assert_eq!(reply.len(), 20 + 5008);
    assert_eq!(reply[24..], request[4..]);
    assert!(cable.log.iter().all(|(_, frame)| frame.len() <= 1514));
}

#[test]
fn an_unknown_host_gets_no_packets() {
    let mut cable = Cable::new();
    let udp = cable.a.udp_open().unwrap();
    let nobody = address(Ipv4Addr::new(192, 168, 1, 9), 7);
    cable.a.udp_send_to(udp, b"hello", nobody).unwrap();
    cable.run(30 * SECOND);
    assert_eq!(cable.log.len(), 1);
}

#[test]
fn packets_for_other_networks_go_to_the_gateway() {
    let mut cable = Cable::new();
    let udp = cable.a.udp_open().unwrap();
    let far = address(Ipv4Addr::new(8, 8, 8, 8), 53);
    cable.a.udp_send_to(udp, b"hello", far).unwrap();
    cable.step();
    let request = ArpMessage::parse(&cable.log[0].1[14..]).unwrap();
    assert_eq!(request.target_ip, Ipv4Addr::new(192, 168, 1, 254));
}

#[test]
fn udp_ports_get_their_datagrams() {
    let mut cable = Cable::new();
    let server = cable.b.udp_open().unwrap();
    let any = address(Ipv4Addr::UNSPECIFIED, 53);
    cable.b.udp_bind(server, any).unwrap();
    let client = cable.a.udp_open().unwrap();
    cable.a.udp_connect(client, address(B, 53)).unwrap();
    for flags in [
        UdpFlags::empty(),
        UdpFlags::NO_CHECKSUM,
        UdpFlags::LITE,
        UdpFlags::empty(),
    ] {
        cable.a.udp_set_flags(client, flags).unwrap();
        cable.a.udp_set_checksum_len(client, 10).unwrap();
        cable.a.udp_send(client, b"question").unwrap();
        cable.run(SECOND);
        let (question, source) = cable.b.udp_receive(server).unwrap();
        assert_eq!(*question, *b"question", "{flags:?}");
        assert_eq!(source, address(A, 4096));
        cable.b.udp_send_to(server, b"answer", source).unwrap();
        cable.run(SECOND);
        let (answer, source) = cable.a.udp_receive(client).unwrap();
        assert_eq!((&*answer, source), (&b"answer"[..], address(B, 53)));
    }
}

#[test]
fn a_connected_udp_port_ignores_other_peers() {
    let mut cable = Cable::new();
    let client = cable.a.udp_open().unwrap();
    cable.a.udp_bind(client, address(A, 1000)).unwrap();
    cable.a.udp_connect(client, address(B, 53)).unwrap();
    let other = cable.b.udp_open().unwrap();
    cable.b.udp_bind(other, address(B, 54)).unwrap();
    cable.b.udp_send_to(other, b"x", address(A, 1000)).unwrap();
    cable.run(SECOND);
    assert_eq!(cable.a.udp_receive(client), None);
    cable.a.udp_disconnect(client).unwrap();
    cable.b.udp_send_to(other, b"x", address(A, 1000)).unwrap();
    cable.run(SECOND);
    assert!(cable.a.udp_receive(client).is_some());
}

#[test]
fn a_closed_udp_port_is_reported() {
    let mut cable = Cable::new();
    let raw = cable.a.raw_open(protocol::ICMP).unwrap();
    let udp = cable.a.udp_open().unwrap();
    cable.a.udp_send_to(udp, b"hello", address(B, 9)).unwrap();
    cable.run(SECOND);
    let (message, _) = cable.a.raw_receive(raw).unwrap();
    let icmp = IcmpHeader::parse(&message[20..]).unwrap();
    assert_eq!(icmp.kind, IcmpHeader::UNREACHABLE);
    assert_eq!(icmp.code, Unreachable::Port as u8);
    let quoted = Ipv4Header::parse(&message[28..]);
    // Only the first 8 bytes of the datagram come back.
    assert!(quoted.is_err());
    assert_eq!(message.len(), 28 + 28);
    assert_eq!(cable.b.stats().udp.protocol_errors, 1);
}

#[test]
fn datagrams_have_a_limit() {
    let config = Config {
        received_datagrams: 3,
        ..Config::DEFAULT
    };
    let mut cable = Cable::with_config(config);
    let server = cable.b.udp_open().unwrap();
    cable.b.udp_bind(server, address(B, 53)).unwrap();
    let client = cable.a.udp_open().unwrap();
    for _ in 0..5 {
        cable.a.udp_send_to(client, b"x", address(B, 53)).unwrap();
        cable.run(SECOND);
    }
    let received = std::iter::from_fn(|| cable.b.udp_receive(server)).count();
    assert_eq!(received, 3);
    assert_eq!(cable.b.stats().udp.memory_errors, 2);
}

/// Sends `data` both ways at once and returns what arrived.
fn exchange(cable: &mut Cable, data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let (a, b) = cable.connect();
    let (mut sent_a, mut sent_b) = (0, 0);
    let (mut at_a, mut at_b) = (Vec::new(), Vec::new());
    cable.run_until(600 * SECOND, |cable| {
        for (stack, id, sent) in [
            (&mut cable.a, a, &mut sent_a),
            (&mut cable.b, b, &mut sent_b),
        ] {
            match stack.tcp_write(id, &data[*sent..]) {
                Ok(len) => *sent += len,
                Err(error) => assert_eq!(error, Error::WouldBlock),
            }
        }
        read_all(&mut cable.a, a, &mut at_a);
        read_all(&mut cable.b, b, &mut at_b);
        at_a.len() == data.len() && at_b.len() == data.len()
    });
    // `a` closes first, and both sides learn about it.
    cable.a.tcp_close(a);
    cable.run(SECOND);
    assert_eq!(cable.a.tcp_state(a), Some(TcpState::FinWait2));
    assert_eq!(cable.b.tcp_state(b), Some(TcpState::CloseWait));
    assert_eq!(cable.b.tcp_read(b, &mut [0]), Ok(0));
    cable.b.tcp_close(b);
    cable.run_until(20 * SECOND, |cable| cable.b.tcp_state(b).is_none());
    assert_eq!(cable.a.tcp_state(a), Some(TcpState::TimeWait));
    cable.run(125 * SECOND);
    assert_eq!(cable.a.tcp_state(a), None);
    (at_a, at_b)
}

fn data(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 + i / 251) as u8).collect()
}

#[test]
fn tcp_carries_data_both_ways() {
    let mut cable = Cable::new();
    let data = data(100_000);
    let (at_a, at_b) = exchange(&mut cable, &data);
    assert!(at_a == data && at_b == data);
    assert_eq!(cable.a.stats().tcp.retransmitted, 0);
    assert_eq!(cable.b.stats().tcp.retransmitted, 0);
    assert_eq!(cable.a.stats().tcp.dropped, 0);
}

#[test]
fn tcp_sends_a_lost_segment_again() {
    let mut cable = Cable::new();
    let count = Cell::new(0);
    cable.lose = Box::new(move |from_a, frame| {
        let has_data = segment(frame).is_some_and(|(_, data)| !data.is_empty());
        if from_a && has_data {
            count.set(count.get() + 1);
        }
        from_a && has_data && count.get() == 3
    });
    let data = data(20_000);
    let (at_a, at_b) = exchange(&mut cable, &data);
    assert!(at_a == data && at_b == data);
    assert_eq!(cable.a.stats().tcp.retransmitted, 1);
}

#[test]
fn tcp_survives_a_bad_network() {
    let config = Config {
        tcp_window: 8 * 1460,
        ..Config::DEFAULT
    };
    for seed in 1..8 {
        let mut cable = Cable::with_config(config);
        let (a, b) = cable.connect();
        let mut random = common::random(seed);
        cable.lose = Box::new(move |_, _| random() % 10 == 0);
        let data = data(60_000);
        let mut sent = 0;
        let mut received = Vec::new();
        cable.run_until(3600 * SECOND, |cable| {
            if let Ok(len) = cable.a.tcp_write(a, &data[sent..]) {
                sent += len;
            }
            read_all(&mut cable.b, b, &mut received);
            received.len() == data.len()
        });
        assert!(received == data, "seed {seed}");
        assert!(cable.a.stats().tcp.retransmitted > 0);
    }
}

#[test]
fn fast_retransmit_does_not_wait_for_the_timer() {
    let config = Config {
        tcp_window: 16 * 1460,
        ..Config::DEFAULT
    };
    let mut cable = Cable::with_config(config);
    let (a, b) = cable.connect();
    let data = data(100_000);
    let mut sent = 0;
    let mut received = Vec::new();
    let lost = Rc::new(Cell::new(0));
    let count = lost.clone();
    cable.lose = Box::new(move |from_a, frame| {
        if from_a && segment(frame).is_some_and(|(_, data)| !data.is_empty()) {
            count.set(count.get() + 1);
        }
        from_a && count.get() == 20
    });
    let start = cable.now;
    cable.run_until(60 * SECOND, |cable| {
        if let Ok(len) = cable.a.tcp_write(a, &data[sent..]) {
            sent += len;
        }
        read_all(&mut cable.b, b, &mut received);
        received.len() == data.len()
    });
    assert!(received == data);
    assert!(lost.get() > 20);
    assert_eq!(cable.a.stats().tcp.retransmitted, 1);
    // The retransmission timer alone needs more than a second.
    assert!(cable.now - start < SECOND, "{:?}", cable.now - start);
}

#[test]
fn a_reader_that_pauses_stops_the_sender() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    let data = data(10_000);
    assert_eq!(cable.a.tcp_write(a, &data), Ok(data.len()));
    // Longer than all retransmissions together would take.
    cable.run(3600 * SECOND);
    assert_eq!(cable.a.tcp_state(a), Some(TcpState::Established));
    assert!(cable.b.tcp_available(b) < 3000);
    let mut received = Vec::new();
    cable.run_until(120 * SECOND, |cable| {
        read_all(&mut cable.b, b, &mut received);
        received.len() == data.len()
    });
    assert!(received == data);
}

#[test]
fn a_lost_window_update_is_asked_for() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    let data = data(5_000);
    cable.a.tcp_write(a, &data).unwrap();
    cable.run(SECOND);
    cable.lose = Box::new(|_, _| true);
    let mut received = Vec::new();
    read_all(&mut cable.b, b, &mut received);
    cable.run(SECOND);
    cable.lose = Box::new(|_, _| false);
    cable.run_until(120 * SECOND, |cable| {
        read_all(&mut cable.b, b, &mut received);
        received.len() == data.len()
    });
    assert!(received == data);
}

#[test]
fn unsent_data_arrives_before_the_end() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    let data = data(30_000);
    cable.a.tcp_write(a, &data).unwrap();
    cable.a.tcp_close(a);
    assert_eq!(cable.a.tcp_write(a, b"x"), Err(Error::InvalidArgument));
    let mut received = Vec::new();
    cable.run_until(60 * SECOND, |cable| {
        read_all(&mut cable.b, b, &mut received);
        cable.b.tcp_state(b) == Some(TcpState::CloseWait)
    });
    read_all(&mut cable.b, b, &mut received);
    assert!(received == data);
}

#[test]
fn both_sides_can_close_at_once() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    cable.a.tcp_close(a);
    cable.b.tcp_close(b);
    cable.run(SECOND);
    assert_eq!(cable.a.tcp_state(a), Some(TcpState::TimeWait));
    assert_eq!(cable.b.tcp_state(b), Some(TcpState::TimeWait));
}

#[test]
fn a_closed_port_refuses_connections() {
    let mut cable = Cable::new();
    let id = cable.a.tcp_open().unwrap();
    cable.a.tcp_connect(id, address(B, 81)).unwrap();
    cable.run(SECOND);
    assert_eq!(cable.a.tcp_error(id), Some(Error::Reset));
    assert_eq!(cable.a.tcp_read(id, &mut [0]), Err(Error::Reset));
    assert_eq!(cable.a.tcp_write(id, b"x"), Err(Error::Reset));
}

#[test]
fn connecting_to_nobody_ends_after_a_while() {
    let mut cable = Cable::new();
    let id = cable.a.tcp_open().unwrap();
    let nobody = address(Ipv4Addr::new(192, 168, 1, 9), 80);
    cable.a.tcp_connect(id, nobody).unwrap();
    cable.run(10 * SECOND);
    assert_eq!(cable.a.tcp_state(id), Some(TcpState::SynSent));
    cable.run(10 * SECOND);
    assert_eq!(cable.a.tcp_error(id), Some(Error::Aborted));
}

#[test]
fn an_abort_resets_the_peer() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    cable.a.tcp_write(a, b"last words").unwrap();
    cable.step();
    cable.a.tcp_abort(a);
    cable.run(SECOND);
    assert_eq!(cable.a.tcp_state(a), None);
    let mut buffer = [0; 20];
    assert_eq!(cable.b.tcp_read(b, &mut buffer), Ok(10));
    assert_eq!(cable.b.tcp_read(b, &mut buffer), Err(Error::Reset));
}

#[test]
fn a_reset_outside_of_the_window_does_nothing() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    cable.run(SECOND);
    let reset = |offset: u32| {
        let (_, frame) = cable
            .log
            .iter()
            .rev()
            .find(|(from_a, frame)| *from_a && segment(frame).is_some())
            .unwrap();
        let mut frame = frame.clone();
        let tcp = 14 + 20;
        let seq = u32::from_be_bytes(frame[tcp + 4..tcp + 8].try_into().unwrap());
        frame[tcp + 4..tcp + 8].copy_from_slice(&(seq.wrapping_add(offset)).to_be_bytes());
        frame[tcp + 13] = TcpFlags::RST.bits();
        frame[tcp + 16..tcp + 18].fill(0);
        let sum = ogc_lwip::checksum::transport_checksum(&frame[tcp..], A, B, protocol::TCP);
        frame[tcp + 16..tcp + 18].copy_from_slice(&sum.to_be_bytes());
        ogc_lwip::Packet::from_slice(ogc_lwip::Layer::Raw, &frame)
    };
    let (far, near) = (reset(100_000), reset(0));
    cable.b.receive(cable.id_b, far).unwrap();
    assert_eq!(cable.b.tcp_state(b), Some(TcpState::Established));
    cable.b.receive(cable.id_b, near).unwrap();
    assert_eq!(cable.b.tcp_error(b), Some(Error::Reset));
    assert_eq!(cable.a.tcp_state(a), Some(TcpState::Established));
}

#[test]
fn a_full_backlog_makes_peers_wait() {
    let mut cable = Cable::new();
    let id = cable.b.tcp_open().unwrap();
    cable.b.tcp_bind(id, address(B, 80)).unwrap();
    let listener = cable.b.tcp_listen(id, 2).unwrap();
    let clients: Vec<_> = (0..3)
        .map(|_| {
            let id = cable.a.tcp_open().unwrap();
            cable.a.tcp_connect(id, address(B, 80)).unwrap();
            cable.run(SECOND / 10);
            id
        })
        .collect();
    assert_eq!(cable.a.tcp_state(clients[1]), Some(TcpState::Established));
    assert_eq!(cable.a.tcp_state(clients[2]), Some(TcpState::SynSent));
    let first = cable.b.tcp_accept(listener).unwrap();
    assert_eq!(cable.b.tcp_remote(first), cable.a.tcp_local(clients[0]));
    cable.run(5 * SECOND);
    assert_eq!(cable.a.tcp_state(clients[2]), Some(TcpState::Established));
    cable.b.tcp_close_listener(listener);
    cable.run(SECOND);
    assert_eq!(cable.a.tcp_state(clients[0]), Some(TcpState::Established));
    assert_eq!(cable.a.tcp_error(clients[1]), Some(Error::Reset));
}

#[test]
fn a_small_peer_gets_small_segments() {
    let small = Config {
        tcp_mss: 100,
        tcp_window: 250,
        ..Config::DEFAULT
    };
    let mut cable = Cable::new();
    (cable.b, cable.id_b) = common::host(small, 2);
    let id = cable.b.tcp_open().unwrap();
    cable.b.tcp_bind(id, address(B, 80)).unwrap();
    let listener = cable.b.tcp_listen(id, 1).unwrap();
    let a = cable.a.tcp_open().unwrap();
    cable.a.tcp_connect(a, address(B, 80)).unwrap();
    // This data is queued before the peer says what it can take.
    let data = data(3000);
    assert_eq!(cable.a.tcp_write(a, &data), Ok(3000));
    let mut b = None;
    let mut received = Vec::new();
    cable.run_until(60 * SECOND, |cable| {
        b = b.or_else(|| cable.b.tcp_accept(listener));
        if let Some(b) = b {
            read_all(&mut cable.b, b, &mut received);
        }
        received.len() == data.len()
    });
    assert!(received == data);
    let longest = cable.log.iter().filter_map(|(_, frame)| segment(frame));
    assert_eq!(longest.map(|(_, data)| data.len()).max(), Some(100));
}

#[test]
fn an_idle_connection_sends_nothing() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    cable.run(SECOND);
    let quiet = cable.log.len();
    cable.run(7300 * SECOND);
    assert_eq!(cable.log.len(), quiet);
    assert_eq!(cable.a.tcp_state(a), Some(TcpState::Established));
    assert_eq!(cable.b.tcp_state(b), Some(TcpState::Established));
}

#[test]
fn an_important_connection_replaces_another_one() {
    let config = Config {
        tcp_connections: 2,
        ..Config::DEFAULT
    };
    let mut cable = Cable::with_config(config);
    let (a, b) = cable.connect();
    cable.a.tcp_set_priority(a, TcpPriority::MAX).unwrap();
    let id = cable.a.tcp_open().unwrap();
    assert_eq!(cable.a.tcp_open(), Err(Error::OutOfMemory));
    cable.a.tcp_close(id);
    cable.a.tcp_set_priority(a, TcpPriority::MIN).unwrap();
    cable.a.tcp_open().unwrap();
    // The user still holds the aborted connection, but it takes no room.
    cable.a.tcp_open().unwrap();
    assert_eq!(cable.a.tcp_error(a), Some(Error::Aborted));
    assert_eq!(cable.a.tcp_open(), Err(Error::OutOfMemory));
    cable.run(SECOND);
    assert_eq!(cable.b.tcp_error(b), Some(Error::Reset));
}

#[test]
fn the_port_of_an_ended_connection_is_free() {
    let mut cable = Cable::new();
    let (a, b) = cable.connect();
    let port = cable.a.tcp_local(a).unwrap();
    let id = cable.a.tcp_open().unwrap();
    assert_eq!(cable.a.tcp_bind(id, port), Err(Error::AddressInUse));
    cable.b.tcp_abort(b);
    cable.run(SECOND);
    assert_eq!(cable.a.tcp_error(a), Some(Error::Reset));
    cable.a.tcp_bind(id, port).unwrap();
}

#[test]
fn a_new_address_aborts_connections() {
    let mut cable = Cable::new();
    let (a, _) = cable.connect();
    cable.a.set_ip(cable.id_a, Ipv4Addr::new(192, 168, 1, 7));
    assert_eq!(cable.a.tcp_error(a), Some(Error::Aborted));
}

#[test]
fn sequence_numbers_wrap_around() {
    let mut cable = Cable::new();
    // The first number of `a` is close to the end of the range.
    let mut numbers = [0, u32::MAX - 5000].into_iter().cycle();
    let mut stack = ogc_lwip::Stack::new(Config::DEFAULT, move || numbers.next().unwrap());
    let id = stack.add_ethernet(common::mac(1));
    stack.set_default_interface(id);
    stack.set_addresses(id, cable.a.interface(cable.id_a).unwrap().addresses());
    stack.set_up(id, true);
    (cable.a, cable.id_a) = (stack, id);
    let data = data(50_000);
    let (at_a, at_b) = exchange(&mut cable, &data);
    assert!(at_a == data && at_b == data);
    let wrapped = cable.log.iter().any(|(from_a, frame)| {
        *from_a && segment(frame).is_some_and(|(header, _)| header.seq.0 < 50_000)
    });
    assert!(wrapped);
}

#[test]
fn loopback_reaches_the_own_host() {
    let mut cable = Cable::new();
    let stack = &mut cable.a;
    let loopback = stack.add_loopback();
    assert_eq!(stack.find_interface("lo1").map(|i| i.id()), Some(loopback));
    let server = stack.udp_open().unwrap();
    stack
        .udp_bind(server, address(Ipv4Addr::UNSPECIFIED, 7))
        .unwrap();
    let client = stack.udp_open().unwrap();
    let target = address(Ipv4Addr::LOCALHOST, 7);
    stack.udp_send_to(client, b"me", target).unwrap();
    assert_eq!(stack.next_deadline(), Some(Duration::ZERO));
    stack.poll(Duration::from_millis(1));
    let (data, source) = stack.udp_receive(server).unwrap();
    assert_eq!((&*data, *source.ip()), (&b"me"[..], Ipv4Addr::LOCALHOST));
    assert_eq!(stack.next_frame(cable.id_a), None);
}

#[test]
fn an_idle_stack_has_no_deadline() {
    let mut cable = Cable::new();
    assert_eq!(cable.a.next_deadline(), None);
    let (a, _) = cable.connect();
    assert!(cable.a.next_deadline().is_some_and(|at| at > cable.now));
    cable.a.tcp_abort(a);
    // Only the entry in the ARP table is left.
    let deadline = cable.a.next_deadline().unwrap();
    assert!(deadline <= cable.now + 5 * SECOND);
    cable.run(1300 * SECOND);
    assert_eq!(cable.a.next_deadline(), None);
}

#[test]
fn socket_options_reach_accepted_connections() {
    use ogc_lwip::socket::SocketKind;
    let mut cable = Cable::new();
    let server = cable.b.socket_open(SocketKind::Stream).unwrap();
    let keep_alive = SocketOptions::KEEP_ALIVE;
    cable
        .b
        .socket_set_options(server, keep_alive, true)
        .unwrap();
    cable.b.socket_bind(server, address(B, 80)).unwrap();
    cable.b.socket_listen(server, 1).unwrap();
    let client = cable.a.socket_open(SocketKind::Stream).unwrap();
    let result = cable.a.socket_connect(client, address(B, 80));
    assert_eq!(result, Err(Error::InProgress));
    cable.run(SECOND);
    assert_eq!(cable.a.socket_connect_result(client), Ok(()));
    let (accepted, peer) = cable.b.socket_accept(server).unwrap();
    assert_eq!(cable.a.socket_local_address(client), Ok(peer));
    assert_eq!(cable.b.socket_options(accepted), Ok(keep_alive));
    cable
        .b
        .socket_set_keep_alive_idle(accepted, 60 * SECOND)
        .unwrap();
    // The peer answers for an hour, and then its cable is cut.
    let quiet = cable.log.len();
    cable.run(3600 * SECOND);
    assert!(cable.log.len() > quiet + 100);
    assert_eq!(cable.b.socket_connect_result(accepted), Ok(()));
    cable.lose = Box::new(|_, _| true);
    cable.run((60 + 9 * 75 + 2) * SECOND);
    let error = cable.b.socket_take_error(accepted);
    assert_eq!(error, Ok(Some(Error::Aborted)));
}
