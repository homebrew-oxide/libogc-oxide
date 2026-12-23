// SPDX-License-Identifier: Zlib

extern crate std;

use std::collections::VecDeque;
use std::vec;
use std::vec::Vec;

use super::*;

const SECTOR: usize = 512;

/// A disk that checks what it is sent.
struct Disk {
    data: Vec<u8>,
    /// Bytes for the next transfers to the console.
    output: VecDeque<Vec<u8>>,
    /// Where the next data goes, and how much of it is missing.
    input: Option<(usize, usize)>,
    commands: Vec<Vec<u8>>,
    sense: Option<u8>,
    resets: u32,
    /// Fails this many transfers.
    failures: VecDeque<Error>,
    status: u8,
    longest: usize,
}

impl Disk {
    fn new() -> Transport<Self> {
        let disk = Disk {
            data: (0..64 * SECTOR).map(|i| (i / 7) as u8).collect(),
            output: VecDeque::new(),
            input: None,
            commands: Vec::new(),
            sense: None,
            resets: 0,
            failures: VecDeque::new(),
            status: 0,
            longest: 0,
        };
        Transport::new(disk, MAX_TRANSFER_OLD)
    }

    fn answer(&mut self, data: &[u8]) {
        for chunk in data.chunks(MAX_TRANSFER_OLD) {
            self.output.push_back(chunk.to_vec());
        }
    }
}

impl Pipe for Disk {
    fn send(&mut self, data: &[u8], _: Duration) -> Result<usize, Error> {
        if let Some(error) = self.failures.pop_front() {
            return Err(error);
        }
        self.longest = self.longest.max(data.len());
        if let Some((at, missing)) = &mut self.input
            && *missing > 0
        {
            self.data[*at..][..data.len()].copy_from_slice(data);
            *at += data.len();
            *missing -= data.len();
            return Ok(data.len());
        }
        assert_eq!(data.len(), COMMAND_SIZE);
        assert_eq!(data[..4], *b"USBC");
        let len = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
        let command = &data[15..][..usize::from(data[14])];
        self.commands.push(command.to_vec());
        let is_in = data[12] == 0x80;
        let start = |command: &[u8]| {
            let sector = u32::from_be_bytes(command[2..6].try_into().unwrap());
            let count = u16::from_be_bytes([command[7], command[8]]);
            assert_eq!(usize::from(count) * SECTOR, len);
            sector as usize * SECTOR
        };
        let mut status = core::mem::take(&mut self.status);
        match command[0] {
            scsi::TEST_UNIT_READY => status = u8::from(self.sense.is_some()),
            scsi::REQUEST_SENSE => {
                let mut sense = [0; 18];
                sense[2] = self.sense.take().unwrap_or(0) | 0xf0;
                self.answer(&sense);
            }
            scsi::INQUIRY => self.answer(&[0x60; 36]),
            scsi::READ_CAPACITY => self.answer(&[0, 0, 0, 63, 0, 0, 2, 0]),
            scsi::START_STOP => {}
            scsi::READ => {
                assert!(is_in);
                let at = start(command);
                let data = self.data[at..at + len].to_vec();
                self.answer(&data);
            }
            scsi::WRITE => {
                assert!(!is_in);
                self.input = Some((start(command), len));
            }
            other => panic!("unexpected command {other}"),
        }
        let mut message = b"USBS".to_vec();
        message.extend(&data[4..8]);
        message.extend([0, 0, 0, 0, status]);
        self.output.push_back(message);
        Ok(data.len())
    }

    fn receive(&mut self, data: &mut [u8], _: Duration) -> Result<usize, Error> {
        if let Some(error) = self.failures.pop_front() {
            return Err(error);
        }
        self.longest = self.longest.max(data.len());
        let answer = self.output.pop_front().unwrap();
        data[..answer.len()].copy_from_slice(&answer);
        Ok(answer.len())
    }

    fn reset(&mut self) -> Result<(), Error> {
        self.resets += 1;
        self.output.clear();
        self.input = None;
        Ok(())
    }
}

#[test]
fn units_are_mounted() {
    let mut disk = Disk::new();
    let capacity = disk.mount(0).unwrap();
    assert_eq!((capacity.sector_size, capacity.last_sector), (512, 63));
    let numbers: Vec<_> = disk.pipe.commands.iter().map(|c| (c[0], c.len())).collect();
    assert_eq!(numbers, [(0, 6), (0x12, 6), (0x25, 10)]);

    disk.pipe.commands.clear();
    disk.pipe.sense = Some(2);
    disk.mount(1).unwrap();
    assert_eq!(disk.pipe.resets, 1);
    let sense = [scsi::REQUEST_SENSE, 0x20, 0, 0, 18, 0];
    assert_eq!(disk.pipe.commands[1], sense);
    for (key, error) in [(2, Error::NotReady), (3, Error::Broken), (4, Error::Broken)] {
        disk.pipe.sense = Some(key);
        assert_eq!(disk.clear_errors(0), Err(error));
    }
    disk.pipe.sense = Some(6);
    assert_eq!(disk.clear_errors(0), Ok(()));
}

#[test]
fn sectors_move_in_pieces() {
    let mut disk = Disk::new();
    let mut data = vec![0; 20 * SECTOR];
    disk.read(0, 3, SECTOR, &mut data).unwrap();
    assert_eq!(data, disk.pipe.data[3 * SECTOR..23 * SECTOR]);
    assert_eq!(disk.pipe.longest, MAX_TRANSFER_OLD);
    assert_eq!(disk.pipe.commands[0], [0x28, 0, 0, 0, 0, 3, 0, 0, 20, 0]);

    disk.write(0, 40, SECTOR, &data).unwrap();
    assert_eq!(data, disk.pipe.data[40 * SECTOR..60 * SECTOR]);
    assert_eq!(disk.pipe.resets, 0);
}

#[test]
fn commands_are_sent_again() {
    let mut disk = Disk::new();
    let mut data = [0; SECTOR];
    disk.pipe.failures = [Error::Service(-7004); 3].into();
    disk.read(0, 0, SECTOR, &mut data).unwrap();
    assert_eq!(disk.pipe.resets, 3);

    disk.pipe.failures = [Error::Service(-7004); 4].into();
    let result = disk.read(0, 0, SECTOR, &mut data);
    assert_eq!(result, Err(Error::Service(-7004)));

    disk.pipe.resets = 0;
    disk.pipe.failures = [Error::TimedOut].into();
    assert_eq!(disk.capacity(0), Err(Error::TimedOut));
    assert_eq!(disk.pipe.resets, 1);
}

#[test]
fn bad_answers_are_errors() {
    let mut disk = Disk::new();
    disk.pipe.status = 1;
    let result = disk.read(0, 0, SECTOR, &mut [0; SECTOR]);
    assert_eq!(result, Err(Error::Status(1)));

    let mut status = b"USBS".to_vec();
    status.extend(disk.tag.wrapping_add(1).to_le_bytes());
    status.extend([0; 5]);
    disk.pipe.output.push_back(status);
    assert_eq!(disk.read_status(TIMEOUT), Err(Error::Tag));
    disk.pipe.output.push_back(vec![0; 13]);
    assert_eq!(disk.read_status(TIMEOUT), Err(Error::Signature));
    disk.pipe.output.push_back(vec![0; 12]);
    assert_eq!(disk.read_status(TIMEOUT), Err(Error::ShortRead));

    disk.pipe.output.push_back(vec![0; 100]);
    let mut data = [0; 512];
    let result = disk.move_data(&mut Data::In(&mut data));
    assert_eq!(result, Err(Error::Residue));
}

#[test]
fn raw_commands_keep_their_length() {
    let mut disk = Disk::new();
    assert_eq!(disk.execute(0, &[], Data::None), Err(Error::InvalidCommand));
    let long = [0; 17];
    assert_eq!(
        disk.execute(0, &long, Data::None),
        Err(Error::InvalidCommand)
    );
    assert_eq!(disk.pipe.resets, 0);
    assert_eq!(disk.execute(0, &[0; 12], Data::None), Ok(0));
    assert_eq!(disk.pipe.commands.last().unwrap().len(), 12);

    disk.move_medium(0, Motion::Eject, true).unwrap();
    disk.move_medium(0, Motion::Start, false).unwrap();
    let commands = &disk.pipe.commands[1..];
    assert_eq!(commands[0], [0x1b, 0, 0, 0, 2, 0]);
    assert_eq!(commands[1], [0x1b, 1, 0, 0, 1, 0]);
}
