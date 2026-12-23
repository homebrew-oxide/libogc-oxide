// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Leon Woestenberg
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Axon Digital Design B.V., The Netherlands

//! DHCP client.

use alloc::vec::Vec;
use core::net::{Ipv4Addr, SocketAddrV4};
use core::time::Duration;

use crate::addr::MacAddress;
use crate::ip::Settings;
use crate::stack::{Net, Stack};
use crate::udp::Coverage;
use crate::{Addresses, Discard, Error, InterfaceFlags, InterfaceId};

#[doc(alias = "DHCP_CLIENT_PORT")]
pub const CLIENT_PORT: u16 = 68;
#[doc(alias = "DHCP_SERVER_PORT")]
pub const SERVER_PORT: u16 = 67;

/// State of the DHCP client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DhcpState {
    /// Asked for the offered address.
    #[doc(alias = "DHCP_REQUESTING")]
    Requesting = 1,
    #[doc(alias = "DHCP_INIT")]
    Init = 2,
    #[doc(alias = "DHCP_REBOOTING")]
    Rebooting = 3,
    /// Asks any server to extend the lease.
    #[doc(alias = "DHCP_REBINDING")]
    Rebinding = 4,
    /// Asks the server to extend the lease.
    #[doc(alias = "DHCP_RENEWING")]
    Renewing = 5,
    /// Waits for an offer.
    #[doc(alias = "DHCP_SELECTING")]
    Selecting = 6,
    #[doc(alias = "DHCP_INFORMING")]
    Informing = 7,
    /// Looks for another host with the address.
    #[doc(alias = "DHCP_CHECKING")]
    Checking = 8,
    #[doc(alias = "DHCP_PERMANENT")]
    Permanent = 9,
    /// The interface has its address.
    #[doc(alias = "DHCP_BOUND")]
    Bound = 10,
    /// Waits before it starts again.
    #[doc(alias = "DHCP_BACKING_OFF")]
    BackingOff = 12,
    #[doc(alias = "DHCP_OFF")]
    Off = 13,
}

/// Numbers of the messages.
pub mod message {
    #[doc(alias = "DHCP_DISCOVER")]
    pub const DISCOVER: u8 = 1;
    #[doc(alias = "DHCP_OFFER")]
    pub const OFFER: u8 = 2;
    #[doc(alias = "DHCP_REQUEST")]
    pub const REQUEST: u8 = 3;
    #[doc(alias = "DHCP_DECLINE")]
    pub const DECLINE: u8 = 4;
    #[doc(alias = "DHCP_ACK")]
    pub const ACK: u8 = 5;
    #[doc(alias = "DHCP_NAK")]
    pub const NAK: u8 = 6;
    #[doc(alias = "DHCP_RELEASE")]
    pub const RELEASE: u8 = 7;
    #[doc(alias = "DHCP_INFORM")]
    pub const INFORM: u8 = 8;

    #[doc(alias = "DHCP_BOOTREQUEST")]
    pub const BOOT_REQUEST: u8 = 1;
    #[doc(alias = "DHCP_BOOTREPLY")]
    pub const BOOT_REPLY: u8 = 2;
    #[doc(alias = "DHCP_HTYPE_ETH")]
    pub const HARDWARE_ETHERNET: u8 = 1;
    #[doc(alias = "DHCP_HLEN_ETH")]
    pub const HARDWARE_ADDRESS_LEN: u8 = 6;
}

/// Numbers of the options.
pub mod option {
    #[doc(alias = "DHCP_OPTION_PAD")]
    pub const PAD: u8 = 0;
    #[doc(alias = "DHCP_OPTION_SUBNET_MASK")]
    pub const SUBNET_MASK: u8 = 1;
    #[doc(alias = "DHCP_OPTION_ROUTER")]
    pub const ROUTER: u8 = 3;
    #[doc(alias = "DHCP_OPTION_DNS_SERVER")]
    pub const DNS_SERVER: u8 = 6;
    #[doc(alias = "DHCP_OPTION_HOSTNAME")]
    pub const HOST_NAME: u8 = 12;
    #[doc(alias = "DHCP_OPTION_IP_TTL")]
    pub const IP_TTL: u8 = 23;
    #[doc(alias = "DHCP_OPTION_MTU")]
    pub const MTU: u8 = 26;
    #[doc(alias = "DHCP_OPTION_BROADCAST")]
    pub const BROADCAST: u8 = 28;
    #[doc(alias = "DHCP_OPTION_TCP_TTL")]
    pub const TCP_TTL: u8 = 37;
    #[doc(alias = "DHCP_OPTION_REQUESTED_IP")]
    pub const REQUESTED_IP: u8 = 50;
    #[doc(alias = "DHCP_OPTION_LEASE_TIME")]
    pub const LEASE_TIME: u8 = 51;
    #[doc(alias = "DHCP_OPTION_OVERLOAD")]
    pub const OVERLOAD: u8 = 52;
    #[doc(alias = "DHCP_OPTION_MESSAGE_TYPE")]
    pub const MESSAGE_TYPE: u8 = 53;
    #[doc(alias = "DHCP_OPTION_SERVER_ID")]
    pub const SERVER_ID: u8 = 54;
    #[doc(alias = "DHCP_OPTION_PARAMETER_REQUEST_LIST")]
    pub const PARAMETER_REQUEST_LIST: u8 = 55;
    #[doc(alias = "DHCP_OPTION_MAX_MSG_SIZE")]
    pub const MAX_MESSAGE_SIZE: u8 = 57;
    #[doc(alias = "DHCP_OPTION_T1")]
    pub const RENEWAL_TIME: u8 = 58;
    #[doc(alias = "DHCP_OPTION_T2")]
    pub const REBINDING_TIME: u8 = 59;
    #[doc(alias = "DHCP_OPTION_CLIENT_ID")]
    pub const CLIENT_ID: u8 = 61;
    #[doc(alias = "DHCP_OPTION_TFTP_SERVERNAME")]
    pub const TFTP_SERVER_NAME: u8 = 66;
    #[doc(alias = "DHCP_OPTION_BOOTFILE")]
    pub const BOOT_FILE: u8 = 67;
    #[doc(alias = "DHCP_OPTION_END")]
    pub const END: u8 = 255;

    /// Value of [`OVERLOAD`]: the options go on in the field for the file name.
    #[doc(alias = "DHCP_OVERLOAD_FILE")]
    pub const OVERLOAD_FILE: u8 = 1;
    /// Value of [`OVERLOAD`]: the options go on in the field for the server name.
    #[doc(alias = "DHCP_OVERLOAD_SNAME")]
    pub const OVERLOAD_SERVER_NAME: u8 = 2;
    /// Value of [`OVERLOAD`]: the options go on in both fields.
    #[doc(alias = "DHCP_OVERLOAD_SNAME_FILE")]
    pub const OVERLOAD_BOTH: u8 = 3;
}

const HARDWARE_ADDRESS: usize = 28;
const SERVER_NAME: usize = 44;
const FILE: usize = 108;
const COOKIE: usize = 236;
#[doc(alias = "DHCP_MSG_LEN")]
const OPTIONS: usize = 240;
#[doc(alias = "DHCP_MIN_OPTIONS_LEN")]
const MIN_OPTIONS_LEN: usize = 68;
const MAGIC: [u8; 4] = [0x63, 0x82, 0x53, 0x63];
const REQUESTED_PARAMETERS: [u8; 4] = [
    option::SUBNET_MASK,
    option::ROUTER,
    option::BROADCAST,
    option::DNS_SERVER,
];

/// What a server gave to an interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lease {
    pub netmask: Option<Ipv4Addr>,
    pub gateway: Option<Ipv4Addr>,
    pub broadcast: Option<Ipv4Addr>,
    #[doc(alias = "DHCP_MAX_DNS")]
    pub dns: [Option<Ipv4Addr>; 2],
    /// `None` if the address stays valid forever.
    pub duration: Option<Duration>,
    pub renewal: Option<Duration>,
    pub rebinding: Option<Duration>,
}

/// DHCP client of an interface.
#[doc(alias = "dhcp")]
#[derive(Debug)]
pub struct Dhcp {
    state: DhcpState,
    tries: u32,
    transaction: u32,
    server: Ipv4Addr,
    ip: Ipv4Addr,
    lease: Lease,
    retry_at: Option<Duration>,
    renew_at: Option<Duration>,
    rebind_at: Option<Duration>,
    expires_at: Option<Duration>,
}

impl Dhcp {
    fn new(transaction: u32) -> Self {
        Self {
            state: DhcpState::Init,
            tries: 0,
            transaction,
            server: Ipv4Addr::UNSPECIFIED,
            ip: Ipv4Addr::UNSPECIFIED,
            lease: Lease::default(),
            retry_at: None,
            renew_at: None,
            rebind_at: None,
            expires_at: None,
        }
    }

    pub fn state(&self) -> DhcpState {
        self.state
    }

    /// Address of the server that gave the lease.
    pub fn server(&self) -> Ipv4Addr {
        self.server
    }

    /// Values of the last lease.
    pub fn lease(&self) -> &Lease {
        &self.lease
    }

    fn set_state(&mut self, state: DhcpState) {
        if self.state != state {
            self.state = state;
            self.tries = 0;
        }
    }

    /// Counts a try, and waits for the time that `delay` returns for it.
    fn retry_after(&mut self, now: Duration, delay: impl Fn(u32) -> u64) {
        self.tries += 1;
        self.retry_at = Some(now + Duration::from_millis(delay(self.tries)));
    }
}

/// Message from a server, with its fixed part checked.
struct Reply<'a>(&'a [u8]);

impl<'a> Reply<'a> {
    fn parse(data: &'a [u8], mac: MacAddress, transaction: u32) -> Result<Self, Discard> {
        if data.len() < OPTIONS {
            return Err(Discard::Truncated);
        }
        if data[0] != message::BOOT_REPLY || data[COOKIE..OPTIONS] != MAGIC {
            return Err(Discard::Malformed);
        }
        if data[HARDWARE_ADDRESS..][..6] != mac.0 || data[4..8] != transaction.to_be_bytes() {
            return Err(Discard::NotForUs);
        }
        Ok(Self(data))
    }

    fn ip(&self) -> Ipv4Addr {
        Ipv4Addr::new(self.0[16], self.0[17], self.0[18], self.0[19])
    }

    #[doc(alias = "dhcp_get_option_ptr")]
    fn option(&self, kind: u8) -> Option<&'a [u8]> {
        let options = &self.0[OPTIONS..];
        find_option(options, kind).or_else(|| {
            let overload = find_option(options, option::OVERLOAD)?;
            let field = match *overload.first()? {
                option::OVERLOAD_FILE => &self.0[FILE..COOKIE],
                option::OVERLOAD_SERVER_NAME => &self.0[SERVER_NAME..FILE],
                option::OVERLOAD_BOTH => {
                    let file = find_option(&self.0[FILE..COOKIE], kind);
                    return file.or_else(|| find_option(&self.0[SERVER_NAME..FILE], kind));
                }
                _ => return None,
            };
            find_option(field, kind)
        })
    }

    fn option_ip(&self, kind: u8) -> Option<Ipv4Addr> {
        let bytes = self.option(kind)?.first_chunk::<4>()?;
        Some(Ipv4Addr::from(*bytes))
    }

    /// Time of an option, or `None` for the value that means forever.
    fn option_time(&self, kind: u8) -> Option<Option<Duration>> {
        let seconds = u32::from_be_bytes(*self.option(kind)?.first_chunk()?);
        Some((seconds != u32::MAX).then(|| Duration::from_secs(seconds.into())))
    }

    #[doc(alias = "dhcp_handle_ack")]
    fn lease(&self) -> Lease {
        let mut dns = [None; 2];
        let servers = self.option(option::DNS_SERVER).unwrap_or_default();
        for (entry, address) in dns.iter_mut().zip(servers.as_chunks::<4>().0) {
            *entry = Some(Ipv4Addr::from(*address));
        }
        let duration = self.option_time(option::LEASE_TIME).flatten();
        Lease {
            netmask: self.option_ip(option::SUBNET_MASK),
            gateway: self.option_ip(option::ROUTER),
            broadcast: self.option_ip(option::BROADCAST),
            dns,
            duration,
            renewal: self
                .option_time(option::RENEWAL_TIME)
                .unwrap_or(duration.map(|time| time / 2)),
            rebinding: self
                .option_time(option::REBINDING_TIME)
                .unwrap_or(duration.map(|time| time / 8 * 7)),
        }
    }
}

fn find_option(mut options: &[u8], kind: u8) -> Option<&[u8]> {
    loop {
        options = match *options {
            [option::PAD, ref rest @ ..] => rest,
            [found, len, ref rest @ ..] if found != option::END => {
                let (value, rest) = rest.split_at_checked(len.into())?;
                if found == kind {
                    return Some(value);
                }
                rest
            }
            _ => return None,
        };
    }
}

/// Netmask of the class that an address belongs to.
fn class_mask(ip: Ipv4Addr) -> Ipv4Addr {
    match ip.octets()[0] {
        0..=127 => Ipv4Addr::new(255, 0, 0, 0),
        128..=191 => Ipv4Addr::new(255, 255, 0, 0),
        192.. => Ipv4Addr::new(255, 255, 255, 0),
    }
}

/// Options that a request can have besides its type.
#[derive(Clone, Copy, Default)]
struct Extra {
    max_message_size: bool,
    requested_ip: Option<Ipv4Addr>,
    server: Option<Ipv4Addr>,
    parameters: bool,
}

fn request(kind: u8, transaction: u32, ip: Ipv4Addr, mac: MacAddress, extra: Extra) -> Vec<u8> {
    let mut data = alloc::vec![0; OPTIONS];
    data[..3].copy_from_slice(&[
        message::BOOT_REQUEST,
        message::HARDWARE_ETHERNET,
        message::HARDWARE_ADDRESS_LEN,
    ]);
    data[4..8].copy_from_slice(&transaction.to_be_bytes());
    data[12..16].copy_from_slice(&ip.octets());
    data[HARDWARE_ADDRESS..][..6].copy_from_slice(&mac.0);
    data[COOKIE..].copy_from_slice(&MAGIC);
    let mut add = |kind: u8, value: &[u8]| {
        data.extend_from_slice(&[kind, value.len() as u8]);
        data.extend_from_slice(value);
    };
    add(option::MESSAGE_TYPE, &[kind]);
    if extra.max_message_size {
        add(option::MAX_MESSAGE_SIZE, &576u16.to_be_bytes());
    }
    if let Some(ip) = extra.requested_ip {
        add(option::REQUESTED_IP, &ip.octets());
    }
    if let Some(server) = extra.server {
        add(option::SERVER_ID, &server.octets());
    }
    if extra.parameters {
        add(option::PARAMETER_REQUEST_LIST, &REQUESTED_PARAMETERS);
    }
    data.push(option::END);
    let len = data.len().max(OPTIONS + MIN_OPTIONS_LEN);
    data.resize(len.next_multiple_of(4), 0);
    data
}

impl Net {
    fn dhcp(&mut self, id: InterfaceId) -> Option<&mut Dhcp> {
        self.interface_mut(id)?.dhcp.as_mut()
    }

    fn dhcp_send(
        &mut self,
        id: InterfaceId,
        kind: u8,
        server: Ipv4Addr,
        extra: Extra,
    ) -> Result<(), Error> {
        let interface = self.interface_mut(id).ok_or(Error::Interface)?;
        let mac = interface.mac().ok_or(Error::Interface)?;
        let ip = interface.addresses.ip;
        let dhcp = interface.dhcp.as_mut().ok_or(Error::InvalidArgument)?;
        dhcp.transaction = dhcp.transaction.wrapping_add(1);
        let data = request(kind, dhcp.transaction, ip, mac, extra);
        self.udp_output(
            id,
            &data,
            SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, CLIENT_PORT),
            SocketAddrV4::new(server, SERVER_PORT),
            &Settings::new(self.config.ttl),
            Coverage::All,
        )
    }

    // The retry of a message comes after a while, whether it could be sent or not.

    fn dhcp_discover(&mut self, id: InterfaceId) {
        let extra = Extra {
            max_message_size: true,
            parameters: true,
            ..Extra::default()
        };
        let _ = self.dhcp_send(id, message::DISCOVER, Ipv4Addr::BROADCAST, extra);
        let now = self.now;
        if let Some(dhcp) = self.dhcp(id) {
            dhcp.ip = Ipv4Addr::UNSPECIFIED;
            dhcp.set_state(DhcpState::Selecting);
            dhcp.retry_after(now, |tries| match tries {
                0..=3 => u64::from(tries + 1) * 1000,
                _ => 10_000,
            });
        }
    }

    fn dhcp_select(&mut self, id: InterfaceId) {
        let Some(dhcp) = self.dhcp(id) else {
            return;
        };
        let extra = Extra {
            max_message_size: true,
            requested_ip: Some(dhcp.ip),
            server: Some(dhcp.server),
            parameters: true,
        };
        let _ = self.dhcp_send(id, message::REQUEST, Ipv4Addr::BROADCAST, extra);
        let now = self.now;
        if let Some(dhcp) = self.dhcp(id) {
            dhcp.set_state(DhcpState::Requesting);
            dhcp.retry_after(now, |tries| u64::from(tries.min(4)) * 1000);
        }
    }

    fn dhcp_check(&mut self, id: InterfaceId) {
        let now = self.now;
        let Some(dhcp) = self.dhcp(id) else {
            return;
        };
        dhcp.set_state(DhcpState::Checking);
        dhcp.retry_after(now, |_| 500);
        let ip = dhcp.ip;
        let _ = self.arp_request(id, ip);
    }

    fn dhcp_decline(&mut self, id: InterfaceId, ip: Ipv4Addr) {
        let extra = Extra {
            max_message_size: true,
            requested_ip: Some(ip),
            server: self.dhcp(id).map(|dhcp| dhcp.server),
            ..Extra::default()
        };
        let _ = self.dhcp_send(id, message::DECLINE, Ipv4Addr::BROADCAST, extra);
        self.dhcp_back_off(id);
    }

    #[doc(alias = "dhcp_handle_nak")]
    fn dhcp_back_off(&mut self, id: InterfaceId) {
        let now = self.now;
        if let Some(dhcp) = self.dhcp(id) {
            dhcp.set_state(DhcpState::BackingOff);
            dhcp.renew_at = None;
            dhcp.rebind_at = None;
            dhcp.retry_after(now, |_| 10_000);
        }
    }

    /// Another host has the address that the server offered.
    pub fn dhcp_arp_reply(&mut self, id: InterfaceId, ip: Ipv4Addr) {
        if self
            .dhcp(id)
            .is_some_and(|dhcp| dhcp.state == DhcpState::Checking && dhcp.ip == ip)
        {
            self.dhcp_decline(id, ip);
        }
    }

    fn dhcp_renew(&mut self, id: InterfaceId) {
        let extra = Extra {
            max_message_size: true,
            ..Extra::default()
        };
        let Some(server) = self.dhcp(id).map(|dhcp| dhcp.server) else {
            return;
        };
        let _ = self.dhcp_send(id, message::REQUEST, server, extra);
        let now = self.now;
        if let Some(dhcp) = self.dhcp(id) {
            dhcp.set_state(DhcpState::Renewing);
            dhcp.renew_at = None;
            dhcp.retry_after(now, |tries| u64::from(tries.min(10)) * 2000);
        }
    }

    fn dhcp_rebind(&mut self, id: InterfaceId) {
        let extra = Extra {
            max_message_size: true,
            ..Extra::default()
        };
        let _ = self.dhcp_send(id, message::REQUEST, Ipv4Addr::BROADCAST, extra);
        let now = self.now;
        if let Some(dhcp) = self.dhcp(id) {
            dhcp.set_state(DhcpState::Rebinding);
            dhcp.renew_at = None;
            dhcp.rebind_at = None;
            dhcp.retry_after(now, |tries| u64::from(tries.min(10)) * 1000);
        }
    }
}

impl Stack {
    /// Asks a DHCP server for an address. [`Interface::is_up`](crate::Interface::is_up)
    /// tells when the interface has one.
    pub fn dhcp_start(&mut self, id: InterfaceId) -> Result<(), Error> {
        let transaction = self.net.random.next_u32();
        let interface = self.net.interface_mut(id).ok_or(Error::Interface)?;
        if interface.mac().is_none() {
            return Err(Error::Interface);
        }
        interface.dhcp = Some(Dhcp::new(transaction));
        interface.flags |= InterfaceFlags::DHCP;
        self.net.dhcp_discover(id);
        Ok(())
    }

    /// Asks the server to extend the lease now.
    pub fn dhcp_renew(&mut self, id: InterfaceId) -> Result<(), Error> {
        let dhcp = self.net.dhcp(id).ok_or(Error::InvalidArgument)?;
        if dhcp.server.is_unspecified() {
            return Err(Error::NoAddress);
        }
        self.net.dhcp_renew(id);
        Ok(())
    }

    /// Gives the address back to the server. The interface goes down.
    pub fn dhcp_release(&mut self, id: InterfaceId) -> Result<(), Error> {
        let dhcp = self.net.dhcp(id).ok_or(Error::InvalidArgument)?;
        let server = dhcp.server;
        let result = if server.is_unspecified() {
            Ok(())
        } else {
            let extra = Extra {
                server: Some(server),
                ..Extra::default()
            };
            self.net.dhcp_send(id, message::RELEASE, server, extra)
        };
        if let Some(dhcp) = self.net.dhcp(id) {
            *dhcp = Dhcp {
                state: DhcpState::Off,
                ..Dhcp::new(dhcp.transaction)
            };
        }
        self.set_addresses(id, Addresses::NONE);
        self.set_up(id, false);
        result
    }

    /// Stops the client. The interface keeps its address.
    pub fn dhcp_stop(&mut self, id: InterfaceId) {
        if let Some(interface) = self.net.interface_mut(id) {
            interface.dhcp = None;
            interface.flags -= InterfaceFlags::DHCP;
        }
    }

    /// Tells the servers about an address that was set by hand.
    pub fn dhcp_inform(&mut self, id: InterfaceId) -> Result<(), Error> {
        let transaction = self.net.random.next_u32();
        let interface = self.net.interface_mut(id).ok_or(Error::Interface)?;
        if interface.dhcp.is_some() {
            return Err(Error::AlreadyConnected);
        }
        interface.dhcp = Some(Dhcp::new(transaction));
        let extra = Extra {
            max_message_size: true,
            ..Extra::default()
        };
        let result = self
            .net
            .dhcp_send(id, message::INFORM, Ipv4Addr::BROADCAST, extra);
        self.dhcp_stop(id);
        result
    }

    #[doc(alias = "dhcp_recv")]
    pub(crate) fn dhcp_input(&mut self, id: InterfaceId, data: &[u8]) -> Result<(), Discard> {
        use DhcpState::*;
        let interface = self.net.interface_mut(id).ok_or(Discard::NotForUs)?;
        let mac = interface.mac().ok_or(Discard::NotForUs)?;
        let dhcp = interface.dhcp.as_mut().ok_or(Discard::Unsupported)?;
        let reply = Reply::parse(data, mac, dhcp.transaction)?;
        let kind = reply.option(option::MESSAGE_TYPE).and_then(<[u8]>::first);
        match (*kind.ok_or(Discard::Malformed)?, dhcp.state) {
            (message::OFFER, Selecting) => {
                let server = reply.option_ip(option::SERVER_ID);
                dhcp.server = server.ok_or(Discard::Malformed)?;
                dhcp.ip = reply.ip();
                self.net.dhcp_select(id);
            }
            (message::ACK, Requesting) => {
                dhcp.ip = reply.ip();
                dhcp.lease = reply.lease();
                self.net.dhcp_check(id);
            }
            (message::ACK, Rebooting | Rebinding | Renewing) => {
                dhcp.ip = reply.ip();
                dhcp.lease = reply.lease();
                if let Some(server) = reply.option_ip(option::SERVER_ID) {
                    dhcp.server = server;
                }
                self.dhcp_bind(id);
            }
            (message::NAK, Rebooting | Requesting | Rebinding | Renewing) => {
                self.net.dhcp_back_off(id);
            }
            _ => return Err(Discard::Unsupported),
        }
        Ok(())
    }

    /// Gives the interface the address of the lease.
    fn dhcp_bind(&mut self, id: InterfaceId) {
        let now = self.net.now;
        let Some(dhcp) = self.net.dhcp(id) else {
            return;
        };
        // A server that wants a renewal at once would keep both sides busy.
        let after = |time: Option<Duration>| time.map(|time| now + time.max(MIN_RENEWAL));
        dhcp.renew_at = after(dhcp.lease.renewal);
        dhcp.rebind_at = after(dhcp.lease.rebinding);
        dhcp.expires_at = after(dhcp.lease.duration);
        dhcp.retry_at = None;
        dhcp.set_state(DhcpState::Bound);
        let ip = dhcp.ip;
        let netmask = match dhcp.lease.netmask {
            None | Some(Ipv4Addr::UNSPECIFIED) => class_mask(ip),
            Some(netmask) => netmask,
        };
        let gateway = match dhcp.lease.gateway {
            None | Some(Ipv4Addr::UNSPECIFIED) => {
                Ipv4Addr::from_bits(ip.to_bits() & netmask.to_bits() | 1)
            }
            Some(gateway) => gateway,
        };
        self.set_addresses(
            id,
            Addresses {
                ip,
                netmask,
                gateway,
            },
        );
        self.set_up(id, true);
    }

    #[doc(alias = "dhcp_fine_tmr")]
    #[doc(alias = "dhcp_coarse_tmr")]
    pub(crate) fn dhcp_poll(&mut self) {
        let now = self.net.now;
        for index in 0..self.net.interfaces.len() {
            let interface = &mut self.net.interfaces[index];
            let id = interface.id;
            let Some(dhcp) = &mut interface.dhcp else {
                continue;
            };
            if dhcp.rebind_at.is_some_and(|at| at <= now) {
                self.net.dhcp_rebind(id);
            } else if dhcp.renew_at.is_some_and(|at| at <= now) {
                self.net.dhcp_renew(id);
            } else if dhcp.retry_at.is_some_and(|at| at <= now) {
                dhcp.retry_at = None;
                self.dhcp_timeout(id);
            }
        }
    }

    fn dhcp_timeout(&mut self, id: InterfaceId) {
        use DhcpState::*;
        let now = self.net.now;
        let Some(dhcp) = self.net.dhcp(id) else {
            return;
        };
        let is_valid = dhcp.expires_at.is_some_and(|at| now < at);
        match (dhcp.state, dhcp.tries) {
            (BackingOff | Selecting, _) => {
                // A refused lease no longer belongs to this host.
                if dhcp.state == BackingOff {
                    self.set_addresses(id, Addresses::NONE);
                    self.set_up(id, false);
                }
                self.net.dhcp_discover(id);
            }
            (Requesting, 0..=5) => self.net.dhcp_select(id),
            (Rebinding, 0..=8) => self.net.dhcp_rebind(id),
            (Rebinding, _) if is_valid => self.net.dhcp_rebind(id),
            (Requesting | Rebinding, _) => {
                self.set_addresses(id, Addresses::NONE);
                self.set_up(id, false);
                self.net.dhcp_discover(id);
            }
            (Checking, 0..=1) => self.net.dhcp_check(id),
            (Checking, _) => self.dhcp_bind(id),
            (Renewing, _) => self.net.dhcp_renew(id),
            _ => {}
        }
    }

    pub(crate) fn dhcp_deadline(&self) -> Option<Duration> {
        let clients = self.net.interfaces.iter().filter_map(|i| i.dhcp.as_ref());
        clients
            .flat_map(|dhcp| [dhcp.retry_at, dhcp.renew_at, dhcp.rebind_at])
            .flatten()
            .min()
    }
}

/// Shortest time between two renewals.
#[doc(alias = "DHCP_COARSE_TIMER_SECS")]
const MIN_RENEWAL: Duration = Duration::from_secs(60);

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    const MAC: MacAddress = MacAddress([0, 9, 0xbf, 1, 2, 3]);

    fn reply(options: &[u8]) -> Vec<u8> {
        let mut data = vec![0; OPTIONS];
        data[0] = message::BOOT_REPLY;
        data[4..8].copy_from_slice(&7u32.to_be_bytes());
        data[16..20].copy_from_slice(&[192, 168, 1, 77]);
        data[HARDWARE_ADDRESS..][..6].copy_from_slice(&MAC.0);
        data[COOKIE..].copy_from_slice(&MAGIC);
        data.extend_from_slice(options);
        data
    }

    #[test]
    fn writes_requests_like_a_bootp_client() {
        let extra = Extra {
            max_message_size: true,
            parameters: true,
            ..Extra::default()
        };
        let ip = Ipv4Addr::UNSPECIFIED;
        let data = request(message::DISCOVER, 0x0102_0304, ip, MAC, extra);
        assert_eq!(data.len(), OPTIONS + MIN_OPTIONS_LEN);
        assert_eq!(data[..8], [1, 1, 6, 0, 1, 2, 3, 4]);
        assert_eq!(data[28..34], MAC.0);
        let options = [
            0x63, 0x82, 0x53, 0x63, 53, 1, 1, 57, 2, 2, 64, 55, 4, 1, 3, 28, 6, 255, 0,
        ];
        assert_eq!(data[COOKIE..][..options.len()], options);
    }

    #[test]
    fn reads_a_lease() {
        let data = reply(&[
            53, 1, 5, 0, 51, 4, 0, 0, 0x0e, 0x10, 1, 4, 255, 255, 255, 0, 3, 8, 192, 168, 1, 1,
            192, 168, 1, 2, 6, 4, 192, 168, 1, 53, 255,
        ]);
        let reply = Reply::parse(&data, MAC, 7).unwrap();
        assert_eq!(reply.option(option::MESSAGE_TYPE), Some(&[5][..]));
        assert_eq!(reply.ip(), Ipv4Addr::new(192, 168, 1, 77));
        let lease = reply.lease();
        assert_eq!(lease.netmask, Some(Ipv4Addr::new(255, 255, 255, 0)));
        assert_eq!(lease.gateway, Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(lease.dns, [Some(Ipv4Addr::new(192, 168, 1, 53)), None]);
        assert_eq!(lease.duration, Some(Duration::from_secs(3600)));
        assert_eq!(lease.renewal, Some(Duration::from_secs(1800)));
        assert_eq!(lease.rebinding, Some(Duration::from_secs(3150)));
    }

    #[test]
    fn a_lease_can_last_forever() {
        let data = reply(&[51, 4, 255, 255, 255, 255]);
        let lease = Reply::parse(&data, MAC, 7).unwrap().lease();
        assert_eq!((lease.duration, lease.renewal), (None, None));
    }

    #[test]
    fn follows_overloaded_fields() {
        let mut data = reply(&[52, 1, 3, 255]);
        data[SERVER_NAME..][..3].copy_from_slice(&[53, 1, 2]);
        data[FILE..][..6].copy_from_slice(&[54, 4, 10, 0, 0, 1]);
        let reply = Reply::parse(&data, MAC, 7).unwrap();
        assert_eq!(reply.option(option::MESSAGE_TYPE), Some(&[2][..]));
        let server = reply.option_ip(option::SERVER_ID);
        assert_eq!(server, Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(reply.option(option::ROUTER), None);
    }

    #[test]
    fn options_never_run_past_the_message() {
        for options in [
            &[][..],
            &[53],
            &[53, 1],
            &[53, 200, 1],
            &[0, 0, 0],
            &[255, 53, 1, 5],
            &[52, 1],
            &[52, 0, 255],
            &[52, 1, 9],
        ] {
            let data = reply(options);
            let reply = Reply::parse(&data, MAC, 7).unwrap();
            assert_eq!(reply.option(option::MESSAGE_TYPE), None, "{options:?}");
        }
        let data = reply(&[3, 2, 1, 1, 6, 3, 1, 1, 1, 51, 0]);
        assert_eq!(
            Reply::parse(&data, MAC, 7).unwrap().lease(),
            Lease::default()
        );
    }

    #[test]
    fn checks_the_fixed_part() {
        let data = reply(&[53, 1, 5]);
        let parse = |data: &[u8]| Reply::parse(data, MAC, 7).map(|_| ());
        for len in 0..OPTIONS {
            assert_eq!(parse(&data[..len]), Err(Discard::Truncated));
        }
        for (offset, reason) in [
            (0, Discard::Malformed),
            (COOKIE, Discard::Malformed),
            (4, Discard::NotForUs),
            (HARDWARE_ADDRESS, Discard::NotForUs),
        ] {
            let mut bad = data.clone();
            bad[offset] ^= 0x40;
            assert_eq!(parse(&bad), Err(reason));
        }
    }
}
