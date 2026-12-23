// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! The sockets of the system library.

#[cfg(not(feature = "wii"))]
mod console {
    use core::net::{Ipv4Addr, SocketAddrV4};
    use core::time::Duration;

    use ogc::bba;
    use ogc::lwip::socket::SocketKind;
    use ogc::lwip::{self, Shared, Socket, Sockets, Stack};

    use crate::{Error, Network, Stream};

    /// Only takes numeric addresses, because the stack does not look names up.
    impl Network for bba::Network {
        type Stream = SocketStream;

        fn connect(
            &mut self,
            server: &str,
            port: u16,
            limit: Duration,
        ) -> Result<SocketStream, Error> {
            let ip: Ipv4Addr = server.parse().map_err(|_| Error::InvalidLogin)?;
            let sockets = Sockets::new(self.clone());
            let socket = sockets
                .open(SocketKind::Stream)
                .map_err(|_| Error::Network)?;
            let stream = SocketStream { sockets, socket };
            let result = stream.sockets.with(|stack| {
                stack.socket_set_nonblocking(socket, true)?;
                stack.socket_connect(socket, SocketAddrV4::new(ip, port))
            });
            match result {
                Ok(()) => return Ok(stream),
                Err(lwip::Error::InProgress) => {}
                Err(_) => return Err(Error::Network),
            }
            stream.wait(limit, lwip::Error::InProgress, |stack| {
                stack.socket_connect_result(socket)
            })?;
            Ok(stream)
        }
    }

    /// TCP connection through the broadband adapter.
    #[derive(Debug)]
    pub struct SocketStream {
        sockets: Sockets<bba::Network>,
        socket: Socket,
    }

    impl SocketStream {
        /// Repeats a call while it fails with `pending`.
        fn wait<T>(
            &self,
            limit: Duration,
            pending: lwip::Error,
            mut call: impl FnMut(&mut Stack) -> Result<T, lwip::Error>,
        ) -> Result<T, Error> {
            let result = self
                .sockets
                .host()
                .wait_for(Some(limit), |stack| match call(stack) {
                    Err(error) if error == pending => None,
                    result => Some(result),
                });
            result.and_then(|result| result.ok()).ok_or(Error::Network)
        }
    }

    impl Stream for SocketStream {
        fn send(&mut self, data: &[u8], limit: Duration) -> Result<usize, Error> {
            self.wait(limit, lwip::Error::WouldBlock, |stack| {
                stack.socket_send(self.socket, data)
            })
        }

        fn receive(&mut self, buffer: &mut [u8], limit: Duration) -> Result<usize, Error> {
            self.wait(limit, lwip::Error::WouldBlock, |stack| {
                stack.socket_receive(self.socket, buffer)
            })
            .map(|(len, _)| len)
        }
    }

    impl Drop for SocketStream {
        fn drop(&mut self) {
            // Fails only for sockets that are closed already.
            let _ = self.sockets.close(self.socket);
        }
    }
}

#[cfg(feature = "wii")]
mod console {
    use core::net::{Ipv4Addr, SocketAddrV4};
    use core::time::Duration;

    use ogc::network::{self, Events, PollItem, Socket, SocketType};
    use ogc::{thread, time};

    use crate::{Error, Network, Stream};

    /// The network of the console, after [`ogc::network::init`].
    #[derive(Clone, Copy, Debug, Default)]
    pub struct ConsoleNetwork;

    impl Network for ConsoleNetwork {
        type Stream = SocketStream;

        fn connect(
            &mut self,
            server: &str,
            port: u16,
            limit: Duration,
        ) -> Result<SocketStream, Error> {
            const PAUSE: Duration = Duration::from_millis(1);

            let ip: Ipv4Addr = match server.parse() {
                Ok(ip) => ip,
                Err(_) => {
                    let host = network::resolve(server).map_err(|_| Error::InvalidLogin)?;
                    *host.addresses.first().ok_or(Error::InvalidLogin)?
                }
            };
            let address = SocketAddrV4::new(ip, port);
            let socket = Socket::new(SocketType::Stream, 0).map_err(|_| Error::Network)?;
            socket.set_nonblocking(true).map_err(|_| Error::Network)?;
            let start = time::ticks();
            loop {
                // The answer of the first call never says that it worked.
                match socket.connect(address) {
                    Ok(()) | Err(network::Error::IsConnected) => {
                        return Ok(SocketStream(socket));
                    }
                    Err(_) if time::between(start, time::ticks()) > limit => {
                        return Err(Error::Network);
                    }
                    Err(_) => thread::sleep(PAUSE),
                }
            }
        }
    }

    /// TCP connection.
    #[derive(Debug)]
    pub struct SocketStream(Socket);

    impl SocketStream {
        fn wait(&self, events: Events, limit: Duration) -> Result<(), Error> {
            let mut items = [PollItem {
                socket: &self.0,
                events,
                happened: Events::empty(),
            }];
            match network::poll(&mut items, Some(limit)) {
                Ok(1..) => Ok(()),
                _ => Err(Error::Network),
            }
        }
    }

    impl Stream for SocketStream {
        fn send(&mut self, data: &[u8], limit: Duration) -> Result<usize, Error> {
            /// What a single request can carry. More could be sent in part, which
            /// the answer would not tell.
            const MAX: usize = 0x8000;

            self.wait(Events::WRITE, limit)?;
            self.0
                .send(&data[..data.len().min(MAX)], 0)
                .map_err(|_| Error::Network)
        }

        fn receive(&mut self, buffer: &mut [u8], limit: Duration) -> Result<usize, Error> {
            self.wait(Events::READ, limit)?;
            self.0.recv(buffer, 0).map_err(|_| Error::Network)
        }
    }
}

pub use console::*;
