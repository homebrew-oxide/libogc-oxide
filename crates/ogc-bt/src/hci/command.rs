// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

use alloc::vec;
use alloc::vec::Vec;

use super::{HOST_ACL_LEN, HOST_ACL_PACKETS, LinkKey, NAME_LEN, Opcode, PacketTypes, Status};
use crate::{Address, Error};

/// Devices that an [`EventFilter`] lets through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    All,
    /// Devices whose class matches in the bits of the mask.
    Class {
        class: [u8; 3],
        mask: [u8; 3],
    },
    Address(Address),
}

/// Choice of devices that the controller reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventFilter {
    /// Removes all filters.
    ClearAll,
    InquiryResult(Condition),
    /// Requests for a connection, with the automatic answer: 1 asks the host, 2
    /// and 3 accept, the latter with a role switch.
    ConnectionSetup(Condition, u8),
}

/// Command to the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command<'a> {
    /// Looks for devices for `length` times 1.28 seconds.
    #[doc(alias = "hci_inquiry")]
    Inquiry {
        access_code: u32,
        length: u8,
        max_responses: u8,
    },
    /// Repeats an inquiry, with the periods in units of 1.28 seconds.
    #[doc(alias = "hci_periodic_inquiry")]
    PeriodicInquiry {
        max_period: u16,
        min_period: u16,
        access_code: u32,
        length: u8,
        max_responses: u8,
    },
    #[doc(alias = "hci_exit_periodic_inquiry")]
    ExitPeriodicInquiry,
    #[doc(alias = "lp_connect_req")]
    CreateConnection {
        address: Address,
        packet_types: PacketTypes,
        page_scan_repetition: u8,
        page_scan: u8,
        clock_offset: u16,
        allow_role_switch: bool,
    },
    #[doc(alias = "hci_disconnect")]
    Disconnect { handle: u16, reason: Status },
    /// Role 0 makes the host the master.
    #[doc(alias = "hci_accept_conn_request")]
    AcceptConnection { address: Address, role: u8 },
    #[doc(alias = "hci_reject_connection_request")]
    RejectConnection { address: Address, reason: Status },
    #[doc(alias = "hci_link_key_req_reply")]
    LinkKeyReply { address: Address, key: LinkKey },
    #[doc(alias = "hci_link_key_req_neg_reply")]
    LinkKeyNegativeReply(Address),
    /// The code has up to 16 bytes.
    #[doc(alias = "hci_pin_code_request_reply")]
    PinCodeReply { address: Address, code: &'a [u8] },
    #[doc(alias = "hci_pin_code_request_neg_reply")]
    PinCodeNegativeReply(Address),
    #[doc(alias = "hci_auth_req")]
    RequestAuthentication { handle: u16 },
    #[doc(alias = "hci_read_remote_name")]
    ReadRemoteName {
        address: Address,
        page_scan_repetition: u8,
        page_scan: u8,
        clock_offset: u16,
    },
    #[doc(alias = "hci_read_remote_features")]
    ReadRemoteFeatures { handle: u16 },
    #[doc(alias = "hci_read_remote_version_info")]
    ReadRemoteVersion { handle: u16 },
    #[doc(alias = "hci_read_clock_offset")]
    ReadClockOffset { handle: u16 },
    #[doc(alias = "hci_sniff_mode")]
    SniffMode {
        handle: u16,
        max_interval: u16,
        min_interval: u16,
        attempt: u16,
        timeout: u16,
    },
    #[doc(alias = "hci_write_link_policy_settings")]
    WriteLinkPolicy { handle: u16, policy: u16 },
    #[doc(alias = "hci_set_event_mask")]
    SetEventMask(u64),
    #[doc(alias = "hci_reset")]
    Reset,
    #[doc(alias = "hci_set_event_filter")]
    SetEventFilter(EventFilter),
    #[doc(alias = "hci_write_pin_type")]
    WritePinType(u8),
    /// Asks for all keys.
    #[doc(alias = "hci_read_stored_link_key")]
    ReadStoredLinkKeys(Address),
    #[doc(alias = "hci_write_stored_link_key")]
    WriteStoredLinkKey { address: Address, key: LinkKey },
    /// Deletes the key of one device or all keys.
    #[doc(alias = "hci_delete_stored_link_key")]
    DeleteStoredLinkKeys(Option<Address>),
    /// The name is cut after 248 bytes.
    #[doc(alias = "hci_write_local_name")]
    WriteLocalName(&'a [u8]),
    /// In units of 0.625 milliseconds.
    #[doc(alias = "hci_write_page_timeout")]
    WritePageTimeout(u16),
    /// Bit 0 answers inquiries, bit 1 answers connection attempts.
    #[doc(alias = "hci_write_scan_enable")]
    WriteScanEnable(u8),
    #[doc(alias = "hci_write_authentication_enable")]
    WriteAuthenticationEnable(u8),
    #[doc(alias = "hci_write_cod")]
    WriteClassOfDevice([u8; 3]),
    /// In units of 0.625 milliseconds.
    #[doc(alias = "lp_write_flush_timeout")]
    WriteFlushTimeout { handle: u16, timeout: u16 },
    #[doc(alias = "hci_set_hc_to_h_fc")]
    EnableHostFlowControl,
    #[doc(alias = "hci_host_buffer_size")]
    HostBufferSize,
    #[doc(alias = "hci_host_num_comp_packets")]
    HostCompletedPackets { handle: u16, count: u16 },
    #[doc(alias = "hci_read_current_lap")]
    ReadCurrentAccessCodes,
    #[doc(alias = "hci_write_inquiry_scan_type")]
    WriteInquiryScanType(u8),
    #[doc(alias = "hci_write_inquiry_mode")]
    WriteInquiryMode(u8),
    #[doc(alias = "hci_write_page_scan_type")]
    WritePageScanType(u8),
    #[doc(alias = "hci_read_local_version")]
    ReadLocalVersion,
    #[doc(alias = "hci_read_local_features")]
    ReadLocalFeatures,
    #[doc(alias = "hci_read_buffer_size")]
    ReadBufferSize,
    #[doc(alias = "hci_read_bd_addr")]
    ReadAddress,
    /// Any other command.
    #[doc(alias = "hci_vendor_specific_command")]
    Raw {
        opcode: Opcode,
        parameters: &'a [u8],
    },
}

impl Command<'_> {
    pub fn opcode(&self) -> Opcode {
        match self {
            Command::Inquiry { .. } => Opcode::INQUIRY,
            Command::PeriodicInquiry { .. } => Opcode::PERIODIC_INQUIRY,
            Command::ExitPeriodicInquiry => Opcode::EXIT_PERIODIC_INQUIRY,
            Command::CreateConnection { .. } => Opcode::CREATE_CONNECTION,
            Command::Disconnect { .. } => Opcode::DISCONNECT,
            Command::AcceptConnection { .. } => Opcode::ACCEPT_CONNECTION_REQUEST,
            Command::RejectConnection { .. } => Opcode::REJECT_CONNECTION_REQUEST,
            Command::LinkKeyReply { .. } => Opcode::LINK_KEY_REQUEST_REPLY,
            Command::LinkKeyNegativeReply(_) => Opcode::LINK_KEY_REQUEST_NEGATIVE_REPLY,
            Command::PinCodeReply { .. } => Opcode::PIN_CODE_REQUEST_REPLY,
            Command::PinCodeNegativeReply(_) => Opcode::PIN_CODE_REQUEST_NEGATIVE_REPLY,
            Command::RequestAuthentication { .. } => Opcode::AUTHENTICATION_REQUESTED,
            Command::ReadRemoteName { .. } => Opcode::READ_REMOTE_NAME,
            Command::ReadRemoteFeatures { .. } => Opcode::READ_REMOTE_FEATURES,
            Command::ReadRemoteVersion { .. } => Opcode::READ_REMOTE_VERSION_INFORMATION,
            Command::ReadClockOffset { .. } => Opcode::READ_CLOCK_OFFSET,
            Command::SniffMode { .. } => Opcode::SNIFF_MODE,
            Command::WriteLinkPolicy { .. } => Opcode::WRITE_LINK_POLICY,
            Command::SetEventMask(_) => Opcode::SET_EVENT_MASK,
            Command::Reset => Opcode::RESET,
            Command::SetEventFilter(_) => Opcode::SET_EVENT_FILTER,
            Command::WritePinType(_) => Opcode::WRITE_PIN_TYPE,
            Command::ReadStoredLinkKeys(_) => Opcode::READ_STORED_LINK_KEY,
            Command::WriteStoredLinkKey { .. } => Opcode::WRITE_STORED_LINK_KEY,
            Command::DeleteStoredLinkKeys(_) => Opcode::DELETE_STORED_LINK_KEY,
            Command::WriteLocalName(_) => Opcode::WRITE_LOCAL_NAME,
            Command::WritePageTimeout(_) => Opcode::WRITE_PAGE_TIMEOUT,
            Command::WriteScanEnable(_) => Opcode::WRITE_SCAN_ENABLE,
            Command::WriteAuthenticationEnable(_) => Opcode::WRITE_AUTHENTICATION_ENABLE,
            Command::WriteClassOfDevice(_) => Opcode::WRITE_CLASS_OF_DEVICE,
            Command::WriteFlushTimeout { .. } => Opcode::WRITE_FLUSH_TIMEOUT,
            Command::EnableHostFlowControl => Opcode::SET_CONTROLLER_TO_HOST_FLOW_CONTROL,
            Command::HostBufferSize => Opcode::HOST_BUFFER_SIZE,
            Command::HostCompletedPackets { .. } => Opcode::HOST_NUMBER_COMPLETED_PACKETS,
            Command::ReadCurrentAccessCodes => Opcode::READ_CURRENT_ACCESS_CODES,
            Command::WriteInquiryScanType(_) => Opcode::WRITE_INQUIRY_SCAN_TYPE,
            Command::WriteInquiryMode(_) => Opcode::WRITE_INQUIRY_MODE,
            Command::WritePageScanType(_) => Opcode::WRITE_PAGE_SCAN_TYPE,
            Command::ReadLocalVersion => Opcode::READ_LOCAL_VERSION_INFORMATION,
            Command::ReadLocalFeatures => Opcode::READ_LOCAL_FEATURES,
            Command::ReadBufferSize => Opcode::READ_BUFFER_SIZE,
            Command::ReadAddress => Opcode::READ_DEVICE_ADDRESS,
            Command::Raw { opcode, .. } => *opcode,
        }
    }

    /// The packet: opcode, length and parameters.
    ///
    /// Fails with [`Error::BadValue`] if the parameters do not fit.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut out = vec![0; 3];
        out[..2].copy_from_slice(&self.opcode().0.to_le_bytes());
        self.push_parameters(&mut out)?;
        out[2] = u8::try_from(out.len() - 3).map_err(|_| Error::BadValue)?;
        Ok(out)
    }

    fn push_parameters(&self, out: &mut Vec<u8>) -> Result<(), Error> {
        fn words(out: &mut Vec<u8>, words: &[u16]) {
            out.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        }
        match *self {
            Command::Inquiry {
                access_code,
                length,
                max_responses,
            } => {
                out.extend(&access_code.to_le_bytes()[..3]);
                out.extend([length, max_responses]);
            }
            Command::PeriodicInquiry {
                max_period,
                min_period,
                access_code,
                length,
                max_responses,
            } => {
                words(out, &[max_period, min_period]);
                out.extend(&access_code.to_le_bytes()[..3]);
                out.extend([length, max_responses]);
            }
            Command::CreateConnection {
                address,
                packet_types,
                page_scan_repetition,
                page_scan,
                clock_offset,
                allow_role_switch,
            } => {
                out.extend(address.0);
                words(out, &[packet_types.bits()]);
                out.extend([page_scan_repetition, page_scan]);
                words(out, &[clock_offset]);
                out.push(allow_role_switch.into());
            }
            Command::Disconnect { handle, reason } => {
                words(out, &[handle]);
                out.push(reason.0);
            }
            Command::AcceptConnection { address, role } => {
                out.extend(address.0);
                out.push(role);
            }
            Command::RejectConnection { address, reason } => {
                out.extend(address.0);
                out.push(reason.0);
            }
            Command::LinkKeyReply { address, key } => {
                out.extend(address.0);
                out.extend(key.0);
            }
            Command::LinkKeyNegativeReply(address) | Command::PinCodeNegativeReply(address) => {
                out.extend(address.0);
            }
            Command::PinCodeReply { address, code } => {
                let mut padded = [0; 16];
                padded
                    .get_mut(..code.len())
                    .ok_or(Error::BadValue)?
                    .copy_from_slice(code);
                out.extend(address.0);
                out.push(code.len() as u8);
                out.extend(padded);
            }
            Command::RequestAuthentication { handle }
            | Command::ReadRemoteFeatures { handle }
            | Command::ReadRemoteVersion { handle }
            | Command::ReadClockOffset { handle } => words(out, &[handle]),
            Command::ReadRemoteName {
                address,
                page_scan_repetition,
                page_scan,
                clock_offset,
            } => {
                out.extend(address.0);
                out.extend([page_scan_repetition, page_scan]);
                words(out, &[clock_offset]);
            }
            Command::SniffMode {
                handle,
                max_interval,
                min_interval,
                attempt,
                timeout,
            } => words(out, &[handle, max_interval, min_interval, attempt, timeout]),
            Command::WriteLinkPolicy { handle, policy } => words(out, &[handle, policy]),
            Command::SetEventMask(mask) => out.extend(mask.to_le_bytes()),
            Command::SetEventFilter(filter) => {
                let (kind, condition, accept) = match filter {
                    EventFilter::ClearAll => (0, Condition::All, None),
                    EventFilter::InquiryResult(condition) => (1, condition, None),
                    EventFilter::ConnectionSetup(condition, accept) => (2, condition, Some(accept)),
                };
                match condition {
                    Condition::All => out.extend([kind, 0]),
                    Condition::Class { class, mask } => {
                        out.extend([kind, 1]);
                        out.extend(class);
                        out.extend(mask);
                    }
                    Condition::Address(address) => {
                        out.extend([kind, 2]);
                        out.extend(address.0);
                    }
                }
                out.extend(accept);
            }
            Command::ReadStoredLinkKeys(address) => {
                out.extend(address.0);
                out.push(1);
            }
            Command::WriteStoredLinkKey { address, key } => {
                out.push(1);
                out.extend(address.0);
                out.extend(key.0);
            }
            Command::DeleteStoredLinkKeys(address) => {
                out.extend(address.unwrap_or(Address::ANY).0);
                out.push(address.is_none().into());
            }
            Command::WriteLocalName(name) => {
                let mut padded = [0; NAME_LEN];
                let len = name.len().min(NAME_LEN);
                padded[..len].copy_from_slice(&name[..len]);
                out.extend(padded);
            }
            Command::WritePageTimeout(timeout) => words(out, &[timeout]),
            Command::WritePinType(value)
            | Command::WriteScanEnable(value)
            | Command::WriteAuthenticationEnable(value)
            | Command::WriteInquiryScanType(value)
            | Command::WriteInquiryMode(value)
            | Command::WritePageScanType(value) => out.push(value),
            Command::WriteClassOfDevice(class) => out.extend(class),
            Command::WriteFlushTimeout { handle, timeout } => words(out, &[handle, timeout]),
            Command::EnableHostFlowControl => out.push(1),
            Command::HostBufferSize => {
                words(out, &[HOST_ACL_LEN]);
                out.push(255);
                words(out, &[HOST_ACL_PACKETS, 1]);
            }
            Command::HostCompletedPackets { handle, count } => {
                out.push(1);
                words(out, &[handle, count]);
            }
            Command::Raw { parameters, .. } => out.extend(parameters),
            Command::ExitPeriodicInquiry
            | Command::Reset
            | Command::ReadCurrentAccessCodes
            | Command::ReadLocalVersion
            | Command::ReadLocalFeatures
            | Command::ReadBufferSize
            | Command::ReadAddress => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEER: Address = Address([1, 2, 3, 4, 5, 6]);

    #[test]
    fn commands_have_the_expected_bytes() {
        let check = |command: Command, expected: &[u8]| {
            assert_eq!(command.encode().unwrap(), expected, "{command:?}");
        };
        check(Command::Reset, &[0x03, 0x0c, 0]);
        check(
            Command::Inquiry {
                access_code: 0x9e8b00,
                length: 3,
                max_responses: 255,
            },
            &[0x01, 0x04, 5, 0x00, 0x8b, 0x9e, 3, 255],
        );
        check(
            Command::PeriodicInquiry {
                max_period: 5,
                min_period: 4,
                access_code: 0x9e8b00,
                length: 3,
                max_responses: 1,
            },
            &[0x03, 0x04, 9, 5, 0, 4, 0, 0x00, 0x8b, 0x9e, 3, 1],
        );
        check(
            Command::CreateConnection {
                address: PEER,
                packet_types: PacketTypes::from_bits_retain(0xcc18),
                page_scan_repetition: 1,
                page_scan: 0,
                clock_offset: 0x1234,
                allow_role_switch: true,
            },
            &[
                0x05, 0x04, 13, 1, 2, 3, 4, 5, 6, 0x18, 0xcc, 1, 0, 0x34, 0x12, 1,
            ],
        );
        check(
            Command::Disconnect {
                handle: 0x102,
                reason: Status(0x13),
            },
            &[0x06, 0x04, 3, 0x02, 0x01, 0x13],
        );
        check(
            Command::SetEventFilter(EventFilter::InquiryResult(Condition::All)),
            &[0x05, 0x0c, 2, 1, 0],
        );
        check(
            Command::SetEventFilter(EventFilter::ConnectionSetup(Condition::Address(PEER), 2)),
            &[0x05, 0x0c, 9, 2, 2, 1, 2, 3, 4, 5, 6, 2],
        );
        check(
            Command::HostBufferSize,
            &[0x33, 0x0c, 7, 0x9b, 0x06, 255, 20, 0, 1, 0],
        );
        check(
            Command::DeleteStoredLinkKeys(None),
            &[0x12, 0x0c, 7, 0, 0, 0, 0, 0, 0, 1],
        );
        check(
            Command::DeleteStoredLinkKeys(Some(PEER)),
            &[0x12, 0x0c, 7, 1, 2, 3, 4, 5, 6, 0],
        );
        check(
            Command::Raw {
                opcode: Opcode::VENDOR_PATCH_START,
                parameters: &[0],
            },
            &[0x4f, 0xfc, 1, 0],
        );
    }

    /// Lengths of the packets of the C library, which count the packet type.
    #[test]
    fn commands_have_the_upstream_length() {
        let key = LinkKey([7; 16]);
        for (command, len) in [
            (Command::LinkKeyReply { address: PEER, key }, 26),
            (Command::LinkKeyNegativeReply(PEER), 10),
            (Command::PinCodeNegativeReply(PEER), 10),
            (
                Command::PinCodeReply {
                    address: PEER,
                    code: &PEER.0,
                },
                27,
            ),
            (
                Command::AcceptConnection {
                    address: PEER,
                    role: 0,
                },
                11,
            ),
            (Command::RequestAuthentication { handle: 1 }, 6),
            (
                Command::ReadRemoteName {
                    address: PEER,
                    page_scan_repetition: 1,
                    page_scan: 0,
                    clock_offset: 0,
                },
                14,
            ),
            (
                Command::WriteLinkPolicy {
                    handle: 1,
                    policy: 5,
                },
                8,
            ),
            (Command::SetEventMask(!0), 12),
            (Command::ReadStoredLinkKeys(PEER), 11),
            (Command::WriteStoredLinkKey { address: PEER, key }, 27),
            (Command::WriteLocalName(b"Wii\0"), 252),
            (Command::WritePageTimeout(0x2000), 6),
            (Command::WriteScanEnable(2), 5),
            (Command::WriteClassOfDevice([0, 4, 0x48]), 7),
            (
                Command::WriteFlushTimeout {
                    handle: 1,
                    timeout: 2,
                },
                8,
            ),
            (Command::EnableHostFlowControl, 5),
            (
                Command::HostCompletedPackets {
                    handle: 1,
                    count: 1,
                },
                9,
            ),
            (Command::ReadBufferSize, 4),
            (Command::ExitPeriodicInquiry, 4),
        ] {
            let packet = command.encode().unwrap();
            assert_eq!(packet.len() + 1, len, "{command:?}");
            assert_eq!(usize::from(packet[2]), packet.len() - 3);
        }
    }

    #[test]
    fn oversized_parameters_are_refused() {
        let command = Command::PinCodeReply {
            address: PEER,
            code: &[0; 17],
        };
        assert_eq!(command.encode(), Err(Error::BadValue));
        let command = Command::Raw {
            opcode: Opcode(0),
            parameters: &[0; 256],
        };
        assert_eq!(command.encode(), Err(Error::BadValue));
    }
}
