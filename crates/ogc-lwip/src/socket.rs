// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Sockets that never wait.
//!
//! These are methods of [`Stack`]. [`Sockets`](crate::Sockets) has the same calls
//! with waiting.

use alloc::vec::Vec;
use core::net::SocketAddrV4;
use core::time::Duration;

use crate::ip::Settings;
pub use crate::ip::{SocketOptions, type_of_service};
use crate::raw::RawId;
use crate::stack::Stack;
use crate::tcp::{ListenerId, TcpId, TcpState};
use crate::udp::{UNSPECIFIED, UdpFlags, UdpId};
use crate::{Error, Packet};

/// Handle of a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Socket(u32);

/// Protocol of a socket.
#[doc(alias = "netconn_type")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketKind {
    /// TCP connection.
    #[doc(alias = "SOCK_STREAM")]
    #[doc(alias = "NETCONN_TCP")]
    Stream,
    /// UDP port.
    #[doc(alias = "SOCK_DGRAM")]
    #[doc(alias = "NETCONN_UDP")]
    Datagram(UdpFlags),
    /// Packets of an IP protocol. Received ones start with their IP header.
    #[doc(alias = "SOCK_RAW")]
    #[doc(alias = "NETCONN_RAW")]
    Raw(u8),
}

#[derive(Clone, Copy, Debug)]
enum Handle {
    Stream(TcpId),
    Listener(ListenerId),
    Datagram(UdpId),
    Raw(RawId),
}

#[doc(alias = "netsocket")]
#[doc(alias = "netconn")]
#[derive(Debug)]
pub(crate) struct SocketState {
    handle: Handle,
    is_nonblocking: bool,
    /// Error of the last failed call.
    error: Option<Error>,
}

/// Set of sockets.
#[doc(alias = "fd_set")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocketSet(Vec<Socket>);

impl SocketSet {
    #[doc(alias = "FD_ZERO")]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    #[doc(alias = "FD_SET")]
    pub fn insert(&mut self, socket: Socket) {
        if !self.contains(socket) {
            self.0.push(socket);
        }
    }

    #[doc(alias = "FD_CLR")]
    pub fn remove(&mut self, socket: Socket) {
        self.0.retain(|other| *other != socket);
    }

    #[doc(alias = "FD_ISSET")]
    pub fn contains(&self, socket: Socket) -> bool {
        self.0.contains(&socket)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = Socket> {
        self.0.iter().copied()
    }
}

impl FromIterator<Socket> for SocketSet {
    fn from_iter<I: IntoIterator<Item = Socket>>(sockets: I) -> Self {
        let mut set = Self::new();
        for socket in sockets {
            set.insert(socket);
        }
        set
    }
}

impl<const N: usize> From<[Socket; N]> for SocketSet {
    fn from(sockets: [Socket; N]) -> Self {
        sockets.into_iter().collect()
    }
}

impl Stack {
    fn handle(&self, socket: Socket) -> Result<Handle, Error> {
        let state = self.sockets.get(socket.0).ok_or(Error::NotASocket)?;
        Ok(state.handle)
    }

    fn insert_socket(&mut self, handle: Handle) -> Result<Socket, Error> {
        let state = SocketState {
            handle,
            is_nonblocking: false,
            error: None,
        };
        match self.sockets.insert(state) {
            Some(socket) => Ok(Socket(socket)),
            None => {
                self.close_handle(handle);
                Err(Error::TooManySockets)
            }
        }
    }

    fn close_handle(&mut self, handle: Handle) {
        match handle {
            Handle::Stream(id) => self.tcp_close(id),
            Handle::Listener(id) => self.tcp_close_listener(id),
            Handle::Datagram(id) => self.udp_close(id),
            Handle::Raw(id) => self.raw_close(id),
        }
    }

    /// Creates a socket.
    pub fn socket_open(&mut self, kind: SocketKind) -> Result<Socket, Error> {
        if self.sockets.is_full() {
            return Err(Error::TooManySockets);
        }
        let handle = match kind {
            SocketKind::Stream => Handle::Stream(self.tcp_open()?),
            SocketKind::Datagram(flags) => {
                let id = self.udp_open()?;
                self.udp_set_flags(id, flags)?;
                Handle::Datagram(id)
            }
            SocketKind::Raw(protocol) => Handle::Raw(self.raw_open(protocol)?),
        };
        self.insert_socket(handle)
    }

    /// Closes a socket. Data that a stream already took still goes to the peer.
    pub fn socket_close(&mut self, socket: Socket) -> Result<(), Error> {
        let state = self.sockets.remove(socket.0).ok_or(Error::NotASocket)?;
        self.close_handle(state.handle);
        Ok(())
    }

    /// Sets the own address. Port 0 picks a free port.
    pub fn socket_bind(&mut self, socket: Socket, address: SocketAddrV4) -> Result<(), Error> {
        match self.handle(socket)? {
            Handle::Stream(id) => self.tcp_bind(id, address),
            Handle::Listener(_) => Err(Error::AlreadyConnected),
            Handle::Datagram(id) => self.udp_bind(id, address),
            Handle::Raw(id) => self.raw_bind(id, *address.ip()),
        }
    }

    /// Accepts connections. Up to `backlog` of them wait for
    /// [`socket_accept`](Self::socket_accept).
    pub fn socket_listen(&mut self, socket: Socket, backlog: usize) -> Result<(), Error> {
        let id = match self.handle(socket)? {
            Handle::Stream(id) => id,
            Handle::Listener(_) => return Ok(()),
            _ => return Err(Error::InvalidArgument),
        };
        let listener = self.tcp_listen(id, backlog)?;
        if let Some(state) = self.sockets.get_mut(socket.0) {
            state.handle = Handle::Listener(listener);
        }
        Ok(())
    }

    /// Takes the next connection and the address of its peer.
    pub fn socket_accept(&mut self, socket: Socket) -> Result<(Socket, SocketAddrV4), Error> {
        let Handle::Listener(id) = self.handle(socket)? else {
            return Err(Error::InvalidArgument);
        };
        if self.sockets.is_full() {
            return Err(Error::TooManySockets);
        }
        let id = self.tcp_accept(id).ok_or(Error::WouldBlock)?;
        let peer = self.tcp_remote(id).unwrap_or(UNSPECIFIED);
        Ok((self.insert_socket(Handle::Stream(id))?, peer))
    }

    /// Sets the address of the peer. A stream returns [`Error::InProgress`], and
    /// [`socket_connect_result`](Self::socket_connect_result) tells how it went.
    pub fn socket_connect(&mut self, socket: Socket, address: SocketAddrV4) -> Result<(), Error> {
        match self.handle(socket)? {
            Handle::Stream(id) => {
                self.tcp_connect(id, address)?;
                Err(Error::InProgress)
            }
            Handle::Listener(_) => Err(Error::InvalidArgument),
            Handle::Datagram(id) => self.udp_connect(id, address),
            Handle::Raw(id) => self.raw_connect(id, *address.ip()),
        }
    }

    /// Whether a stream is connected, or why not.
    pub fn socket_connect_result(&self, socket: Socket) -> Result<(), Error> {
        let Handle::Stream(id) = self.handle(socket)? else {
            return Err(Error::InvalidArgument);
        };
        match self.tcp_state(id) {
            Some(TcpState::SynSent) => Err(Error::InProgress),
            Some(TcpState::Closed) | None => Err(self.tcp_error(id).unwrap_or(Error::NotConnected)),
            Some(_) => Ok(()),
        }
    }

    /// Forgets the address of the peer.
    pub fn socket_disconnect(&mut self, socket: Socket) -> Result<(), Error> {
        match self.handle(socket)? {
            Handle::Datagram(id) => self.udp_disconnect(id),
            _ => Err(Error::InvalidArgument),
        }
    }

    /// Sends data. Returns how much of it a stream took.
    pub fn socket_send(&mut self, socket: Socket, data: &[u8]) -> Result<usize, Error> {
        let result = match self.handle(socket)? {
            Handle::Stream(id) => self.tcp_write(id, data),
            Handle::Listener(_) => Err(Error::NotConnected),
            Handle::Datagram(id) => self.udp_send(id, data).map(|()| data.len()),
            Handle::Raw(id) => self.raw_send(id, data).map(|()| data.len()),
        };
        self.note_error(socket, result)
    }

    /// Sends a datagram to an address.
    pub fn socket_send_to(
        &mut self,
        socket: Socket,
        data: &[u8],
        address: SocketAddrV4,
    ) -> Result<usize, Error> {
        let result = match self.handle(socket)? {
            Handle::Stream(_) => Err(Error::AlreadyConnected),
            Handle::Listener(_) => Err(Error::NotConnected),
            Handle::Datagram(id) => self.udp_send_to(id, data, address),
            Handle::Raw(id) => self.raw_send_to(id, data, *address.ip()),
        };
        self.note_error(socket, result.map(|()| data.len()))
    }

    /// Takes received data and the address that it came from. 0 bytes are the end
    /// of a stream. The part of a datagram that does not fit is lost.
    pub fn socket_receive(
        &mut self,
        socket: Socket,
        buffer: &mut [u8],
    ) -> Result<(usize, SocketAddrV4), Error> {
        let mut copy = |packet: &Packet| {
            let len = packet.len().min(buffer.len());
            buffer[..len].copy_from_slice(&packet[..len]);
            len
        };
        let result = match self.handle(socket)? {
            Handle::Stream(id) => {
                let peer = self.tcp_remote(id).unwrap_or(UNSPECIFIED);
                self.tcp_read(id, buffer).map(|len| (len, peer))
            }
            Handle::Listener(_) => Err(Error::NotConnected),
            Handle::Datagram(id) => match self.udp_receive(id) {
                Some((data, source)) => Ok((copy(&data), source)),
                None => Err(Error::WouldBlock),
            },
            Handle::Raw(id) => match self.raw_receive(id) {
                Some((packet, source)) => Ok((copy(&packet), SocketAddrV4::new(source, 0))),
                None => Err(Error::WouldBlock),
            },
        };
        self.note_error(socket, result)
    }

    fn note_error<T>(&mut self, socket: Socket, result: Result<T, Error>) -> Result<T, Error> {
        if let Err(error) = &result
            && *error != Error::WouldBlock
            && let Some(state) = self.sockets.get_mut(socket.0)
        {
            state.error = Some(*error);
        }
        result
    }

    /// Whether a call to receive or accept returns at once.
    pub fn socket_can_read(&self, socket: Socket) -> bool {
        match self.handle(socket) {
            Ok(Handle::Stream(id)) => self.tcp_can_read(id),
            Ok(Handle::Listener(id)) => self.tcp_can_accept(id),
            Ok(Handle::Datagram(id)) => {
                let pcb = self.udp.get(id.0);
                pcb.is_some_and(|pcb| !pcb.received.is_empty())
            }
            Ok(Handle::Raw(id)) => {
                let pcb = self.raw.get(id.0);
                pcb.is_some_and(|pcb| !pcb.received.is_empty())
            }
            // The call returns an error.
            Err(_) => true,
        }
    }

    /// Whether a call to send returns at once. A stream that is still connecting
    /// has to wait.
    pub fn socket_can_write(&self, socket: Socket) -> bool {
        match self.handle(socket) {
            Ok(Handle::Stream(id)) => match self.tcp_state(id) {
                Some(TcpState::SynSent | TcpState::SynReceived) => false,
                Some(TcpState::Established | TcpState::CloseWait) => self.tcp_send_space(id) > 0,
                _ => true,
            },
            _ => true,
        }
    }

    /// Bytes that the next call to receive can return.
    #[doc(alias = "FIONREAD")]
    pub fn socket_available(&self, socket: Socket) -> Result<usize, Error> {
        Ok(match self.handle(socket)? {
            Handle::Stream(id) => self.tcp_available(id),
            Handle::Listener(_) => 0,
            Handle::Datagram(id) => {
                let pcb = self.udp.get(id.0);
                pcb.and_then(|pcb| pcb.received.front())
                    .map_or(0, |(data, _)| data.len())
            }
            Handle::Raw(id) => {
                let pcb = self.raw.get(id.0);
                pcb.and_then(|pcb| pcb.received.front())
                    .map_or(0, |(data, _)| data.len())
            }
        })
    }

    /// Own address of a socket.
    #[doc(alias = "net_getsockname")]
    #[doc(alias = "lwip_getsockname")]
    pub fn socket_local_address(&self, socket: Socket) -> Result<SocketAddrV4, Error> {
        let address = match self.handle(socket)? {
            Handle::Stream(id) => self.tcp_local(id),
            Handle::Listener(id) => self.tcp_listener_local(id),
            Handle::Datagram(id) => self.udp.get(id.0).map(|pcb| pcb.local),
            Handle::Raw(id) => {
                let pcb = self.raw.get(id.0);
                pcb.map(|pcb| SocketAddrV4::new(pcb.local, 0))
            }
        };
        address.ok_or(Error::NotASocket)
    }

    /// Address of the peer.
    #[doc(alias = "netconn_peer")]
    #[doc(alias = "lwip_getpeername")]
    pub fn socket_peer_address(&self, socket: Socket) -> Result<SocketAddrV4, Error> {
        let address = match self.handle(socket)? {
            Handle::Stream(id) => self.tcp_remote(id),
            Handle::Listener(_) => None,
            Handle::Datagram(id) => self.udp.get(id.0).map(|pcb| pcb.remote),
            Handle::Raw(id) => {
                let pcb = self.raw.get(id.0);
                pcb.map(|pcb| SocketAddrV4::new(pcb.remote, 0))
            }
        };
        address
            .filter(|address| *address != UNSPECIFIED)
            .ok_or(Error::NotConnected)
    }

    /// Whether the socket never waits.
    pub fn socket_is_nonblocking(&self, socket: Socket) -> Result<bool, Error> {
        let state = self.sockets.get(socket.0).ok_or(Error::NotASocket)?;
        Ok(state.is_nonblocking)
    }

    /// Sets whether calls of [`Sockets`](crate::Sockets) return
    /// [`Error::WouldBlock`] instead of waiting.
    #[doc(alias = "FIONBIO")]
    #[doc(alias = "O_NONBLOCK")]
    pub fn socket_set_nonblocking(
        &mut self,
        socket: Socket,
        nonblocking: bool,
    ) -> Result<(), Error> {
        let state = self.sockets.get_mut(socket.0).ok_or(Error::NotASocket)?;
        state.is_nonblocking = nonblocking;
        Ok(())
    }

    /// Returns the error of the last failed call or of the connection, and forgets
    /// it.
    #[doc(alias = "SO_ERROR")]
    pub fn socket_take_error(&mut self, socket: Socket) -> Result<Option<Error>, Error> {
        let handle = self.handle(socket)?;
        let state = self.sockets.get_mut(socket.0).ok_or(Error::NotASocket)?;
        let error = state.error.take();
        Ok(error.or(match handle {
            Handle::Stream(id) => self.tcp_error(id),
            _ => None,
        }))
    }

    fn settings(&mut self, socket: Socket) -> Result<&mut Settings, Error> {
        match self.handle(socket)? {
            Handle::Stream(id) => self.tcp_settings(id),
            Handle::Listener(id) => self.tcp_listener_settings(id),
            Handle::Datagram(id) => {
                let pcb = self.udp.get_mut(id.0).ok_or(Error::NotASocket)?;
                Ok(&mut pcb.settings)
            }
            Handle::Raw(id) => {
                let pcb = self.raw.get_mut(id.0).ok_or(Error::NotASocket)?;
                Ok(&mut pcb.settings)
            }
        }
    }

    fn stream(&self, socket: Socket) -> Result<TcpId, Error> {
        match self.handle(socket)? {
            Handle::Stream(id) => Ok(id),
            _ => Err(Error::UnsupportedOption),
        }
    }

    pub fn socket_options(&mut self, socket: Socket) -> Result<SocketOptions, Error> {
        Ok(self.settings(socket)?.options)
    }

    /// Turns options on or off. Only `BROADCAST`, `KEEP_ALIVE`, `REUSE_ADDRESS` and
    /// `REUSE_PORT` can change.
    pub fn socket_set_options(
        &mut self,
        socket: Socket,
        options: SocketOptions,
        on: bool,
    ) -> Result<(), Error> {
        let allowed = SocketOptions::BROADCAST
            | SocketOptions::KEEP_ALIVE
            | SocketOptions::REUSE_ADDRESS
            | SocketOptions::REUSE_PORT;
        let settings = self.settings(socket)?;
        if !allowed.contains(options) {
            return Err(Error::UnsupportedOption);
        }
        settings.options.set(options, on);
        Ok(())
    }

    /// Hops that packets of the socket may take.
    pub fn socket_ttl(&mut self, socket: Socket) -> Result<u8, Error> {
        Ok(self.settings(socket)?.ttl)
    }

    #[doc(alias = "IP_TTL")]
    pub fn socket_set_ttl(&mut self, socket: Socket, ttl: u8) -> Result<(), Error> {
        self.settings(socket)?.ttl = ttl;
        Ok(())
    }

    /// Type of service of the packets, with the values of [`type_of_service`].
    pub fn socket_type_of_service(&mut self, socket: Socket) -> Result<u8, Error> {
        Ok(self.settings(socket)?.tos)
    }

    #[doc(alias = "IP_TOS")]
    pub fn socket_set_type_of_service(&mut self, socket: Socket, value: u8) -> Result<(), Error> {
        self.settings(socket)?.tos = value;
        Ok(())
    }

    /// Whether a stream sends small pieces of data at once. It always does, the
    /// option only keeps its value.
    pub fn socket_no_delay(&mut self, socket: Socket) -> Result<bool, Error> {
        let id = self.stream(socket)?;
        Ok(*self.tcp_no_delay(id)?)
    }

    #[doc(alias = "TCP_NODELAY")]
    #[doc(alias = "TF_NODELAY")]
    pub fn socket_set_no_delay(&mut self, socket: Socket, no_delay: bool) -> Result<(), Error> {
        let id = self.stream(socket)?;
        *self.tcp_no_delay(id)? = no_delay;
        Ok(())
    }

    /// Time without data after which a stream with `KEEP_ALIVE` checks its peer.
    pub fn socket_keep_alive_idle(&mut self, socket: Socket) -> Result<Duration, Error> {
        let id = self.stream(socket)?;
        Ok(*self.tcp_keep_alive_idle(id)?)
    }

    #[doc(alias = "TCP_KEEPALIVE")]
    pub fn socket_set_keep_alive_idle(
        &mut self,
        socket: Socket,
        idle: Duration,
    ) -> Result<(), Error> {
        let id = self.stream(socket)?;
        *self.tcp_keep_alive_idle(id)? = idle;
        Ok(())
    }
}
