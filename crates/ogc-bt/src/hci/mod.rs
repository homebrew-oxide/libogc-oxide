// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

//! Packets of the host controller interface.

mod command;
mod event;
mod numbers;

pub use command::{Command, Condition, EventFilter};
pub use event::{InquiryResult, LinkKey, Packet, StoredLinkKey};
pub use numbers::{Opcode, Status, event as event_code, group, vendor_event};

/// Access code for a limited inquiry. Remotes of other makers only answer this
/// one.
pub const LIMITED_INQUIRY: u32 = 0x009e_8b00;

/// Longest name of a device in bytes.
#[doc(alias = "BD_NAME_LEN")]
pub const NAME_LEN: usize = 248;
/// Largest number of devices that an inquiry can ask for.
#[doc(alias = "BD_MAX_INQUIRY_DEVS")]
pub const MAX_INQUIRY_DEVICES: u8 = 255;
/// Size of a [`LinkKey`].
#[doc(alias("BD_LINK_KEY_LEN", "HCI_LINK_KEY_LEN"))]
pub const LINK_KEY_LEN: usize = 16;

/// Longest data packet that the stack takes from the controller.
#[doc(alias = "HCI_HOST_ACL_MAX_LEN")]
pub const HOST_ACL_LEN: u16 = 1691;
/// Number of data packets that the stack can hold.
#[doc(alias = "HCI_HOST_MAX_NUM_ACL")]
pub const HOST_ACL_PACKETS: u16 = 20;

bitflags::bitflags! {
    /// Kinds of baseband packets.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct PacketTypes: u16 {
        #[doc(alias = "HCI_DM1")]
        const DM1 = 0x0008;
        #[doc(alias = "HCI_DM3")]
        const DM3 = 0x0400;
        #[doc(alias = "HCI_DM5")]
        const DM5 = 0x4000;
        #[doc(alias = "HCI_DH1")]
        const DH1 = 0x0010;
        #[doc(alias = "HCI_DH3")]
        const DH3 = 0x0800;
        #[doc(alias = "HCI_DH5")]
        const DH5 = 0x8000;
        #[doc(alias = "HCI_HV1")]
        const HV1 = 0x0020;
        #[doc(alias = "HCI_HV2")]
        const HV2 = 0x0040;
        #[doc(alias = "HCI_HV3")]
        const HV3 = 0x0080;
        /// Packets for voice.
        #[doc(alias = "SCO_PTYPE_MASK")]
        const SCO = 0x00e0;
    }
}

bitflags::bitflags! {
    /// What a controller can do, the first three bytes of its feature list.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Features: u32 {
        #[doc(alias = "LMP_3SLOT")]
        const THREE_SLOT = 0x01;
        #[doc(alias = "LMP_5SLOT")]
        const FIVE_SLOT = 0x02;
        #[doc(alias = "LMP_ENCRYPT")]
        const ENCRYPTION = 0x04;
        #[doc(alias = "LMP_SOFFSET")]
        const SLOT_OFFSET = 0x08;
        #[doc(alias = "LMP_TACCURACY")]
        const TIMING_ACCURACY = 0x10;
        #[doc(alias = "LMP_RSWITCH")]
        const ROLE_SWITCH = 0x20;
        #[doc(alias = "LMP_HOLD")]
        const HOLD = 0x40;
        #[doc(alias = "LMP_SNIFF")]
        const SNIFF = 0x80;
        #[doc(alias = "LMP_PARK")]
        const PARK = 0x01 << 8;
        #[doc(alias = "LMP_RSSI")]
        const RSSI = 0x02 << 8;
        #[doc(alias = "LMP_QUALITY")]
        const QUALITY = 0x04 << 8;
        #[doc(alias = "LMP_SCO")]
        const SCO = 0x08 << 8;
        #[doc(alias = "LMP_HV2")]
        const HV2 = 0x10 << 8;
        #[doc(alias = "LMP_HV3")]
        const HV3 = 0x20 << 8;
        #[doc(alias = "LMP_ULAW")]
        const U_LAW = 0x40 << 8;
        #[doc(alias = "LMP_ALAW")]
        const A_LAW = 0x80 << 8;
        #[doc(alias = "LMP_CVSD")]
        const CVSD = 0x01 << 16;
        #[doc(alias = "LMP_PSCHEME")]
        const PAGING_SCHEME = 0x02 << 16;
        #[doc(alias = "LMP_PCONTROL")]
        const POWER_CONTROL = 0x04 << 16;
        const _ = !0;
    }
}

/// Versions that a controller reports.
#[doc(alias = "hci_version_info")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Version {
    pub hci_version: u8,
    pub hci_revision: u16,
    pub lmp_version: u8,
    pub manufacturer: u16,
    pub lmp_subversion: u16,
}
