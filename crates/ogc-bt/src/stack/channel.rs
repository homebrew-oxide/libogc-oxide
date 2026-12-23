// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

use alloc::vec::Vec;

use super::{Channel, ConnectionId, Event, Stack};
use crate::hci::Command;
use crate::l2cap::{
    self, ConfigurationOption, Signal, code, configuration, connection, option, reject, service,
};
use crate::reader::Reader;
use crate::{Address, Error, Transport};

const MAX_CHANNELS: usize = 14;
const MAX_LISTENERS: usize = 20;
const MAX_PINGS: usize = 6;

/// Another packet with more options follows.
const CONTINUES: u16 = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// Waits for the link.
    New,
    Connecting,
    Configuring,
    Open,
    Disconnecting,
}

/// Request without an answer so far.
struct Request {
    code: u8,
    id: u8,
    packet: Vec<u8>,
    /// Seconds until the request is sent again, and the value to start from.
    timer: u16,
    timeout: u16,
    retries: u8,
}

pub(super) struct LogicalChannel {
    pub connection: ConnectionId,
    pub kind: Channel,
    pub address: Address,
    pub state: State,
    /// Numbers of the channel on this side and on the other one.
    local: u16,
    remote: u16,
    /// Whether this side asked for the channel.
    initiator: bool,
    in_mtu: u16,
    out_mtu: u16,
    /// Seconds until the configuration has to be complete.
    timer: u8,
    requests: Vec<Request>,

    configuration_sent: bool,
    configuration_accepted: bool,
    peer_configured: bool,
    /// Options for the answer to a configuration that comes in several parts.
    answer: Vec<u8>,
    /// Whether `answer` has the options that the stack does not know.
    unknown: bool,
}

pub(super) struct Listener {
    pub connection: ConnectionId,
    kind: Channel,
    address: Address,
}

impl<T: Transport> Stack<T> {
    /// Asks a device for an answer, see [`Event::Pong`].
    #[doc(alias = "l2ca_ping")]
    pub fn ping(&mut self, address: Address) -> Result<(), Error> {
        if self.pings.len() == MAX_PINGS {
            return Err(Error::OutOfMemory);
        }
        let id = self.next_signal_id();
        self.send_packet(address, &l2cap::signal(code::ECHO_REQUEST, id, &[], &[]))?;
        self.pings.push((address, id));
        Ok(())
    }

    pub(super) fn listen_for(
        &mut self,
        connection: ConnectionId,
        address: Address,
        kind: Channel,
    ) -> Result<(), Error> {
        if self.listeners.len() == MAX_LISTENERS {
            return Err(Error::OutOfMemory);
        }
        self.listeners.push(Listener {
            connection,
            kind,
            address,
        });
        Ok(())
    }

    /// Opens a channel, after a link to the device if there is none.
    #[doc(alias = "l2ca_connect_req")]
    pub(super) fn open_channel(
        &mut self,
        connection: ConnectionId,
        address: Address,
        kind: Channel,
    ) -> Result<(), Error> {
        let index = self.add_channel(connection, address, kind, true)?;
        let sent = if self.is_connected(address) {
            self.request_channel(index)
        } else {
            self.page(address)
        };
        if sent.is_err() {
            self.channels.pop();
        }
        sent
    }

    fn page(&mut self, address: Address) -> Result<(), Error> {
        let (page_scan_repetition, page_scan, clock_offset) = self.page_parameters(address);
        self.add_link(address, None)?;
        let sent = self.send(&Command::CreateConnection {
            address,
            packet_types: self.packet_types,
            page_scan_repetition,
            page_scan,
            clock_offset,
            allow_role_switch: true,
        });
        if sent.is_err() {
            self.close_link(address);
        }
        sent
    }

    fn add_channel(
        &mut self,
        connection: ConnectionId,
        address: Address,
        kind: Channel,
        initiator: bool,
    ) -> Result<usize, Error> {
        if self.channels.len() == MAX_CHANNELS {
            return Err(Error::OutOfMemory);
        }
        let local = (l2cap::MIN_CID..l2cap::MAX_CID)
            .find(|&cid| self.channels.iter().all(|c| c.local != cid))
            .ok_or(Error::OutOfMemory)?;
        self.channels.push(LogicalChannel {
            connection,
            kind,
            address,
            state: State::New,
            local,
            remote: l2cap::NULL_CID,
            initiator,
            in_mtu: l2cap::MTU,
            out_mtu: l2cap::DEFAULT_MTU,
            timer: l2cap::CONFIGURATION_TIMEOUT,
            requests: Vec::new(),
            configuration_sent: false,
            configuration_accepted: false,
            peer_configured: false,
            answer: Vec::new(),
            unknown: false,
        });
        Ok(self.channels.len() - 1)
    }

    /// Asks for the channels that waited for the link.
    pub(super) fn request_channels(&mut self, address: Address) -> Result<(), Error> {
        while let Some(index) = self
            .channels
            .iter()
            .position(|c| c.address == address && c.state == State::New)
        {
            if self.request_channel(index).is_err() {
                self.channel_failed(index)?;
            }
        }
        Ok(())
    }

    fn request_channel(&mut self, index: usize) -> Result<(), Error> {
        let channel = &mut self.channels[index];
        let words = [channel.kind.psm(), channel.local];
        self.request(index, code::CONNECTION_REQUEST, &words, &[])?;
        self.channels[index].state = State::Connecting;
        Ok(())
    }

    #[doc(alias = "l2ca_disconnect_req")]
    pub(super) fn request_disconnection(&mut self, index: usize) -> Result<(), Error> {
        let channel = &self.channels[index];
        let words = [channel.remote, channel.local];
        self.request(index, code::DISCONNECTION_REQUEST, &words, &[])?;
        self.channels[index].state = State::Disconnecting;
        Ok(())
    }

    #[doc(alias = "l2ca_config_req")]
    fn request_configuration(&mut self, index: usize) -> Result<(), Error> {
        let channel = &mut self.channels[index];
        channel.configuration_sent = true;
        let words = [channel.remote, 0];
        let mut options = Vec::new();
        let flush_timeout = self.options.flush_timeout;
        for (kind, value, default) in [
            (option::MTU, channel.in_mtu, l2cap::DEFAULT_MTU),
            (
                option::FLUSH_TIMEOUT,
                flush_timeout,
                l2cap::DEFAULT_FLUSH_TIMEOUT,
            ),
        ] {
            if value != default {
                options.extend([kind, 2]);
                options.extend(value.to_le_bytes());
            }
        }
        self.request(index, code::CONFIGURATION_REQUEST, &words, &options)
    }

    fn next_signal_id(&mut self) -> u8 {
        self.last_signal = self.last_signal.checked_add(1).unwrap_or(1);
        self.last_signal
    }

    #[doc(alias = "l2cap_signal")]
    fn request(
        &mut self,
        index: usize,
        code: u8,
        words: &[u16],
        options: &[u8],
    ) -> Result<(), Error> {
        let id = self.next_signal_id();
        let packet = l2cap::signal(code, id, words, options);
        self.send_packet(self.channels[index].address, &packet)?;
        self.channels[index].requests.push(Request {
            code,
            id,
            packet,
            timer: l2cap::RESPONSE_TIMEOUT,
            timeout: l2cap::RESPONSE_TIMEOUT,
            retries: self.options.max_retransmissions,
        });
        Ok(())
    }

    fn respond(
        &mut self,
        address: Address,
        code: u8,
        id: u8,
        words: &[u16],
        options: &[u8],
    ) -> Result<(), Error> {
        self.send_packet(address, &l2cap::signal(code, id, words, options))
    }

    /// Sends data over an open channel. Data that is too long is cut and causes
    /// [`Error::Buffer`].
    #[doc(alias = "l2ca_datawrite")]
    pub(super) fn write(&mut self, index: usize, data: &[u8]) -> Result<(), Error> {
        let channel = &self.channels[index];
        if channel.state != State::Open {
            return Err(Error::NotConnected);
        }
        let len = data.len().min(channel.out_mtu.into());
        let packet = l2cap::packet(channel.remote, &data[..len]);
        self.send_packet(channel.address, &packet)?;
        if len < data.len() {
            return Err(Error::Buffer);
        }
        Ok(())
    }

    /// Handles a complete packet with its header.
    pub(super) fn handle_packet(&mut self, address: Address, packet: &[u8]) -> Result<(), Error> {
        let mut r = Reader(packet);
        r.u16()?;
        let cid = r.u16()?;
        let payload = r.0;
        match cid {
            l2cap::NULL_CID | l2cap::CONNECTIONLESS_CID => Ok(()),
            l2cap::SIGNAL_CID => self.handle_signals(address, payload),
            _ => {
                let Some(channel) = self
                    .channels
                    .iter()
                    .find(|c| c.local == cid && c.address == address)
                else {
                    let id = self.next_signal_id();
                    return self.reject_cid(address, id, cid);
                };
                match channel.state {
                    State::Open => self.handle_message(channel.connection, payload),
                    _ => Ok(()),
                }
            }
        }
    }

    fn reject_cid(&mut self, address: Address, id: u8, cid: u16) -> Result<(), Error> {
        let words = [reject::INVALID_CID, cid, l2cap::NULL_CID];
        self.respond(address, code::COMMAND_REJECT, id, &words, &[])
    }

    #[doc(alias = "l2cap_process_sig")]
    fn handle_signals(&mut self, address: Address, mut packet: &[u8]) -> Result<(), Error> {
        let too_long = packet.len() > l2cap::MTU.into();
        while !packet.is_empty() {
            let signal = Signal::take(&mut packet)?;
            if too_long {
                let words = [reject::MTU_EXCEEDED, l2cap::MTU];
                return self.respond(address, code::COMMAND_REJECT, signal.id, &words, &[]);
            }
            self.handle_signal(address, signal)?;
        }
        Ok(())
    }

    fn handle_signal(&mut self, address: Address, signal: Signal) -> Result<(), Error> {
        let id = signal.id;
        let mut r = Reader(signal.data);
        match signal.code {
            code::CONNECTION_REQUEST => self.connection_request(address, id, r.u16()?, r.u16()?),
            code::CONFIGURATION_REQUEST => {
                let (cid, flags) = (r.u16()?, r.u16()?);
                match self.channel_by_cid(address, cid) {
                    Some(index) => self.configuration_request(index, id, flags, r.0),
                    None => self.reject_cid(address, id, cid),
                }
            }
            code::DISCONNECTION_REQUEST => {
                let (cid, remote) = (r.u16()?, r.u16()?);
                let Some(index) = self.channel_by_cid(address, cid) else {
                    return self.reject_cid(address, id, cid);
                };
                let answer = [cid, remote];
                let sent = self.respond(address, code::DISCONNECTION_RESPONSE, id, &answer, &[]);
                let channel = self.channels.remove(index);
                self.channel_closed(&channel, true)?;
                sent
            }
            code::ECHO_REQUEST => self.respond(address, code::ECHO_RESPONSE, id, &[], &[]),
            code::ECHO_RESPONSE => {
                if self.take_ping(address, id) {
                    self.events.push_back(Event::Pong(address));
                }
                Ok(())
            }
            code::COMMAND_REJECT => {
                self.take_ping(address, id);
                match self.answered(address, |request| request.id == id) {
                    Some((index, _)) => self.channel_failed(index),
                    None => Ok(()),
                }
            }
            code::CONNECTION_RESPONSE
            | code::CONFIGURATION_RESPONSE
            | code::DISCONNECTION_RESPONSE => {
                let request = signal.code - 1;
                // Decoded first, so that a broken answer leaves the request alone.
                let words = match request {
                    code::DISCONNECTION_REQUEST => [r.u16()?, r.u16()?, 0],
                    _ => [r.u16()?, r.u16()?, r.u16()?],
                };
                let Some((index, answered)) =
                    self.answered(address, |r| r.id == id && r.code == request)
                else {
                    return Ok(());
                };
                match request {
                    code::CONNECTION_REQUEST => {
                        self.connection_response(index, answered, words[0], words[2])
                    }
                    code::CONFIGURATION_REQUEST => {
                        self.configuration_response(index, words[1], words[2], r.0)
                    }
                    _ => {
                        let channel = self.channels.remove(index);
                        self.channel_closed(&channel, false)
                    }
                }
            }
            _ => {
                let words = [reject::NOT_UNDERSTOOD];
                self.respond(address, code::COMMAND_REJECT, id, &words, &[])
            }
        }
    }

    fn take_ping(&mut self, address: Address, id: u8) -> bool {
        let index = self.pings.iter().position(|&ping| ping == (address, id));
        index.map(|index| self.pings.remove(index)).is_some()
    }

    /// Channel that peers and this side can use, by its local number.
    fn channel_by_cid(&self, address: Address, cid: u16) -> Option<usize> {
        self.channels
            .iter()
            .position(|c| c.local == cid && c.address == address && c.remote != l2cap::NULL_CID)
    }

    /// Takes a request that the device answered, with the index of its channel.
    fn answered(
        &mut self,
        address: Address,
        matches: impl Fn(&Request) -> bool,
    ) -> Option<(usize, Request)> {
        let mut channels = self.channels.iter_mut().enumerate();
        channels.find_map(|(index, channel)| {
            if channel.address != address {
                return None;
            }
            let request = channel.requests.iter().position(&matches)?;
            Some((index, channel.requests.remove(request)))
        })
    }

    fn connection_request(
        &mut self,
        address: Address,
        id: u8,
        psm: u16,
        remote: u16,
    ) -> Result<(), Error> {
        let refuse = |result| [l2cap::NULL_CID, remote, result, 0];
        let listener = self
            .listeners
            .iter()
            .position(|l| l.address == address && l.kind.psm() == psm);
        let Some(listener) = listener.filter(|_| remote != l2cap::NULL_CID) else {
            let words = refuse(connection::NO_SUCH_SERVICE);
            return self.respond(address, code::CONNECTION_RESPONSE, id, &words, &[]);
        };
        let Listener {
            connection, kind, ..
        } = self.listeners[listener];
        let Ok(index) = self.add_channel(connection, address, kind, false) else {
            let words = refuse(connection::NO_RESOURCES);
            return self.respond(address, code::CONNECTION_RESPONSE, id, &words, &[]);
        };
        self.listeners.remove(listener);
        let channel = &mut self.channels[index];
        channel.state = State::Configuring;
        channel.remote = remote;
        let words = [channel.local, remote, connection::SUCCESS, 0];
        self.respond(address, code::CONNECTION_RESPONSE, id, &words, &[])
    }

    fn connection_response(
        &mut self,
        index: usize,
        mut request: Request,
        remote: u16,
        result: u16,
    ) -> Result<(), Error> {
        let channel = &mut self.channels[index];
        match result {
            connection::SUCCESS if remote != l2cap::NULL_CID => {
                channel.remote = remote;
                channel.state = State::Configuring;
                self.request_configuration(index)
            }
            connection::PENDING => {
                request.timer = l2cap::EXTENDED_RESPONSE_TIMEOUT;
                request.timeout = l2cap::RESPONSE_TIMEOUT / 2;
                channel.requests.push(request);
                Ok(())
            }
            _ => self.channel_failed(index),
        }
    }

    fn configuration_request(
        &mut self,
        index: usize,
        id: u8,
        flags: u16,
        mut options: &[u8],
    ) -> Result<(), Error> {
        let channel = &mut self.channels[index];
        let address = channel.address;
        while !options.is_empty() {
            let option = ConfigurationOption::take(&mut options)?;
            let echo = match option.kind {
                kind if kind & option::HINT != 0 => false,
                option::MTU => {
                    channel.out_mtu = option.word()?;
                    false
                }
                option::FLUSH_TIMEOUT => false,
                option::QUALITY_OF_SERVICE => {
                    !channel.unknown && option.value.get(1) == Some(&service::GUARANTEED)
                }
                _ => {
                    if !channel.unknown {
                        channel.unknown = true;
                        channel.answer.clear();
                    }
                    true
                }
            };
            if echo {
                if channel.answer.len() + option.bytes.len() > l2cap::MTU.into() {
                    channel.answer.clear();
                    return Err(Error::OutOfMemory);
                }
                channel.answer.extend(option.bytes);
            }
        }

        let remote = channel.remote;
        if flags & CONTINUES != 0 {
            let words = [remote, 0, configuration::SUCCESS];
            return self.respond(address, code::CONFIGURATION_RESPONSE, id, &words, &[]);
        }
        let answer = core::mem::take(&mut channel.answer);
        let unknown = core::mem::take(&mut channel.unknown);
        if !channel.initiator && !channel.configuration_sent {
            self.request_configuration(index)?;
        }
        let result = match unknown {
            true => configuration::UNKNOWN_OPTION,
            false => configuration::SUCCESS,
        };
        let words = [remote, 0, result];
        self.respond(address, code::CONFIGURATION_RESPONSE, id, &words, &answer)?;
        if !unknown {
            self.channels[index].peer_configured = true;
            self.open_if_configured(index);
        }
        Ok(())
    }

    fn configuration_response(
        &mut self,
        index: usize,
        flags: u16,
        result: u16,
        mut options: &[u8],
    ) -> Result<(), Error> {
        let continues = flags & CONTINUES != 0;
        let channel = &mut self.channels[index];
        if channel.state == State::Disconnecting {
            return Ok(());
        }
        match result {
            configuration::SUCCESS => {
                channel.configuration_accepted = true;
                channel.timer = l2cap::CONFIGURATION_TIMEOUT;
                let address = channel.address;
                self.open_if_configured(index);
                let timeout = self.options.flush_timeout;
                if timeout != l2cap::DEFAULT_FLUSH_TIMEOUT
                    && let Some(handle) = self.link_handle(address)
                {
                    self.send(&Command::WriteFlushTimeout { handle, timeout })?;
                }
            }
            configuration::UNACCEPTABLE => {
                while !options.is_empty() {
                    let Ok(option) = ConfigurationOption::take(&mut options) else {
                        return self.channel_failed(index);
                    };
                    let accepted = match option.kind {
                        option::MTU => match option.word() {
                            Ok(mtu) if mtu < l2cap::MTU => {
                                self.channels[index].in_mtu = mtu;
                                true
                            }
                            _ => false,
                        },
                        option::QUALITY_OF_SERVICE => {
                            option.value.get(1) == Some(&service::BEST_EFFORT)
                        }
                        _ => true,
                    };
                    if !accepted {
                        return self.channel_failed(index);
                    }
                }
                if !continues {
                    return self.request_configuration(index);
                }
            }
            _ if !continues => return self.channel_failed(index),
            _ => {}
        }
        if continues {
            // An empty request asks for the rest of the answer.
            let words = [self.channels[index].remote, 0];
            return self.request(index, code::CONFIGURATION_REQUEST, &words, &[]);
        }
        Ok(())
    }

    fn open_if_configured(&mut self, index: usize) {
        let channel = &mut self.channels[index];
        if channel.state == State::Configuring
            && channel.configuration_accepted
            && channel.peer_configured
        {
            channel.state = State::Open;
            self.events.push_back(Event::ChannelOpen {
                connection: channel.connection,
                channel: channel.kind,
                result: Ok(()),
            });
        }
    }

    pub(super) fn tick_channels(&mut self) -> Result<(), Error> {
        let mut result = Ok(());
        let mut index = 0;
        while index < self.channels.len() {
            let len = self.channels.len();
            result = result.and(self.tick_channel(index));
            // A timeout can remove this channel and others of the connection.
            // The rest gets its turn in the next second.
            if self.channels.len() < len {
                break;
            }
            index += 1;
        }
        result
    }

    fn tick_channel(&mut self, index: usize) -> Result<(), Error> {
        let unreliable = self.options.flush_timeout < l2cap::DEFAULT_FLUSH_TIMEOUT;
        let channel = &mut self.channels[index];
        if channel.state == State::Configuring {
            channel.timer = channel.timer.saturating_sub(1);
            if channel.timer == 0 {
                return self.channel_failed(index);
            }
        }
        if !unreliable {
            return Ok(());
        }
        let mut again = Vec::new();
        for request in &mut channel.requests {
            request.timer -= 1;
            if request.timer > 0 {
                continue;
            }
            if request.retries == 0 {
                let channel = self.channels.remove(index);
                if !matches!(channel.state, State::Open | State::Disconnecting) {
                    self.events.push_back(open_failed(&channel));
                }
                return self.channel_closed(&channel, false);
            }
            request.retries -= 1;
            request.timeout = request.timeout.saturating_mul(2);
            request.timer = request.timeout;
            again.push(request.packet.clone());
        }
        let address = channel.address;
        for packet in again {
            self.send_packet(address, &packet)?;
        }
        Ok(())
    }

    /// Gives up on a channel and with it on the connection.
    pub(super) fn channel_failed(&mut self, index: usize) -> Result<(), Error> {
        let channel = &self.channels[index];
        let connection = channel.connection;
        match channel.state {
            // The device does not know the channel any more.
            State::Disconnecting => {
                let channel = self.channels.remove(index);
                return self.channel_closed(&channel, false);
            }
            State::Open => {}
            _ => self.events.push_back(open_failed(channel)),
        }
        self.disconnect(connection)
    }
}

pub(super) fn open_failed(channel: &LogicalChannel) -> Event {
    Event::ChannelOpen {
        connection: channel.connection,
        channel: channel.kind,
        result: Err(Error::NotConnected),
    }
}
