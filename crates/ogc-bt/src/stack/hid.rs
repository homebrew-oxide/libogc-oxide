// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use super::channel::{LogicalChannel, State, open_failed};
use super::{Event, Stack};
use crate::hci::{Command, Status};
use crate::hidp::{self, handshake, report, transaction};
use crate::{Address, Error, Transport};

const MAX_CONNECTIONS: usize = 14;
const MAX_MESSAGES: usize = 256;

/// Name of a connection to a device. Stays invalid once the connection ended.
#[doc(alias("bte_pcb", "bte_new"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionId(u32);

/// The two channels of a human interface device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Control,
    /// Carries the reports.
    Interrupt,
}

impl Channel {
    pub fn psm(self) -> u16 {
        match self {
            Channel::Control => hidp::CONTROL_PSM,
            Channel::Interrupt => hidp::INTERRUPT_PSM,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Closing {
    No,
    /// The device closes the channels.
    Peer,
    /// The stack closes the channels and then the link.
    Host,
}

pub(super) struct Connection {
    id: ConnectionId,
    address: Address,
    closing: Closing,
    /// Messages without an answer. The first one was sent.
    messages: VecDeque<Vec<u8>>,
}

impl<T: Transport> Stack<T> {
    /// Connects to a device and opens the control channel.
    /// [`Event::ChannelOpen`] tells the result.
    #[doc(alias = "bte_connectasync")]
    pub fn connect(&mut self, address: Address) -> Result<ConnectionId, Error> {
        if self.is_connected(address) {
            return Err(Error::InUse);
        }
        let id = self.add_connection(address)?;
        if let Err(error) = self.open_channel(id, address, Channel::Control) {
            self.connections.pop();
            return Err(error);
        }
        Ok(id)
    }

    /// Opens the interrupt channel, after the control channel.
    #[doc(alias = "bte_connectasync_step2")]
    pub fn connect_interrupt(&mut self, connection: ConnectionId) -> Result<(), Error> {
        let address = self.usable(connection)?.address;
        self.link_handle(address).ok_or(Error::NotConnected)?;
        self.open_channel(connection, address, Channel::Interrupt)
    }

    /// Waits until a device opens the control channel. Call it before
    /// [`Stack::accept`].
    #[doc(alias = "bte_listenasync")]
    pub fn listen(&mut self, address: Address) -> Result<ConnectionId, Error> {
        let id = self.add_connection(address)?;
        if let Err(error) = self.listen_for(id, address, Channel::Control) {
            self.connections.pop();
            return Err(error);
        }
        Ok(id)
    }

    /// Waits until the device opens the interrupt channel, after the control
    /// channel.
    #[doc(alias = "bte_listenasync_step2")]
    pub fn listen_interrupt(&mut self, connection: ConnectionId) -> Result<(), Error> {
        let address = self.usable(connection)?.address;
        self.link_handle(address).ok_or(Error::NotConnected)?;
        self.listen_for(connection, address, Channel::Interrupt)
    }

    /// Closes the channels and the link. [`Event::Disconnected`] follows, maybe
    /// at once.
    #[doc(alias("bte_disconnect", "bte_free"))]
    pub fn disconnect(&mut self, connection: ConnectionId) -> Result<(), Error> {
        let entry = self.connection(connection)?;
        if entry.closing == Closing::Host {
            return Ok(());
        }
        entry.closing = Closing::Host;
        self.listeners.retain(|l| l.connection != connection);
        self.close_next_channel(connection)
    }

    /// Sends an output report over the interrupt channel.
    ///
    /// Returns [`Error::Buffer`] if the report was longer than the device allows
    /// and was cut.
    #[doc(alias = "bte_senddata")]
    pub fn send_data(&mut self, connection: ConnectionId, report: &[u8]) -> Result<(), Error> {
        self.usable(connection)?;
        let message = message(transaction::DATA, report)?;
        self.write_to(connection, Channel::Interrupt, &message)
    }

    /// Sends an output report over the control channel. The device confirms each
    /// one, and [`Event::MessageSent`] tells when it did. The next one waits
    /// until then.
    #[doc(alias("bte_sendmessage", "bte_sendmessageasync"))]
    pub fn send_message(&mut self, connection: ConnectionId, report: &[u8]) -> Result<(), Error> {
        let entry = self.usable(connection)?;
        let message = message(transaction::SET_REPORT, report)?;
        if entry.messages.len() == MAX_MESSAGES {
            return Err(Error::OutOfMemory);
        }
        if entry.messages.is_empty() {
            self.write_to(connection, Channel::Control, &message)?;
        }
        self.connection(connection)?.messages.push_back(message);
        Ok(())
    }

    fn add_connection(&mut self, address: Address) -> Result<ConnectionId, Error> {
        if self.connections.iter().any(|c| c.address == address) {
            return Err(Error::InUse);
        }
        if self.connections.len() == MAX_CONNECTIONS {
            return Err(Error::OutOfMemory);
        }
        self.last_connection = self.last_connection.wrapping_add(1);
        let id = ConnectionId(self.last_connection);
        self.connections.push(Connection {
            id,
            address,
            closing: Closing::No,
            messages: VecDeque::new(),
        });
        Ok(id)
    }

    fn connection(&mut self, id: ConnectionId) -> Result<&mut Connection, Error> {
        let mut connections = self.connections.iter_mut();
        connections.find(|c| c.id == id).ok_or(Error::NotConnected)
    }

    /// The connection, unless it is about to end.
    fn usable(&mut self, id: ConnectionId) -> Result<&mut Connection, Error> {
        let connection = self.connection(id)?;
        match connection.closing {
            Closing::No => Ok(connection),
            _ => Err(Error::Closed),
        }
    }

    fn write_to(&mut self, id: ConnectionId, kind: Channel, message: &[u8]) -> Result<(), Error> {
        let index = self
            .channels
            .iter()
            .position(|c| c.connection == id && c.kind == kind)
            .ok_or(Error::NotConnected)?;
        self.write(index, message)
    }

    #[doc(alias = "bte_process_input")]
    pub(super) fn handle_message(&mut self, id: ConnectionId, data: &[u8]) -> Result<(), Error> {
        let Ok(connection) = self.usable(id) else {
            return Ok(());
        };
        let Some((&header, data)) = data.split_first() else {
            return Ok(());
        };
        let parameter = header & hidp::PARAMETER_MASK;
        match header & hidp::TRANSACTION_MASK {
            transaction::HANDSHAKE if connection.messages.pop_front().is_some() => {
                self.events.push_back(Event::MessageSent {
                    connection: id,
                    result: match parameter {
                        handshake::SUCCESSFUL => Ok(()),
                        _ => Err(Error::BadValue),
                    },
                });
                self.send_next_message(id)
            }
            transaction::DATA if parameter == report::INPUT => {
                self.events.push_back(Event::Report {
                    connection: id,
                    data: data.to_vec(),
                });
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Sends the first message in the queue that goes out.
    fn send_next_message(&mut self, id: ConnectionId) -> Result<(), Error> {
        while let Some(message) = self.connection(id)?.messages.front().cloned() {
            let Err(error) = self.write_to(id, Channel::Control, &message) else {
                break;
            };
            self.connection(id)?.messages.pop_front();
            self.events.push_back(Event::MessageSent {
                connection: id,
                result: Err(error),
            });
        }
        Ok(())
    }

    /// Goes on after a channel is gone.
    pub(super) fn channel_closed(
        &mut self,
        channel: &LogicalChannel,
        by_peer: bool,
    ) -> Result<(), Error> {
        let id = channel.connection;
        let Ok(connection) = self.connection(id) else {
            return Ok(());
        };
        if connection.closing == Closing::No {
            connection.closing = match by_peer {
                true => Closing::Peer,
                false => Closing::Host,
            };
        }
        let closing = connection.closing;
        self.listeners.retain(|l| l.connection != id);
        match closing {
            Closing::Host => self.close_next_channel(id),
            _ if self.channels.iter().any(|c| c.connection == id) => Ok(()),
            _ => {
                self.remove_connection(id);
                Ok(())
            }
        }
    }

    fn close_next_channel(&mut self, id: ConnectionId) -> Result<(), Error> {
        self.channels
            .retain(|c| c.connection != id || !matches!(c.state, State::New | State::Connecting));
        for kind in [Channel::Interrupt, Channel::Control] {
            while let Some(index) = self
                .channels
                .iter()
                .position(|c| c.connection == id && c.kind == kind)
            {
                if self.channels[index].state == State::Disconnecting
                    || self.request_disconnection(index).is_ok()
                {
                    return Ok(());
                }
                self.channels.remove(index);
            }
        }
        let Some(address) = self.remove_connection(id) else {
            return Ok(());
        };
        match self.link_handle(address) {
            Some(handle) => self.send(&Command::Disconnect {
                handle,
                reason: Status::OTHER_END_TERMINATED_CONNECTION_USER_ENDED,
            }),
            None => {
                self.abandon_link(address);
                Ok(())
            }
        }
    }

    fn remove_connection(&mut self, id: ConnectionId) -> Option<Address> {
        let index = self.connections.iter().position(|c| c.id == id)?;
        let connection = self.connections.remove(index);
        self.listeners.retain(|l| l.connection != id);
        self.channels.retain(|c| c.connection != id);
        for _ in connection.messages {
            self.events.push_back(Event::MessageSent {
                connection: id,
                result: Err(Error::Closed),
            });
        }
        self.events
            .push_back(Event::Disconnected { connection: id });
        Some(connection.address)
    }

    /// Ends everything that needed the link to a device.
    #[doc(alias = "lp_disconnect_ind")]
    pub(super) fn end_connections(&mut self, address: Address) {
        self.pings.retain(|ping| ping.0 != address);
        for channel in self.channels.iter().filter(|c| c.address == address) {
            if !matches!(channel.state, State::Open | State::Disconnecting) {
                self.events.push_back(open_failed(channel));
            }
        }
        while let Some(id) = self
            .connections
            .iter()
            .find(|c| c.address == address)
            .map(|c| c.id)
        {
            self.remove_connection(id);
        }
    }
}

fn message(transaction: u8, report: &[u8]) -> Result<Vec<u8>, Error> {
    if report.is_empty() {
        return Err(Error::BadValue);
    }
    let mut message = Vec::with_capacity(1 + report.len());
    message.push(transaction | report::OUTPUT);
    message.extend(report);
    Ok(message)
}
