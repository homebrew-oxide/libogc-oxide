// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2001-2004 Swedish Institute of Computer Science

//! Counters.

use core::fmt;

/// Counters of one protocol.
#[doc(alias = "stats_proto")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub sent: u32,
    pub retransmitted: u32,
    pub received: u32,
    pub forwarded: u32,
    pub dropped: u32,
    pub checksum_errors: u32,
    pub length_errors: u32,
    pub memory_errors: u32,
    pub routing_errors: u32,
    pub protocol_errors: u32,
    pub other_errors: u32,
    pub cache_hits: u32,
}

impl fmt::Display for Counters {
    #[doc(alias = "stats_display_proto")]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "xmit: {}\n\trexmit: {}\n\trecv: {}\n\tfw: {}\n\tdrop: {}\n\tchkerr: {}\n\t\
             lenerr: {}\n\tmemerr: {}\n\trterr: {}\n\tproterr: {}\n\terr: {}\n\tcachehit: {}",
            self.sent,
            self.retransmitted,
            self.received,
            self.forwarded,
            self.dropped,
            self.checksum_errors,
            self.length_errors,
            self.memory_errors,
            self.routing_errors,
            self.protocol_errors,
            self.other_errors,
            self.cache_hits,
        )
    }
}

impl Counters {
    pub(crate) fn count_discard(&mut self, reason: crate::Discard) {
        use crate::Discard::*;
        self.dropped += 1;
        match reason {
            Truncated => self.length_errors += 1,
            Checksum => self.checksum_errors += 1,
            Malformed => self.other_errors += 1,
            Unsupported => self.protocol_errors += 1,
            NoMemory => self.memory_errors += 1,
            NotForUs => {}
        }
    }
}

/// Counters of all protocols.
#[doc(alias = "stats_")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub link: Counters,
    pub fragments: Counters,
    pub ip: Counters,
    pub icmp: Counters,
    pub udp: Counters,
    pub tcp: Counters,
}

impl fmt::Display for Stats {
    #[doc(alias = "stats_display")]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, counters) in [
            ("LINK", &self.link),
            ("IP_FRAG", &self.fragments),
            ("IP", &self.ip),
            ("ICMP", &self.icmp),
            ("UDP", &self.udp),
            ("TCP", &self.tcp),
        ] {
            write!(f, "\n{name}\n\t{counters}\n")?;
        }
        Ok(())
    }
}
