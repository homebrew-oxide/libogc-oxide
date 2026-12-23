// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! Server with files in memory. It reads requests the way [MS-CIFS] describes
//! them and panics when one is not well formed.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::time::Duration;

use ogc_smb::{Error, Login, Network, Stream};

pub const CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
/// Answer to the challenge for the password "Password", from [MS-NLMP] 4.2.2.
const PROOF: [u8; 24] = [
    0x67, 0xc4, 0x30, 0x11, 0xf3, 0x02, 0x98, 0xa2, 0xad, 0x35, 0xec, 0xe6, 0x4f, 0x16, 0x33, 0x1c,
    0x44, 0xbd, 0xbe, 0xd9, 0x27, 0x84, 0x1f, 0x94,
];

const TREE: u16 = 0x1111;
const USER: u16 = 0x2222;
const SEARCH: u16 = 0x3333;
/// 2020-01-01 00:00:00 UTC.
pub const TIME: u64 = 132_223_104_000_000_000;
pub const TIME_ZONE: i16 = -60;

const BAD_FILE: u32 = 2 << 16 | 1;
const LOGIN_FAILED: u32 = 2 << 16 | 2;
const NO_MORE_FILES: u32 = 18 << 16 | 1;
const FILE_EXISTS: u32 = 80 << 16 | 1;

pub fn login() -> Login {
    Login {
        server: "nas".into(),
        share: "games".into(),
        user: "user".into(),
        password: "Password".into(),
    }
}

/// Content of a file, or `None` for a directory.
type Node = Option<Vec<u8>>;

type Tamper = Box<dyn FnMut(&mut Vec<u8>)>;

pub struct Server {
    pub nodes: BTreeMap<String, Node>,
    pub is_unicode: bool,
    /// Whether ports 445 and 139 are open.
    pub ports: [bool; 2],
    pub capabilities: u32,
    pub max_buffer: u32,
    /// Answers in frames of this many bytes.
    pub chunk: usize,
    /// Commands in the order of their arrival.
    pub log: Vec<u8>,
    pub connections: usize,
    /// How the last file was opened.
    pub access: u16,
    /// Changes the frames that go to the client.
    pub tamper: Tamper,
    files: BTreeMap<u16, String>,
    found: VecDeque<String>,
    incoming: Vec<u8>,
    outgoing: VecDeque<u8>,
    has_session: bool,
    /// The connection has ended, and the client does not know.
    pub is_cut: bool,
}

#[derive(Clone)]
pub struct Net(pub Rc<RefCell<Server>>);

pub struct Connection {
    server: Rc<RefCell<Server>>,
    number: usize,
}

struct Input<'a> {
    message: &'a [u8],
    at: usize,
    is_unicode: bool,
}

impl Input<'_> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        self.at += N;
        self.message[self.at - N..self.at].try_into().unwrap()
    }

    fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }

    fn text(&mut self) -> String {
        if !self.is_unicode {
            return self.ascii();
        }
        self.at += self.at % 2;
        let units: Vec<u16> = std::iter::repeat_with(|| self.u16())
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16(&units).unwrap()
    }

    fn ascii(&mut self) -> String {
        let bytes: Vec<u8> = std::iter::repeat_with(|| self.u8())
            .take_while(|byte| *byte != 0)
            .collect();
        String::from_utf8(bytes).unwrap()
    }

    fn marked_text(&mut self) -> String {
        assert_eq!(self.u8(), 4);
        self.text()
    }

    /// Checks the number of words and moves behind the byte count.
    fn begin_bytes(&mut self, words: u8) {
        assert_eq!(self.message[32], words);
        assert_eq!(self.at, 33 + 2 * usize::from(words));
        let count = self.u16();
        assert_eq!(usize::from(count), self.message.len() - self.at);
    }
}

fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

impl Server {
    pub fn new() -> Self {
        Self {
            nodes: BTreeMap::from([("\\".into(), None)]),
            is_unicode: true,
            ports: [true, true],
            capabilities: 0,
            max_buffer: 16644,
            chunk: 1000,
            log: Vec::new(),
            connections: 0,
            access: 0,
            tamper: Box::new(|_| {}),
            files: BTreeMap::new(),
            found: VecDeque::new(),
            incoming: Vec::new(),
            outgoing: VecDeque::new(),
            has_session: true,
            is_cut: false,
        }
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        if self.is_unicode {
            text.encode_utf16().flat_map(u16::to_le_bytes).collect()
        } else {
            text.as_bytes().to_vec()
        }
    }

    fn handle_frame(&mut self, frame: &[u8]) -> Vec<u8> {
        let (header, message) = frame.split_at(4);
        if !self.has_session {
            assert_eq!(header, [0x81, 0, 0, 68]);
            assert_eq!(
                message,
                b"\x20CKFDENECFDEFFCFGEFFCCACACACACACA\0\x20FDENECEDEMEJEFEOFECACACACACACAAA\0"
            );
            self.has_session = true;
            return vec![0x82, 0, 0, 0];
        }
        assert_eq!(header[0], 0);
        let (status, ids, answer) = match self.handle(message) {
            Ok((ids, answer)) => (0, ids, answer),
            Err(status) => (status, (0, 0), vec![0, 0, 0]),
        };
        let mut reply = b"\xffSMB".to_vec();
        reply.push(message[4]);
        reply.extend(status.to_le_bytes());
        reply.push(0x88);
        reply.extend(1u16.to_le_bytes());
        reply.extend([0; 12]);
        reply.extend(words(&[ids.0, 0xdead, ids.1, 1]));
        reply.extend(answer);
        // A frame without a message comes first.
        let mut frames = vec![0x85, 0, 0, 0];
        frames.extend((reply.len() as u32).to_be_bytes());
        frames.extend(reply);
        frames
    }

    /// Returns the ids for the header and everything behind it, or an error status.
    fn handle(&mut self, message: &[u8]) -> Result<((u16, u16), Vec<u8>), u32> {
        let command = message[4];
        self.log.push(command);
        assert_eq!(&message[..4], b"\xffSMB");
        let mut input = Input {
            message,
            at: 33,
            is_unicode: message[11] & 0x80 != 0,
        };
        assert_eq!(input.is_unicode, self.is_unicode && command != 0x72);
        let ids = [24, 28].map(|at| u16::from_le_bytes([message[at], message[at + 1]]));
        match command {
            0x72 => {}
            0x73 => assert_eq!(ids, [0, 0]),
            0x75 => assert_eq!(ids, [0, USER]),
            _ => assert_eq!(ids, [TREE, USER]),
        }
        let body = match command {
            0x72 => {
                input.begin_bytes(0);
                assert_eq!(input.u8(), 2);
                assert_eq!(input.ascii(), "NT LM 0.12");
                let unicode = if self.is_unicode { 4 } else { 0 };
                let mut body = vec![17, 0, 0, 3];
                body.extend(words(&[50, 1]));
                body.extend(self.max_buffer.to_le_bytes());
                body.extend(65536u32.to_le_bytes());
                body.extend(0x7777_7777u32.to_le_bytes());
                body.extend((self.capabilities | unicode).to_le_bytes());
                body.extend(TIME.to_le_bytes());
                body.extend(TIME_ZONE.to_le_bytes());
                body.push(8);
                let domain = [self.encode("HOME"), self.encode("\0")].concat();
                body.extend((8 + domain.len() as u16).to_le_bytes());
                body.extend(CHALLENGE);
                body.extend(domain);
                body
            }
            0x73 => {
                assert_eq!(input.u32(), 0xff);
                assert_eq!(u32::from(input.u16()), self.max_buffer.min(65472));
                assert_eq!([input.u16(), input.u16()], [50, 1]);
                assert_eq!(input.u32(), 0x7777_7777);
                assert_eq!([input.u16(), input.u16()], [24, 24]);
                assert_eq!(input.u32(), 0);
                assert_eq!(input.u32(), if self.is_unicode { 4 } else { 0 });
                input.begin_bytes(13);
                assert_eq!(input.bytes(), [0; 24]);
                let proof: [u8; 24] = input.bytes();
                let names = [(); 4].map(|()| input.text());
                assert_eq!(input.at, message.len());
                assert_eq!(names[1..], ["HOME", "Unix (libOGC)", "Nintendo Wii"]);
                if proof != PROOF || names[0] != "USER" {
                    return Err(LOGIN_FAILED);
                }
                return Ok(((0, USER), vec![3, 0xff, 0, 0, 0, 0, 0, 0, 0]));
            }
            0x75 => {
                assert_eq!(input.u32(), 0xff);
                assert_eq!([input.u16(), input.u16()], [0, 1]);
                input.begin_bytes(4);
                assert_eq!(input.u8(), 0);
                assert_eq!(input.text(), "\\\\NAS\\GAMES");
                assert_eq!(input.ascii(), "?????");
                return Ok(((TREE, USER), vec![3, 0xff, 0, 0, 0, 0, 0, 0, 0]));
            }
            0x2d => {
                assert_eq!(input.u32(), 0xff);
                assert_eq!(input.u16(), 0);
                let access = input.u16();
                self.access = access;
                assert_eq!([input.u16(), input.u16()], [6, 0]);
                assert_eq!(input.u32(), 0);
                let mode = input.u16();
                assert_eq!(input.bytes(), [0; 12]);
                input.begin_bytes(15);
                let path = input.text();
                match self.nodes.get_mut(&path) {
                    Some(Some(data)) if mode & 3 != 0 => {
                        if mode & 2 != 0 {
                            data.clear();
                        }
                    }
                    Some(_) => return Err(FILE_EXISTS),
                    None if mode & 16 != 0 => {
                        self.nodes.insert(path.clone(), Some(Vec::new()));
                    }
                    None => return Err(BAD_FILE),
                }
                let id = self.files.last_key_value().map_or(0x4000, |(id, _)| id + 1);
                self.files.insert(id, path);
                let mut body = vec![15];
                body.extend(words(&[0xff, 0, id]));
                body.extend([0; 26]);
                body
            }
            0x04 => {
                let file = input.u16();
                assert_eq!(input.u32(), u32::MAX);
                input.begin_bytes(3);
                self.files.remove(&file).unwrap();
                vec![0, 0, 0]
            }
            0x2e => {
                assert_eq!(input.u32(), 0xff);
                let file = input.u16();
                let low = input.u32();
                let max = input.u16();
                assert_eq!(input.u16(), max);
                assert_eq!(input.u32(), 0);
                input.u16();
                let offset = (u64::from(input.u32()) << 32 | u64::from(low)) as usize;
                input.begin_bytes(12);
                let data = self.nodes[&self.files[&file]].as_ref().unwrap();
                let data = data.get(offset..).unwrap_or_default();
                let len = data
                    .len()
                    .min(max.into())
                    .min(self.max_buffer as usize - 60);
                let mut body = vec![12];
                body.extend(words(&[0xff, 0, 0, 0, 0, len as u16, 60, 0, 0, 0, 0, 0]));
                body.extend((len as u16 + 1).to_le_bytes());
                body.push(0);
                body.extend(&data[..len]);
                body
            }
            0x2f => {
                assert_eq!(input.u32(), 0xff);
                let file = input.u16();
                let low = input.u32();
                assert_eq!(input.bytes(), [0; 10]);
                let [len, start] = [input.u16(), input.u16()];
                let offset = (u64::from(input.u32()) << 32 | u64::from(low)) as usize;
                input.begin_bytes(14);
                assert_eq!(usize::from(start), input.at);
                let new = &message[input.at..];
                assert_eq!(new.len(), len.into());
                assert!(message.len() <= self.max_buffer as usize || self.capabilities != 0);
                let data = self.nodes.get_mut(&self.files[&file]).unwrap();
                let data = data.as_mut().unwrap();
                data.resize(data.len().max(offset + new.len()), 0);
                data[offset..offset + new.len()].copy_from_slice(new);
                let mut body = vec![6];
                body.extend(words(&[0xff, 0, len, 0, 0, 0, 0]));
                body
            }
            0x00 => {
                input.begin_bytes(0);
                let path = input.marked_text();
                if self.nodes.contains_key(&path) {
                    return Err(FILE_EXISTS);
                }
                self.nodes.insert(path, None);
                vec![0, 0, 0]
            }
            0x01 => {
                input.begin_bytes(0);
                let node = self.nodes.remove(&input.marked_text());
                assert_eq!(node.ok_or(BAD_FILE)?, None);
                vec![0, 0, 0]
            }
            0x06 => {
                assert_eq!(input.u16(), 2);
                input.begin_bytes(1);
                self.nodes.remove(&input.marked_text()).ok_or(BAD_FILE)?;
                vec![0, 0, 0]
            }
            0x07 => {
                assert_eq!(input.u16(), 2);
                input.begin_bytes(1);
                let from = input.marked_text();
                let to = input.marked_text();
                assert_eq!(input.at, message.len());
                let node = self.nodes.remove(&from).ok_or(BAD_FILE)?;
                self.nodes.insert(to, node);
                vec![0, 0, 0]
            }
            0x80 => {
                input.begin_bytes(0);
                let mut body = vec![5];
                body.extend(words(&[1000, 64, 512, 250, 0, 0]));
                body
            }
            0x34 => {
                assert_eq!(input.u16(), SEARCH);
                input.begin_bytes(1);
                self.found.clear();
                vec![0, 0, 0]
            }
            0x32 => self.transact(&mut input)?,
            _ => panic!("command {command:#x}"),
        };
        Ok(((TREE, USER), body))
    }

    fn transact(&mut self, input: &mut Input<'_>) -> Result<Vec<u8>, u32> {
        let len = input.u16();
        assert_eq!(input.u16(), 0);
        assert_eq!([input.u16(), input.u16()], [10, 16384]);
        assert_eq!(input.bytes(), [0; 10]);
        assert_eq!([input.u16(), input.u16()], [len, 68]);
        assert_eq!([input.u16(), input.u16(), input.u16()], [0, 0, 1]);
        let kind = input.u16();
        input.begin_bytes(15);
        assert_eq!(input.bytes(), [0; 3]);
        assert_eq!(input.message.len(), 68 + usize::from(len));

        let (parameters, data) = match kind {
            5 => {
                assert_eq!(input.u16(), 0x107);
                assert_eq!(input.u32(), 0);
                let path = input.text();
                let node = self.nodes.get(&path).ok_or(BAD_FILE)?;
                let mut data = Self::times();
                data.extend(Self::attributes(node).to_le_bytes());
                data.extend([0; 12]);
                data.extend(Self::size(node).to_le_bytes());
                data.extend([0; 20]);
                (vec![0, 0], data)
            }
            1 => {
                let attributes = input.u16();
                assert_eq!([input.u16(), input.u16(), input.u16()], [1, 6, 0x104]);
                assert_eq!(input.u32(), 0);
                let pattern = input.text();
                let directory = pattern.strip_suffix('*').unwrap();
                self.found = self
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.is_some() || attributes & 16 != 0)
                    .filter_map(|(path, _)| path.strip_prefix(directory))
                    .filter(|name| !name.is_empty() && !name.contains('\\'))
                    .map(|name| format!("{directory}{name}"))
                    .collect();
                if self.found.is_empty() {
                    return Err(NO_MORE_FILES);
                }
                let (rest, data) = self.next_found();
                ([words(&[SEARCH]), rest].concat(), data)
            }
            2 => {
                assert_eq!([input.u16(), input.u16(), input.u16()], [SEARCH, 1, 0x104]);
                assert_eq!(input.u32(), 0);
                assert_eq!(input.u16(), 12);
                assert_eq!(input.text(), "");
                self.next_found()
            }
            _ => panic!("transaction {kind}"),
        };
        assert!(parameters.len() <= 10);
        let start = 56 + parameters.len().next_multiple_of(4);
        let mut body = vec![10];
        let [parameters_len, data_len] = [parameters.len() as u16, data.len() as u16];
        body.extend(words(&[parameters_len, data_len, 0, parameters_len, 56, 0]));
        body.extend(words(&[data_len, start as u16, 0, 0]));
        body.extend(((start - 55) as u16 + data_len).to_le_bytes());
        body.push(0);
        body.extend(parameters);
        body.resize(start - 32, 0);
        body.extend(data);
        Ok(body)
    }

    fn times() -> Vec<u8> {
        [TIME, TIME + 10_000_000, TIME + 20_000_000, 0]
            .iter()
            .flat_map(|time| time.to_le_bytes())
            .collect()
    }

    fn attributes(node: &Node) -> u32 {
        if node.is_none() { 0x10 } else { 0x20 }
    }

    fn size(node: &Node) -> u64 {
        node.as_ref().map_or(0, |data| data.len() as u64)
    }

    fn next_found(&mut self) -> (Vec<u8>, Vec<u8>) {
        let path = self.found.pop_front().unwrap();
        let node = &self.nodes[&path];
        let name = self.encode(path.rsplit('\\').next().unwrap());
        let mut data = vec![0; 8];
        data.extend(Self::times());
        data.extend(Self::size(node).to_le_bytes());
        data.extend([0xee; 8]);
        data.extend(Self::attributes(node).to_le_bytes());
        data.extend((name.len() as u32).to_le_bytes());
        data.extend([0xee; 30]);
        data.extend(name);
        let is_last = u16::from(self.found.is_empty());
        (words(&[1, is_last, 0, 0]), data)
    }
}

impl Net {
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(Server::new())))
    }
}

impl Network for Net {
    type Stream = Connection;

    fn connect(&mut self, name: &str, port: u16, _: Duration) -> Result<Connection, Error> {
        assert_eq!(name, "nas");
        let mut server = self.0.borrow_mut();
        let is_open = match port {
            445 => server.ports[0],
            139 => server.ports[1],
            _ => panic!("port {port}"),
        };
        if !is_open {
            return Err(Error::Network);
        }
        server.connections += 1;
        server.incoming.clear();
        server.outgoing.clear();
        server.files.clear();
        server.has_session = port == 445;
        server.is_cut = false;
        Ok(Connection {
            server: self.0.clone(),
            number: server.connections,
        })
    }
}

impl Stream for Connection {
    fn send(&mut self, data: &[u8], _: Duration) -> Result<usize, Error> {
        let mut server = self.server.borrow_mut();
        assert_eq!(server.connections, self.number);
        if server.is_cut {
            return Err(Error::Network);
        }
        let len = data.len().min(server.chunk);
        server.incoming.extend(&data[..len]);
        while let Some(header) = server.incoming.first_chunk::<4>() {
            let end = 4 + (u32::from_be_bytes(*header) & 0xff_ffff) as usize;
            if server.incoming.len() < end {
                break;
            }
            let frame: Vec<u8> = server.incoming.drain(..end).collect();
            let mut reply = server.handle_frame(&frame);
            (server.tamper)(&mut reply);
            server.outgoing.extend(reply);
        }
        Ok(len)
    }

    fn receive(&mut self, buffer: &mut [u8], _: Duration) -> Result<usize, Error> {
        let mut server = self.server.borrow_mut();
        let len = buffer.len().min(server.chunk).min(server.outgoing.len());
        if len == 0 {
            return Err(Error::Network);
        }
        for (byte, received) in buffer.iter_mut().zip(server.outgoing.drain(..len)) {
            *byte = received;
        }
        Ok(len)
    }
}
