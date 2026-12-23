// SPDX-License-Identifier: Zlib

use alloc::vec;
use alloc::vec::Vec;

use super::*;

const DONE: Outcome = Outcome::Done { missing: 0 };
const READ: Request = Request::Read {
    offset: 0x1000,
    len: 0x20,
    resumes: true,
};

/// Answers commands from a list, and with success when the list is empty.
struct Fake {
    answers: VecDeque<Outcome>,
    values: VecDeque<u32>,
    sent: Vec<[u32; 3]>,
    transfers: Vec<(Target, u32)>,
    states: Vec<State>,
    resets: Vec<Reset>,
    inserted_id: [u8; ID_SIZE],
    disc_id: [u8; ID_SIZE],
    info: [u8; INFO_SIZE],
    stored: Option<u8>,
    is_canceled: bool,
}

fn fake(answers: &[Outcome], values: &[u32]) -> Fake {
    Fake {
        answers: answers.iter().copied().collect(),
        values: values.iter().copied().collect(),
        sent: vec![],
        transfers: vec![],
        states: vec![],
        resets: vec![],
        inserted_id: [7; ID_SIZE],
        disc_id: [7; ID_SIZE],
        info: [0; INFO_SIZE],
        stored: None,
        is_canceled: false,
    }
}

fn failed(missing: u32) -> Outcome {
    Outcome::Failed { missing }
}

impl Fake {
    fn opcodes(&self) -> Vec<u32> {
        self.sent.iter().map(|words| words[0]).collect()
    }
}

impl Hardware for Fake {
    fn run(&mut self, command: Command) -> Outcome {
        self.sent.push(command.words);
        self.transfers.extend(command.transfer);
        self.answers.pop_front().unwrap_or(DONE)
    }

    fn value(&mut self) -> u32 {
        self.values.pop_front().expect("no value left")
    }

    fn take_id(&mut self) -> [u8; ID_SIZE] {
        self.inserted_id
    }

    fn take_info(&mut self) -> [u8; INFO_SIZE] {
        self.info
    }

    fn reset(&mut self, reset: Reset) {
        self.resets.push(reset);
    }

    fn wait_for_cover(&mut self) -> bool {
        !self.take_cancel()
    }

    fn take_cancel(&mut self) -> bool {
        core::mem::take(&mut self.is_canceled)
    }

    fn show(&mut self, state: State) {
        if self.states.last() != Some(&state) {
            self.states.push(state);
        }
    }

    fn store_error(&mut self, code: u8) {
        self.stored = Some(code);
    }

    fn disc_id(&mut self) -> [u8; ID_SIZE] {
        self.disc_id
    }

    fn set_disc_id(&mut self, id: &[u8; ID_SIZE]) {
        self.disc_id = *id;
    }
}

const EXTENSION: [u8; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];
const COMMANDS: [[u8; 12]; 2] = [[0x11; 12], [0x22; 12]];

fn unlocked() -> Drive {
    let mut drive = Drive::new();
    drive.set_unlock(Some(Unlock {
        commands: COMMANDS,
        extension: |date| (date == 0x2002_0402).then_some(&EXTENSION[..]),
    }));
    drive
}

#[test]
fn errors_fit_in_one_byte() {
    let code = |status: u32| Status(status).short_code();
    assert_eq!(code(0), 0);
    assert_eq!(code(0x0302_3a00), 91);
    assert_eq!(code(0x0b5a01), 11);
    assert_eq!(code(0x0010_0007), 16);
    assert_eq!(code(0x0010_0008), 17);
    assert_eq!(code(0x00ab_cdef), 29);
    assert_eq!(code(0xff03_1100), 184);
    assert_eq!(code(INTERNAL_ERROR), 255);
    assert_eq!(code(TIMEOUT), 254);
}

#[test]
fn commands_have_the_layout_of_the_drive() {
    let words = |command: Command| command.words;
    assert_eq!(
        words(Command::read(0x1_0000_0004, 0x40, Target::Request(0))),
        [0xa800_0000, 0x4000_0001, 0x40]
    );
    assert_eq!(words(Command::seek(0x800)), [0xab00_0000, 0x200, 0]);
    assert_eq!(words(Command::configure_audio(true, 0))[0], 0xe401_000a);
    assert_eq!(words(Command::configure_audio(true, 5))[0], 0xe401_0005);
    assert_eq!(words(Command::configure_audio(false, 0))[0], 0xe400_0000);
    assert_eq!(words(Command::enable_extensions(true))[0], 0x5501_0000);
    assert_eq!(
        words(Command::call(EXTENSION_ADDRESS)),
        [0xfe12_0000, 0x40_d000, 0x6675_6e63]
    );
}

#[test]
fn large_reads_are_split() {
    let mut hw = fake(&[], &[]);
    let request = Request::Read {
        offset: 0x8000,
        len: CHUNK_SIZE + 0x20,
        resumes: true,
    };
    let result = Drive::new().execute(&mut hw, &request);
    assert_eq!(result, Ok(CHUNK_SIZE + 0x20));
    assert_eq!(
        hw.transfers,
        [
            (Target::Request(0), CHUNK_SIZE),
            (Target::Request(CHUNK_SIZE), 0x20)
        ]
    );
    assert_eq!(hw.sent[1], [0xa800_0000, 0x2_2000, 0x20]);
}

#[test]
fn reads_continue_after_missing_bytes() {
    let mut hw = fake(&[Outcome::Done { missing: 0x40 }], &[]);
    let request = Request::Read {
        offset: 0,
        len: 0x60,
        resumes: true,
    };
    assert_eq!(Drive::new().execute(&mut hw, &request), Ok(0x60));
    assert_eq!(hw.transfers[1], (Target::Request(0x20), 0x40));
}

#[test]
fn passing_errors_are_retried() {
    let mut hw = fake(&[failed(0x20)], &[error::TRANSFER_PROTOCOL]);
    let mut drive = Drive::new();
    assert_eq!(drive.execute(&mut hw, &READ), Ok(0x20));
    assert_eq!(hw.opcodes(), [0xa800_0000, 0xe000_0000, 0xa800_0000]);
    assert!(!drive.is_fatal());
}

#[test]
fn the_same_error_twice_is_fatal() {
    let answers = [failed(0x20), DONE, failed(0x20), DONE];
    let mut hw = fake(&answers, &[error::INVALID_FIELD; 2]);
    let mut drive = Drive::new();
    assert_eq!(drive.execute(&mut hw, &READ), Err(Error::Fatal));
    assert_eq!(hw.opcodes().last(), Some(&0xe300_0000));
    assert_eq!(hw.stored, Some(8));
    assert_eq!(drive.execute(&mut hw, &READ), Err(Error::Fatal));
    assert_eq!(drive.execute(&mut hw, &Request::Mount), Ok(0));
    assert!(!drive.is_fatal());
}

#[test]
fn a_silent_drive_is_reset() {
    let mut hw = fake(&[Outcome::TimedOut], &[]);
    let mut drive = Drive::new();
    assert_eq!(drive.execute(&mut hw, &READ), Err(Error::Fatal));
    assert_eq!(hw.resets, [Reset::Soft]);
    assert_eq!(hw.stored, Some(254));
    assert!(drive.is_fatal());
}

#[test]
fn unreadable_discs_wait_for_the_user() {
    // The second different error in a row makes the drive try something else.
    let status = 0x0600_0000 | error::UNRECOVERABLE_READ;
    let mut hw = fake(&[failed(0x20)], &[status]);
    let mut drive = Drive::new();
    drive.was_checked = true;
    assert_eq!(drive.execute(&mut hw, &READ), Ok(0x20));
    assert_eq!(hw.states, [State::Busy, State::Retry, State::Busy]);
    assert_eq!(hw.stored, Some(184));
    assert_eq!(hw.resets, [Reset::Hard]);
    assert_eq!(
        hw.opcodes(),
        [
            0xa800_0000,
            0xe000_0000,
            0xe300_0000,
            0xa800_0040,
            0xa800_0000
        ]
    );
}

#[test]
fn reads_continue_when_the_same_disc_returns() {
    let status = 0x0100_0000 | error::NO_MEDIUM;
    let mut hw = fake(&[failed(0x20)], &[status]);
    assert_eq!(Drive::new().execute(&mut hw, &READ), Ok(0x20));
    assert!(hw.states.contains(&State::CoverOpen));

    let mut hw = fake(&[failed(0x20)], &[status]);
    hw.inserted_id = [8; ID_SIZE];
    let result = Drive::new().execute(&mut hw, &READ);
    assert_eq!(result, Err(Error::DiscChanged));

    let mut hw = fake(&[failed(0x20)], &[status]);
    let request = Request::Read {
        offset: 0,
        len: 0x20,
        resumes: false,
    };
    let result = Drive::new().execute(&mut hw, &request);
    assert_eq!(result, Err(Error::CoverClosed));
}

#[test]
fn canceled_requests_leave_their_problem_to_the_next() {
    let status = 0x0300_0000 | error::NO_MEDIUM;
    let mut hw = fake(&[failed(0x20)], &[status]);
    hw.is_canceled = true;
    let mut drive = Drive::new();
    assert_eq!(drive.execute(&mut hw, &READ), Err(Error::Canceled));
    assert_eq!(hw.states, [State::Busy]);
    assert_eq!(drive.execute(&mut hw, &READ), Ok(0x20));
    assert_eq!(hw.states, [State::Busy, State::NoDisc, State::Busy]);
}

#[test]
fn mounting_a_readable_disc_needs_no_unlock() {
    let mut hw = fake(&[], &[]);
    hw.disc_id = [0; ID_SIZE];
    assert_eq!(Drive::new().execute(&mut hw, &Request::Mount), Ok(0));
    assert_eq!(hw.disc_id, [7; ID_SIZE]);
    assert_eq!(hw.opcodes(), [0xa800_0040]);
    assert_eq!(hw.resets, [Reset::Hard, Reset::Interface]);
}

#[test]
fn mounting_waits_for_a_disc() {
    let answers = [failed(0x20), failed(0x20)];
    let mut hw = fake(&answers, &[0x0300_0000 | error::NO_MEDIUM]);
    assert_eq!(Drive::new().execute(&mut hw, &Request::Mount), Ok(0));
    assert_eq!(hw.states, [State::Busy, State::NoDisc, State::Busy]);
}

#[test]
fn unlocked_drives_get_the_extension() {
    let mut hw = fake(&[failed(0x20)], &[]);
    hw.info[4..8].copy_from_slice(&0x2002_0402u32.to_be_bytes());
    let mut drive = unlocked();
    assert_eq!(drive.execute(&mut hw, &Request::Mount), Ok(0));
    assert_eq!(drive.info().unwrap().release_date, 0x2002_0402);
    assert_eq!(
        hw.sent,
        [
            [0xa800_0040, 0, 0x20],
            [0x1200_0000, 0, 0x20],
            [0x1111_1111; 3],
            [0x2222_2222; 3],
            [0xfe01_0100, 0x40_d000, 0xc_0000],
            [0x0102_0304, 0x0506_0708, 0x090a_0b0c],
            [0xfe01_0100, 0x40_d00c, 0x2_0000],
            [0x0d0e_0000, 0, 0],
            [0xfe12_0000, 0x40_d000, 0x6675_6e63],
            [0x1111_1111; 3],
            [0x2222_2222; 3],
            [0x5501_0000, 0, 0],
            [0xfe11_4100, 0, 0],
            [0xee06_0300, 0, 0],
            [0xa800_0040, 0, 0x20],
        ]
    );
}

#[test]
fn unknown_drives_work_without_the_extension() {
    let mut hw = fake(&[failed(0x20)], &[]);
    assert_eq!(unlocked().execute(&mut hw, &Request::Mount), Ok(0));
    assert_eq!(hw.sent.last(), Some(&[0xa800_0040, 0, 0x20]));
}

#[test]
fn maintenance_needs_the_unlock() {
    let mut hw = fake(&[], &[]);
    let request = Request::Motor(Motor::empty());
    let result = Drive::new().execute(&mut hw, &request);
    assert_eq!(result, Err(Error::Locked));
    assert!(hw.sent.is_empty());
    assert_eq!(unlocked().execute(&mut hw, &request), Ok(0));
    assert_eq!(hw.opcodes(), [0x1111_1111, 0x2222_2222, 0xfe11_0000]);
    let request = Request::SetOffset(0x10_0000);
    assert_eq!(unlocked().execute(&mut hw, &request), Ok(0));
    assert_eq!(hw.sent.last(), Some(&[0x3200_0000, 0x4_0000, 0]));
}

#[test]
fn the_status_skips_all_recovery() {
    let mut hw = fake(&[], &[0x0300_0000 | error::NO_MEDIUM]);
    let mut drive = Drive::new();
    drive.is_fatal = true;
    let status = drive.execute(&mut hw, &Request::Status).unwrap();
    assert_eq!(Status(status).condition(), Condition::NoDisc);
}

#[test]
fn queues_sort_by_priority() {
    let mut queue = Queue::new();
    queue.push(Priority::Low, 1);
    queue.push(Priority::Normal, 2);
    queue.push(Priority::Highest, 3);
    queue.push(Priority::Normal, 4);
    assert!(queue.contains(|&item| item == 4));
    assert_eq!(queue.remove(|&item| item == 2), Some(2));
    assert_eq!(queue.remove(|&item| item == 2), None);
    let order: Vec<i32> = core::iter::from_fn(|| queue.pop()).collect();
    assert_eq!(order, [3, 4, 1]);
}
