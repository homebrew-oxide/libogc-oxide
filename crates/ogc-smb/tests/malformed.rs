// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! Servers that send damaged answers.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use common::{Net, login};
use ogc_smb::{Access, Attributes, Client, Error, Network, OpenMode, Sharing, Stream};

/// Uses every command and passes on the first error.
fn use_everything(network: impl Network) -> Result<(), Error> {
    let mut client = Client::new(network, login())?;
    client.create_directory("d")?;
    let mode = OpenMode::CREATE;
    let file = client.open("d/x", Access::ReadWrite, Sharing::DenyNone, mode)?;
    client.write(&file, 0, b"some data")?;
    client.read(&file, 0, &mut [0; 20])?;
    client.close(file)?;
    client.rename("d/x", "d/y")?;
    client.create_directory("d/z")?;
    for entry in client.search("d/*", Attributes::DIRECTORY)?.take(5) {
        entry?;
    }
    client.delete_directory("d/z")?;
    client.delete("d/y")?;
    client.disk_space()?;
    Ok(())
}

/// Gives recorded answers, no matter what the client asks.
struct Replay(Rc<RefCell<VecDeque<Vec<u8>>>>);

struct ReplayStream {
    answers: Rc<RefCell<VecDeque<Vec<u8>>>>,
    current: VecDeque<u8>,
}

impl Network for Replay {
    type Stream = ReplayStream;

    fn connect(&mut self, _: &str, _: u16, _: Duration) -> Result<ReplayStream, Error> {
        Ok(ReplayStream {
            answers: self.0.clone(),
            current: VecDeque::new(),
        })
    }
}

impl Stream for ReplayStream {
    fn send(&mut self, data: &[u8], _: Duration) -> Result<usize, Error> {
        let answer = self.answers.borrow_mut().pop_front();
        self.current.extend(answer.ok_or(Error::Network)?);
        Ok(data.len())
    }

    fn receive(&mut self, buffer: &mut [u8], _: Duration) -> Result<usize, Error> {
        let len = buffer.len().min(self.current.len());
        for (byte, received) in buffer.iter_mut().zip(self.current.drain(..len)) {
            *byte = received;
        }
        Ok(len)
    }
}

/// Damages one answer after the other, in all ways that `damage` knows. That
/// returns `false` when it has no more.
fn damage_everything(damage: impl Fn(&mut Vec<u8>, usize) -> bool) {
    let recorded = Rc::new(RefCell::new(VecDeque::new()));
    let recorder = recorded.clone();
    let net = Net::new();
    net.0.borrow_mut().tamper =
        Box::new(move |frame| recorder.borrow_mut().push_back(frame.clone()));
    use_everything(net).unwrap();
    let answers = recorded.take();
    assert!(answers.len() > 20);
    let replay = |answers| use_everything(Replay(Rc::new(RefCell::new(answers))));
    assert_eq!(replay(answers.clone()), Ok(()));

    for index in 0..answers.len() {
        for way in 0.. {
            let mut answers = answers.clone();
            if !damage(&mut answers[index], way) {
                break;
            }
            // Some damage has no effect. All that counts is that this returns.
            let _ = replay(answers);
        }
    }
}

/// Frames start with an empty one of four bytes.
const START: usize = 8;

#[test]
fn cut_answers() {
    // The frame says how short it is, so only the message is damaged.
    damage_everything(|frame, way| {
        let is_shorter = START + way < frame.len();
        if is_shorter {
            frame.truncate(START + way);
            frame[4..START].copy_from_slice(&(way as u32).to_be_bytes());
        }
        is_shorter
    });
}

#[test]
fn lost_ends() {
    damage_everything(|frame, way| {
        let is_shorter = way < frame.len();
        frame.truncate(way);
        is_shorter
    });
}

#[test]
fn wrong_values() {
    const VALUES: [u8; 4] = [0x00, 0x7f, 0x80, 0xff];
    damage_everything(|frame, way| {
        if let Some(byte) = frame.get_mut(4 + way / VALUES.len()) {
            *byte = VALUES[way % VALUES.len()];
            true
        } else {
            false
        }
    });
}

fn error_after(change: impl Fn(&mut Vec<u8>) + 'static) -> Error {
    let net = Net::new();
    net.0.borrow_mut().ports[1] = false;
    net.0.borrow_mut().tamper = Box::new(change);
    use_everything(net).unwrap_err()
}

#[test]
fn errors_have_reasons() {
    const COMMAND: usize = START + 4;
    /// Dialect number and length of the challenge in the first answer.
    const DIALECT: usize = START + 33;
    const CHALLENGE_LEN: usize = START + 66;

    assert_eq!(error_after(|frame| frame[START] = b'S'), Error::NotSmb);
    assert_eq!(error_after(|frame| frame[START] = 0xfe), Error::NotSmb);
    assert_eq!(error_after(|frame| frame[COMMAND] += 1), Error::WrongAnswer);
    assert_eq!(
        error_after(|frame| frame[DIALECT] = 0xff),
        Error::NoCommonDialect
    );
    assert_eq!(
        error_after(|frame| frame[CHALLENGE_LEN] = 16),
        Error::ChallengeLength
    );
    assert_eq!(error_after(|frame| frame[5] = 0xff), Error::Malformed);
    // Keepalives without an end.
    assert_eq!(
        error_after(|frame| *frame = [0x85, 0, 0, 0].repeat(1000)),
        Error::WrongAnswer
    );
}
