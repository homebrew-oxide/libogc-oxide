// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use alloc::collections::VecDeque;
use core::net::Ipv4Addr;

use crate::ip::{Envelope, Settings};
use crate::stack::Stack;
use crate::wire::Ipv4Header;
use crate::{Error, Layer, Packet};

/// Handle for the packets of one IP protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RawId(pub(crate) u32);

#[doc(alias = "raw_pcb")]
#[derive(Debug)]
pub(crate) struct RawPcb {
    pub settings: Settings,
    pub protocol: u8,
    pub local: Ipv4Addr,
    pub remote: Ipv4Addr,
    consume: bool,
    pub received: VecDeque<(Packet, Ipv4Addr)>,
}

impl Stack {
    /// Hands a packet to the raw handles. Returns whether one of them keeps it from
    /// the other protocols.
    pub(crate) fn raw_input(&mut self, ip: &Ipv4Header, packet: &Packet) -> bool {
        let limit = self.net.config.received_datagrams;
        let mut waiting = self.waiting_datagrams();
        for (_, pcb) in self.raw.iter_mut().rev() {
            if pcb.protocol != ip.protocol {
                continue;
            }
            if waiting < limit {
                pcb.received.push_back((packet.clone(), ip.source));
                waiting += 1;
            }
            if pcb.consume {
                return true;
            }
        }
        false
    }

    /// Creates a handle that gets every packet of an IP protocol.
    #[doc(alias = "raw_new")]
    pub fn raw_open(&mut self, protocol: u8) -> Result<RawId, Error> {
        let pcb = RawPcb {
            settings: Settings::new(self.net.config.ttl),
            protocol,
            local: Ipv4Addr::UNSPECIFIED,
            remote: Ipv4Addr::UNSPECIFIED,
            consume: false,
            received: VecDeque::new(),
        };
        self.raw.insert(pcb).map(RawId).ok_or(Error::OutOfMemory)
    }

    #[doc(alias = "raw_remove")]
    pub fn raw_close(&mut self, id: RawId) {
        self.raw.remove(id.0);
    }

    fn raw_pcb(&mut self, id: RawId) -> Result<&mut RawPcb, Error> {
        self.raw.get_mut(id.0).ok_or(Error::InvalidArgument)
    }

    /// Sets the source address of the packets that the handle sends.
    pub fn raw_bind(&mut self, id: RawId, address: Ipv4Addr) -> Result<(), Error> {
        self.raw_pcb(id)?.local = address;
        Ok(())
    }

    /// Sets the address for [`raw_send`](Self::raw_send).
    pub fn raw_connect(&mut self, id: RawId, address: Ipv4Addr) -> Result<(), Error> {
        self.raw_pcb(id)?.remote = address;
        Ok(())
    }

    /// Sets whether the stack itself no longer sees the packets that the handle
    /// gets.
    pub fn raw_set_consume(&mut self, id: RawId, consume: bool) -> Result<(), Error> {
        self.raw_pcb(id)?.consume = consume;
        Ok(())
    }

    /// Sends data to the address of [`raw_connect`](Self::raw_connect).
    pub fn raw_send(&mut self, id: RawId, data: &[u8]) -> Result<(), Error> {
        let remote = self.raw_pcb(id)?.remote;
        if remote.is_unspecified() {
            return Err(Error::NotConnected);
        }
        self.raw_send_to(id, data, remote)
    }

    /// Sends data behind an IP header with the protocol of the handle.
    #[doc(alias = "raw_sendto")]
    pub fn raw_send_to(
        &mut self,
        id: RawId,
        data: &[u8],
        destination: Ipv4Addr,
    ) -> Result<(), Error> {
        let pcb = self.raw.get(id.0).ok_or(Error::InvalidArgument)?;
        let envelope = Envelope {
            source: pcb.local,
            destination,
            protocol: pcb.protocol,
            ttl: pcb.settings.ttl,
            tos: pcb.settings.tos,
        };
        self.net
            .ip_output(Packet::from_slice(Layer::Ip, data), envelope)
    }

    /// Takes the next packet and the address of its sender. The packet starts with
    /// its IP header.
    #[doc(alias = "raw_recv")]
    pub fn raw_receive(&mut self, id: RawId) -> Option<(Packet, Ipv4Addr)> {
        self.raw.get_mut(id.0)?.received.pop_front()
    }
}
