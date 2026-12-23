// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Requests to the I/O processor of the Wii: message layout and order of sending.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Size of a message in bytes. It fills one cache line.
pub const MESSAGE_SIZE: usize = 32;
/// Offset of the result in a message that came back.
pub const RESULT_OFFSET: usize = 4;
/// Size of an entry in the table of an [`Ioctlv`](Command::Ioctlv).
pub const VECTOR_SIZE: usize = 8;

/// Longest path of a device or file, including the zero at its end.
#[doc(alias = "IPC_MAXPATH_LEN")]
#[doc(alias = "ISFS_MAXPATH")]
pub const MAX_PATH: usize = 64;

/// What the service has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Command {
    #[doc(alias = "IOS_OPEN")]
    Open = 1,
    #[doc(alias = "IOS_CLOSE")]
    Close = 2,
    #[doc(alias = "IOS_READ")]
    Read = 3,
    #[doc(alias = "IOS_WRITE")]
    Write = 4,
    #[doc(alias = "IOS_SEEK")]
    Seek = 5,
    #[doc(alias = "IOS_IOCTL")]
    Ioctl = 6,
    #[doc(alias = "IOS_IOCTLV")]
    Ioctlv = 7,
}

/// Encodes a message. The arguments depend on the command.
#[doc(alias = "_ipcreq")]
pub fn encode(command: Command, fd: i32, args: [u32; 5]) -> [u8; MESSAGE_SIZE] {
    let mut message = [0; MESSAGE_SIZE];
    let words = [command as u32, 0, fd as u32].into_iter().chain(args);
    for (bytes, word) in message.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    message
}

/// Encodes an entry of a vector table.
#[doc(alias = "ioctlv")]
#[doc(alias = "_ioctlv")]
pub fn encode_vector(address: u32, len: u32) -> [u8; VECTOR_SIZE] {
    (u64::from(address) << 32 | u64::from(len)).to_be_bytes()
}

/// How a request restarts the I/O processor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Relaunch {
    #[default]
    No,
    /// The restart also ends this program.
    #[doc(alias = "RELNCH_RELAUNCH")]
    Full,
    /// This program keeps running.
    #[doc(alias = "RELNCH_BACKGROUND")]
    Background,
}

struct Entry<T> {
    address: u32,
    relaunch: Relaunch,
    request: T,
}

/// Order of the requests to the I/O processor.
///
/// The processor accepts one message at a time and confirms it. It can answer in
/// any order.
pub struct Channel<T> {
    waiting: VecDeque<Entry<T>>,
    sent: Vec<Entry<T>>,
    /// Messages that may be sent right now. It is negative while a restart has
    /// to be confirmed twice.
    credit: i32,
    relaunching: Option<u32>,
}

impl<T> Default for Channel<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Channel<T> {
    /// A channel without requests.
    pub const fn new() -> Self {
        Self {
            waiting: VecDeque::new(),
            sent: Vec::new(),
            credit: 1,
            relaunching: None,
        }
    }

    /// Queues a request, whose message is at a physical address.
    pub fn submit(&mut self, address: u32, relaunch: Relaunch, request: T) {
        self.waiting.push_back(Entry {
            address,
            relaunch,
            request,
        });
    }

    /// Takes the address of the message to send now, if there is one.
    pub fn send(&mut self) -> Option<u32> {
        if self.credit <= 0 {
            return None;
        }
        let entry = self.waiting.pop_front()?;
        let address = entry.address;
        if entry.relaunch != Relaunch::No {
            self.relaunching = Some(address);
        }
        self.credit -= if entry.relaunch == Relaunch::Full {
            2
        } else {
            1
        };
        self.sent.push(entry);
        Some(address)
    }

    /// The processor took a message. Returns the request that restarts it, which
    /// gets no other answer when it works.
    pub fn acknowledge(&mut self) -> Option<T> {
        self.credit = (self.credit + 1).min(1);
        if self.credit <= 0 {
            return None;
        }
        let address = self.relaunching.take()?;
        self.reply(address)
    }

    /// The processor answered the message at the address. Returns its request, or
    /// `None` if the message is not from this program.
    pub fn reply(&mut self, address: u32) -> Option<T> {
        // An answer means that the restart failed, so its second confirmation will
        // not come.
        if self.relaunching == Some(address) {
            self.relaunching = None;
            self.credit = (self.credit + 1).min(1);
        }
        let index = self.sent.iter().position(|e| e.address == address)?;
        Some(self.sent.swap_remove(index).request)
    }

    /// Starts over with a new I/O processor program. Returns all requests that
    /// will not be answered.
    pub fn reset(&mut self) -> impl Iterator<Item = T> + use<T> {
        self.credit = 1;
        self.relaunching = None;
        let sent = core::mem::take(&mut self.sent);
        let waiting = core::mem::take(&mut self.waiting);
        sent.into_iter().chain(waiting).map(|e| e.request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_have_the_expected_layout() {
        let message = encode(Command::Ioctl, 3, [0x1000, 0x20, 4, 0x40, 8]);
        assert_eq!(message[..12], [0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 3]);
        assert_eq!(message[12..20], [0, 0, 0x10, 0, 0, 0, 0, 0x20]);
        assert_eq!(message[28..], [0, 0, 0, 8]);
        assert_eq!(
            encode_vector(0x1234_5678, 9),
            [0x12, 0x34, 0x56, 0x78, 0, 0, 0, 9]
        );
    }

    #[test]
    fn one_message_is_under_way_at_a_time() {
        let mut channel = Channel::new();
        channel.submit(0x100, Relaunch::No, 'a');
        channel.submit(0x200, Relaunch::No, 'b');
        assert_eq!(channel.send(), Some(0x100));
        assert_eq!(channel.send(), None);
        assert_eq!(channel.acknowledge(), None);
        assert_eq!(channel.send(), Some(0x200));
        // Surplus confirmations do not add up.
        channel.acknowledge();
        channel.acknowledge();
        assert_eq!(channel.reply(0x200), Some('b'));
        assert_eq!(channel.reply(0x300), None);
        assert_eq!(channel.reply(0x100), Some('a'));
        assert_eq!(channel.reply(0x100), None);
        channel.submit(0x300, Relaunch::No, 'c');
        channel.submit(0x400, Relaunch::No, 'd');
        assert_eq!((channel.send(), channel.send()), (Some(0x300), None));
    }

    #[test]
    fn restarts_end_with_the_confirmation() {
        let mut channel = Channel::new();
        channel.submit(0x100, Relaunch::Background, 'a');
        channel.submit(0x200, Relaunch::Full, 'b');
        channel.send();
        assert_eq!(channel.acknowledge(), Some('a'));
        assert_eq!(channel.send(), Some(0x200));
        assert_eq!(channel.acknowledge(), None);
        channel.submit(0x300, Relaunch::No, 'c');
        assert_eq!(channel.send(), None);
        assert_eq!(channel.acknowledge(), Some('b'));
        assert_eq!(channel.send(), Some(0x300));
        channel.submit(0x400, Relaunch::No, 'd');
        assert_eq!(channel.reset().collect::<Vec<_>>(), ['c', 'd']);
        channel.submit(0x500, Relaunch::No, 'e');
        assert_eq!(channel.send(), Some(0x500));
    }

    #[test]
    fn requests_go_on_after_a_failed_restart() {
        let mut channel = Channel::new();
        channel.submit(0x100, Relaunch::Full, 'a');
        channel.submit(0x200, Relaunch::No, 'b');
        assert_eq!(channel.send(), Some(0x100));
        assert_eq!(channel.acknowledge(), None);
        assert_eq!(channel.send(), None);
        assert_eq!(channel.reply(0x100), Some('a'));
        assert_eq!(channel.send(), Some(0x200));
        assert_eq!(channel.acknowledge(), None);
        assert_eq!(channel.reply(0x200), Some('b'));
    }
}
