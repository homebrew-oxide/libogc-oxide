// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! TCP connections.

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::net::{Ipv4Addr, SocketAddrV4};
use core::time::Duration;

use crate::checksum::transport_checksum;
use crate::ip::{Envelope, Settings, SocketOptions};
use crate::stack::{Net, Stack};
use crate::table::Table;
use crate::udp::UNSPECIFIED;
use crate::wire::{Ipv4Header, Seq, TcpFlags, TcpHeader, protocol};
use crate::{Config, Discard, Error, InterfaceId, Layer, Packet};

/// Handle of a TCP connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TcpId(pub(crate) u32);

/// Handle of a port that accepts TCP connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerId(pub(crate) u32);

/// State of a TCP connection.
#[doc(alias = "tcp_state")]
#[doc(alias = "tcp_debug_print_state")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum TcpState {
    #[doc(alias = "CLOSED")]
    Closed = 0,
    #[doc(alias = "LISTEN")]
    Listen = 1,
    #[doc(alias = "SYN_SENT")]
    SynSent = 2,
    #[doc(alias = "SYN_RCVD")]
    SynReceived = 3,
    #[doc(alias = "ESTABLISHED")]
    Established = 4,
    #[doc(alias = "FIN_WAIT_1")]
    FinWait1 = 5,
    #[doc(alias = "FIN_WAIT_2")]
    FinWait2 = 6,
    #[doc(alias = "CLOSE_WAIT")]
    CloseWait = 7,
    #[doc(alias = "CLOSING")]
    Closing = 8,
    #[doc(alias = "LAST_ACK")]
    LastAck = 9,
    #[doc(alias = "TIME_WAIT")]
    TimeWait = 10,
}

/// How important a connection is when there is no room for another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TcpPriority(u8);

impl TcpPriority {
    #[doc(alias = "TCP_PRIO_MIN")]
    pub const MIN: Self = Self(1);
    #[doc(alias = "TCP_PRIO_NORMAL")]
    pub const NORMAL: Self = Self(64);
    #[doc(alias = "TCP_PRIO_MAX")]
    pub const MAX: Self = Self(127);

    /// The value is limited to the range from `MIN` to `MAX`.
    pub const fn new(value: u8) -> Self {
        match value {
            0 => Self::MIN,
            1..=127 => Self(value),
            _ => Self::MAX,
        }
    }
}

const fn ticks(time: Duration) -> u32 {
    (time.as_millis() / Tcp::SLOW_INTERVAL.as_millis()) as u32
}

#[doc(alias = "TCP_FIN_WAIT_TIMEOUT")]
const FIN_WAIT_TIMEOUT: u32 = ticks(Duration::from_secs(20));
#[doc(alias = "TCP_SYN_RCVD_TIMEOUT")]
const SYN_RECEIVED_TIMEOUT: u32 = ticks(Duration::from_secs(20));
/// Twice the time that a segment may live in the network.
#[doc(alias = "TCP_MSL")]
const TIME_WAIT_TIMEOUT: u32 = ticks(Duration::from_secs(2 * 60));
/// Retransmission timeouts that segments after a gap are kept.
#[doc(alias = "TCP_OOSEQ_TIMEOUT")]
const OUT_OF_ORDER_TIMEOUT: u32 = 6;
#[doc(alias = "TCP_KEEPDEFAULT")]
const KEEP_ALIVE_IDLE: Duration = Duration::from_secs(7200);
#[doc(alias = "TCP_KEEPINTVL")]
const KEEP_ALIVE_INTERVAL: Duration = Duration::from_secs(75);
#[doc(alias = "TCP_KEEPCNT")]
const KEEP_ALIVE_COUNT: u32 = 9;
const FIRST_TIMEOUT: u32 = ticks(Duration::from_secs(3));
/// Smallest segment size that a peer can ask for. Less would make the headers
/// larger than the data.
const MIN_MSS: u16 = 48;
#[doc(alias = "tcp_backoff")]
const BACKOFF: [u8; 13] = [1, 2, 3, 4, 5, 6, 7, 7, 7, 7, 7, 7, 7];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ack {
    None,
    /// Goes out with the next data, or when the fast timer runs.
    #[doc(alias = "TF_ACK_DELAY")]
    Delayed,
    #[doc(alias = "TF_ACK_NOW")]
    Now,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    User,
    /// Waits to be accepted.
    Listener(u32),
    /// Closed by the user, but not by the peer yet.
    Nobody,
}

/// Piece of the stream, with room for the headers.
#[doc(alias = "tcp_seg")]
#[derive(Debug)]
struct Segment {
    seq: Seq,
    flags: TcpFlags,
    mss: Option<u16>,
    data: Packet,
}

impl Segment {
    fn control(seq: Seq, flags: TcpFlags, mss: Option<u16>) -> Self {
        Self {
            seq,
            flags,
            mss,
            data: Packet::new(Layer::Transport, 0),
        }
    }

    /// Sequence number after the segment.
    #[doc(alias = "TCP_TCPLEN")]
    fn end(&self) -> Seq {
        let control = self.flags.intersects(TcpFlags::SYN | TcpFlags::FIN);
        self.seq + self.data.len() as u32 + u32::from(control)
    }

    /// Cuts data from the front into an own segment.
    fn split_front(&mut self, len: usize) -> Self {
        let front = Self {
            seq: self.seq,
            flags: TcpFlags::empty(),
            mss: None,
            data: Packet::from_slice(Layer::Transport, &self.data[..len]),
        };
        self.skip(len);
        front
    }

    /// Removes up to `len` bytes from the front.
    fn skip(&mut self, len: usize) {
        let len = len.min(self.data.len());
        // Never more than there is.
        let _ = self.data.pull(len);
        self.seq = self.seq + len as u32;
    }
}

/// Segment that just arrived.
struct Incoming {
    header: TcpHeader,
    local: SocketAddrV4,
    remote: SocketAddrV4,
    data: Packet,
}

impl Incoming {
    fn parse(ip: &Ipv4Header, mut packet: Packet) -> Result<Self, Discard> {
        packet.pull(ip.header_len)?;
        let (header, len) = TcpHeader::parse(&packet)?;
        if transport_checksum(&packet, ip.source, ip.destination, protocol::TCP) != 0 {
            return Err(Discard::Checksum);
        }
        packet.pull(len)?;
        Ok(Self {
            header,
            local: SocketAddrV4::new(ip.destination, header.destination),
            remote: SocketAddrV4::new(ip.source, header.source),
            data: packet,
        })
    }

    fn has(&self, flag: TcpFlags) -> bool {
        self.header.flags.contains(flag)
    }

    fn len(&self) -> u32 {
        self.data.len() as u32 + u32::from(self.has(TcpFlags::SYN) || self.has(TcpFlags::FIN))
    }

    fn end(&self) -> Seq {
        self.header.seq + self.len()
    }

    fn reset_sender(&self, net: &mut Net) {
        let Self { local, remote, .. } = *self;
        send_reset(net, self.header.ack, self.end(), local, remote);
    }
}

fn send(
    net: &mut Net,
    header: &TcpHeader,
    data: &[u8],
    source: Ipv4Addr,
    destination: Ipv4Addr,
    settings: &Settings,
) {
    let mut packet = Packet::from_slice(Layer::Transport, data);
    header.write(packet.push_header(header.header_len()));
    let sum = transport_checksum(&packet, source, destination, protocol::TCP);
    packet[16..18].copy_from_slice(&sum.to_be_bytes());
    net.stats.tcp.sent += 1;
    let envelope = Envelope {
        source,
        destination,
        protocol: protocol::TCP,
        ttl: settings.ttl,
        tos: settings.tos,
    };
    // A packet that is lost here is sent again like one that the network lost.
    let _ = net.ip_output(packet, envelope);
}

#[doc(alias = "tcp_rst")]
fn send_reset(net: &mut Net, seq: Seq, ack: Seq, local: SocketAddrV4, remote: SocketAddrV4) {
    let header = TcpHeader {
        source: local.port(),
        destination: remote.port(),
        seq,
        ack,
        flags: TcpFlags::RST | TcpFlags::ACK,
        window: net.config.tcp_window,
        mss: None,
    };
    let settings = Settings::new(net.config.ttl);
    send(net, &header, &[], *local.ip(), *remote.ip(), &settings);
}

#[doc(alias = "tcp_pcb")]
#[derive(Debug)]
struct Pcb {
    settings: Settings,
    owner: Owner,
    state: TcpState,
    error: Option<Error>,
    priority: TcpPriority,
    local: SocketAddrV4,
    remote: SocketAddrV4,
    no_delay: bool,

    received: VecDeque<Packet>,
    /// The peer sends nothing after what is in `received`.
    #[doc(alias = "TF_GOT_FIN")]
    end_of_stream: bool,
    ack: Ack,
    next_received: Seq,
    receive_window: u16,
    /// Sorted by sequence number. The segments may overlap.
    out_of_order: Vec<Segment>,

    /// Tick of the last segment from the peer.
    last_activity: u32,
    keep_alive_idle: Duration,
    probes: u32,

    mss: u16,
    /// Slow timer ticks since the last transmission.
    ticks_since_send: u32,
    /// Tick and sequence number of the segment whose round trip is measured.
    round_trip: Option<(u32, Seq)>,
    /// Round trip time in ticks, times 8.
    average: i32,
    /// Deviation of the round trip time in ticks, times 4.
    deviation: i32,
    timeout: u32,
    retransmissions: u8,
    #[doc(alias = "TF_INFR")]
    fast_recovery: bool,
    duplicate_acks: u8,
    congestion_window: u16,
    slow_start_threshold: u16,

    last_ack: Seq,
    next_sent: Seq,
    next_queued: Seq,
    send_window: u32,
    /// Sequence and ACK number of the last window update.
    window_update: (Seq, Seq),
    unsent: VecDeque<Segment>,
    unacked: VecDeque<Segment>,
}

/// What a segment did to a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Open,
    #[doc(alias = "TF_CLOSED")]
    Closed,
    #[doc(alias = "TF_RESET")]
    Reset,
}

impl Pcb {
    fn new(config: &Config, now: u32) -> Self {
        Self {
            settings: Settings::new(config.ttl),
            owner: Owner::User,
            state: TcpState::Closed,
            error: None,
            priority: TcpPriority::NORMAL,
            local: UNSPECIFIED,
            remote: UNSPECIFIED,
            no_delay: false,
            received: VecDeque::new(),
            end_of_stream: false,
            ack: Ack::None,
            next_received: Seq(0),
            receive_window: config.tcp_window,
            out_of_order: Vec::new(),
            last_activity: now,
            keep_alive_idle: KEEP_ALIVE_IDLE,
            probes: 0,
            mss: config.tcp_mss,
            ticks_since_send: 0,
            round_trip: None,
            average: 0,
            deviation: FIRST_TIMEOUT as i32,
            timeout: FIRST_TIMEOUT,
            retransmissions: 0,
            fast_recovery: false,
            duplicate_acks: 0,
            congestion_window: 1,
            slow_start_threshold: 0,
            last_ack: Seq(0),
            next_sent: Seq(0),
            next_queued: Seq(0),
            send_window: 0,
            window_update: (Seq(0), Seq(0)),
            unsent: VecDeque::new(),
            unacked: VecDeque::new(),
        }
    }

    /// Queues the first segment.
    fn start(&mut self, state: TcpState, flags: TcpFlags, seq: Seq) {
        self.state = state;
        self.last_ack = seq;
        self.next_sent = seq;
        self.next_queued = seq;
        self.window_update.1 = seq;
        self.queue_control(flags, Some(self.mss));
    }

    #[doc(alias = "tcp_send_ctrl")]
    fn queue_control(&mut self, flags: TcpFlags, mss: Option<u16>) {
        self.unsent
            .push_back(Segment::control(self.next_queued, flags, mss));
        self.next_queued = self.next_queued + 1;
    }

    fn is_active(&self) -> bool {
        !matches!(self.state, TcpState::Closed | TcpState::TimeWait)
    }

    /// Whether the connection is over, and only the user still has its handle.
    fn has_ended(&self) -> bool {
        self.state == TcpState::Closed && self.remote != UNSPECIFIED
    }

    fn idle_ticks(&self, now: u32) -> u32 {
        now.wrapping_sub(self.last_activity)
    }

    #[doc(alias = "tcp_ack")]
    fn acknowledge(&mut self) {
        self.ack = match self.ack {
            Ack::None => Ack::Delayed,
            Ack::Delayed | Ack::Now => Ack::Now,
        };
    }

    /// Room for more data from the user.
    fn send_space(&self, config: &Config) -> usize {
        let used = (self.next_queued - self.last_ack) as usize;
        let segments = self.unsent.len() + self.unacked.len();
        if segments >= config.tcp_segments {
            return 0;
        }
        usize::from(config.tcp_send_buffer).saturating_sub(used)
    }

    fn can_send(&self) -> bool {
        use TcpState::*;
        matches!(self.state, Established | CloseWait | SynSent | SynReceived)
    }

    /// Queues as much of the data as there is room for.
    #[doc(alias = "tcp_enqueue")]
    fn queue(&mut self, data: &[u8], config: &Config) -> usize {
        let mss = usize::from(self.mss);
        let mut rest = &data[..data.len().min(self.send_space(config))];
        let taken = rest.len();
        if let Some(last) = self.unsent.back_mut()
            && !last.flags.intersects(TcpFlags::SYN | TcpFlags::FIN)
        {
            let len = rest.len().min(mss.saturating_sub(last.data.len()));
            last.data.append(&rest[..len]);
            rest = &rest[len..];
            self.next_queued = self.next_queued + len as u32;
        }
        while !rest.is_empty() {
            if self.unsent.len() + self.unacked.len() >= config.tcp_segments {
                break;
            }
            let (data, later) = rest.split_at(rest.len().min(mss));
            self.unsent.push_back(Segment {
                seq: self.next_queued,
                flags: TcpFlags::empty(),
                mss: None,
                data: Packet::from_slice(Layer::Transport, data),
            });
            self.next_queued = self.next_queued + data.len() as u32;
            rest = later;
        }
        if let Some(last) = self.unsent.back_mut()
            && taken > rest.len()
        {
            last.flags |= TcpFlags::PSH;
        }
        taken - rest.len()
    }

    /// Takes the next segment that the windows allow.
    fn next_segment(&mut self) -> Option<Segment> {
        let window = self.send_window.min(self.congestion_window.into());
        let first = self.unsent.front_mut()?;
        let in_flight = first.seq - self.last_ack;
        let room = window.checked_sub(in_flight)? as usize;
        // Data from before the connection stood may exceed the peer's maximum.
        let mut len = first.data.len().min(self.mss.into());
        if len > room {
            if in_flight != 0 || room == 0 {
                return None;
            }
            len = room;
        }
        if len < first.data.len() {
            return Some(first.split_front(len));
        }
        self.unsent.pop_front()
    }

    #[doc(alias = "tcp_output")]
    fn output(&mut self, net: &mut Net, now: u32) {
        while net.has_room()
            && let Some(segment) = self.next_segment()
        {
            self.transmit(segment, net, now);
        }
        if self.ack == Ack::Now {
            self.ack = Ack::None;
            self.send_empty(self.next_sent, net);
        }
    }

    #[doc(alias = "tcp_output_segment")]
    fn transmit(&mut self, segment: Segment, net: &mut Net, now: u32) {
        let mut flags = segment.flags;
        if self.state != TcpState::SynSent {
            flags |= TcpFlags::ACK;
            self.ack = Ack::None;
        }
        let window = match self.receive_window {
            window if window < self.mss => 0,
            window => window,
        };
        let header = TcpHeader {
            source: self.local.port(),
            destination: self.remote.port(),
            seq: segment.seq,
            ack: self.next_received,
            flags,
            window,
            mss: segment.mss,
        };
        let (source, destination) = (*self.local.ip(), *self.remote.ip());
        send(
            net,
            &header,
            &segment.data,
            source,
            destination,
            &self.settings,
        );
        self.ticks_since_send = 0;
        // The answer to a repeated segment may belong to its first copy.
        if self.round_trip.is_none() && self.retransmissions == 0 {
            self.round_trip = Some((now, segment.seq));
        }
        if self.next_sent.is_before(segment.end()) {
            self.next_sent = segment.end();
        }
        let index = self
            .unacked
            .partition_point(|other| other.seq.is_before(segment.seq));
        self.unacked.insert(index, segment);
    }

    /// Sends a segment that has nothing but an ACK.
    fn send_empty(&self, seq: Seq, net: &mut Net) {
        let header = TcpHeader {
            source: self.local.port(),
            destination: self.remote.port(),
            seq,
            ack: self.next_received,
            flags: TcpFlags::ACK,
            window: self.receive_window,
            mss: None,
        };
        let (source, destination) = (*self.local.ip(), *self.remote.ip());
        send(net, &header, &[], source, destination, &self.settings);
    }

    fn halve_threshold(&mut self) {
        let window = self.send_window.min(self.congestion_window.into());
        self.slow_start_threshold = (window as u16 / 2).max(self.mss.saturating_mul(2));
    }

    fn count_retransmission(&mut self, net: &mut Net) {
        self.retransmissions = self.retransmissions.saturating_add(1);
        self.round_trip = None;
        net.stats.tcp.retransmitted += 1;
    }

    /// Queues everything again that the peer did not confirm.
    #[doc(alias = "tcp_rexmit_rto")]
    fn retransmit_all(&mut self, net: &mut Net) {
        self.count_retransmission(net);
        while let Some(segment) = self.unacked.pop_back() {
            self.unsent.push_front(segment);
        }
    }

    /// Queues the first segment again that the peer did not confirm.
    #[doc(alias = "tcp_rexmit")]
    fn retransmit_first(&mut self, net: &mut Net) {
        if let Some(segment) = self.unacked.pop_front() {
            self.count_retransmission(net);
            self.unsent.push_front(segment);
        }
    }

    fn measured_timeout(&self) -> u32 {
        ((self.average >> 3) + self.deviation).max(1) as u32
    }

    /// Runs every 500 ms. Returns whether the connection has to be given up.
    #[doc(alias = "tcp_slowtmr")]
    fn slow_tick(&mut self, net: &mut Net, now: u32) -> bool {
        let idle = self.idle_ticks(now);
        if self.state == TcpState::TimeWait {
            return idle > TIME_WAIT_TIMEOUT;
        }
        let limit = match self.state {
            TcpState::SynSent => net.config.tcp_connect_retries.min(net.config.tcp_retries),
            _ => net.config.tcp_retries,
        };
        if self.retransmissions >= limit {
            return true;
        }
        self.ticks_since_send = self.ticks_since_send.saturating_add(1);
        if self.ticks_since_send >= self.timeout {
            if !self.unacked.is_empty() {
                if self.state != TcpState::SynSent {
                    let step = usize::from(self.retransmissions).min(BACKOFF.len() - 1);
                    self.timeout = self.measured_timeout() << BACKOFF[step];
                }
                self.halve_threshold();
                self.congestion_window = self.mss;
                self.retransmit_all(net);
            } else if self.send_window == 0 {
                self.probe_window(net, now);
            }
        }
        if self.options(SocketOptions::KEEP_ALIVE)
            && matches!(self.state, TcpState::Established | TcpState::CloseWait)
        {
            let limit = self.keep_alive_idle + KEEP_ALIVE_COUNT * KEEP_ALIVE_INTERVAL;
            if idle > ticks(limit) {
                return true;
            }
            if idle > ticks(self.keep_alive_idle + self.probes * KEEP_ALIVE_INTERVAL) {
                self.send_keep_alive(net);
                self.probes += 1;
            }
        }
        if idle >= self.timeout.saturating_mul(OUT_OF_ORDER_TIMEOUT) {
            self.out_of_order.clear();
        }
        match self.state {
            TcpState::FinWait2 => idle > FIN_WAIT_TIMEOUT,
            TcpState::SynReceived => idle > SYN_RECEIVED_TIMEOUT,
            TcpState::LastAck => idle > TIME_WAIT_TIMEOUT,
            _ => false,
        }
    }

    fn options(&self, options: SocketOptions) -> bool {
        self.settings.options.contains(options)
    }

    /// Sends one byte into a closed window, so that the peer says when it opens.
    fn probe_window(&mut self, net: &mut Net, now: u32) {
        let segment = match self.unsent.front_mut() {
            Some(first) if first.data.len() > 1 => Some(first.split_front(1)),
            _ => self.unsent.pop_front(),
        };
        if let Some(segment) = segment {
            self.transmit(segment, net, now);
        }
    }

    #[doc(alias = "tcp_keepalive")]
    fn send_keep_alive(&self, net: &mut Net) {
        self.send_empty(self.next_sent - 1, net);
    }

    #[doc(alias = "tcp_parseopt")]
    fn apply_options(&mut self, segment: &Incoming) {
        if let Some(mss) = segment.header.mss {
            self.mss = self.mss.min(mss.max(MIN_MSS));
        }
    }

    #[doc(alias = "tcp_process")]
    fn process(&mut self, segment: Incoming, net: &mut Net, now: u32) -> Outcome {
        let TcpHeader { seq, ack, .. } = segment.header;
        if segment.has(TcpFlags::RST) {
            let valid = if self.state == TcpState::SynSent {
                segment.has(TcpFlags::ACK) && ack == self.next_sent
            } else {
                let last = self.next_received + u32::from(self.receive_window);
                seq.is_between(self.next_received, last)
            };
            return if valid { Outcome::Reset } else { Outcome::Open };
        }
        self.last_activity = now;
        self.probes = 0;
        match self.state {
            TcpState::SynSent => {
                self.finish_connect(&segment, net);
                return Outcome::Open;
            }
            TcpState::SynReceived => {
                if !segment.has(TcpFlags::ACK) {
                    return Outcome::Open;
                }
                if !ack.is_between(self.last_ack + 1, self.next_sent) {
                    segment.reset_sender(net);
                    return Outcome::Open;
                }
                self.state = TcpState::Established;
                self.receive(segment, net, now);
                self.congestion_window = self.mss;
            }
            _ if segment.has(TcpFlags::SYN) => {
                self.ack = Ack::Now;
                return Outcome::Open;
            }
            _ => self.receive(segment, net, now),
        }
        self.advance_state()
    }

    fn finish_connect(&mut self, segment: &Incoming, net: &mut Net) {
        let TcpHeader {
            seq, ack, window, ..
        } = segment.header;
        if !segment.has(TcpFlags::ACK) {
            return;
        }
        if !segment.has(TcpFlags::SYN) || ack != self.last_ack + 1 {
            segment.reset_sender(net);
            return;
        }
        self.next_received = seq + 1;
        self.last_ack = ack;
        self.next_sent = ack;
        self.send_window = window.into();
        self.window_update = (seq - 1, ack);
        self.state = TcpState::Established;
        // The first segment is the SYN, wherever it waits.
        if self.unacked.pop_front().is_none() {
            self.unsent.pop_front();
        }
        self.apply_options(segment);
        self.congestion_window = self.mss;
        self.retransmissions = 0;
        self.timeout = self.measured_timeout();
        self.acknowledge();
    }

    /// Changes the state after a FIN from either side is through.
    fn advance_state(&mut self) -> Outcome {
        use TcpState::*;
        let sent_all = self.last_ack == self.next_queued;
        self.state = match (self.state, self.end_of_stream, sent_all) {
            (Established, true, _) => CloseWait,
            (FinWait1, true, true) | (FinWait2, true, _) | (Closing, _, true) => TimeWait,
            (FinWait1, true, false) => Closing,
            (FinWait1, false, true) => FinWait2,
            (LastAck, _, true) => return Outcome::Closed,
            (state, _, _) => state,
        };
        if self.state == TimeWait {
            self.purge();
        }
        Outcome::Open
    }

    /// Drops the segments that are no longer needed. Received data stays.
    #[doc(alias = "tcp_pcb_purge")]
    fn purge(&mut self) {
        self.unsent.clear();
        self.unacked.clear();
        self.out_of_order.clear();
    }

    #[doc(alias = "tcp_receive")]
    fn receive(&mut self, segment: Incoming, net: &mut Net, now: u32) {
        if segment.has(TcpFlags::ACK) {
            self.receive_ack(&segment, net, now);
        }
        let first = self.next_received;
        let len = segment.len();
        let seq = segment.header.seq;
        if len == 0 {
            let window = u32::from(self.receive_window).max(1);
            if !seq.is_between(first, first + (window - 1)) {
                self.ack = Ack::Now;
            }
            return;
        }
        let window = u32::from(self.receive_window);
        let starts_too_late = !seq.is_before(first + window);
        if self.end_of_stream || !segment.end().is_after(first) || starts_too_late {
            self.ack = Ack::Now;
            return;
        }
        let in_order = !seq.is_after(first);
        let segment = Segment {
            seq,
            flags: segment.header.flags & TcpFlags::FIN,
            mss: None,
            data: segment.data,
        };
        if in_order {
            self.take(segment);
            self.take_waiting();
            if self.end_of_stream {
                self.ack = Ack::Now;
            } else {
                self.acknowledge();
            }
        } else {
            self.ack = Ack::Now;
            self.keep_out_of_order(segment, net.config.tcp_segments);
        }
    }

    /// Takes the part of a segment that is new.
    fn take(&mut self, mut segment: Segment) {
        segment.skip((self.next_received - segment.seq) as usize);
        self.next_received = segment.end();
        self.end_of_stream = segment.flags.contains(TcpFlags::FIN);
        // Nobody reads after the user closed the connection.
        if !segment.data.is_empty() && self.owner != Owner::Nobody {
            let len = u16::try_from(segment.data.len()).unwrap_or(u16::MAX);
            self.receive_window = self.receive_window.saturating_sub(len);
            self.received.push_back(segment.data);
        }
    }

    /// Takes the segments that a gap held back before.
    fn take_waiting(&mut self) {
        while !self.end_of_stream
            && let Some(first) = self.out_of_order.first()
            && !first.seq.is_after(self.next_received)
        {
            let segment = self.out_of_order.remove(0);
            if segment.end().is_after(self.next_received) {
                self.take(segment);
            }
        }
        if self.end_of_stream {
            self.out_of_order.clear();
        }
    }

    fn keep_out_of_order(&mut self, segment: Segment, limit: usize) {
        let has_room = self.out_of_order.len() < limit;
        let index = self
            .out_of_order
            .partition_point(|other| other.seq.is_before(segment.seq));
        match self.out_of_order.get_mut(index) {
            Some(other) if other.seq == segment.seq => {
                if segment.end().is_after(other.end()) {
                    *other = segment;
                }
            }
            _ if has_room => self.out_of_order.insert(index, segment),
            _ => {}
        }
    }

    fn receive_ack(&mut self, segment: &Incoming, net: &mut Net, now: u32) {
        let TcpHeader {
            seq, ack, window, ..
        } = segment.header;
        let window = u32::from(window);
        let (old_seq, old_ack) = self.window_update;
        let right_edge = old_seq + self.send_window;
        if old_seq.is_before(seq)
            || old_seq == seq && old_ack.is_before(ack)
            || old_ack == ack && window > self.send_window
        {
            self.send_window = window;
            self.window_update = (seq, ack);
        }
        if ack == self.last_ack {
            if self.send_window == 0 {
                // The peer is alive, so the probes may go on.
                if self.owner != Owner::Nobody {
                    self.retransmissions = 0;
                }
            } else if self.window_update.0 + self.send_window == right_edge
                && !self.unacked.is_empty()
            {
                self.duplicate_ack(net);
            }
        } else if ack.is_between(self.last_ack + 1, self.next_sent) {
            self.new_ack(ack);
            self.measure_round_trip(ack, now);
        }
    }

    fn duplicate_ack(&mut self, net: &mut Net) {
        self.duplicate_acks = self.duplicate_acks.saturating_add(1);
        if self.duplicate_acks < 3 {
            return;
        }
        if self.fast_recovery {
            self.congestion_window = self.congestion_window.saturating_add(self.mss);
        } else {
            self.retransmit_first(net);
            self.halve_threshold();
            self.congestion_window = self
                .slow_start_threshold
                .saturating_add(self.mss.saturating_mul(3));
            self.fast_recovery = true;
        }
    }

    fn new_ack(&mut self, ack: Seq) {
        if self.fast_recovery {
            self.fast_recovery = false;
            self.congestion_window = self.slow_start_threshold;
        }
        self.retransmissions = 0;
        self.timeout = self.measured_timeout();
        self.duplicate_acks = 0;
        self.last_ack = ack;
        let (window, mss) = (self.congestion_window, self.mss);
        let step = if window < self.slow_start_threshold {
            mss
        } else {
            (u32::from(mss) * u32::from(mss) / u32::from(window.max(1))) as u16
        };
        if let Some(window) = window.checked_add(step) {
            self.congestion_window = window;
        }
        for queue in [&mut self.unacked, &mut self.unsent] {
            while queue
                .front()
                .is_some_and(|segment| !segment.end().is_after(ack))
            {
                queue.pop_front();
            }
        }
        // A probe may have moved the start of a segment that waits.
        if let Some(first) = self.unsent.front_mut()
            && first.seq.is_before(ack)
        {
            first.skip((ack - first.seq) as usize);
        }
    }

    fn measure_round_trip(&mut self, ack: Seq, now: u32) {
        let Some((start, seq)) = self.round_trip else {
            return;
        };
        if !seq.is_before(ack) {
            return;
        }
        let time = now.wrapping_sub(start).min(i16::MAX as u32) as i32;
        let error = time - (self.average >> 3);
        self.average += error;
        self.deviation += error.abs() - (self.deviation >> 2);
        self.timeout = self.measured_timeout();
        self.round_trip = None;
    }

    #[doc(alias = "tcp_recved")]
    fn reopen_window(&mut self, len: usize, limit: u16) {
        let len = u16::try_from(len).unwrap_or(u16::MAX);
        self.receive_window = self.receive_window.saturating_add(len).min(limit);
        self.ack = match self.ack {
            Ack::None => Ack::Delayed,
            Ack::Delayed if self.receive_window >= limit / 2 => Ack::Now,
            ack => ack,
        };
    }
}

#[doc(alias = "tcp_pcb_listen")]
#[derive(Debug)]
struct Listener {
    settings: Settings,
    priority: TcpPriority,
    local: SocketAddrV4,
    backlog: usize,
}

#[derive(Debug)]
pub(crate) struct Tcp {
    /// Connections that have ended do not count for the limit of the configuration.
    pcbs: Table<Pcb>,
    listeners: Table<Listener>,
    /// Slow timer ticks.
    #[doc(alias = "tcp_ticks")]
    now: u32,
    pub next_tick: Duration,
    is_slow_tick: bool,
    last_port: u16,
}

fn overlap(a: SocketAddrV4, b: SocketAddrV4) -> bool {
    a.port() == b.port() && (a.ip().is_unspecified() || b.ip().is_unspecified() || a.ip() == b.ip())
}

impl Tcp {
    #[doc(alias = "TCP_TMR_INTERVAL")]
    #[doc(alias = "TCP_FAST_INTERVAL")]
    pub const FAST_INTERVAL: Duration = Duration::from_millis(250);
    #[doc(alias = "TCP_SLOW_INTERVAL")]
    const SLOW_INTERVAL: Duration = Duration::from_millis(500);
    #[doc(alias = "TCP_LOCAL_PORT_RANGE_START")]
    const FIRST_PORT: u16 = 4096;
    #[doc(alias = "TCP_LOCAL_PORT_RANGE_END")]
    const LAST_PORT: u16 = 0x7fff;

    pub fn new(config: &Config, random: u32) -> Self {
        let ports = u32::from(Self::LAST_PORT - Self::FIRST_PORT + 1);
        Self {
            pcbs: Table::new(usize::MAX),
            listeners: Table::new(config.tcp_listeners),
            now: 0,
            next_tick: Duration::ZERO,
            is_slow_tick: false,
            last_port: Self::FIRST_PORT + (random % ports) as u16,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pcbs.is_empty()
    }

    #[doc(alias = "tcp_tmr")]
    #[doc(alias = "tcp_fasttmr")]
    pub fn tick(&mut self, net: &mut Net) {
        for (_, pcb) in self.pcbs.iter_mut() {
            if pcb.ack == Ack::Delayed {
                pcb.ack = Ack::Now;
            }
        }
        self.is_slow_tick = !self.is_slow_tick;
        if !self.is_slow_tick {
            return;
        }
        self.now = self.now.wrapping_add(1);
        let mut expired = Vec::new();
        for (id, pcb) in self.pcbs.iter_mut() {
            if pcb.state != TcpState::Closed && pcb.slow_tick(net, self.now) {
                expired.push(id);
            }
        }
        for id in expired {
            self.finish(id, Some(Error::Aborted));
        }
    }

    pub fn output(&mut self, net: &mut Net) {
        for (_, pcb) in self.pcbs.iter_mut() {
            if pcb.state != TcpState::Closed {
                pcb.output(net, self.now);
            }
        }
    }

    /// Ends a connection. It stays until the user closes it, too.
    fn finish(&mut self, id: u32, error: Option<Error>) {
        let Some(pcb) = self.pcbs.get_mut(id) else {
            return;
        };
        if pcb.owner == Owner::User {
            pcb.purge();
            pcb.state = TcpState::Closed;
            pcb.error = error;
        } else {
            self.pcbs.remove(id);
        }
    }

    fn abort(&mut self, id: u32, net: &mut Net) {
        if let Some(pcb) = self.pcbs.get(id)
            && pcb.is_active()
        {
            send_reset(net, pcb.next_sent, pcb.next_received, pcb.local, pcb.remote);
        }
        self.finish(id, Some(Error::Aborted));
    }

    /// Adds a connection. When there is no room, the oldest one that only waits for
    /// late segments goes, or else the least important one up to `priority`.
    #[doc(alias = "tcp_alloc")]
    fn insert(&mut self, pcb: Pcb, priority: Option<TcpPriority>, net: &mut Net) -> Option<u32> {
        let limit = net.config.tcp_connections;
        if self.connections() >= limit {
            let now = self.now;
            let time_wait = self
                .pcbs
                .iter()
                .filter(|(_, pcb)| pcb.state == TcpState::TimeWait && pcb.owner == Owner::Nobody)
                .max_by_key(|(_, pcb)| pcb.idle_ticks(now));
            if let Some((id, _)) = time_wait {
                self.pcbs.remove(id);
            } else if let Some(priority) = priority {
                let least = self
                    .pcbs
                    .iter()
                    .filter(|(_, pcb)| pcb.is_active() && pcb.priority <= priority)
                    .min_by_key(|(_, pcb)| (pcb.priority, u32::MAX - pcb.idle_ticks(now)));
                if let Some((id, _)) = least {
                    self.abort(id, net);
                }
            }
        }
        (self.connections() < limit)
            .then(|| self.pcbs.insert(pcb))
            .flatten()
    }

    fn connections(&self) -> usize {
        self.pcbs.iter().filter(|(_, pcb)| !pcb.has_ended()).count()
    }

    #[doc(alias = "tcp_new_port")]
    fn free_port(&mut self) -> Option<u16> {
        for _ in Self::FIRST_PORT..=Self::LAST_PORT {
            self.last_port = match self.last_port {
                Self::LAST_PORT.. => Self::FIRST_PORT,
                port => port + 1,
            };
            let port = self.last_port;
            let pcbs = self.pcbs.iter().map(|(_, pcb)| pcb.local.port());
            let listeners = self.listeners.iter().map(|(_, l)| l.local.port());
            if !pcbs.chain(listeners).any(|used| used == port) {
                return Some(port);
            }
        }
        None
    }

    fn input(&mut self, segment: Incoming, net: &mut Net) -> Result<(), Discard> {
        let now = self.now;
        let found = self.pcbs.iter_mut().filter(|(_, pcb)| {
            pcb.state != TcpState::Closed
                && pcb.local == segment.local
                && pcb.remote == segment.remote
        });
        // A new connection may have the addresses of one that is almost gone.
        let found = found.min_by_key(|(_, pcb)| pcb.state == TcpState::TimeWait);
        if let Some((id, pcb)) = found {
            if pcb.state == TcpState::TimeWait {
                // The peer did not get the last ACK.
                if segment.len() > 0 && !segment.has(TcpFlags::RST) {
                    pcb.ack = Ack::Now;
                    pcb.output(net, now);
                }
                return Ok(());
            }
            match pcb.process(segment, net, now) {
                Outcome::Open => pcb.output(net, now),
                Outcome::Closed => self.finish(id, None),
                Outcome::Reset => self.finish(id, Some(Error::Reset)),
            }
            return Ok(());
        }
        let listener = self.listeners.iter().find(|(_, listener)| {
            listener.local.port() == segment.local.port()
                && (listener.local.ip().is_unspecified()
                    || listener.local.ip() == segment.local.ip())
        });
        if let Some((id, _)) = listener {
            return self.listener_input(id, &segment, net);
        }
        if !segment.has(TcpFlags::RST) {
            segment.reset_sender(net);
        }
        Err(Discard::Unsupported)
    }

    #[doc(alias = "tcp_listen_input")]
    fn listener_input(
        &mut self,
        id: u32,
        segment: &Incoming,
        net: &mut Net,
    ) -> Result<(), Discard> {
        let Some(listener) = self.listeners.get(id) else {
            return Err(Discard::Unsupported);
        };
        if segment.has(TcpFlags::RST) {
            return Ok(());
        }
        if segment.has(TcpFlags::ACK) {
            segment.reset_sender(net);
            return Ok(());
        }
        if !segment.has(TcpFlags::SYN) {
            return Ok(());
        }
        let owner = Owner::Listener(id);
        let waiting = self.pcbs.iter().filter(|(_, pcb)| pcb.owner == owner);
        if waiting.count() >= listener.backlog {
            return Err(Discard::NoMemory);
        }
        let mut pcb = Pcb::new(&net.config, self.now);
        pcb.settings = listener.settings;
        pcb.settings.options &= SocketOptions::DEBUG
            | SocketOptions::DONT_ROUTE
            | SocketOptions::KEEP_ALIVE
            | SocketOptions::OUT_OF_BAND_INLINE
            | SocketOptions::LINGER;
        pcb.owner = owner;
        pcb.priority = listener.priority;
        pcb.local = segment.local;
        pcb.remote = segment.remote;
        pcb.next_received = segment.header.seq + 1;
        pcb.send_window = segment.header.window.into();
        pcb.window_update.0 = segment.header.seq - 1;
        pcb.apply_options(segment);
        pcb.slow_start_threshold = segment.header.window.max(2 * pcb.mss);
        let seq = Seq(net.random.next_u32());
        pcb.start(TcpState::SynReceived, TcpFlags::SYN | TcpFlags::ACK, seq);
        let id = self.insert(pcb, None, net).ok_or(Discard::NoMemory)?;
        if let Some(pcb) = self.pcbs.get_mut(id) {
            pcb.output(net, self.now);
        }
        Ok(())
    }
}

impl Stack {
    pub(crate) fn tcp_input(
        &mut self,
        id: InterfaceId,
        ip: &Ipv4Header,
        packet: Packet,
    ) -> Result<(), Discard> {
        let net = &mut self.net;
        net.stats.tcp.received += 1;
        let result = if net.is_for_many(id, ip.destination) {
            Err(Discard::NotForUs)
        } else {
            Incoming::parse(ip, packet).and_then(|segment| self.tcp.input(segment, net))
        };
        result.inspect_err(|reason| net.stats.tcp.count_discard(*reason))
    }

    /// Reacts to an interface that gets another address.
    pub(crate) fn tcp_address_changed(&mut self, old: Ipv4Addr, new: Ipv4Addr) {
        let affected: Vec<u32> = self
            .tcp
            .pcbs
            .iter()
            .filter(|(_, pcb)| pcb.is_active() && *pcb.local.ip() == old)
            .map(|(id, _)| id)
            .collect();
        for id in affected {
            self.tcp.abort(id, &mut self.net);
        }
        for (_, listener) in self.tcp.listeners.iter_mut() {
            if *listener.local.ip() == old {
                listener.local.set_ip(new);
            }
        }
    }

    fn tcp_pcb(&mut self, id: TcpId) -> Result<&mut Pcb, Error> {
        self.tcp
            .pcbs
            .get_mut(id.0)
            .filter(|pcb| pcb.owner == Owner::User)
            .ok_or(Error::InvalidArgument)
    }

    /// Creates a TCP connection that is not connected yet.
    ///
    /// When all are in use, the least important one is aborted.
    #[doc(alias = "tcp_new")]
    pub fn tcp_open(&mut self) -> Result<TcpId, Error> {
        let pcb = Pcb::new(&self.net.config, self.tcp.now);
        self.tcp
            .insert(pcb, Some(TcpPriority::NORMAL), &mut self.net)
            .map(TcpId)
            .ok_or(Error::OutOfMemory)
    }

    /// Sets the own address. Port 0 picks a free port.
    pub fn tcp_bind(&mut self, id: TcpId, mut address: SocketAddrV4) -> Result<(), Error> {
        if self.tcp_pcb(id)?.state != TcpState::Closed {
            return Err(Error::AlreadyConnected);
        }
        if address.port() == 0 {
            address.set_port(self.tcp.free_port().ok_or(Error::AddressInUse)?);
        }
        let listeners = self.tcp.listeners.iter().map(|(_, l)| l.local);
        let pcbs = self.tcp.pcbs.iter().filter_map(|(other, pcb)| {
            let is_over = pcb.state == TcpState::TimeWait || pcb.has_ended();
            (other != id.0 && !is_over).then_some(pcb.local)
        });
        if listeners.chain(pcbs).any(|used| overlap(used, address)) {
            return Err(Error::AddressInUse);
        }
        self.tcp_pcb(id)?.local = address;
        Ok(())
    }

    /// Starts to connect. [`tcp_state`](Self::tcp_state) tells when the connection
    /// stands, [`tcp_error`](Self::tcp_error) when it failed.
    pub fn tcp_connect(&mut self, id: TcpId, address: SocketAddrV4) -> Result<(), Error> {
        let local = {
            let pcb = self.tcp_pcb(id)?;
            if pcb.state != TcpState::Closed {
                return Err(Error::AlreadyConnected);
            }
            pcb.local
        };
        if address.ip().is_unspecified() || address.port() == 0 {
            return Err(Error::InvalidValue);
        }
        let interface = self.net.route(*address.ip()).ok_or(Error::NoRoute)?;
        let ip = match *local.ip() {
            Ipv4Addr::UNSPECIFIED => interface.addresses.ip,
            ip => ip,
        };
        let port = match local.port() {
            0 => self.tcp.free_port().ok_or(Error::AddressInUse)?,
            port => port,
        };
        let seq = Seq(self.net.random.next_u32());
        let now = self.tcp.now;
        let mss = self.net.config.tcp_mss;
        let window = self.net.config.tcp_window;
        let fresh = Pcb::new(&self.net.config, now);
        let pcb = self.tcp_pcb(id)?;
        *pcb = Pcb {
            settings: pcb.settings,
            priority: pcb.priority,
            no_delay: pcb.no_delay,
            keep_alive_idle: pcb.keep_alive_idle,
            local: SocketAddrV4::new(ip, port),
            remote: address,
            send_window: window.into(),
            slow_start_threshold: mss.saturating_mul(10),
            ..fresh
        };
        pcb.start(TcpState::SynSent, TcpFlags::SYN, seq);
        self.tcp.output(&mut self.net);
        Ok(())
    }

    /// Accepts connections on the address of [`tcp_bind`](Self::tcp_bind). Up to
    /// `backlog` of them wait for [`tcp_accept`](Self::tcp_accept).
    pub fn tcp_listen(&mut self, id: TcpId, backlog: usize) -> Result<ListenerId, Error> {
        let pcb = self.tcp_pcb(id)?;
        if pcb.state != TcpState::Closed {
            return Err(Error::AlreadyConnected);
        }
        let (mut local, mut settings, priority) = (pcb.local, pcb.settings, pcb.priority);
        if local.port() == 0 {
            local.set_port(self.tcp.free_port().ok_or(Error::AddressInUse)?);
        }
        settings.options |= SocketOptions::LISTENS;
        let listener = Listener {
            settings,
            priority,
            local,
            backlog: backlog.max(1),
        };
        let listener = self.tcp.listeners.insert(listener);
        let listener = listener.ok_or(Error::OutOfMemory)?;
        self.tcp.pcbs.remove(id.0);
        Ok(ListenerId(listener))
    }

    /// Takes the next connection that a peer opened.
    pub fn tcp_accept(&mut self, id: ListenerId) -> Option<TcpId> {
        let (id, pcb) = self.tcp.pcbs.iter_mut().find(|(_, pcb)| {
            pcb.owner == Owner::Listener(id.0) && pcb.state != TcpState::SynReceived
        })?;
        pcb.owner = Owner::User;
        Some(TcpId(id))
    }

    /// Whether [`tcp_accept`](Self::tcp_accept) has a connection.
    pub fn tcp_can_accept(&self, id: ListenerId) -> bool {
        self.tcp.pcbs.iter().any(|(_, pcb)| {
            pcb.owner == Owner::Listener(id.0) && pcb.state != TcpState::SynReceived
        })
    }

    /// Stops to accept connections, and aborts those that still wait.
    pub fn tcp_close_listener(&mut self, id: ListenerId) {
        self.tcp.listeners.remove(id.0);
        let waiting: Vec<u32> = self
            .tcp
            .pcbs
            .iter()
            .filter(|(_, pcb)| pcb.owner == Owner::Listener(id.0))
            .map(|(id, _)| id)
            .collect();
        for id in waiting {
            self.tcp.abort(id, &mut self.net);
        }
    }

    /// Queues data and returns how much of it. [`Error::WouldBlock`] means that
    /// there is no room now.
    pub fn tcp_write(&mut self, id: TcpId, data: &[u8]) -> Result<usize, Error> {
        let now = self.tcp.now;
        let config = self.net.config;
        let pcb = self.tcp_pcb(id)?;
        if !pcb.can_send() {
            return Err(pcb.error.unwrap_or(Error::NotConnected));
        }
        if data.is_empty() {
            return Ok(0);
        }
        match pcb.queue(data, &config) {
            0 => Err(Error::WouldBlock),
            len => {
                if let Some(pcb) = self.tcp.pcbs.get_mut(id.0) {
                    pcb.output(&mut self.net, now);
                }
                Ok(len)
            }
        }
    }

    /// Bytes that [`tcp_write`](Self::tcp_write) takes now.
    #[doc(alias = "tcp_sndbuf")]
    pub fn tcp_send_space(&self, id: TcpId) -> usize {
        self.tcp.pcbs.get(id.0).map_or(0, |pcb| {
            if pcb.can_send() {
                pcb.send_space(&self.net.config)
            } else {
                0
            }
        })
    }

    /// Takes received data and returns how much. 0 is the end of the stream, and
    /// [`Error::WouldBlock`] means that no data is here yet.
    #[doc(alias = "tcp_recv")]
    pub fn tcp_read(&mut self, id: TcpId, buffer: &mut [u8]) -> Result<usize, Error> {
        let len = self.tcp_peek(id, buffer)?;
        let limit = self.net.config.tcp_window;
        let now = self.tcp.now;
        if let Some(pcb) = self.tcp.pcbs.get_mut(id.0) {
            let mut left = len;
            while let Some(first) = pcb.received.front_mut() {
                let taken = left.min(first.len());
                // Never more than there is.
                let _ = first.pull(taken);
                left -= taken;
                if !first.is_empty() {
                    break;
                }
                pcb.received.pop_front();
            }
            if len > 0 && pcb.is_active() && !pcb.end_of_stream {
                pcb.reopen_window(len, limit);
                pcb.output(&mut self.net, now);
            }
        }
        Ok(len)
    }

    /// Same as [`tcp_read`](Self::tcp_read), but the data stays.
    pub fn tcp_peek(&self, id: TcpId, buffer: &mut [u8]) -> Result<usize, Error> {
        let pcb = self.tcp.pcbs.get(id.0).ok_or(Error::InvalidArgument)?;
        let mut len = 0;
        for packet in &pcb.received {
            let part = packet.len().min(buffer.len() - len);
            buffer[len..len + part].copy_from_slice(&packet[..part]);
            len += part;
        }
        if len > 0 || buffer.is_empty() || pcb.end_of_stream {
            return Ok(len);
        }
        Err(match (pcb.error, pcb.state) {
            (Some(error), _) => error,
            (None, TcpState::Closed) => Error::NotConnected,
            _ => Error::WouldBlock,
        })
    }

    /// Bytes that [`tcp_read`](Self::tcp_read) has now.
    pub fn tcp_available(&self, id: TcpId) -> usize {
        self.tcp.pcbs.get(id.0).map_or(0, |pcb| {
            pcb.received.iter().map(|packet| packet.len()).sum()
        })
    }

    /// Whether [`tcp_read`](Self::tcp_read) returns something other than
    /// [`Error::WouldBlock`].
    pub fn tcp_can_read(&self, id: TcpId) -> bool {
        self.tcp_peek(id, &mut [0]) != Err(Error::WouldBlock)
    }

    /// State of a connection. A connection that was closed on both sides is gone.
    pub fn tcp_state(&self, id: TcpId) -> Option<TcpState> {
        self.tcp.pcbs.get(id.0).map(|pcb| pcb.state)
    }

    /// Reason why a connection ended or could not be made.
    #[doc(alias = "tcp_err")]
    pub fn tcp_error(&self, id: TcpId) -> Option<Error> {
        self.tcp.pcbs.get(id.0)?.error
    }

    /// Own address of a connection.
    pub fn tcp_local(&self, id: TcpId) -> Option<SocketAddrV4> {
        self.tcp.pcbs.get(id.0).map(|pcb| pcb.local)
    }

    /// Address of the peer.
    pub fn tcp_remote(&self, id: TcpId) -> Option<SocketAddrV4> {
        self.tcp.pcbs.get(id.0).map(|pcb| pcb.remote)
    }

    /// Own address of a listener.
    pub fn tcp_listener_local(&self, id: ListenerId) -> Option<SocketAddrV4> {
        self.tcp.listeners.get(id.0).map(|listener| listener.local)
    }

    /// Closes a connection. Data that was written still goes to the peer, but the
    /// handle is no longer valid.
    pub fn tcp_close(&mut self, id: TcpId) {
        let now = self.tcp.now;
        let Ok(pcb) = self.tcp_pcb(id) else {
            return;
        };
        pcb.owner = Owner::Nobody;
        pcb.received.clear();
        pcb.receive_window = pcb.receive_window.max(pcb.mss);
        pcb.state = match pcb.state {
            TcpState::Closed | TcpState::SynSent => {
                self.tcp.pcbs.remove(id.0);
                return;
            }
            TcpState::SynReceived | TcpState::Established => TcpState::FinWait1,
            TcpState::CloseWait => TcpState::LastAck,
            state => state,
        };
        pcb.queue_control(TcpFlags::FIN, None);
        if let Some(pcb) = self.tcp.pcbs.get_mut(id.0) {
            pcb.output(&mut self.net, now);
        }
    }

    /// Ends a connection at once. Data that waits is lost.
    pub fn tcp_abort(&mut self, id: TcpId) {
        if self.tcp_pcb(id).is_ok() {
            self.tcp.abort(id.0, &mut self.net);
            self.tcp.pcbs.remove(id.0);
        }
    }

    /// Sets how important the connection is when all are in use.
    #[doc(alias = "tcp_setprio")]
    pub fn tcp_set_priority(&mut self, id: TcpId, priority: TcpPriority) -> Result<(), Error> {
        self.tcp_pcb(id)?.priority = priority;
        Ok(())
    }

    pub(crate) fn tcp_settings(&mut self, id: TcpId) -> Result<&mut Settings, Error> {
        Ok(&mut self.tcp_pcb(id)?.settings)
    }

    pub(crate) fn tcp_listener_settings(&mut self, id: ListenerId) -> Result<&mut Settings, Error> {
        let listener = self.tcp.listeners.get_mut(id.0);
        Ok(&mut listener.ok_or(Error::InvalidArgument)?.settings)
    }

    pub(crate) fn tcp_no_delay(&mut self, id: TcpId) -> Result<&mut bool, Error> {
        Ok(&mut self.tcp_pcb(id)?.no_delay)
    }

    pub(crate) fn tcp_keep_alive_idle(&mut self, id: TcpId) -> Result<&mut Duration, Error> {
        Ok(&mut self.tcp_pcb(id)?.keep_alive_idle)
    }
}
