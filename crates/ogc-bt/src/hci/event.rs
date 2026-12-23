// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

use alloc::vec::Vec;
use core::fmt;

use super::{NAME_LEN, Opcode, Status, event_code};
use crate::reader::Reader;
use crate::{Address, Error};

/// Secret that two paired devices share.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkKey(pub [u8; 16]);

impl LinkKey {
    /// The key with its bytes reversed, which is how the system settings store
    /// it.
    pub fn reversed(mut self) -> LinkKey {
        self.0.reverse();
        self
    }
}

impl fmt::Debug for LinkKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LinkKey(..)")
    }
}

/// Link key together with the device it belongs to.
#[doc(alias("linkkey_info", "hci_link_key"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredLinkKey {
    pub address: Address,
    pub key: LinkKey,
}

/// Device that answered an inquiry.
#[doc(alias("inquiry_info", "inquiry_info_ex", "hci_inq_res"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InquiryResult {
    pub address: Address,
    pub class: [u8; 3],
    pub page_scan_repetition: u8,
    pub page_scan: u8,
    pub clock_offset: u16,
}

/// Packet from the event endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Packet<'a> {
    InquiryComplete(Status),
    InquiryResults(Vec<InquiryResult>),
    ConnectionComplete {
        status: Status,
        handle: u16,
        address: Address,
        link_type: u8,
        encryption: u8,
    },
    ConnectionRequest {
        address: Address,
        class: [u8; 3],
        link_type: u8,
    },
    DisconnectionComplete {
        status: Status,
        handle: u16,
        reason: Status,
    },
    AuthenticationComplete {
        status: Status,
        handle: u16,
    },
    /// The name ends at the first zero byte.
    RemoteName {
        status: Status,
        address: Address,
        name: &'a [u8],
    },
    /// The status and what follows it.
    CommandComplete {
        opcode: Opcode,
        status: Status,
        values: &'a [u8],
    },
    CommandStatus {
        status: Status,
        opcode: Opcode,
    },
    /// Connection handles and how many packets each one finished.
    CompletedPackets(Vec<(u16, u16)>),
    LinkKeys(Vec<StoredLinkKey>),
    PinCodeRequest(Address),
    LinkKeyRequest(Address),
    LinkKeyNotification(StoredLinkKey),
    /// First parameter of an event of the maker.
    Vendor(u8),
    /// Event that the stack has no use for.
    Other(u8),
}

impl<'a> Packet<'a> {
    /// Decodes an event: code, length and parameters.
    pub fn parse(packet: &'a [u8]) -> Result<Packet<'a>, Error> {
        let mut r = Reader(packet);
        let code = r.u8()?;
        let len = r.u8()?;
        let mut r = Reader(r.take(len.into())?);
        Ok(match code {
            event_code::INQUIRY_COMPLETE => Packet::InquiryComplete(Status(r.u8()?)),
            event_code::INQUIRY_RESULT => inquiry_results(r, false)?,
            event_code::INQUIRY_RESULT_WITH_RSSI => inquiry_results(r, true)?,
            event_code::CONNECTION_COMPLETE => Packet::ConnectionComplete {
                status: Status(r.u8()?),
                handle: r.u16()? & 0xfff,
                address: r.address()?,
                link_type: r.u8()?,
                encryption: r.u8()?,
            },
            event_code::CONNECTION_REQUEST => Packet::ConnectionRequest {
                address: r.address()?,
                class: r.array()?,
                link_type: r.u8()?,
            },
            event_code::DISCONNECTION_COMPLETE => Packet::DisconnectionComplete {
                status: Status(r.u8()?),
                handle: r.u16()? & 0xfff,
                reason: Status(r.u8()?),
            },
            event_code::AUTH_COMPLETE => Packet::AuthenticationComplete {
                status: Status(r.u8()?),
                handle: r.u16()? & 0xfff,
            },
            event_code::REMOTE_NAME_REQ_COMPLETE => {
                let status = Status(r.u8()?);
                let address = r.address()?;
                let name = &r.0[..r.0.len().min(NAME_LEN)];
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                Packet::RemoteName {
                    status,
                    address,
                    name: &name[..end],
                }
            }
            event_code::COMMAND_COMPLETE => {
                r.u8()?;
                let opcode = Opcode(r.u16()?);
                // The controller sends opcode zero without a status when it has
                // room for more commands.
                let status = Status(r.u8().unwrap_or(0));
                Packet::CommandComplete {
                    opcode,
                    status,
                    values: r.0,
                }
            }
            event_code::COMMAND_STATUS => {
                let status = Status(r.u8()?);
                r.u8()?;
                Packet::CommandStatus {
                    status,
                    opcode: Opcode(r.u16()?),
                }
            }
            event_code::NUMBER_OF_COMPLETED_PACKETS => {
                let count = r.u8()?;
                let entry = |_| Ok((r.u16()? & 0xfff, r.u16()?));
                Packet::CompletedPackets((0..count).map(entry).collect::<Result<_, Error>>()?)
            }
            event_code::RETURN_LINK_KEYS => {
                let count = r.u8()?;
                let entry = |_| stored_link_key(&mut r);
                Packet::LinkKeys((0..count).map(entry).collect::<Result<_, _>>()?)
            }
            event_code::PIN_CODE_REQUEST => Packet::PinCodeRequest(r.address()?),
            event_code::LINK_KEY_REQUEST => Packet::LinkKeyRequest(r.address()?),
            event_code::LINK_KEY_NOTIFICATION => {
                Packet::LinkKeyNotification(stored_link_key(&mut r)?)
            }
            event_code::VENDOR_SPECIFIC_EVENT => Packet::Vendor(r.u8()?),
            _ => Packet::Other(code),
        })
    }
}

fn stored_link_key(r: &mut Reader) -> Result<StoredLinkKey, Error> {
    Ok(StoredLinkKey {
        address: r.address()?,
        key: LinkKey(r.array()?),
    })
}

fn inquiry_results<'a>(mut r: Reader, with_rssi: bool) -> Result<Packet<'a>, Error> {
    let count = r.u8()?;
    let entry = |_| {
        let address = r.address()?;
        let page_scan_repetition = r.u8()?;
        let page_scan = r.u8()?;
        if !with_rssi {
            r.u8()?;
        }
        let result = InquiryResult {
            address,
            page_scan_repetition,
            page_scan,
            class: r.array()?,
            clock_offset: r.u16()?,
        };
        if with_rssi {
            r.u8()?;
        }
        Ok(result)
    };
    let results = (0..count).map(entry).collect::<Result<_, Error>>()?;
    Ok(Packet::InquiryResults(results))
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn inquiry_results_have_two_layouts() {
        let plain = [
            0x02, 15, 1, 1, 2, 3, 4, 5, 6, 0x01, 0x02, 0x00, 0x04, 0x25, 0x00, 0x34, 0x12,
        ];
        let rssi = [
            0x22, 15, 1, 1, 2, 3, 4, 5, 6, 0x01, 0x02, 0x04, 0x25, 0x00, 0x34, 0x12, 0xc0,
        ];
        let expected = Packet::InquiryResults(vec![InquiryResult {
            address: Address([1, 2, 3, 4, 5, 6]),
            class: [0x04, 0x25, 0x00],
            page_scan_repetition: 1,
            page_scan: 2,
            clock_offset: 0x1234,
        }]);
        assert_eq!(Packet::parse(&plain), Ok(expected.clone()));
        assert_eq!(Packet::parse(&rssi), Ok(expected));
    }

    #[test]
    fn command_results_carry_their_status() {
        assert_eq!(
            Packet::parse(&[0x0e, 6, 1, 0x05, 0x10, 0, 9, 8]),
            Ok(Packet::CommandComplete {
                opcode: Opcode::READ_BUFFER_SIZE,
                status: Status::SUCCESS,
                values: &[9, 8],
            })
        );
        assert_eq!(
            Packet::parse(&[0x0f, 4, 0x0c, 1, 0x05, 0x04]),
            Ok(Packet::CommandStatus {
                status: Status::COMMAND_DISALLOWED,
                opcode: Opcode::CREATE_CONNECTION,
            })
        );
        assert!(Packet::parse(&[0x0e, 3, 1, 0, 0]).is_ok());
    }

    #[test]
    fn short_packets_are_errors() {
        // Every event with a full set of parameters, then cut at each length.
        for code in 0..=255 {
            let mut packet = vec![code, 250, 1];
            packet.resize(252, 0x11);
            for len in 0..packet.len() {
                assert_eq!(Packet::parse(&packet[..len]), Err(Error::PacketSize));
            }
            for len in 0..250 {
                packet[1] = len;
                let _ = Packet::parse(&packet);
            }
        }
        // More entries than the packet holds.
        assert_eq!(
            Packet::parse(&[0x13, 5, 2, 1, 0, 1, 0]),
            Err(Error::PacketSize)
        );
    }
}
