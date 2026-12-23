// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! NetBIOS sessions: the frames around SMB messages, and the request that opens a
//! session on port 139.

use alloc::vec::Vec;
use core::time::Duration;

use crate::{Error, Stream};

#[doc(alias = "RECV_TIMEOUT")]
const TIME_LIMIT: Duration = Duration::from_secs(3);

/// Largest message: a full transfer and the headers in front of it.
#[doc(alias = "SMB_MAX_TRANSMIT_SIZE")]
pub(crate) const MAX_TRANSFER: usize = 65472;
const MAX_MESSAGE: usize = MAX_TRANSFER + 128;

pub(crate) const HEADER_LEN: usize = 4;

#[doc(alias = "SESS_MSG")]
const MESSAGE: u8 = 0;
#[doc(alias = "SESS_REQ")]
const REQUEST: u8 = 0x81;
#[doc(alias = "SESS_POS_RESP")]
const ACCEPTED: u8 = 0x82;

/// Frames without a message that a server may send in between.
const MAX_KEEPALIVES: usize = 16;

/// Encodes a name for a session request.
#[doc(alias = "L1_Encode")]
#[doc(alias = "L2_Encode")]
fn encode_name(name: &[u8], suffix: u8) -> [u8; 34] {
    let mut plain = [b' '; 16];
    plain[..name.len()].copy_from_slice(name);
    plain[15] = suffix;
    let mut encoded = [0; 34];
    encoded[0] = 32;
    for (pair, byte) in encoded[1..33].as_chunks_mut().0.iter_mut().zip(plain) {
        *pair = [b'A' + (byte >> 4), b'A' + (byte & 0xf)];
    }
    encoded
}

pub(crate) fn send(stream: &mut impl Stream, mut data: &[u8]) -> Result<(), Error> {
    while !data.is_empty() {
        let len = stream.send(data, TIME_LIMIT)?;
        data = data.get(len..).filter(|_| len > 0).ok_or(Error::Network)?;
    }
    Ok(())
}

fn receive_exact(stream: &mut impl Stream, mut buffer: &mut [u8]) -> Result<(), Error> {
    while !buffer.is_empty() {
        let len = stream.receive(buffer, TIME_LIMIT)?;
        buffer = buffer
            .get_mut(len..)
            .filter(|_| len > 0)
            .ok_or(Error::Network)?;
    }
    Ok(())
}

fn receive_frame(stream: &mut impl Stream, data: &mut Vec<u8>) -> Result<u8, Error> {
    let mut header = [0; HEADER_LEN];
    receive_exact(stream, &mut header)?;
    let [kind, len @ ..] = header;
    let len = len
        .iter()
        .fold(0, |len, byte| len << 8 | usize::from(*byte));
    if len > MAX_MESSAGE {
        return Err(Error::Malformed);
    }
    data.resize(len, 0);
    receive_exact(stream, data)?;
    Ok(kind)
}

/// Waits for the next message.
pub(crate) fn receive(stream: &mut impl Stream, data: &mut Vec<u8>) -> Result<(), Error> {
    for _ in 0..MAX_KEEPALIVES {
        if receive_frame(stream, data)? == MESSAGE {
            return Ok(());
        }
    }
    Err(Error::WrongAnswer)
}

#[doc(alias = "SMB_RequestNBTSession")]
pub(crate) fn request_session(stream: &mut impl Stream) -> Result<(), Error> {
    let called = encode_name(b"*SMBSERVER", 0x20);
    let calling = encode_name(b"SMBCLIENT", 0);
    let header = [REQUEST, 0, 0, (called.len() + calling.len()) as u8];
    send(stream, &[&header[..], &called, &calling].concat())?;
    let mut answer = Vec::new();
    if receive_frame(stream, &mut answer)? == ACCEPTED {
        Ok(())
    } else {
        Err(Error::Network)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Example from RFC 1001, section 14.1.
    #[test]
    fn names_are_encoded() {
        let encoded = encode_name(b"FRED", b' ');
        assert_eq!(&encoded, b"\x20EGFCEFEECACACACACACACACACACACACA\0");
    }
}
