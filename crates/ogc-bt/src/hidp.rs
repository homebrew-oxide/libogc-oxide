// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Numbers of the human interface device protocol.
//!
//! Each message starts with a byte that has the transaction in the upper half
//! and a parameter in the lower half.

/// Service number of the control channel.
#[doc(alias("HIDP_CONTROL_CHANNEL", "HIDP_PSM"))]
pub const CONTROL_PSM: u16 = 0x11;
/// Service number of the interrupt channel, which carries the reports.
#[doc(alias("HIDP_DATA_CHANNEL", "INTR_PSM"))]
pub const INTERRUPT_PSM: u16 = 0x13;

#[doc(alias = "HIDP_HDR_TRANS_MASK")]
pub const TRANSACTION_MASK: u8 = 0xf0;
#[doc(alias = "HIDP_HDR_PARAM_MASK")]
pub const PARAMETER_MASK: u8 = 0x0f;

/// Connection states of the C library.
pub mod state {
    #[doc(alias = "HIDP_STATE_READY")]
    pub const READY: u8 = 0x00;
    #[doc(alias = "HIDP_STATE_LISTEN")]
    pub const LISTEN: u8 = 0x01;
    #[doc(alias = "HIDP_STATE_CONNECTING")]
    pub const CONNECTING: u8 = 0x02;
    #[doc(alias = "HIDP_STATE_CONNECTED")]
    pub const CONNECTED: u8 = 0x04;
}

/// Upper half of the first byte.
pub mod transaction {
    #[doc(alias = "HIDP_TRANS_HANDSHAKE")]
    pub const HANDSHAKE: u8 = 0x00;
    #[doc(alias = "HIDP_TRANS_HIDCONTROL")]
    pub const HID_CONTROL: u8 = 0x10;
    #[doc(alias = "HIDP_TRANS_GETREPORT")]
    pub const GET_REPORT: u8 = 0x40;
    #[doc(alias = "HIDP_TRANS_SETREPORT")]
    pub const SET_REPORT: u8 = 0x50;
    #[doc(alias = "HIDP_TRANS_GETPROTOCOL")]
    pub const GET_PROTOCOL: u8 = 0x60;
    #[doc(alias = "HIDP_TRANS_SETPROTOCOL")]
    pub const SET_PROTOCOL: u8 = 0x70;
    #[doc(alias = "HIDP_TRANS_GETIDLE")]
    pub const GET_IDLE: u8 = 0x80;
    #[doc(alias = "HIDP_TRANS_SETIDLE")]
    pub const SET_IDLE: u8 = 0x90;
    #[doc(alias = "HIDP_TRANS_DATA")]
    pub const DATA: u8 = 0xa0;
    #[doc(alias = "HIDP_TRANS_DATAC")]
    pub const DATA_CONTINUED: u8 = 0xb0;
}

/// Parameter of a handshake.
pub mod handshake {
    #[doc(alias = "HIDP_HSHK_SUCCESSFULL")]
    pub const SUCCESSFUL: u8 = 0x00;
    #[doc(alias = "HIDP_HSHK_NOTREADY")]
    pub const NOT_READY: u8 = 0x01;
    #[doc(alias = "HIDP_HSHK_INV_REPORTID")]
    pub const INVALID_REPORT_ID: u8 = 0x02;
    #[doc(alias = "HIDP_HSHK_NOTSUPPORTED")]
    pub const NOT_SUPPORTED: u8 = 0x03;
    #[doc(alias = "HIDP_HSHK_IVALIDPARAM")]
    pub const INVALID_PARAMETER: u8 = 0x04;
    #[doc(alias = "HIDP_HSHK_UNKNOWNERROR")]
    pub const UNKNOWN_ERROR: u8 = 0x0e;
    #[doc(alias = "HIDP_HSHK_FATALERROR")]
    pub const FATAL_ERROR: u8 = 0x0f;
}

/// Parameter of [`transaction::HID_CONTROL`].
pub mod control {
    #[doc(alias = "HIDP_CTRL_NOP")]
    pub const NOP: u8 = 0x00;
    #[doc(alias = "HIDP_CTRL_HARDRESET")]
    pub const HARD_RESET: u8 = 0x01;
    #[doc(alias = "HIDP_CTRL_SOFTRESET")]
    pub const SOFT_RESET: u8 = 0x02;
    #[doc(alias = "HIDP_CTRL_SUSPEND")]
    pub const SUSPEND: u8 = 0x03;
    #[doc(alias = "HIDP_CTRL_RESUME")]
    pub const RESUME: u8 = 0x04;
    #[doc(alias = "HIDP_CTRL_VC_UNPLUG")]
    pub const VIRTUAL_CABLE_UNPLUG: u8 = 0x05;
}

/// Kind of a report, the parameter of the data transactions.
pub mod report {
    #[doc(alias = "HIDP_DATA_RTYPE_MASK")]
    pub const MASK: u8 = 0x03;
    #[doc(alias = "HIDP_DATA_RSRVD_MASK")]
    pub const RESERVED_MASK: u8 = 0x0c;
    #[doc(alias = "HIDP_DATA_RTYPE_OTHER")]
    pub const OTHER: u8 = 0x00;
    #[doc(alias = "HIDP_DATA_RTYPE_INPUT")]
    pub const INPUT: u8 = 0x01;
    #[doc(alias = "HIDP_DATA_RTYPE_OUPUT")]
    pub const OUTPUT: u8 = 0x02;
    #[doc(alias = "HIDP_DATA_RTYPE_FEATURE")]
    pub const FEATURE: u8 = 0x03;
}

/// Parameter of the protocol transactions.
pub mod protocol {
    #[doc(alias = "HIDP_PROTO_BOOT")]
    pub const BOOT: u8 = 0x00;
    #[doc(alias = "HIDP_PROTO_REPORT")]
    pub const REPORT: u8 = 0x01;
}
