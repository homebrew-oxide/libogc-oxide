// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Sockets that wait.

use core::net::{Ipv4Addr, SocketAddrV4};
use core::time::Duration;

use crate::addr::MacAddress;
use crate::dhcp::DhcpState;
use crate::socket::{Socket, SocketKind, SocketSet};
use crate::{Addresses, Error, InterfaceId, Shared, Stack};

/// Where an interface gets its addresses from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSource {
    Static(Addresses),
    /// A DHCP server. The call gives up after `tries` times 500 ms, but the client
    /// goes on.
    Dhcp {
        tries: u32,
    },
}

/// Sockets of a shared stack.
///
/// Calls wait unless [`Stack::socket_set_nonblocking`] is set for the socket.
/// Options are methods of [`Stack`], see [`Sockets::with`].
#[derive(Debug)]
pub struct Sockets<H> {
    host: H,
}

impl<H: Shared> Sockets<H> {
    #[doc(alias = "net_init")]
    pub fn new(host: H) -> Self {
        Self { host }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    /// Runs a call of the stack, such as one that sets a socket option.
    #[doc(alias = "net_getsockopt")]
    #[doc(alias = "net_setsockopt")]
    #[doc(alias = "net_ioctl")]
    #[doc(alias = "lwip_getsockopt")]
    #[doc(alias = "lwip_setsockopt")]
    #[doc(alias = "lwip_ioctl")]
    pub fn with<T>(&self, action: impl FnOnce(&mut Stack) -> T) -> T {
        self.host.with(action)
    }

    /// Gives the default interface its addresses and starts it.
    #[doc(alias = "if_config")]
    #[doc(alias = "if_configex")]
    pub fn configure(&self, source: AddressSource) -> Result<Addresses, Error> {
        let id = self.default_interface()?;
        let tries = match source {
            AddressSource::Static(addresses) => {
                let Addresses {
                    ip,
                    netmask,
                    gateway,
                } = addresses;
                if [ip, netmask, gateway].contains(&Ipv4Addr::UNSPECIFIED) {
                    return Err(Error::InvalidArgument);
                }
                self.with(|stack| {
                    stack.dhcp_stop(id);
                    stack.set_addresses(id, addresses);
                    stack.set_up(id, true);
                });
                return Ok(addresses);
            }
            AddressSource::Dhcp { tries } => tries,
        };
        self.with(|stack| {
            let interface = stack.interface(id).ok_or(Error::Interface)?;
            if interface.dhcp().is_none() {
                stack.dhcp_start(id)?;
            }
            Ok(())
        })?;
        let limit = Duration::from_millis(500) * tries;
        let bound = |stack: &mut Stack| {
            let interface = stack.interface(id)?;
            (interface.dhcp()?.state() == DhcpState::Bound).then(|| interface.addresses())
        };
        self.host
            .wait_for(Some(limit), bound)
            .ok_or(Error::NoAddress)
    }

    fn default_interface(&self) -> Result<InterfaceId, Error> {
        self.with(|stack| stack.default_interface().map(|interface| interface.id()))
            .ok_or(Error::Interface)
    }

    /// Address of the default interface.
    #[doc(alias = "net_gethostip")]
    pub fn host_ip(&self) -> Option<Ipv4Addr> {
        let ip = self.with(|stack| Some(stack.default_interface()?.addresses().ip));
        ip.filter(|ip| !ip.is_unspecified())
    }

    /// Hardware address of the default interface.
    #[doc(alias = "net_get_mac_address")]
    pub fn mac_address(&self) -> Option<MacAddress> {
        self.with(|stack| stack.default_interface()?.mac())
    }

    /// Creates a socket.
    #[doc(alias = "net_socket")]
    #[doc(alias = "lwip_socket")]
    pub fn open(&self, kind: SocketKind) -> Result<Socket, Error> {
        self.with(|stack| stack.socket_open(kind))
    }

    /// Closes a socket. Data that a stream already took still goes to the peer, as
    /// long as the stack runs.
    #[doc(alias = "net_close")]
    #[doc(alias = "lwip_close")]
    pub fn close(&self, socket: Socket) -> Result<(), Error> {
        self.with(|stack| stack.socket_close(socket))
    }

    /// Sets the own address. Port 0 picks a free port.
    #[doc(alias = "net_bind")]
    #[doc(alias = "lwip_bind")]
    pub fn bind(&self, socket: Socket, address: SocketAddrV4) -> Result<(), Error> {
        self.with(|stack| stack.socket_bind(socket, address))
    }

    /// Accepts connections. Up to `backlog` of them wait for
    /// [`accept`](Self::accept).
    #[doc(alias = "net_listen")]
    #[doc(alias = "lwip_listen")]
    pub fn listen(&self, socket: Socket, backlog: usize) -> Result<(), Error> {
        self.with(|stack| stack.socket_listen(socket, backlog))
    }

    /// Runs `call` until it returns something other than [`Error::WouldBlock`].
    fn wait<T>(
        &self,
        socket: Socket,
        mut call: impl FnMut(&mut Stack) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let result = self.host.wait_for(None, |stack| match call(stack) {
            Err(Error::WouldBlock) if stack.socket_is_nonblocking(socket) == Ok(false) => None,
            result => Some(result),
        });
        result.unwrap_or(Err(Error::WouldBlock))
    }

    /// Takes the next connection and the address of its peer.
    #[doc(alias = "net_accept")]
    #[doc(alias = "lwip_accept")]
    pub fn accept(&self, socket: Socket) -> Result<(Socket, SocketAddrV4), Error> {
        self.wait(socket, |stack| stack.socket_accept(socket))
    }

    /// Connects to an address.
    ///
    /// A nonblocking stream returns [`Error::InProgress`]. It can be written to
    /// when the attempt is over, and [`Stack::socket_connect_result`] tells how it
    /// went.
    #[doc(alias = "net_connect")]
    #[doc(alias = "lwip_connect")]
    pub fn connect(&self, socket: Socket, address: SocketAddrV4) -> Result<(), Error> {
        let (result, nonblocking) = self.with(|stack| {
            let result = stack.socket_connect(socket, address);
            (result, stack.socket_is_nonblocking(socket))
        });
        if result != Err(Error::InProgress) || nonblocking? {
            return result;
        }
        let done = self
            .host
            .wait_for(None, |stack| match stack.socket_connect_result(socket) {
                Err(Error::InProgress) => None,
                result => Some(result),
            });
        done.unwrap_or(Err(Error::InProgress))
    }

    /// Sends data. A stream waits until it took everything, and returns less only
    /// when it is nonblocking or the connection ended.
    #[doc(alias = "net_send")]
    #[doc(alias = "net_write")]
    #[doc(alias = "lwip_send")]
    #[doc(alias = "lwip_write")]
    pub fn send(&self, socket: Socket, data: &[u8]) -> Result<usize, Error> {
        let mut sent = 0;
        loop {
            match self.wait(socket, |stack| stack.socket_send(socket, &data[sent..])) {
                Ok(len) => sent += len,
                Err(_) if sent > 0 => return Ok(sent),
                Err(error) => return Err(error),
            }
            if sent >= data.len() {
                return Ok(sent);
            }
        }
    }

    /// Sends a datagram to an address.
    #[doc(alias = "net_sendto")]
    #[doc(alias = "lwip_sendto")]
    pub fn send_to(
        &self,
        socket: Socket,
        data: &[u8],
        address: SocketAddrV4,
    ) -> Result<usize, Error> {
        self.with(|stack| stack.socket_send_to(socket, data, address))
    }

    /// Receives data. 0 bytes are the end of a stream.
    #[doc(alias = "net_recv")]
    #[doc(alias = "net_read")]
    #[doc(alias = "lwip_recv")]
    #[doc(alias = "lwip_read")]
    pub fn receive(&self, socket: Socket, buffer: &mut [u8]) -> Result<usize, Error> {
        self.receive_from(socket, buffer).map(|(len, _)| len)
    }

    /// Receives data and the address that it came from.
    #[doc(alias = "net_recvfrom")]
    #[doc(alias = "lwip_recvfrom")]
    pub fn receive_from(
        &self,
        socket: Socket,
        buffer: &mut [u8],
    ) -> Result<(usize, SocketAddrV4), Error> {
        self.wait(socket, |stack| stack.socket_receive(socket, buffer))
    }

    /// Waits until a socket of `read` can be read or a socket of `write` can be
    /// written. Returns these sockets, or two empty sets when `limit` has passed.
    #[doc(alias = "net_select")]
    #[doc(alias = "lwip_select")]
    pub fn select(
        &self,
        read: &SocketSet,
        write: &SocketSet,
        limit: Option<Duration>,
    ) -> (SocketSet, SocketSet) {
        let ready = self.host.wait_for(limit, |stack| {
            let read: SocketSet = read.iter().filter(|s| stack.socket_can_read(*s)).collect();
            let write: SocketSet = write
                .iter()
                .filter(|s| stack.socket_can_write(*s))
                .collect();
            (!read.is_empty() || !write.is_empty()).then_some((read, write))
        });
        ready.unwrap_or_default()
    }
}
