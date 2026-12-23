// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use alloc::vec::Vec;
use core::fmt;
use core::ops::{Deref, DerefMut};

use crate::Discard;

/// Protocol layer that a packet is built for. It decides how much space stays
/// free in front of the data for the headers of the layers below.
#[doc(alias = "pbuf_layer")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    #[doc(alias = "PBUF_TRANSPORT")]
    Transport,
    #[doc(alias = "PBUF_IP")]
    Ip,
    #[doc(alias = "PBUF_LINK")]
    Link,
    #[doc(alias = "PBUF_RAW")]
    Raw,
}

impl Layer {
    #[doc(alias = "PBUF_LINK_HLEN")]
    const LINK_HEADER: usize = 16;
    #[doc(alias = "PBUF_IP_HLEN")]
    const IP_HEADER: usize = 20;
    #[doc(alias = "PBUF_TRANSPORT_HLEN")]
    const TRANSPORT_HEADER: usize = 20;

    const fn headroom(self) -> usize {
        match self {
            Self::Transport => Self::LINK_HEADER + Self::IP_HEADER + Self::TRANSPORT_HEADER,
            Self::Ip => Self::LINK_HEADER + Self::IP_HEADER,
            Self::Link => Self::LINK_HEADER,
            Self::Raw => 0,
        }
    }
}

/// Packet with room for headers in front of its data.
#[doc(alias = "pbuf")]
#[derive(Clone, PartialEq, Eq)]
pub struct Packet {
    buffer: Vec<u8>,
    start: usize,
}

impl Packet {
    /// Packet with `len` zero bytes.
    #[doc(alias = "pbuf_alloc")]
    pub fn new(layer: Layer, len: usize) -> Self {
        let start = layer.headroom();
        Self {
            buffer: alloc::vec![0; start + len],
            start,
        }
    }

    /// Packet with a copy of `data`.
    #[doc(alias = "pbuf_take")]
    pub fn from_slice(layer: Layer, data: &[u8]) -> Self {
        let start = layer.headroom();
        let mut buffer = Vec::with_capacity(start + data.len());
        buffer.resize(start, 0);
        buffer.extend_from_slice(data);
        Self { buffer, start }
    }

    /// Adds zero bytes in front of the data and returns them.
    #[doc(alias = "pbuf_header")]
    pub fn push_header(&mut self, len: usize) -> &mut [u8] {
        if let Some(start) = self.start.checked_sub(len) {
            self.start = start;
        } else {
            let missing = len - self.start + Layer::Link.headroom();
            self.buffer.splice(0..0, core::iter::repeat_n(0, missing));
            self.start = self.start + missing - len;
        }
        let header = &mut self.buffer[self.start..][..len];
        header.fill(0);
        header
    }

    /// Removes bytes from the front.
    pub fn pull(&mut self, len: usize) -> Result<(), Discard> {
        if len > self.len() {
            return Err(Discard::Truncated);
        }
        self.start += len;
        Ok(())
    }

    /// Shortens the data. Does nothing when it is not longer than `len`.
    #[doc(alias = "pbuf_realloc")]
    pub fn truncate(&mut self, len: usize) {
        self.buffer.truncate(self.start.saturating_add(len));
    }

    /// Adds bytes at the end.
    #[doc(alias = "pbuf_cat")]
    #[doc(alias = "pbuf_chain")]
    pub fn append(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }
}

impl Deref for Packet {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.buffer[self.start..]
    }
}

impl DerefMut for Packet {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.buffer[self.start..]
    }
}

impl fmt::Debug for Packet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Packet({:02x?})", &**self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_use_the_free_space() {
        let mut packet = Packet::from_slice(Layer::Transport, b"data");
        packet.push_header(20).fill(1);
        packet.push_header(20).fill(2);
        packet.push_header(14).fill(3);
        assert_eq!(packet.len(), 58);
        assert_eq!(packet[13..15], [3, 2]);
        packet.pull(54).unwrap();
        assert_eq!(*packet, *b"data");
        assert_eq!(packet.push_header(4), [0; 4]);
    }

    #[test]
    fn grows_without_free_space() {
        let mut packet = Packet::from_slice(Layer::Raw, b"data");
        packet.push_header(8).copy_from_slice(b"12345678");
        packet.push_header(20).fill(b'x');
        assert_eq!(packet[18..], *b"xx12345678data");
        assert_eq!(packet.len(), 32);
    }

    #[test]
    fn checks_lengths() {
        let mut packet = Packet::from_slice(Layer::Ip, b"data");
        assert_eq!(packet.pull(5), Err(Discard::Truncated));
        packet.truncate(100);
        assert_eq!(*packet, *b"data");
        packet.truncate(2);
        packet.append(b"ta");
        assert_eq!(*packet, *b"data");
        packet.pull(4).unwrap();
        packet.truncate(0);
        assert!(packet.is_empty());
    }
}
