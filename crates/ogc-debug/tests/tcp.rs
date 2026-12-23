// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! A debugger on another host that connects through the network.

mod common;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::rc::Rc;
use std::time::Duration;

use common::{PROGRAM, Program, context, packet};
use ogc_debug::{DEFAULT_PORT, Stub, TcpConnection};
use ogc_lwip::addr::MacAddress;
use ogc_lwip::tcp::TcpState;
use ogc_lwip::{Addresses, Clock, Config, Error, InterfaceId, Layer, Link, Packet, Stack, TcpId};

const CONSOLE: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const DEBUGGER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);

fn addresses(ip: Ipv4Addr) -> Addresses {
    Addresses {
        ip,
        netmask: Ipv4Addr::new(255, 255, 255, 0),
        gateway: Ipv4Addr::UNSPECIFIED,
    }
}

fn random() -> impl FnMut() -> u32 + Send + 'static {
    let mut state = 7u32;
    move || {
        state = state.wrapping_mul(0x19660d).wrapping_add(0x3c6ef35f);
        state
    }
}

/// Time that passes with every look at it.
#[derive(Clone, Default)]
struct Time(Rc<Cell<Duration>>);

impl Clock for Time {
    fn now(&self) -> Duration {
        self.0.set(self.0.get() + Duration::from_millis(1));
        self.0.get()
    }
}

enum Step {
    Send(Vec<u8>),
    HangUp,
}

/// The other host. It works whenever the console looks at its adapter.
struct Host {
    stack: Stack,
    interface: InterfaceId,
    connection: TcpId,
    time: Duration,
    /// What it does as soon as a number of packets has arrived.
    script: VecDeque<(usize, Step)>,
    received: Vec<u8>,
    outgoing: VecDeque<Packet>,
}

#[derive(Clone)]
struct Cable(Rc<RefCell<Host>>);

impl Host {
    fn new() -> Self {
        let mut stack = Stack::new(Config::DEFAULT, random());
        let interface = stack.add_ethernet(MacAddress([2, 0, 0, 0, 0, 2]));
        stack.set_default_interface(interface);
        stack.set_addresses(interface, addresses(DEBUGGER));
        stack.set_up(interface, true);
        let connection = stack.tcp_open().unwrap();
        Self {
            stack,
            interface,
            connection,
            time: Duration::ZERO,
            script: VecDeque::new(),
            received: Vec::new(),
            outgoing: VecDeque::new(),
        }
    }

    fn connect(&mut self) {
        self.connection = self.stack.tcp_open().unwrap();
        let console = SocketAddrV4::new(CONSOLE, DEFAULT_PORT);
        match self.stack.tcp_connect(self.connection, console) {
            Ok(()) | Err(Error::WouldBlock) => {}
            Err(error) => panic!("{error}"),
        }
    }

    fn work(&mut self) {
        self.time += Duration::from_millis(1);
        self.stack.set_link_up(self.interface, true);
        self.stack.poll(self.time);
        let mut data = [0; 512];
        while let Ok(len @ 1..) = self.stack.tcp_read(self.connection, &mut data) {
            self.received.extend(&data[..len]);
        }
        // Packets end with two digits of checksum.
        let ends = self.received.windows(3).filter(|end| end[0] == b'#');
        let packets = ends.count();
        let is_connected = self.stack.tcp_state(self.connection) == Some(TcpState::Established);
        if is_connected
            && let Some((_, step)) = self.script.pop_front_if(|(count, _)| *count == packets)
        {
            match step {
                Step::Send(data) => {
                    self.stack.tcp_write(self.connection, &data).unwrap();
                }
                Step::HangUp => self.stack.tcp_close(self.connection),
            }
        }
        while let Some(frame) = self.stack.next_frame(self.interface) {
            self.outgoing.push_back(frame);
        }
    }
}

impl Cable {
    fn take_received(&self) -> Vec<u8> {
        std::mem::take(&mut self.0.borrow_mut().received)
    }
}

impl Link for Cable {
    fn mac(&self) -> MacAddress {
        MacAddress([2, 0, 0, 0, 0, 1])
    }

    fn is_up(&mut self) -> bool {
        true
    }

    fn poll(&mut self) {
        self.0.borrow_mut().work();
    }

    fn receive(&mut self) -> Option<Packet> {
        self.0.borrow_mut().outgoing.pop_front()
    }

    fn can_send(&self) -> bool {
        true
    }

    fn send(&mut self, frame: &[u8]) {
        let mut host = self.0.borrow_mut();
        let interface = host.interface;
        host.stack
            .receive(interface, Packet::from_slice(Layer::Raw, frame))
            .unwrap();
    }
}

#[test]
fn a_debugger_connects_and_comes_back() {
    let cable = Cable(Rc::new(RefCell::new(Host::new())));
    let time = Time::default();
    let connection = TcpConnection::new(
        cable.clone(),
        time.clone(),
        random(),
        addresses(CONSOLE),
        DEFAULT_PORT,
    )
    .unwrap();
    let mut stub = Stub::new(connection);
    let mut program = Program::new();
    let mut context = context();

    let confirm = |command| Step::Send([&b"+"[..], &packet(command)].concat());

    cable.0.borrow_mut().connect();
    cable.0.borrow_mut().script =
        VecDeque::from([(0, Step::Send(packet("m80004000,3fe"))), (1, confirm("c"))]);
    stub.handle(&mut program, PROGRAM, &mut context).unwrap();
    let received = cable.take_received();
    assert!(received.starts_with(b"+$000102"));
    assert_eq!(received.len(), 1 + 2044 + 4 + 1);

    // The program runs for an hour, which does not count for the connection.
    time.0.set(time.0.get() + Duration::from_secs(3600));
    cable.0.borrow_mut().script =
        VecDeque::from([(1, confirm("D")), (2, Step::Send(b"+".to_vec()))]);
    stub.handle(&mut program, PROGRAM, &mut context).unwrap();
    let report = packet("T0501:80100000;40:80004100;thread:2000;");
    assert_eq!(
        cable.take_received(),
        [&report[..], b"+", &packet("OK")].concat()
    );

    // The next stop waits for a new debugger. This one breaks off.
    {
        let mut host = cable.0.borrow_mut();
        host.work();
        let old = host.connection;
        assert_eq!(host.stack.tcp_state(old), Some(TcpState::CloseWait));
        host.stack.tcp_close(old);
        host.connect();
        host.script = VecDeque::from([
            (0, Step::Send(packet("Z0,80004200,4"))),
            (1, Step::Send(b"+".to_vec())),
            (1, Step::HangUp),
        ]);
    }
    let before = program.memory.clone();
    stub.handle(&mut program, PROGRAM, &mut context).unwrap();
    assert_eq!(cable.take_received(), [b"+", &packet("OK")[..]].concat());
    assert_eq!(program.memory, before);
}
