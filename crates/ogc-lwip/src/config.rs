// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

/// Sizes and limits of a [`Stack`](crate::Stack).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Number of TCP connections.
    #[doc(alias = "MEMP_NUM_TCP_PCB")]
    pub tcp_connections: usize,
    /// Number of listening TCP sockets.
    #[doc(alias = "MEMP_NUM_TCP_PCB_LISTEN")]
    pub tcp_listeners: usize,
    /// Number of segments that wait in one direction of a TCP connection.
    #[doc(alias = "MEMP_NUM_TCP_SEG")]
    #[doc(alias = "TCP_SND_QUEUELEN")]
    pub tcp_segments: usize,
    /// Largest payload of a TCP segment.
    #[doc(alias = "TCP_MSS")]
    pub tcp_mss: u16,
    /// Data that a TCP peer may send ahead.
    #[doc(alias = "TCP_WND")]
    pub tcp_window: u16,
    /// Data that a TCP connection keeps until the peer has it.
    #[doc(alias = "TCP_SND_BUF")]
    pub tcp_send_buffer: u16,
    /// Attempts to send a segment before the connection is given up.
    #[doc(alias = "TCP_MAXRTX")]
    pub tcp_retries: u8,
    /// Same as `tcp_retries` for the first segment of a connection.
    #[doc(alias = "TCP_SYNMAXRTX")]
    pub tcp_connect_retries: u8,
    /// Hops that packets may take. TCP, UDP, ICMP and raw packets start with it.
    #[doc(alias = "TCP_TTL")]
    #[doc(alias = "UDP_TTL")]
    #[doc(alias = "ICMP_TTL")]
    #[doc(alias = "RAW_TTL")]
    pub ttl: u8,
    /// Number of UDP ports in use at the same time.
    #[doc(alias = "MEMP_NUM_UDP_PCB")]
    pub udp_ports: usize,
    /// Number of raw IP handles.
    #[doc(alias = "MEMP_NUM_RAW_PCB")]
    pub raw_handles: usize,
    /// Number of sockets.
    #[doc(alias = "MEMP_NUM_NETCONN")]
    pub sockets: usize,
    /// Datagrams that wait in all sockets together. Further ones are dropped.
    #[doc(alias = "PBUF_POOL_SIZE")]
    pub received_datagrams: usize,
    /// Frames that wait for the adapter. Further ones are dropped.
    #[doc(alias = "BBA_NUM_BUFFERS")]
    pub outgoing_frames: usize,
    /// Number of hosts in the ARP table.
    #[doc(alias = "ARP_TABLE_SIZE")]
    pub arp_entries: usize,
    /// Time that an ARP entry stays valid, in steps of 5 seconds.
    #[doc(alias = "ARP_MAXAGE")]
    pub arp_max_age: u8,
}

impl Config {
    pub const DEFAULT: Self = Self {
        tcp_connections: 16,
        tcp_listeners: 8,
        tcp_segments: 128,
        tcp_mss: 1460,
        tcp_window: 1460,
        tcp_send_buffer: 36 * 1460,
        tcp_retries: 12,
        tcp_connect_retries: 4,
        ttl: 255,
        udp_ports: 16,
        raw_handles: 4,
        sockets: 16,
        received_datagrams: 128,
        outgoing_frames: 32,
        arp_entries: 10,
        arp_max_age: 240,
    };
}

impl Default for Config {
    fn default() -> Self {
        Self::DEFAULT
    }
}
