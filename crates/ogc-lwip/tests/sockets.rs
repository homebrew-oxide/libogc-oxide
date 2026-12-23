// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Calls that wait, with a second host that runs while the first one sleeps.

mod common;

use std::cell::{Cell, RefCell};
use std::net::Ipv4Addr;
use std::rc::Rc;
use std::time::Duration;

use common::{A, B, MASK, address, mac};
use ogc_lwip::addr::MacAddress;
use ogc_lwip::blocking::AddressSource;
use ogc_lwip::socket::{Socket, SocketKind, SocketOptions, SocketSet};
use ogc_lwip::{
    Addresses, Clock, Config, Error, InterfaceId, Link, Local, Packet, Sleep, Sockets, Stack,
    UdpFlags,
};

const DATAGRAM: SocketKind = SocketKind::Datagram(UdpFlags::empty());

/// The other end of the cable: a host that echoes everything on port 7.
struct Peer {
    stack: Stack,
    id: InterfaceId,
    listener: Socket,
    echo: Socket,
    streams: Vec<Socket>,
}

impl Peer {
    fn new() -> Self {
        let (mut stack, id) = common::host(Config::DEFAULT, 2);
        let listener = stack.socket_open(SocketKind::Stream).unwrap();
        stack.socket_bind(listener, address(B, 7)).unwrap();
        stack.socket_listen(listener, 4).unwrap();
        let echo = stack.socket_open(DATAGRAM).unwrap();
        stack.socket_bind(echo, address(B, 7)).unwrap();
        Self {
            stack,
            id,
            listener,
            echo,
            streams: Vec::new(),
        }
    }

    fn run(&mut self, now: Duration) {
        let stack = &mut self.stack;
        stack.poll(now);
        if let Ok((stream, _)) = stack.socket_accept(self.listener) {
            self.streams.push(stream);
        }
        let mut buffer = [0; 1000];
        if let Ok((len, from)) = stack.socket_receive(self.echo, &mut buffer) {
            stack
                .socket_send_to(self.echo, &buffer[..len], from)
                .unwrap();
        }
        self.streams
            .retain(|stream| match stack.socket_receive(*stream, &mut buffer) {
                Ok((0, _)) => {
                    stack.socket_close(*stream).unwrap();
                    false
                }
                Ok((len, _)) => {
                    assert_eq!(stack.socket_send(*stream, &buffer[..len]), Ok(len));
                    true
                }
                Err(error) => error == Error::WouldBlock,
            });
    }
}

struct Cable(Rc<RefCell<Peer>>);

impl Link for Cable {
    fn mac(&self) -> MacAddress {
        mac(1)
    }

    fn is_up(&mut self) -> bool {
        true
    }

    fn poll(&mut self) {}

    fn receive(&mut self) -> Option<Packet> {
        let peer = &mut *self.0.borrow_mut();
        peer.stack.next_frame(peer.id)
    }

    fn can_send(&self) -> bool {
        true
    }

    fn send(&mut self, frame: &[u8]) {
        let peer = &mut *self.0.borrow_mut();
        let frame = Packet::from_slice(ogc_lwip::Layer::Raw, frame);
        let _ = peer.stack.receive(peer.id, frame);
    }
}

struct Time {
    now: Cell<Duration>,
    peer: Rc<RefCell<Peer>>,
}

impl Clock for Time {
    fn now(&self) -> Duration {
        self.now.get()
    }
}

impl Sleep for Time {
    fn sleep(&self, duration: Duration) {
        self.now.set(self.now.get() + duration);
        self.peer.borrow_mut().run(self.now.get());
    }
}

fn sockets() -> Sockets<Local<Cable, Time>> {
    let peer = Rc::new(RefCell::new(Peer::new()));
    let time = Time {
        now: Cell::new(Duration::ZERO),
        peer: peer.clone(),
    };
    let stack = Stack::new(Config::DEFAULT, common::random(5));
    let sockets = Sockets::new(Local::new(stack, Cable(peer), time));
    let addresses = Addresses {
        ip: A,
        netmask: MASK,
        gateway: B,
    };
    let source = AddressSource::Static(addresses);
    assert_eq!(sockets.configure(source), Ok(addresses));
    sockets
}

#[test]
fn configures_the_interface() {
    let sockets = sockets();
    assert_eq!(sockets.host_ip(), Some(A));
    assert_eq!(sockets.mac_address(), Some(mac(1)));
    let nothing = AddressSource::Static(Addresses::NONE);
    assert_eq!(sockets.configure(nothing), Err(Error::InvalidArgument));
    let start = sockets.host().now();
    let dhcp = AddressSource::Dhcp { tries: 20 };
    assert_eq!(sockets.configure(dhcp), Err(Error::NoAddress));
    let waited = sockets.host().now() - start;
    assert_eq!(waited, Duration::from_secs(10));
}

#[test]
fn streams_send_and_receive() {
    let sockets = sockets();
    let stream = sockets.open(SocketKind::Stream).unwrap();
    sockets.connect(stream, address(B, 7)).unwrap();
    let peer = sockets.with(|stack| stack.socket_peer_address(stream));
    assert_eq!(peer, Ok(address(B, 7)));
    let data: Vec<u8> = (0..20_000).map(|i| (i / 3) as u8).collect();
    let mut received = Vec::new();
    for part in data.chunks(5000) {
        assert_eq!(sockets.send(stream, part), Ok(part.len()));
        while received.len() < data.len() {
            let mut buffer = [0; 333];
            let len = sockets.receive(stream, &mut buffer).unwrap();
            received.extend_from_slice(&buffer[..len]);
            if received.len() % 5000 == 0 {
                break;
            }
        }
    }
    assert_eq!(received, data);
    sockets.close(stream).unwrap();
    assert_eq!(sockets.send(stream, b"x"), Err(Error::NotASocket));
    assert_eq!(sockets.close(stream), Err(Error::NotASocket));
}

#[test]
fn a_large_write_waits_for_room() {
    let sockets = sockets();
    let server = sockets.open(SocketKind::Stream).unwrap();
    let local = address(Ipv4Addr::LOCALHOST, 9);
    sockets.bind(server, local).unwrap();
    sockets.listen(server, 1).unwrap();
    let client = sockets.open(SocketKind::Stream).unwrap();
    sockets.connect(client, local).unwrap();
    let (stream, _) = sockets.accept(server).unwrap();
    sockets
        .with(|stack| stack.socket_set_nonblocking(client, true))
        .unwrap();
    let space = usize::from(Config::DEFAULT.tcp_send_buffer);
    assert_eq!(sockets.send(client, &vec![1; 100_000]), Ok(space));
    assert_eq!(sockets.send(client, b"x"), Err(Error::WouldBlock));
    let mut left = space;
    while left > 0 {
        left -= sockets.receive(stream, &mut [0; 4096]).unwrap();
    }
    sockets.close(client).unwrap();
    assert_eq!(sockets.receive(stream, &mut [0; 1]), Ok(0));
}

#[test]
fn datagrams_go_to_an_address() {
    let sockets = sockets();
    let socket = sockets.open(DATAGRAM).unwrap();
    assert_eq!(sockets.send(socket, b"x"), Err(Error::NotConnected));
    assert_eq!(sockets.send_to(socket, b"hello", address(B, 7)), Ok(5));
    let mut buffer = [0; 3];
    let result = sockets.receive_from(socket, &mut buffer);
    // The rest of the datagram is lost.
    assert_eq!(result, Ok((3, address(B, 7))));
    assert_eq!(&buffer, b"hel");
    sockets.connect(socket, address(B, 7)).unwrap();
    assert_eq!(sockets.send(socket, b"again"), Ok(5));
    assert_eq!(sockets.receive(socket, &mut [0; 9]), Ok(5));
    let nonblocking = sockets.with(|stack| stack.socket_set_nonblocking(socket, true));
    assert_eq!(nonblocking, Ok(()));
    let result = sockets.receive(socket, &mut buffer);
    assert_eq!(result, Err(Error::WouldBlock));
}

#[test]
fn select_waits_for_the_first_socket() {
    let sockets = sockets();
    let quiet = sockets.open(DATAGRAM).unwrap();
    let busy = sockets.open(DATAGRAM).unwrap();
    let read = SocketSet::from([quiet, busy]);
    let limit = Some(Duration::from_millis(250));
    let start = sockets.host().now();
    let nothing = sockets.select(&read, &SocketSet::new(), limit);
    assert!(nothing.0.is_empty() && nothing.1.is_empty());
    assert_eq!(Some(sockets.host().now() - start), limit);
    sockets.send_to(busy, b"x", address(B, 7)).unwrap();
    let ready = sockets.select(&read, &SocketSet::new(), None);
    assert_eq!(ready.0, SocketSet::from([busy]));
    assert_eq!(sockets.with(|stack| stack.socket_available(busy)), Ok(1));

    // A connection attempt is over when the stream can be written to.
    for (port, result) in [(7, Ok(())), (8, Err(Error::Reset))] {
        let stream = sockets.open(SocketKind::Stream).unwrap();
        sockets
            .with(|stack| stack.socket_set_nonblocking(stream, true))
            .unwrap();
        let connecting = sockets.connect(stream, address(B, port));
        assert_eq!(connecting, Err(Error::InProgress));
        let write = SocketSet::from([stream]);
        let ready = sockets.select(&SocketSet::new(), &write, None);
        assert_eq!(ready.1, write);
        let connected = sockets.with(|stack| stack.socket_connect_result(stream));
        assert_eq!(connected, result);
    }
}

#[test]
fn a_refused_connection_is_an_error() {
    let sockets = sockets();
    let stream = sockets.open(SocketKind::Stream).unwrap();
    let result = sockets.connect(stream, address(B, 8));
    assert_eq!(result, Err(Error::Reset));
    let error = sockets.with(|stack| stack.socket_take_error(stream));
    assert_eq!(error, Ok(Some(Error::Reset)));
}

#[test]
fn options_keep_their_values() {
    let sockets = sockets();
    let stream = sockets.open(SocketKind::Stream).unwrap();
    let datagram = sockets.open(DATAGRAM).unwrap();
    sockets.with(|stack| {
        stack.socket_set_ttl(stream, 3).unwrap();
        stack.socket_set_type_of_service(datagram, 0x10).unwrap();
        stack.socket_set_no_delay(stream, true).unwrap();
        assert_eq!(stack.socket_ttl(stream), Ok(3));
        assert_eq!(stack.socket_ttl(datagram), Ok(255));
        assert_eq!(stack.socket_type_of_service(datagram), Ok(0x10));
        assert_eq!(stack.socket_no_delay(stream), Ok(true));
        let result = stack.socket_no_delay(datagram);
        assert_eq!(result, Err(Error::UnsupportedOption));
        let linger = SocketOptions::LINGER;
        let result = stack.socket_set_options(stream, linger, true);
        assert_eq!(result, Err(Error::UnsupportedOption));
        assert_eq!(stack.socket_options(stream), Ok(SocketOptions::empty()));
    });
}

#[test]
fn sockets_have_a_limit() {
    let sockets = sockets();
    let open = || sockets.open(SocketKind::Raw(1));
    let raw: Vec<_> = (0..4).map(|_| open().unwrap()).collect();
    assert_eq!(open(), Err(Error::OutOfMemory));
    sockets.close(raw[0]).unwrap();
    let last = open().unwrap();
    assert!(!raw.contains(&last));
    for _ in 4..16 {
        sockets.open(DATAGRAM).unwrap();
    }
    assert_eq!(sockets.open(DATAGRAM), Err(Error::TooManySockets));
}
