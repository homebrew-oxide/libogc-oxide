// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

//! Packets of the logical link control and adaptation protocol, which splits a
//! link into channels.

use alloc::vec::Vec;

use crate::Error;
use crate::reader::Reader;

/// Length of the header in front of each packet.
#[doc(alias = "L2CAP_HDR_LEN")]
pub const HEADER_LEN: usize = 4;
/// Length of the header in front of each signal.
#[doc(alias = "L2CAP_SIGHDR_LEN")]
pub const SIGNAL_HEADER_LEN: usize = 4;

/// Channel that does not exist.
#[doc(alias = "L2CAP_NULL_CID")]
pub const NULL_CID: u16 = 0x0000;
/// Channel for signals.
#[doc(alias = "L2CAP_SIG_CID")]
pub const SIGNAL_CID: u16 = 0x0001;
/// Channel for data without a connection.
#[doc(alias = "L2CAP_CONNLESS_CID")]
pub const CONNECTIONLESS_CID: u16 = 0x0002;
/// First number for channels that are made on demand.
#[doc(alias = "L2CAP_MIN_CID")]
pub const MIN_CID: u16 = 0x0040;
#[doc(alias = "L2CAP_MAX_CID")]
pub const MAX_CID: u16 = 0xffff;

/// Longest payload that the stack takes.
#[doc(alias = "L2CAP_MTU")]
pub const MTU: u16 = 673;
/// Longest payload unless a side asks for another one.
#[doc(alias = "L2CAP_CFG_DEFAULT_INMTU")]
pub const DEFAULT_MTU: u16 = 672;
/// Retransmits for as long as the link lives.
#[doc(alias = "L2CAP_CFG_DEFAULT_OUTFLUSHTO")]
pub const DEFAULT_FLUSH_TIMEOUT: u16 = 0xffff;
/// Seconds to wait for the answer to a signal.
#[doc(alias = "L2CAP_RTX")]
pub const RESPONSE_TIMEOUT: u16 = 60;
/// Seconds to wait after the other side said that it needs longer.
#[doc(alias = "L2CAP_ERTX")]
pub const EXTENDED_RESPONSE_TIMEOUT: u16 = 300;
/// Seconds to wait for the end of the configuration.
#[doc(alias = "L2CAP_CFG_TO")]
pub const CONFIGURATION_TIMEOUT: u8 = 30;

/// Kinds of signals. Answers are odd.
pub mod code {
    #[doc(alias = "L2CAP_CMD_REJ")]
    pub const COMMAND_REJECT: u8 = 0x01;
    #[doc(alias = "L2CAP_CONN_REQ")]
    pub const CONNECTION_REQUEST: u8 = 0x02;
    #[doc(alias = "L2CAP_CONN_RSP")]
    pub const CONNECTION_RESPONSE: u8 = 0x03;
    #[doc(alias = "L2CAP_CFG_REQ")]
    pub const CONFIGURATION_REQUEST: u8 = 0x04;
    #[doc(alias = "L2CAP_CFG_RSP")]
    pub const CONFIGURATION_RESPONSE: u8 = 0x05;
    #[doc(alias = "L2CAP_DISCONN_REQ")]
    pub const DISCONNECTION_REQUEST: u8 = 0x06;
    #[doc(alias = "L2CAP_DISCONN_RSP")]
    pub const DISCONNECTION_RESPONSE: u8 = 0x07;
    #[doc(alias = "L2CAP_ECHO_REQ")]
    pub const ECHO_REQUEST: u8 = 0x08;
    #[doc(alias = "L2CAP_ECHO_RSP")]
    pub const ECHO_RESPONSE: u8 = 0x09;
    #[doc(alias = "L2CAP_INFO_REQ")]
    pub const INFORMATION_REQUEST: u8 = 0x0a;
    #[doc(alias = "L2CAP_INFO_RSP")]
    pub const INFORMATION_RESPONSE: u8 = 0x0b;
}

/// Options in a configuration.
pub mod option {
    #[doc(alias = "L2CAP_CFG_MTU")]
    pub const MTU: u8 = 0x01;
    #[doc(alias = "L2CAP_FLUSHTO")]
    pub const FLUSH_TIMEOUT: u8 = 0x02;
    #[doc(alias = "L2CAP_QOS")]
    pub const QUALITY_OF_SERVICE: u8 = 0x03;
    /// Bit that lets the other side ignore an option.
    pub const HINT: u8 = 0x80;
}

/// Service types in [`option::QUALITY_OF_SERVICE`].
pub mod service {
    #[doc(alias = "L2CAP_QOS_NO_TRAFFIC")]
    pub const NO_TRAFFIC: u8 = 0x00;
    #[doc(alias = "L2CAP_QOS_BEST_EFFORT")]
    pub const BEST_EFFORT: u8 = 0x01;
    #[doc(alias = "L2CAP_QOS_GUARANTEED")]
    pub const GUARANTEED: u8 = 0x02;
}

/// Results of a configuration.
pub mod configuration {
    #[doc(alias = "L2CAP_CFG_SUCCESS")]
    pub const SUCCESS: u16 = 0x0000;
    #[doc(alias = "L2CAP_CFG_UNACCEPT")]
    pub const UNACCEPTABLE: u16 = 0x0001;
    #[doc(alias = "L2CAP_CFG_REJ")]
    pub const REJECTED: u16 = 0x0002;
    #[doc(alias = "L2CAP_CFG_UNKNOWN")]
    pub const UNKNOWN_OPTION: u16 = 0x0003;
}

/// Results of a connection request.
pub mod connection {
    #[doc(alias = "L2CAP_CONN_SUCCESS")]
    pub const SUCCESS: u16 = 0x0000;
    #[doc(alias = "L2CAP_CONN_PND")]
    pub const PENDING: u16 = 0x0001;
    #[doc(alias = "L2CAP_CONN_REF_PSM")]
    pub const NO_SUCH_SERVICE: u16 = 0x0002;
    #[doc(alias = "L2CAP_CONN_REF_SEC")]
    pub const SECURITY: u16 = 0x0003;
    #[doc(alias = "L2CAP_CONN_REF_RES")]
    pub const NO_RESOURCES: u16 = 0x0004;
}

/// Reasons in a [`code::COMMAND_REJECT`].
pub mod reject {
    #[doc(alias = "L2CAP_CMD_NOT_UNDERSTOOD")]
    pub const NOT_UNDERSTOOD: u16 = 0x0000;
    #[doc(alias = "L2CAP_MTU_EXCEEDED")]
    pub const MTU_EXCEEDED: u16 = 0x0001;
    #[doc(alias = "L2CAP_INVALID_CID")]
    pub const INVALID_CID: u16 = 0x0002;
}

/// Command on [`SIGNAL_CID`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal<'a> {
    /// One of the numbers in [`code`].
    pub code: u8,
    /// Ties an answer to its request.
    pub id: u8,
    pub data: &'a [u8],
}

impl<'a> Signal<'a> {
    /// Takes the first signal from `packet` and leaves the rest.
    pub fn take(packet: &mut &'a [u8]) -> Result<Signal<'a>, Error> {
        let mut r = Reader(packet);
        let code = r.u8()?;
        let id = r.u8()?;
        let len = r.u16()?;
        let data = r.take(len.into())?;
        *packet = r.0;
        Ok(Signal { code, id, data })
    }
}

/// Puts the header in front of a payload.
///
/// # Panics
///
/// If the payload has 64 KiB or more.
pub fn packet(cid: u16, payload: &[u8]) -> Vec<u8> {
    let len = u16::try_from(payload.len()).expect("payload fits its length field");
    let mut packet = Vec::with_capacity(HEADER_LEN + payload.len());
    packet.extend(len.to_le_bytes());
    packet.extend(cid.to_le_bytes());
    packet.extend(payload);
    packet
}

/// Packet with a single signal whose data are 16-bit numbers and then options.
pub(crate) fn signal(code: u8, id: u8, words: &[u16], options: &[u8]) -> Vec<u8> {
    let data_len = 2 * words.len() + options.len();
    let mut payload = Vec::with_capacity(SIGNAL_HEADER_LEN + data_len);
    payload.extend([code, id]);
    payload.extend((data_len as u16).to_le_bytes());
    payload.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    payload.extend(options);
    packet(SIGNAL_CID, &payload)
}

/// Option of a configuration with its header.
#[derive(Clone, Copy)]
pub(crate) struct ConfigurationOption<'a> {
    pub kind: u8,
    pub value: &'a [u8],
    /// Header and value.
    pub bytes: &'a [u8],
}

impl<'a> ConfigurationOption<'a> {
    pub(crate) fn take(options: &mut &'a [u8]) -> Result<ConfigurationOption<'a>, Error> {
        let whole = *options;
        let mut r = Reader(whole);
        let kind = r.u8()?;
        let len = r.u8()?;
        let value = r.take(len.into())?;
        *options = r.0;
        Ok(ConfigurationOption {
            kind,
            value,
            bytes: &whole[..2 + value.len()],
        })
    }

    pub(crate) fn word(&self) -> Result<u16, Error> {
        Reader(self.value).u16()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signals_have_two_headers() {
        let packet = signal(code::CONNECTION_REQUEST, 7, &[0x11, 0x40], &[]);
        assert_eq!(packet, [8, 0, 1, 0, 0x02, 7, 4, 0, 0x11, 0, 0x40, 0]);
        let mut rest = &packet[HEADER_LEN..];
        let signal = Signal::take(&mut rest).unwrap();
        assert_eq!(signal.code, code::CONNECTION_REQUEST);
        assert_eq!(signal.data, [0x11, 0, 0x40, 0]);
        assert!(rest.is_empty());
        for len in 0..8 {
            assert_eq!(
                Signal::take(&mut &packet[HEADER_LEN..HEADER_LEN + len]),
                Err(Error::PacketSize)
            );
        }
    }
}
