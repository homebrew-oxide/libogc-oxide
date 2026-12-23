// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! Broken packets must never cause a panic or stop the stack.

mod common;

use std::net::Ipv4Addr;
use std::time::Duration;

use common::{A, B, Cable, address, random, read_all};
use ogc_lwip::checksum::{checksum, transport_checksum};
use ogc_lwip::wire::{Ipv4Header, TcpFlags, protocol};
use ogc_lwip::{Discard, Layer, Packet, TcpId};

/// Frames that `a` sends in a run with ARP, a ping, fragments, UDP and TCP.
fn frames() -> Vec<Vec<u8>> {
    let mut cable = Cable::new();
    let second = Duration::from_secs(1);
    let raw = cable.a.raw_open(protocol::ICMP).unwrap();
    let mut ping = vec![8, 0, 0, 0, 0, 1, 0, 1, 1, 2, 3, 4];
    let sum = checksum(&ping);
    ping[2..4].copy_from_slice(&sum.to_be_bytes());
    cable.a.raw_send_to(raw, &ping, B).unwrap();
    cable.run(second);
    let udp = cable.a.udp_open().unwrap();
    for len in [20, 1600] {
        let data = vec![7; len];
        cable.a.udp_send_to(udp, &data, address(B, 53)).unwrap();
        cable.run(second);
    }
    let (a, b) = cable.connect();
    cable.a.tcp_write(a, b"some data").unwrap();
    cable.run(second);
    cable.a.tcp_close(a);
    cable.b.tcp_close(b);
    cable.run(second);
    let from_a = cable.log.into_iter().filter(|(from_a, _)| *from_a);
    let frames: Vec<_> = from_a.map(|(_, frame)| frame).collect();
    assert!(frames.len() > 8);
    frames
}

/// Host `b` with open ports, and a connection to `a`.
///
/// The connection has the numbers of the one in [`frames`] if `same` is set. Its
/// segments are valid then.
fn target(same: bool) -> (Cable, TcpId, TcpId) {
    let mut cable = Cable::new();
    if !same {
        let id = cable.a.tcp_open().unwrap();
        cable.a.tcp_connect(id, address(B, 1)).unwrap();
        cable.a.tcp_abort(id);
    }
    let (a, b) = cable.connect();
    let udp = cable.b.udp_open().unwrap();
    let any = address(Ipv4Addr::UNSPECIFIED, 53);
    cable.b.udp_bind(udp, any).unwrap();
    cable.b.raw_open(protocol::ICMP).unwrap();
    cable.b.dhcp_start(cable.id_b).unwrap();
    (cable, a, b)
}

fn feed(cable: &mut Cable, frame: &[u8]) -> Result<(), Discard> {
    let result = cable
        .b
        .receive(cable.id_b, Packet::from_slice(Layer::Raw, frame));
    while cable.b.next_frame(cable.id_b).is_some() {}
    result
}

/// The connection from before still works.
fn check(cable: &mut Cable, a: TcpId, b: TcpId) {
    cable.a.tcp_write(a, b"still here").unwrap();
    let mut received = Vec::new();
    cable.run_until(Duration::from_secs(60), |cable| {
        read_all(&mut cable.b, b, &mut received);
        received.len() >= 10
    });
    assert_eq!(received, b"still here");
}

/// Corrects the checksums, so that the packet gets past them.
fn repair(frame: &mut [u8]) {
    let Some(ip_len) = frame.get(14).map(|byte| usize::from(byte & 0xf) * 4) else {
        return;
    };
    if frame[12..14] != [8, 0] || ip_len < 20 || frame.len() < 14 + ip_len {
        return;
    }
    let packet = &mut frame[14..];
    packet[10..12].fill(0);
    let sum = checksum(&packet[..ip_len]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
    let Ok(ip) = Ipv4Header::parse(packet) else {
        return;
    };
    let offset = match ip.protocol {
        protocol::TCP => 16,
        protocol::UDP => 6,
        protocol::ICMP => 2,
        _ => return,
    };
    let data = &mut packet[ip_len..ip.total_len];
    if data.len() < offset + 2 {
        return;
    }
    data[offset..offset + 2].fill(0);
    let sum = match ip.protocol {
        protocol::ICMP => checksum(data),
        _ => transport_checksum(data, ip.source, ip.destination, ip.protocol),
    };
    data[offset..offset + 2].copy_from_slice(&sum.to_be_bytes());
}

#[test]
fn cut_frames_are_dropped() {
    let (mut cable, a, b) = target(false);
    for frame in frames() {
        // Ethernet adds zeros to short frames, so only the packet itself counts.
        for len in 0..frame.len() {
            assert!(feed(&mut cable, &frame[..len]).is_err(), "{len} {frame:x?}");
        }
    }
    check(&mut cable, a, b);
}

#[test]
fn cut_packets_with_matching_headers_are_handled() {
    let (mut cable, a, b) = target(false);
    for frame in frames() {
        if frame[12..14] != [8, 0] {
            continue;
        }
        for len in 34..frame.len() {
            let mut cut = frame[..len].to_vec();
            cut[16..18].copy_from_slice(&((len - 14) as u16).to_be_bytes());
            repair(&mut cut);
            let _ = feed(&mut cable, &cut);
        }
    }
    check(&mut cable, a, b);
}

#[test]
fn a_flipped_bit_is_noticed() {
    let (mut cable, a, b) = target(false);
    for frame in frames() {
        // The Ethernet header and ARP have no checksum that the stack sees.
        if frame[12..14] != [8, 0] {
            continue;
        }
        let has_ports = frame[23] != protocol::ICMP;
        for bit in 14 * 8..frame.len() * 8 {
            let mut bad = frame.clone();
            bad[bit / 8] ^= 0x80 >> (bit % 8);
            let result = feed(&mut cable, &bad);
            if bit / 8 < 34 || !has_ports {
                assert!(result.is_err(), "bit {bit} of {frame:x?}");
            }
        }
    }
    check(&mut cable, a, b);
}

#[test]
fn repaired_garbage_is_handled() {
    let mut random = random(77);
    let frames = frames();
    for _ in 0..40 {
        let (mut cable, _, _) = target(true);
        for _ in 0..500 {
            let mut frame = frames[random() as usize % frames.len()].clone();
            for _ in 0..1 + random() % 4 {
                let index = 12 + random() as usize % (frame.len() - 12);
                frame[index] = random() as u8;
            }
            if random() % 4 == 0 {
                frame.truncate(random() as usize % (frame.len() + 1));
            }
            if frame.len() > 14 {
                repair(&mut frame);
            }
            let _ = feed(&mut cable, &frame);
        }
        // Time goes on without a panic, too.
        cable.run(Duration::from_secs(300));
    }
}

#[test]
fn random_segments_of_a_connection_are_handled() {
    for seed in 1..30 {
        let mut random = random(seed);
        let (mut cable, a, b) = target(true);
        cable.run(Duration::from_secs(1));
        let last = cable.log.iter().rev().find_map(|(from_a, frame)| {
            common::segment(frame)
                .filter(|_| *from_a)
                .map(|(header, _)| header)
        });
        let last = last.unwrap();
        for _ in 0..500 {
            let mut header = last;
            header.seq = header.seq + random() % 3000 - 1500;
            header.ack = header.ack + random() % 3000 - 1500;
            header.flags = TcpFlags::from_bits_truncate(random() as u8) - TcpFlags::RST;
            header.window = random() as u16;
            header.mss = (random() % 4 == 0).then(|| random() as u16);
            let mut segment = vec![0; header.header_len() + random() as usize % 1460];
            header.write(&mut segment);
            let ip = Ipv4Header {
                header_len: 20,
                tos: 0,
                total_len: 20 + segment.len(),
                id: 0,
                dont_fragment: true,
                more_fragments: false,
                fragment_offset: 0,
                ttl: 64,
                protocol: protocol::TCP,
                source: A,
                destination: B,
            };
            let mut frame = cable.log[0].1[..12].to_vec();
            frame.extend_from_slice(&[8, 0]);
            frame.extend_from_slice(&ip.to_bytes());
            frame.extend_from_slice(&segment);
            repair(&mut frame);
            feed(&mut cable, &frame).unwrap();
            let _ = cable.b.tcp_write(b, &[1; 100]);
            let _ = cable.b.tcp_read(b, &mut [0; 1000]);
            cable.now += Duration::from_millis((random() % 300).into());
            cable.b.poll(cable.now);
        }
        cable.a.tcp_abort(a);
        cable.b.tcp_close(b);
        cable.run(Duration::from_secs(1000));
        assert_eq!(cable.b.tcp_state(b), None, "seed {seed}");
    }
}

#[test]
fn answers_never_go_to_many_hosts() {
    let mut cable = Cable::new();
    cable.connect();
    let broadcast = Ipv4Addr::new(192, 168, 1, 255);
    for source in [broadcast, Ipv4Addr::BROADCAST, Ipv4Addr::new(224, 0, 0, 1)] {
        for frame in frames() {
            if frame[12..14] != [8, 0] {
                continue;
            }
            let mut spoofed = frame.clone();
            spoofed[26..30].copy_from_slice(&source.octets());
            repair(&mut spoofed);
            let packet = Packet::from_slice(Layer::Raw, &spoofed);
            let result = cable.b.receive(cable.id_b, packet);
            assert_eq!(result, Err(Discard::Malformed));
        }
    }
    assert_eq!(cable.b.next_frame(cable.id_b), None);
}
