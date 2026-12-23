// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

//! Numbers of the protocol between the console and a remote.

/// Device class of a remote.
pub const DEVICE_CLASS: [u8; 3] = [0x04, 0x25, 0x00];
pub const VENDOR: u16 = 0x057e;
pub const PRODUCT: u16 = 0x0306;
/// Battery level of a full battery.
pub const MAX_BATTERY: u8 = 0xc8;
/// Longest report including its number.
#[doc(alias = "MAX_PAYLOAD")]
pub const MAX_REPORT_LEN: usize = 32;

/// Reports to the remote.
pub mod command {
    pub const RUMBLE: u8 = 0x10;
    pub const LEDS: u8 = 0x11;
    pub const REPORT_TYPE: u8 = 0x12;
    pub const IR: u8 = 0x13;
    pub const SPEAKER_ENABLE: u8 = 0x14;
    pub const STATUS: u8 = 0x15;
    pub const WRITE: u8 = 0x16;
    pub const READ: u8 = 0x17;
    pub const STREAM: u8 = 0x18;
    pub const SPEAKER_MUTE: u8 = 0x19;
    pub const IR_2: u8 = 0x1a;
}

/// Reports from the remote.
pub mod report {
    pub const STATUS: u8 = 0x20;
    pub const READ: u8 = 0x21;
    pub const ACKNOWLEDGE: u8 = 0x22;
    pub const BUTTONS: u8 = 0x30;
    pub const BUTTONS_ACCEL: u8 = 0x31;
    pub const BUTTONS_ACCEL_IR: u8 = 0x33;
    pub const BUTTONS_EXPANSION: u8 = 0x34;
    pub const BUTTONS_ACCEL_EXPANSION: u8 = 0x35;
    pub const BUTTONS_IR_EXPANSION: u8 = 0x36;
    pub const BUTTONS_ACCEL_IR_EXPANSION: u8 = 0x37;
}

/// Addresses in the memory of a remote and in its registers.
pub mod address {
    pub const CALIBRATION: u32 = 0x16;
    pub const EXPANSION_BASE: u32 = 0x04a4_0000;
    pub const EXPANSION_CALIBRATION: u32 = 0x04a4_0020;
    pub const EXPANSION_KEY: u32 = 0x04a4_0040;
    pub const EXPANSION_ENABLE_1: u32 = 0x04a4_00f0;
    pub const EXPANSION_ENABLE_2: u32 = 0x04a4_00fb;
    pub const EXPANSION_ID: u32 = 0x04a4_00fa;
    pub const MOTION_PLUS_ENABLE: u32 = 0x04a6_00f0;
    pub const MOTION_PLUS_MODE: u32 = 0x04a6_00fe;
    pub const SPEAKER_1: u32 = 0x04a2_0001;
    pub const SPEAKER_2: u32 = 0x04a2_0008;
    pub const SPEAKER_3: u32 = 0x04a2_0009;
    pub const IR_BLOCK_1: u32 = 0x04b0_0000;
    pub const IR_BLOCK_2: u32 = 0x04b0_001a;
    pub const IR: u32 = 0x04b0_0030;
    pub const IR_MODE: u32 = 0x04b0_0033;
}

/// Values for [`address::IR_MODE`].
pub mod ir_mode {
    pub const BASIC: u8 = 0x01;
    pub const EXTENDED: u8 = 0x03;
    pub const FULL: u8 = 0x05;
}

/// Bits in a [`report::STATUS`].
pub mod status {
    pub const BATTERY_CRITICAL: u8 = 0x01;
    pub const ATTACHMENT: u8 = 0x02;
    pub const SPEAKER_ENABLED: u8 = 0x04;
    pub const IR_ENABLED: u8 = 0x08;
}

/// Last four bytes of the identifier of an extension. Everything that is not
/// listed counts as a Classic Controller.
pub mod expansion_id {
    pub const NUNCHUK: u32 = 0xa420_0000;
    pub const CLASSIC: u32 = 0xa420_0101;
    pub const WII_U_PRO: u32 = 0xa420_0120;
    pub const GUITAR: u32 = 0xa420_0103;
    pub const BALANCE_BOARD: u32 = 0xa420_0402;
    pub const MOTION_PLUS: u32 = 0xa420_0405;
}

/// Length of the block at [`address::EXPANSION_CALIBRATION`] that ends with the
/// identifier.
pub const EXPANSION_BLOCK_LEN: u16 = 224;
