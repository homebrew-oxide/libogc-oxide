// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

mod channel;
mod hid;

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::hci::{
    Command, EventFilter, Features, HOST_ACL_PACKETS, InquiryResult, LIMITED_INQUIRY, LinkKey,
    Opcode, Packet, PacketTypes, Status, StoredLinkKey, Version, vendor_event,
};
use crate::l2cap;
use crate::reader::Reader;
use crate::{Address, Error, Transport};

use channel::{Listener, LogicalChannel};
use hid::Connection;
pub use hid::{Channel, ConnectionId};

/// Largest number of devices at the same time.
const MAX_LINKS: usize = 6;
const MAX_INQUIRY_RESULTS: usize = 256;
const MAX_LINK_KEYS: usize = 256;

const PACKET_START: u16 = 0b10;
const PACKET_CONTINUES: u16 = 0b01;

/// Settings that are fixed when the C library is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Slots of 0.625 milliseconds after which the controller gives up on a
    /// packet. With any value but 0xffff, signals without an answer time out as
    /// well.
    #[doc(alias = "L2CAP_OUT_FLUSHTO")]
    pub flush_timeout: u16,
    /// How often a signal is sent again before the channel counts as lost.
    #[doc(alias = "L2CAP_MAXRTX")]
    pub max_retransmissions: u8,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            flush_timeout: l2cap::DEFAULT_FLUSH_TIMEOUT,
            max_retransmissions: 0,
        }
    }
}

/// What a pairing leaves behind.
#[doc(alias = "pair_mode")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PairMode {
    /// The device remembers the console. Started with the button on the
    /// console.
    #[doc(alias = "PAIR_MODE_NORMAL")]
    #[default]
    Normal,
    /// The device forgets the console when it turns off. Started with two
    /// buttons on the remote.
    #[doc(alias = "PAIR_MODE_TEMPORARY")]
    Temporary,
}

/// Work that takes more than one packet and ends with [`Event::Completed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    InitCore,
    ApplyPatch,
    InitSub,
    ReadStoredLinkKeys,
    ReadAddress,
    SetEventFilter,
    Shutdown,
}

/// Update for the firmware of the controller. The crate does not contain one.
#[derive(Clone, Copy, Debug)]
pub struct FirmwarePatch<'a> {
    /// Sent with [`Opcode::VENDOR_PATCH_CONTINUE`].
    pub body: &'a [u8],
    /// Sent with [`Opcode::VENDOR_PATCH_END`].
    pub end: &'a [u8],
}

/// Something that the program should know about.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    Completed {
        operation: Operation,
        result: Result<(), Error>,
    },
    /// Devices were found, see [`Stack::inquiry_results`].
    InquiryComplete,
    /// Name of a device, or why there is none.
    #[doc(alias = "pad_name_info")]
    RemoteName {
        address: Address,
        name: Result<Vec<u8>, Status>,
    },
    /// A device wants to connect. Answer with [`Stack::accept`] or
    /// [`Stack::reject`].
    #[doc(alias = "BTE_SetConnectionRequestCallback")]
    ConnectionRequest {
        address: Address,
        class: [u8; 3],
        link_type: u8,
    },
    /// Answer with [`Stack::reply_link_key`].
    #[doc(alias = "BTE_SetLinkKeyRequestCallback")]
    LinkKeyRequest(Address),
    /// The device was paired.
    #[doc(alias = "BTE_SetLinkKeyNotificationCallback")]
    LinkKeyNotification(StoredLinkKey),
    /// The pairing button of the console was pressed, or held for longer.
    #[doc(alias = "BTE_SetHostSyncButtonCallback")]
    SyncButton { held: bool },
    /// The radio link to a device ended.
    #[doc(alias = "BTE_SetDisconnectCallback")]
    LinkLost { address: Address, reason: Status },
    /// A channel of a connection opened, or did not. A failure ends the
    /// connection, and [`Event::Disconnected`] follows.
    ChannelOpen {
        connection: ConnectionId,
        channel: Channel,
        result: Result<(), Error>,
    },
    /// Input report.
    #[doc(alias = "bte_received")]
    Report {
        connection: ConnectionId,
        data: Vec<u8>,
    },
    /// Answer to [`Stack::send_message`], in the order of the calls.
    MessageSent {
        connection: ConnectionId,
        result: Result<(), Error>,
    },
    /// All channels are closed and the connection no longer exists.
    #[doc(alias = "bte_disconnected")]
    Disconnected { connection: ConnectionId },
    /// Answer to [`Stack::ping`].
    Pong(Address),
}

/// Radio link to a device.
struct Link {
    address: Address,
    /// Number that the controller gave to the link, once it is up.
    handle: Option<u16>,
    /// Start of a packet whose other parts are missing.
    partial: Vec<u8>,
    /// Length of the packet in `partial`.
    expected: usize,
    /// Packets with their boundary flag that wait for room in the controller.
    queue: VecDeque<(u16, Vec<u8>)>,
    /// Packets that the controller holds.
    in_flight: u16,
    /// Whether the link has to end as soon as it is up.
    abandoned: bool,
}

struct Pending {
    operation: Operation,
    /// Encoded commands. The first one was sent.
    commands: VecDeque<Vec<u8>>,
}

/// Bluetooth stack.
#[doc(alias("bt_state", "hci_pcb"))]
pub struct Stack<T> {
    transport: T,
    options: Options,
    ready: bool,

    address: Address,
    version: Version,
    features: [u8; 8],
    packet_types: PacketTypes,
    acl_mtu: u16,
    acl_credits: u16,
    /// Whether the controller waits until the host has room, and for how many
    /// more packets there is room.
    flow_control: bool,
    host_credits: u16,

    links: Vec<Link>,
    channels: Vec<LogicalChannel>,
    listeners: Vec<Listener>,
    connections: Vec<Connection>,
    /// Devices and signals of the echoes that are missing.
    pings: Vec<(Address, u8)>,
    last_signal: u8,
    last_connection: u32,

    pending: Option<Pending>,
    pair_mode: PairMode,
    max_devices: u8,
    found: Vec<InquiryResult>,
    inquiry_results: Vec<InquiryResult>,
    link_keys: Vec<StoredLinkKey>,
    events: VecDeque<Event>,
}

impl<T: Transport> Stack<T> {
    /// Stack without any connections. Start with [`Stack::init_core`].
    #[doc(alias = "BTE_Init")]
    pub fn new(transport: T) -> Stack<T> {
        Stack::with_options(transport, Options::default())
    }

    pub fn with_options(transport: T, options: Options) -> Stack<T> {
        Stack {
            transport,
            options,
            ready: false,
            address: Address::ANY,
            version: Version::default(),
            features: [0; 8],
            packet_types: PacketTypes::empty(),
            acl_mtu: 0,
            acl_credits: 0,
            flow_control: false,
            host_credits: 0,
            links: Vec::new(),
            channels: Vec::new(),
            listeners: Vec::new(),
            connections: Vec::new(),
            pings: Vec::new(),
            last_signal: 0,
            last_connection: 0,
            pending: None,
            pair_mode: PairMode::Normal,
            max_devices: 0,
            found: Vec::new(),
            inquiry_results: Vec::new(),
            link_keys: Vec::new(),
            events: VecDeque::new(),
        }
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.transport
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Next thing that happened.
    pub fn poll_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Whether [`Stack::init_core`] completed.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Address of the console, once [`Operation::InitCore`] or
    /// [`Operation::ReadAddress`] completed.
    #[doc(alias = "hci_get_bd_addr")]
    pub fn address(&self) -> Address {
        self.address
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn features(&self) -> Features {
        let [a, b, c, ..] = self.features;
        Features::from_bits_retain(u32::from_le_bytes([a, b, c, 0]))
    }

    /// Devices of the last [`Event::InquiryComplete`], the latest first.
    #[doc(alias = "bte_inquiry_res")]
    pub fn inquiry_results(&self) -> &[InquiryResult] {
        &self.inquiry_results
    }

    /// Keys in the controller, once [`Operation::ReadStoredLinkKeys`]
    /// completed. The latest first.
    pub fn stored_link_keys(&self) -> &[StoredLinkKey] {
        &self.link_keys
    }

    /// Resets the controller and sets it up. Forgets every connection.
    #[doc(alias = "BTE_InitCore")]
    pub fn init_core(&mut self) -> Result<(), Error> {
        self.ready = false;
        self.forget_links();
        self.start(
            Operation::InitCore,
            &[
                Command::Reset,
                Command::ReadBufferSize,
                Command::WriteClassOfDevice([0x00, 0x1f, 0x00]),
                Command::WriteLocalName(b""),
                Command::WritePinType(0),
                Command::HostBufferSize,
                Command::ReadLocalVersion,
                Command::ReadAddress,
                Command::ReadLocalFeatures,
                Command::WriteInquiryMode(1),
                Command::WritePageScanType(1),
                Command::WriteInquiryScanType(1),
                Command::WriteClassOfDevice([0x04, 0x02, 0x40]),
                Command::WritePageTimeout(0x2000),
            ],
        )
    }

    fn forget_links(&mut self) {
        self.links.clear();
        self.channels.clear();
        self.listeners.clear();
        self.connections.clear();
        self.pings.clear();
    }

    /// Loads an update into the controller, which resets it. Forgets every
    /// connection.
    #[doc(alias = "BTE_ApplyPatch")]
    pub fn apply_patch(&mut self, patch: FirmwarePatch) -> Result<(), Error> {
        self.forget_links();
        self.start(
            Operation::ApplyPatch,
            &[
                Command::Raw {
                    opcode: Opcode::VENDOR_PATCH_START,
                    parameters: &[0],
                },
                Command::Raw {
                    opcode: Opcode::VENDOR_PATCH_CONTINUE,
                    parameters: patch.body,
                },
                Command::Raw {
                    opcode: Opcode::VENDOR_PATCH_END,
                    parameters: patch.end,
                },
                Command::Reset,
                Command::ReadBufferSize,
                Command::WriteClassOfDevice([0x04, 0x02, 0x40]),
                Command::WriteLocalName(b""),
                Command::WritePinType(0),
                Command::HostBufferSize,
                Command::ReadLocalVersion,
                Command::ReadAddress,
                Command::ReadLocalFeatures,
            ],
        )
    }

    /// Gives the console its name and lets known devices connect.
    #[doc(alias = "BTE_InitSub")]
    pub fn init_sub(&mut self) -> Result<(), Error> {
        self.start(
            Operation::InitSub,
            &[
                Command::WriteInquiryMode(1),
                Command::WritePageScanType(1),
                Command::WriteInquiryScanType(1),
                Command::WriteClassOfDevice([0x00, 0x04, 0x48]),
                Command::WritePageTimeout(0x8000),
                Command::WriteLocalName(b"Wii"),
                Command::WriteScanEnable(0x02),
            ],
        )
    }

    /// Asks for the keys in the controller.
    #[doc(alias = "BTE_ReadStoredLinkKey")]
    pub fn read_stored_link_keys(&mut self) -> Result<(), Error> {
        self.link_keys.clear();
        self.start(
            Operation::ReadStoredLinkKeys,
            &[Command::ReadStoredLinkKeys(self.address)],
        )
    }

    /// Asks for the address of the console.
    #[doc(alias = "BTE_ReadBdAddr")]
    pub fn read_address(&mut self) -> Result<(), Error> {
        self.start(Operation::ReadAddress, &[Command::ReadAddress])
    }

    #[doc(alias = "BTE_SetEvtFilter")]
    pub fn set_event_filter(&mut self, filter: EventFilter) -> Result<(), Error> {
        self.start(
            Operation::SetEventFilter,
            &[Command::SetEventFilter(filter)],
        )
    }

    /// Drops the operation in progress without a [`Event::Completed`].
    #[doc(alias = "BTE_Close")]
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// Resets the controller, which ends every connection without an event. Close
    /// the transport once the operation completed.
    #[doc(alias = "BTE_Shutdown")]
    pub fn shutdown(&mut self) -> Result<(), Error> {
        self.forget_links();
        self.start(Operation::Shutdown, &[Command::Reset])
    }

    /// Asks for the name of a device. [`Event::RemoteName`] has the answer.
    #[doc(alias = "BTE_ReadRemoteName")]
    pub fn read_remote_name(&mut self, address: Address) -> Result<(), Error> {
        let (page_scan_repetition, page_scan, clock_offset) = self.page_parameters(address);
        self.send(&Command::ReadRemoteName {
            address,
            page_scan_repetition,
            page_scan,
            clock_offset,
        })
    }

    /// Looks for devices whose pairing button was pressed, until at least one
    /// answers. Does nothing if there are results and `flush` is not set.
    #[doc(alias = "BTE_Inquiry")]
    pub fn start_inquiry(&mut self, max_devices: u8, flush: bool) -> Result<(), Error> {
        if !self.inquiry_results.is_empty() && !flush {
            return Ok(());
        }
        self.pair_mode = PairMode::Normal;
        self.max_devices = max_devices;
        self.inquire()
    }

    fn inquire(&mut self) -> Result<(), Error> {
        self.found.clear();
        self.send(&Command::Inquiry {
            access_code: LIMITED_INQUIRY,
            length: 3,
            max_responses: self.max_devices,
        })
    }

    /// Looks for guests again and again until [`Stack::stop_periodic_inquiry`].
    /// Does nothing if there are results and `flush` is not set.
    #[doc(alias = "BTE_PeriodicInquiry")]
    pub fn start_periodic_inquiry(&mut self, max_devices: u8, flush: bool) -> Result<(), Error> {
        if !self.inquiry_results.is_empty() && !flush {
            return Ok(());
        }
        self.pair_mode = PairMode::Temporary;
        self.found.clear();
        self.send(&Command::PeriodicInquiry {
            max_period: 5,
            min_period: 4,
            access_code: LIMITED_INQUIRY,
            length: 3,
            max_responses: max_devices,
        })
    }

    #[doc(alias = "BTE_ExitPeriodicInquiry")]
    pub fn stop_periodic_inquiry(&mut self) -> Result<(), Error> {
        self.pair_mode = PairMode::Normal;
        self.send(&Command::ExitPeriodicInquiry)
    }

    /// Kind of the pairing that an inquiry started.
    #[doc(alias = "BTE_GetPairMode")]
    pub fn pair_mode(&self) -> PairMode {
        self.pair_mode
    }

    /// Answers a [`Event::LinkKeyRequest`]. Without a key the device has to pair
    /// again.
    #[doc(alias("BTE_LinkKeyRequestReply", "BTE_LinkKeyRequestNegativeReply"))]
    pub fn reply_link_key(&mut self, address: Address, key: Option<LinkKey>) -> Result<(), Error> {
        self.send(&match key {
            Some(key) => Command::LinkKeyReply { address, key },
            None => Command::LinkKeyNegativeReply(address),
        })
    }

    /// Stores a key in the controller, which keeps it without power.
    #[doc(alias = "BTE_WriteStoredLinkKey")]
    pub fn write_stored_link_key(&mut self, key: StoredLinkKey) -> Result<(), Error> {
        self.send(&Command::WriteStoredLinkKey {
            address: key.address,
            key: key.key,
        })
    }

    #[doc(alias = "BTE_ClearStoredLinkKeys")]
    pub fn clear_stored_link_keys(&mut self) -> Result<(), Error> {
        self.send(&Command::DeleteStoredLinkKeys(None))
    }

    #[doc(alias = "BTE_DeleteStoredLinkKey")]
    pub fn delete_stored_link_key(&mut self, address: Address) -> Result<(), Error> {
        self.send(&Command::DeleteStoredLinkKeys(Some(address)))
    }

    /// Accepts an [`Event::ConnectionRequest`].
    pub fn accept(&mut self, address: Address) -> Result<(), Error> {
        if !self.is_connected(address) {
            self.add_link(address, None)?;
        }
        self.send(&Command::AcceptConnection { address, role: 0 })
    }

    /// Turns down an [`Event::ConnectionRequest`].
    pub fn reject(&mut self, address: Address) -> Result<(), Error> {
        self.send(&Command::RejectConnection {
            address,
            reason: Status::HOST_REJECTED_DUE_TO_SECURITY_REASONS,
        })
    }

    /// Whether there is a link to the device, or one is being made.
    #[doc(alias = "lp_is_connected")]
    pub fn is_connected(&self, address: Address) -> bool {
        self.links.iter().any(|link| link.address == address)
    }

    /// Sends any command.
    pub fn send(&mut self, command: &Command) -> Result<(), Error> {
        self.transport.send_command(&command.encode()?)
    }

    fn start(&mut self, operation: Operation, commands: &[Command]) -> Result<(), Error> {
        let commands: VecDeque<_> = commands
            .iter()
            .map(Command::encode)
            .collect::<Result<_, _>>()?;
        self.transport.send_command(&commands[0])?;
        self.pending = Some(Pending {
            operation,
            commands,
        });
        Ok(())
    }

    /// Goes on with the pending operation if it waits for this command.
    fn command_finished(&mut self, opcode: Opcode, status: Status) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        if pending.commands[0][..2] != opcode.0.to_le_bytes() {
            self.pending = Some(pending);
            return;
        }
        let single = matches!(
            pending.operation,
            Operation::ReadStoredLinkKeys | Operation::ReadAddress | Operation::SetEventFilter
        );
        pending.commands.pop_front();
        let result = match (status, pending.commands.front()) {
            (Status::SUCCESS, Some(next)) => match self.transport.send_command(next) {
                Ok(()) => {
                    self.pending = Some(pending);
                    return;
                }
                failed => failed,
            },
            (Status::SUCCESS, None) => Ok(()),
            _ if single => Err(Error::BadValue),
            _ => Err(Error::NotConnected),
        };
        match pending.operation {
            Operation::InitCore if result.is_ok() => self.ready = true,
            Operation::Shutdown => self.ready = false,
            _ => {}
        }
        self.events.push_back(Event::Completed {
            operation: pending.operation,
            result,
        });
    }

    /// Takes a packet from the event endpoint.
    #[doc(alias = "hci_event_handler")]
    pub fn handle_event(&mut self, packet: &[u8]) -> Result<(), Error> {
        match Packet::parse(packet)? {
            Packet::InquiryComplete(status) => return self.inquiry_complete(status),
            Packet::InquiryResults(results) => {
                for result in results {
                    if self.found.len() < MAX_INQUIRY_RESULTS {
                        self.found.insert(0, result);
                    }
                }
            }
            Packet::ConnectionComplete {
                status,
                handle,
                address,
                ..
            } => return self.connection_complete(status, handle, address),
            Packet::ConnectionRequest {
                address,
                class,
                link_type,
            } => self.events.push_back(Event::ConnectionRequest {
                address,
                class,
                link_type,
            }),
            Packet::DisconnectionComplete {
                status: Status::SUCCESS,
                handle,
                reason,
            } => {
                if let Some(link) = self.link_by_handle(handle) {
                    let address = link.address;
                    self.close_link(address);
                    self.end_connections(address);
                    self.events.push_back(Event::LinkLost { address, reason });
                }
            }
            Packet::AuthenticationComplete {
                status: Status::SUCCESS,
                handle,
            } => {
                if self.link_by_handle(handle).is_some() {
                    // Lets the device change roles and use the sniff mode.
                    return self.send(&Command::WriteLinkPolicy {
                        handle,
                        policy: 0x0005,
                    });
                }
            }
            Packet::RemoteName {
                status,
                address,
                name,
            } => self.events.push_back(Event::RemoteName {
                address,
                name: match status {
                    Status::SUCCESS => Ok(name.to_vec()),
                    status => Err(status),
                },
            }),
            Packet::CommandComplete {
                opcode,
                status,
                values,
            } => {
                let stored = match status {
                    Status::SUCCESS => self.store_values(opcode, values),
                    _ => Ok(()),
                };
                let status = match stored {
                    Ok(()) => status,
                    Err(_) => Status::UNSPECIFIED_ERROR,
                };
                self.command_finished(opcode, status);
                return stored;
            }
            Packet::CommandStatus { status, opcode } if status != Status::SUCCESS => {
                self.command_finished(opcode, status);
            }
            Packet::CompletedPackets(completed) => {
                for (handle, count) in completed {
                    if let Some(link) = self.links.iter_mut().find(|l| l.handle == Some(handle)) {
                        let count = count.min(link.in_flight);
                        link.in_flight -= count;
                        self.acl_credits = self.acl_credits.saturating_add(count);
                    }
                }
                return self.send_queued();
            }
            Packet::LinkKeys(keys) => {
                for key in keys {
                    if self.link_keys.len() < MAX_LINK_KEYS {
                        self.link_keys.insert(0, key);
                    }
                }
            }
            Packet::PinCodeRequest(address) => {
                let code = match self.pair_mode {
                    PairMode::Normal => self.address,
                    PairMode::Temporary => address,
                };
                return self.send(&Command::PinCodeReply {
                    address,
                    code: &code.0,
                });
            }
            Packet::LinkKeyRequest(address) => {
                self.events.push_back(Event::LinkKeyRequest(address));
            }
            Packet::LinkKeyNotification(key) => {
                self.events.push_back(Event::LinkKeyNotification(key));
            }
            Packet::Vendor(vendor_event::BEGIN_PAIRING) => {
                self.events.push_back(Event::SyncButton { held: false });
            }
            Packet::Vendor(vendor_event::CLEAR_PAIRED_DEVICES) => {
                self.events.push_back(Event::SyncButton { held: true });
            }
            _ => {}
        }
        Ok(())
    }

    /// Runs the timers. Call it once per second.
    #[doc(alias = "l2cap_tmr")]
    pub fn tick(&mut self) -> Result<(), Error> {
        self.tick_channels()
    }

    fn store_values(&mut self, opcode: Opcode, values: &[u8]) -> Result<(), Error> {
        let mut r = Reader(values);
        match opcode {
            Opcode::READ_LOCAL_VERSION_INFORMATION => {
                self.version = Version {
                    hci_version: r.u8()?,
                    hci_revision: r.u16()?,
                    lmp_version: r.u8()?,
                    manufacturer: r.u16()?,
                    lmp_subversion: r.u16()?,
                };
            }
            Opcode::READ_LOCAL_FEATURES => {
                self.features = r.array()?;
                for (feature, types) in [
                    (Features::THREE_SLOT, PacketTypes::DM3 | PacketTypes::DH3),
                    (Features::FIVE_SLOT, PacketTypes::DM5 | PacketTypes::DH5),
                    (Features::HV2, PacketTypes::HV2),
                    (Features::HV3, PacketTypes::HV3),
                ] {
                    if self.features().contains(feature) {
                        self.packet_types |= types;
                    }
                }
            }
            Opcode::READ_BUFFER_SIZE => {
                self.acl_mtu = r.u16()?;
                let _sco_mtu = r.u8()?;
                self.acl_credits = r.u16()?;
            }
            Opcode::READ_DEVICE_ADDRESS => self.address = r.address()?,
            Opcode::SET_CONTROLLER_TO_HOST_FLOW_CONTROL => {
                self.flow_control = true;
                self.host_credits = HOST_ACL_PACKETS;
            }
            _ => {}
        }
        Ok(())
    }

    fn inquiry_complete(&mut self, status: Status) -> Result<(), Error> {
        let found = core::mem::take(&mut self.found);
        if status != Status::SUCCESS {
            return Ok(());
        }
        if !found.is_empty() {
            self.inquiry_results = found;
            self.events.push_back(Event::InquiryComplete);
        } else if self.pair_mode == PairMode::Normal {
            return self.inquire();
        }
        Ok(())
    }

    fn connection_complete(
        &mut self,
        status: Status,
        handle: u16,
        address: Address,
    ) -> Result<(), Error> {
        if status != Status::SUCCESS {
            if self.is_connected(address) {
                self.close_link(address);
                self.end_connections(address);
            }
            return Ok(());
        }
        match self.links.iter_mut().find(|l| l.address == address) {
            Some(link) if link.abandoned => {
                link.handle = Some(handle);
                return self.send(&Command::Disconnect {
                    handle,
                    reason: Status::OTHER_END_TERMINATED_CONNECTION_USER_ENDED,
                });
            }
            Some(link) => link.handle = Some(handle),
            None => {
                if let Err(full) = self.add_link(address, Some(handle)) {
                    self.send(&Command::Disconnect {
                        handle,
                        reason: Status::OTHER_END_TERMINATED_CONNECTION_LOW_RESOURCES,
                    })?;
                    return Err(full);
                }
            }
        }
        self.send(&Command::RequestAuthentication { handle })?;
        self.request_channels(address)
    }

    fn add_link(&mut self, address: Address, handle: Option<u16>) -> Result<(), Error> {
        if self.links.len() == MAX_LINKS {
            return Err(Error::OutOfMemory);
        }
        self.links.push(Link {
            address,
            handle,
            partial: Vec::new(),
            expected: 0,
            queue: VecDeque::new(),
            in_flight: 0,
            abandoned: false,
        });
        Ok(())
    }

    /// Forgets a link. The controller has dropped the packets that it held.
    fn close_link(&mut self, address: Address) {
        if let Some(index) = self.links.iter().position(|l| l.address == address) {
            let in_flight = self.links.remove(index).in_flight;
            self.acl_credits = self.acl_credits.saturating_add(in_flight);
        }
    }

    fn link_by_handle(&mut self, handle: u16) -> Option<&mut Link> {
        self.links.iter_mut().find(|l| l.handle == Some(handle))
    }

    fn link_handle(&self, address: Address) -> Option<u16> {
        self.links.iter().find(|l| l.address == address)?.handle
    }

    /// Ends a link that is still being made as soon as it is up.
    fn abandon_link(&mut self, address: Address) {
        for link in self.links.iter_mut().filter(|l| l.address == address) {
            link.abandoned = true;
        }
    }

    /// Page scan repetition mode, page scan mode and clock offset of a device
    /// that a recent inquiry found, or common values.
    fn page_parameters(&self, address: Address) -> (u8, u8, u16) {
        self.found
            .iter()
            .chain(&self.inquiry_results)
            .find(|result| result.address == address)
            .map_or((1, 0, 0), |result| {
                (
                    result.page_scan_repetition,
                    result.page_scan,
                    result.clock_offset,
                )
            })
    }

    /// Sends a packet in parts that fit the controller.
    #[doc(alias("l2cap_write", "lp_acl_write"))]
    fn send_packet(&mut self, address: Address, packet: &[u8]) -> Result<(), Error> {
        let mtu = usize::from(self.acl_mtu);
        let link = self
            .links
            .iter_mut()
            .find(|link| link.address == address && link.handle.is_some())
            .filter(|_| mtu > 0)
            .ok_or(Error::NotConnected)?;
        let parts = packet.len().div_ceil(mtu);
        if link.queue.len() + parts > HOST_ACL_PACKETS.into() {
            return Err(Error::OutOfMemory);
        }
        let flags = core::iter::once(PACKET_START).chain(core::iter::repeat(PACKET_CONTINUES));
        let parts = packet.chunks(mtu).map(<[u8]>::to_vec);
        link.queue.extend(flags.zip(parts));
        self.send_queued()
    }

    /// Sends as many waiting packets as the controller has room for.
    fn send_queued(&mut self) -> Result<(), Error> {
        for link in &mut self.links {
            let Some(handle) = link.handle else { continue };
            while self.acl_credits > 0
                && let Some((boundary, part)) = link.queue.pop_front()
            {
                let mut packet = Vec::with_capacity(4 + part.len());
                packet.extend((handle | boundary << 12).to_le_bytes());
                packet.extend((part.len() as u16).to_le_bytes());
                packet.extend(part);
                self.transport.send_data(&packet)?;
                self.acl_credits -= 1;
                link.in_flight += 1;
            }
        }
        Ok(())
    }

    /// Takes a packet from the data endpoint.
    #[doc(alias("hci_acldata_handler", "l2cap_input"))]
    pub fn handle_acl(&mut self, packet: &[u8]) -> Result<(), Error> {
        let mut r = Reader(packet);
        let header = r.u16()?;
        let len = r.u16()?;
        let data = r.take(len.into())?;
        let handle = header & 0xfff;

        if self.flow_control {
            self.host_credits -= 1;
            if self.host_credits == 0 {
                self.host_credits = HOST_ACL_PACKETS;
                self.send(&Command::HostCompletedPackets {
                    handle,
                    count: HOST_ACL_PACKETS,
                })?;
            }
        }

        let Some(link) = self.link_by_handle(handle) else {
            return Ok(());
        };
        if data.is_empty() {
            return Ok(());
        }
        let address = link.address;
        let mut partial = core::mem::take(&mut link.partial);
        match header >> 12 & 0b11 {
            PACKET_START => {
                let len = Reader(data).u16()?;
                if data.len() < l2cap::HEADER_LEN {
                    return Err(Error::PacketSize);
                }
                let expected = l2cap::HEADER_LEN + usize::from(len);
                if let Some(whole) = data.get(..expected) {
                    return self.handle_packet(address, whole);
                }
                partial.clear();
                partial.extend(data);
                link.partial = partial;
                link.expected = expected;
                Ok(())
            }
            PACKET_CONTINUES if !partial.is_empty() => {
                if partial.len() + data.len() > link.expected {
                    return Err(Error::PacketSize);
                }
                partial.extend(data);
                if partial.len() < link.expected {
                    link.partial = partial;
                    return Ok(());
                }
                self.handle_packet(address, &partial)
            }
            _ => Err(Error::BadValue),
        }
    }
}
