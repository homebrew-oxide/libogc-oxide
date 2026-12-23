// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use core::net::Ipv4Addr;

use crate::addr::{MacAddress, same_network};
use crate::dhcp::Dhcp;
use crate::stack::{Net, Stack};

bitflags::bitflags! {
    /// State of an interface.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct InterfaceFlags: u8 {
        /// The interface is in use.
        #[doc(alias = "NETIF_FLAG_UP")]
        const UP = 0x01;
        /// The network has a broadcast address.
        #[doc(alias = "NETIF_FLAG_BROADCAST")]
        const BROADCAST = 0x02;
        #[doc(alias = "NETIF_FLAG_POINTTOPOINT")]
        const POINT_TO_POINT = 0x04;
        /// The address comes from a DHCP server.
        #[doc(alias = "NETIF_FLAG_DHCP")]
        const DHCP = 0x08;
        /// The cable is connected.
        #[doc(alias = "NETIF_FLAG_LINK_UP")]
        const LINK_UP = 0x10;
    }
}

/// Handle of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InterfaceId(pub(crate) u8);

/// Addresses of an interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Addresses {
    pub ip: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub gateway: Ipv4Addr,
}

impl Addresses {
    pub const NONE: Self = Self {
        ip: Ipv4Addr::UNSPECIFIED,
        netmask: Ipv4Addr::UNSPECIFIED,
        gateway: Ipv4Addr::UNSPECIFIED,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Medium {
    Ethernet(MacAddress),
    Loopback,
}

/// Network interface.
#[doc(alias = "netif")]
#[derive(Debug)]
pub struct Interface {
    pub(crate) id: InterfaceId,
    pub(crate) name: [u8; 2],
    pub(crate) medium: Medium,
    pub(crate) addresses: Addresses,
    pub(crate) mtu: usize,
    pub(crate) flags: InterfaceFlags,
    pub(crate) dhcp: Option<Dhcp>,
}

impl Interface {
    pub fn id(&self) -> InterfaceId {
        self.id
    }

    pub fn addresses(&self) -> Addresses {
        self.addresses
    }

    /// Hardware address, if the interface has one.
    pub fn mac(&self) -> Option<MacAddress> {
        match self.medium {
            Medium::Ethernet(mac) => Some(mac),
            Medium::Loopback => None,
        }
    }

    pub fn flags(&self) -> InterfaceFlags {
        self.flags
    }

    #[doc(alias = "netif_is_up")]
    pub fn is_up(&self) -> bool {
        self.flags.contains(InterfaceFlags::UP)
    }

    /// Largest IP packet that the interface sends in one piece.
    pub fn mtu(&self) -> usize {
        self.mtu
    }

    /// State of the DHCP client, if one runs.
    pub fn dhcp(&self) -> Option<&Dhcp> {
        self.dhcp.as_ref()
    }

    /// Whether packets to the address go to every host in this network.
    #[doc(alias = "ip_addr_isbroadcast")]
    pub fn is_broadcast(&self, address: Ipv4Addr) -> bool {
        let Addresses { ip, netmask, .. } = self.addresses;
        if address.is_broadcast() || address.is_unspecified() {
            return true;
        }
        let host = !netmask.to_bits();
        self.flags.contains(InterfaceFlags::BROADCAST)
            && address != ip
            && same_network(address, ip, netmask)
            && address.to_bits() & host == host
    }

    pub(crate) fn is_in_network(&self, address: Ipv4Addr) -> bool {
        same_network(address, self.addresses.ip, self.addresses.netmask)
    }
}

impl Net {
    pub(crate) fn interface(&self, id: InterfaceId) -> Option<&Interface> {
        self.interfaces.iter().find(|interface| interface.id == id)
    }

    pub(crate) fn interface_mut(&mut self, id: InterfaceId) -> Option<&mut Interface> {
        self.interfaces
            .iter_mut()
            .find(|interface| interface.id == id)
    }
}

impl Stack {
    fn add(&mut self, name: [u8; 2], medium: Medium, flags: InterfaceFlags) -> InterfaceId {
        let net = &mut self.net;
        let id = InterfaceId(net.next_interface);
        net.next_interface = net.next_interface.wrapping_add(1);
        net.interfaces.push(Interface {
            id,
            name,
            medium,
            addresses: Addresses::NONE,
            mtu: if medium == Medium::Loopback { 0 } else { 1500 },
            flags,
            dhcp: None,
        });
        id
    }

    /// Adds an Ethernet interface. It has no address and is not up yet.
    #[doc(alias = "netif_add")]
    #[doc(alias = "bba_create")]
    pub fn add_ethernet(&mut self, mac: MacAddress) -> InterfaceId {
        let flags = InterfaceFlags::BROADCAST;
        self.add(*b"e0", Medium::Ethernet(mac), flags)
    }

    /// Adds the interface that sends packets to 127.0.0.1 back to this host.
    #[doc(alias = "loopif_init")]
    pub fn add_loopback(&mut self) -> InterfaceId {
        let id = self.add(*b"lo", Medium::Loopback, InterfaceFlags::UP);
        self.set_addresses(
            id,
            Addresses {
                ip: Ipv4Addr::LOCALHOST,
                netmask: Ipv4Addr::new(255, 0, 0, 0),
                gateway: Ipv4Addr::LOCALHOST,
            },
        );
        id
    }

    /// Removes an interface.
    #[doc(alias = "netif_remove")]
    pub fn remove_interface(&mut self, id: InterfaceId) {
        if let Some(old) = self.interface(id).map(|i| i.addresses.ip) {
            self.tcp_address_changed(old, Ipv4Addr::UNSPECIFIED);
        }
        let net = &mut self.net;
        net.interfaces.retain(|interface| interface.id != id);
        if net.default_interface == Some(id) {
            net.default_interface = None;
        }
    }

    pub fn interface(&self, id: InterfaceId) -> Option<&Interface> {
        self.net.interface(id)
    }

    pub fn interfaces(&self) -> &[Interface] {
        &self.net.interfaces
    }

    /// Finds an interface by its name, such as `e00`: two letters, and the number
    /// that says how many interfaces were added before.
    #[doc(alias = "netif_find")]
    pub fn find_interface(&self, name: &str) -> Option<&Interface> {
        let (letters, number) = name.as_bytes().split_first_chunk::<2>()?;
        let number = core::str::from_utf8(number).ok()?.parse().ok()?;
        let interface = self.interface(InterfaceId(number))?;
        (interface.name == *letters).then_some(interface)
    }

    /// Sets the interface for packets that no other interface has a network for.
    #[doc(alias = "netif_set_default")]
    pub fn set_default_interface(&mut self, id: InterfaceId) {
        self.net.default_interface = Some(id);
    }

    /// Interface for packets that no other interface has a network for.
    #[doc(alias = "netif_default")]
    pub fn default_interface(&self) -> Option<&Interface> {
        self.interface(self.net.default_interface?)
    }

    /// Sets all addresses of an interface. TCP connections that use an address
    /// that goes away are aborted.
    #[doc(alias = "netif_set_addr")]
    pub fn set_addresses(&mut self, id: InterfaceId, addresses: Addresses) {
        self.set_ip(id, addresses.ip);
        self.set_netmask(id, addresses.netmask);
        self.set_gateway(id, addresses.gateway);
    }

    /// Sets the address of an interface. TCP connections that use the old one are
    /// aborted.
    #[doc(alias = "netif_set_ipaddr")]
    pub fn set_ip(&mut self, id: InterfaceId, ip: Ipv4Addr) {
        let Some(old) = self.interface(id).map(|i| i.addresses.ip) else {
            return;
        };
        if old != ip && !old.is_unspecified() {
            self.tcp_address_changed(old, ip);
        }
        if let Some(interface) = self.net.interface_mut(id) {
            interface.addresses.ip = ip;
        }
    }

    #[doc(alias = "netif_set_netmask")]
    pub fn set_netmask(&mut self, id: InterfaceId, netmask: Ipv4Addr) {
        if let Some(interface) = self.net.interface_mut(id) {
            interface.addresses.netmask = netmask;
        }
    }

    #[doc(alias = "netif_set_gw")]
    pub fn set_gateway(&mut self, id: InterfaceId, gateway: Ipv4Addr) {
        if let Some(interface) = self.net.interface_mut(id) {
            interface.addresses.gateway = gateway;
        }
    }

    /// Starts or stops the use of an interface.
    #[doc(alias = "netif_set_up")]
    #[doc(alias = "netif_set_down")]
    pub fn set_up(&mut self, id: InterfaceId, up: bool) {
        if let Some(interface) = self.net.interface_mut(id) {
            interface.flags.set(InterfaceFlags::UP, up);
        }
    }

    /// Records whether the cable is connected.
    pub fn set_link_up(&mut self, id: InterfaceId, up: bool) {
        if let Some(interface) = self.net.interface_mut(id) {
            interface.flags.set(InterfaceFlags::LINK_UP, up);
        }
    }
}
