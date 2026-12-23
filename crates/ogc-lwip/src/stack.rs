// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::fmt;
use core::time::Duration;

use crate::arp::ArpTable;
use crate::interface::Medium;
use crate::ip::Reassembly;
use crate::raw::RawPcb;
use crate::socket::SocketState;
use crate::stats::Stats;
use crate::table::Table;
use crate::tcp::Tcp;
use crate::udp::UdpPcb;
use crate::wire::EthernetHeader;
use crate::{Config, Discard, Interface, InterfaceId, Packet, Random};

/// Everything below the transport protocols.
pub(crate) struct Net {
    pub config: Config,
    pub now: Duration,
    pub interfaces: Vec<Interface>,
    pub next_interface: u8,
    pub default_interface: Option<InterfaceId>,
    pub arp: ArpTable,
    pub reassembly: Reassembly,
    pub next_ip_id: u16,
    pub outgoing: VecDeque<(InterfaceId, Packet)>,
    pub loopback: VecDeque<(InterfaceId, Packet)>,
    pub random: Box<dyn Random + Send>,
    pub stats: Stats,
}

impl Net {
    /// Whether the queues take another packet.
    pub fn has_room(&self) -> bool {
        self.outgoing.len().max(self.loopback.len()) < self.config.outgoing_frames
    }
}

/// State of the network.
pub struct Stack {
    pub(crate) net: Net,
    pub(crate) tcp: Tcp,
    pub(crate) udp: Table<UdpPcb>,
    pub(crate) raw: Table<RawPcb>,
    pub(crate) sockets: Table<SocketState>,
    next_arp_tick: Duration,
    next_reassembly_tick: Duration,
}

/// Whether a periodic timer has run out. A late call counts once, so that a pause
/// does not end every connection at once.
fn is_due(deadline: &mut Duration, now: Duration, period: Duration) -> bool {
    if now < *deadline {
        return false;
    }
    *deadline += period;
    if *deadline <= now {
        *deadline = now + period;
    }
    true
}

impl Stack {
    #[doc(alias = "ARP_TMR_INTERVAL")]
    const ARP_INTERVAL: Duration = Duration::from_secs(5);
    #[doc(alias = "IP_REASS_TMO")]
    const REASSEMBLY_INTERVAL: Duration = Duration::from_secs(1);

    /// Creates a stack without interfaces.
    #[doc(alias = "etharp_init")]
    #[doc(alias = "ip_init")]
    #[doc(alias = "netif_init")]
    #[doc(alias = "raw_init")]
    #[doc(alias = "stats_init")]
    #[doc(alias = "tcp_init")]
    #[doc(alias = "udp_init")]
    pub fn new(config: Config, random: impl Random + Send + 'static) -> Self {
        let mut random = Box::new(random);
        Self {
            tcp: Tcp::new(&config, random.next_u32()),
            udp: Table::new(config.udp_ports),
            raw: Table::new(config.raw_handles),
            sockets: Table::new(config.sockets),
            net: Net {
                config,
                now: Duration::ZERO,
                interfaces: Vec::new(),
                next_interface: 0,
                default_interface: None,
                arp: ArpTable::default(),
                reassembly: Reassembly::default(),
                next_ip_id: 0,
                outgoing: VecDeque::new(),
                loopback: VecDeque::new(),
                random,
                stats: Stats::default(),
            },
            next_arp_tick: Duration::ZERO,
            next_reassembly_tick: Duration::ZERO,
        }
    }

    pub fn stats(&self) -> &Stats {
        &self.net.stats
    }

    /// Handles a frame that an Ethernet interface received.
    ///
    /// The error says why the frame was dropped. It is counted in the statistics
    /// and needs no reaction.
    #[doc(alias = "netif_input")]
    pub fn receive(&mut self, id: InterfaceId, mut frame: Packet) -> Result<(), Discard> {
        let Some(interface) = self.net.interface(id) else {
            return Err(Discard::NotForUs);
        };
        let Medium::Ethernet(mac) = interface.medium else {
            return Err(Discard::Unsupported);
        };
        self.net.stats.link.received += 1;
        let result = EthernetHeader::parse(&frame).and_then(|header| {
            frame.pull(EthernetHeader::LEN)?;
            Ok(header)
        });
        let result = match result {
            Ok(header) => match header.kind {
                EthernetHeader::IPV4 => {
                    self.net.arp_learn(id, header.source, &frame);
                    return self.ip_input(id, frame);
                }
                EthernetHeader::ARP => self.net.arp_input(id, mac, &frame),
                _ => Err(Discard::Unsupported),
            },
            Err(reason) => Err(reason),
        };
        result.inspect_err(|reason| self.net.stats.link.count_discard(*reason))
    }

    /// Takes the next frame that an Ethernet interface has to send.
    pub fn next_frame(&mut self, id: InterfaceId) -> Option<Packet> {
        let outgoing = &mut self.net.outgoing;
        let index = outgoing
            .iter()
            .position(|(interface, _)| *interface == id)?;
        outgoing.remove(index).map(|(_, frame)| frame)
    }

    /// Runs the timers. `now` is the time since any fixed point.
    #[doc(alias = "etharp_tmr")]
    #[doc(alias = "ip_reass_tmr")]
    pub fn poll(&mut self, now: Duration) {
        self.net.now = now;
        // Packets that these packets cause wait for the next call.
        for _ in 0..self.net.loopback.len() {
            if let Some((id, packet)) = self.net.loopback.pop_front() {
                // The statistics have the reason.
                let _ = self.ip_input(id, packet);
            }
        }
        self.tcp_poll();
        self.dhcp_poll();
        if is_due(&mut self.next_arp_tick, now, Self::ARP_INTERVAL) {
            self.net.arp.tick(self.net.config.arp_max_age);
        }
        let interval = Self::REASSEMBLY_INTERVAL;
        if is_due(&mut self.next_reassembly_tick, now, interval) {
            self.net.reassembly.tick();
        }
    }

    pub(crate) fn tcp_poll(&mut self) {
        let interval = Tcp::FAST_INTERVAL;
        if is_due(&mut self.tcp.next_tick, self.net.now, interval) {
            self.tcp.tick(&mut self.net);
        }
        self.tcp.output(&mut self.net);
    }

    /// Time of the next [`poll`](Self::poll) that has something to do, if no frame
    /// arrives before.
    #[doc(alias = "tcp_timer_needed")]
    pub fn next_deadline(&self) -> Option<Duration> {
        if !self.net.loopback.is_empty() {
            return Some(self.net.now);
        }
        let tcp = (!self.tcp.is_empty()).then_some(self.tcp.next_tick);
        let arp = (!self.net.arp.is_empty()).then_some(self.next_arp_tick);
        let reassembly = self.net.reassembly.is_active();
        let reassembly = reassembly.then_some(self.next_reassembly_tick);
        let dhcp = self.dhcp_deadline();
        [tcp, arp, reassembly, dhcp].into_iter().flatten().min()
    }
}

impl fmt::Debug for Stack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stack")
            .field("interfaces", &self.net.interfaces)
            .field("tcp", &self.tcp)
            .field("udp", &self.udp)
            .field("raw", &self.raw)
            .finish_non_exhaustive()
    }
}
