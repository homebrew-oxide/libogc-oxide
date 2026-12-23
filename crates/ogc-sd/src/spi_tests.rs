// SPDX-License-Identifier: Zlib

extern crate std;

use std::collections::VecDeque;
use std::vec::Vec;

use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Model {
    /// Knows no voltage check and counts bytes.
    Old,
    /// Knows the voltage check and counts bytes.
    Standard,
    HighCapacity,
}

/// What the bytes from the console are.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Commands,
    /// Blocks with a start token.
    Blocks,
    /// The rest of a block.
    Block,
}

/// A card that works like the ones in the specification.
struct Sim {
    model: Model,
    sectors: Vec<[u8; 512]>,
    output: VecDeque<u8>,
    input: Vec<u8>,
    state: State,
    /// Next sector of a transfer.
    position: Option<usize>,
    block_len: usize,
    /// Commands and arguments that the card received.
    log: Vec<(u8, u32)>,
    is_application: bool,
    starts_left: u32,
    clock: Duration,
    /// Damages the data of this many reads.
    damaged_reads: u32,
    /// Answer to the next block of data.
    write_answer: u8,
    is_removed: bool,
}

impl Sim {
    fn new(model: Model) -> Self {
        let sectors = (0..8u8).map(|n| core::array::from_fn(|i| n ^ i as u8));
        Sim {
            model,
            sectors: sectors.collect(),
            output: VecDeque::new(),
            input: Vec::new(),
            state: State::Commands,
            position: None,
            block_len: 512,
            log: Vec::new(),
            is_application: false,
            starts_left: 3,
            clock: Duration::ZERO,
            damaged_reads: 0,
            write_answer: 0xe5,
            is_removed: false,
        }
    }

    fn send_block(&mut self, data: &[u8]) {
        self.output.extend([0xff, 0xff, 0xfe]);
        self.output.extend(data);
        let mut checksum = crc::data(data);
        if self.damaged_reads > 0 {
            self.damaged_reads -= 1;
            checksum ^= 1;
        }
        self.output.extend(checksum.to_be_bytes());
    }

    fn sector_of(&self, address: u32) -> usize {
        if self.model == Model::HighCapacity {
            address as usize
        } else {
            assert_eq!(address % 512, 0);
            address as usize / 512
        }
    }

    fn execute(&mut self, number: u8, argument: u32) {
        self.log.push((number, argument));
        let is_application = core::mem::take(&mut self.is_application);
        let idle = u8::from(self.starts_left > 0);
        self.output.push_back(0xff);
        match (number, is_application) {
            (0, _) => {
                self.starts_left = 3;
                self.output.push_back(1);
            }
            (8, _) if self.model == Model::Old => self.output.push_back(5),
            (8, _) => self.output.extend([1, 0, 0, 1, argument as u8]),
            (55, _) => {
                self.is_application = true;
                self.output.push_back(idle);
            }
            (1, false) | (41, true) => {
                self.starts_left = self.starts_left.saturating_sub(1);
                self.output.push_back(u8::from(self.starts_left > 0));
            }
            (9, false) => {
                self.output.push_back(0);
                let mut csd = [0; 16];
                (csd[12], csd[13]) = (0x02, 0x40);
                self.send_block(&csd);
            }
            (10, false) => {
                self.output.push_back(0);
                self.send_block(&[7; 16]);
            }
            (58, false) => {
                let capacity = if self.model == Model::HighCapacity {
                    0xc0
                } else {
                    0x80
                };
                self.output.extend([0, capacity, 0xff, 0x80, 0]);
            }
            (16, false) => {
                self.block_len = argument as usize;
                self.output.push_back(0);
            }
            (13, true) => {
                assert_eq!(self.block_len, 64);
                self.output.extend([0, 0]);
                self.send_block(&[9; 64]);
            }
            (13, false) => self.output.extend([0, 0]),
            (18, false) => {
                assert_eq!(self.block_len, 512);
                self.output.push_back(0);
                self.position = Some(self.sector_of(argument));
            }
            (12, false) => {
                self.position = None;
                self.state = State::Commands;
                self.output.clear();
                self.output.extend([0x5a, 0xff, 0, 0, 0, 0xff]);
            }
            (23, true) => self.output.push_back(0),
            (25, false) => {
                self.position = Some(self.sector_of(argument));
                self.state = State::Blocks;
                self.output.push_back(0);
            }
            other => panic!("unexpected command {other:?}"),
        }
    }

    fn receive(&mut self, byte: u8) {
        match self.state {
            State::Commands => {
                if self.input.is_empty() && byte & 0xc0 != 0x40 {
                    return;
                }
                self.input.push(byte);
                if let [head @ .., crc] = &self.input[..]
                    && head.len() == 5
                {
                    assert_eq!(crc::command(head), *crc);
                    let argument = u32::from_be_bytes(head[1..].try_into().unwrap());
                    let number = head[0] & 0x3f;
                    self.input.clear();
                    self.execute(number, argument);
                }
            }
            State::Blocks => match byte {
                token::WRITE => self.state = State::Block,
                token::WRITE_END => {
                    self.state = State::Commands;
                    self.position = None;
                    self.output.extend([0xff, 0, 0, 0, 0, 0xff]);
                }
                // An aborted write ends with a command.
                0x4c => {
                    self.state = State::Commands;
                    self.receive(byte);
                }
                _ => {}
            },
            State::Block => {
                self.input.push(byte);
                if self.input.len() == 514 {
                    let block = core::mem::take(&mut self.input);
                    assert_eq!(crc::data(&block[..512]).to_be_bytes(), block[512..]);
                    let answer = core::mem::replace(&mut self.write_answer, 0xe5);
                    if answer == 0xe5 {
                        let position = self.position.as_mut().unwrap();
                        self.sectors[*position].copy_from_slice(&block[..512]);
                        *position += 1;
                    }
                    self.output.extend([answer, 0, 0, 0, 0xff]);
                    self.state = State::Blocks;
                }
            }
        }
    }

    /// Moves one byte in each direction.
    fn exchange(&mut self, byte: u8) -> u8 {
        self.clock += Duration::from_micros(1);
        if self.output.is_empty()
            && self.state == State::Commands
            && let Some(position) = self.position
            && let Some(sector) = self.sectors.get(position).copied()
        {
            self.position = Some(position + 1);
            self.send_block(&sector);
        }
        let answer = self.output.pop_front().unwrap_or(0xff);
        self.receive(byte);
        answer
    }
}

impl Wire for Sim {
    fn read(&mut self, data: &mut [u8]) {
        data.fill_with(|| self.exchange(0xff));
    }

    fn write(&mut self, data: &[u8]) {
        for byte in data {
            self.exchange(*byte);
        }
    }

    fn now(&self) -> Duration {
        self.clock
    }
}

impl Port for Sim {
    fn select<R>(
        &mut self,
        transfer: impl FnOnce(&mut dyn Wire) -> Result<R, Error>,
    ) -> Result<R, Error> {
        if self.is_removed {
            return Err(Error::NoCard);
        }
        transfer(self)
    }

    fn idle(&mut self, _: usize) -> Result<(), Error> {
        Ok(())
    }

    fn now(&self) -> Duration {
        self.clock
    }
}

fn started(model: Model) -> Card<Sim> {
    let mut card = Card::new(Sim::new(model));
    card.start().unwrap();
    card.port.log.clear();
    card
}

#[test]
fn cards_start_the_way_they_know() {
    let numbers = |model| {
        let mut card = Card::new(Sim::new(model));
        card.start().unwrap();
        let numbers: Vec<u8> = card.port.log.iter().map(|(number, _)| *number).collect();
        (numbers, card.addressing())
    };
    let tail = [16, 55, 13];
    let (old, addressing) = numbers(Model::Old);
    assert_eq!(old, [&[0, 8, 1, 1, 1, 9, 10, 16][..], &tail].concat());
    assert_eq!(addressing, Addressing::Byte);
    let new = [&[0, 8, 55, 41, 55, 41, 55, 41, 9, 10, 58, 16][..], &tail].concat();
    assert_eq!(numbers(Model::Standard), (new.clone(), Addressing::Byte));
    assert_eq!(numbers(Model::HighCapacity), (new, Addressing::Sector));
}

#[test]
fn sectors_are_read_and_written() {
    for model in [Model::Old, Model::HighCapacity] {
        let mut card = started(model);
        let unit = if model == Model::Old { 512 } else { 1 };
        let mut data = [0; 1024];
        card.read(3, &mut data).unwrap();
        assert_eq!(data[..512], card.port.sectors[3]);
        assert_eq!(data[512..], card.port.sectors[4]);
        assert_eq!(card.port.log, [(16, 512), (18, 3 * unit), (12, 0)]);

        card.port.log.clear();
        card.write(5, &data).unwrap();
        assert_eq!(card.port.sectors[5], data[..512]);
        assert_eq!(card.port.sectors[6], data[512..]);
        let expected = [(55, 0), (23, 2), (25, 5 * unit), (13, 0)];
        assert_eq!(card.port.log, expected);
    }
}

#[test]
fn registers_are_read_again() {
    let mut card = started(Model::HighCapacity);
    assert_eq!(card.cid().unwrap().manufacturer(), 7);
    assert_eq!(card.csd().unwrap().write_block_len(), 9);
    assert_eq!(card.status().unwrap(), [9; 64]);
}

#[test]
fn damaged_data_ends_the_transfer() {
    let mut card = started(Model::HighCapacity);
    let mut data = [0; 1024];
    card.port.damaged_reads = 1;
    assert_eq!(card.read(0, &mut data), Err(Error::Checksum));
    assert_eq!(card.port.log.last(), Some(&(12, 0)));
    card.read(0, &mut data).unwrap();

    for (answer, error) in [(0xeb, Error::Checksum), (0xed, Error::Write)] {
        card.port.write_answer = answer;
        assert_eq!(card.write(0, &[1; 1024]), Err(error));
        assert_eq!(card.port.log.last(), Some(&(12, 0)));
    }
    card.write(0, &[1; 1024]).unwrap();
}

#[test]
fn bad_cards_are_errors() {
    let mut card = started(Model::Old);
    assert_eq!(card.read(1 << 23, &mut [0; 512]), Err(Error::OutOfRange));
    // The transfer never starts behind the last sector.
    assert_eq!(card.read(8, &mut [0; 512]), Err(Error::Timeout));
    card.port.is_removed = true;
    assert_eq!(card.read(0, &mut [0; 512]), Err(Error::NoCard));

    let mut sim = Sim::new(Model::Standard);
    sim.starts_left = u32::MAX;
    let mut card = Card::new(sim);
    card.is_starting = true;
    assert_eq!(card.wait_until_started(true), Err(Error::Timeout));
    card.is_starting = false;
    let refused = Response::IDLE | Response::ILLEGAL_COMMAND;
    assert_eq!(card.check(5), Err(Error::Refused(refused)));
}
