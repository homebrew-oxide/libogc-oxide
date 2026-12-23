// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

//! Numbers of the host controller interface.

use core::fmt;

/// Number of a command, with the group in the upper six bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opcode(pub u16);

impl Opcode {
    pub const fn new(group: u8, command: u16) -> Opcode {
        Opcode((group as u16) << 10 | command & 0x3ff)
    }

    pub const fn group(self) -> u8 {
        (self.0 >> 10) as u8
    }

    pub const fn command(self) -> u16 {
        self.0 & 0x3ff
    }
}

/// Command groups.
pub mod group {
    #[doc(alias = "HCI_LINK_CTRL_OGF")]
    pub const LINK_CTRL: u8 = 0x01;
    #[doc(alias = "HCI_LINK_POLICY_OGF")]
    pub const LINK_POLICY: u8 = 0x02;
    #[doc(alias = "HCI_HC_BB_OGF")]
    pub const HC_BB: u8 = 0x03;
    #[doc(alias = "HCI_INFO_PARAM_OGF")]
    pub const INFO_PARAM: u8 = 0x04;
    #[doc(alias = "HCI_STATUS_PARAM_OGF")]
    pub const STATUS_PARAM: u8 = 0x05;
    #[doc(alias = "HCI_TESTING_OGF")]
    pub const TESTING: u8 = 0x06;
    #[doc(alias = "HCI_VENDOR_OGF")]
    pub const VENDOR: u8 = 0x3F;
}

impl Opcode {
    #[doc(alias = "HCI_INQUIRY_OCF")]
    pub const INQUIRY: Opcode = Opcode::new(group::LINK_CTRL, 0x01);
    #[doc(alias = "HCI_INQUIRY_CANCEL_OCF")]
    pub const INQUIRY_CANCEL: Opcode = Opcode::new(group::LINK_CTRL, 0x02);
    #[doc(alias = "HCI_PERIODIC_INQUIRY_OCF")]
    pub const PERIODIC_INQUIRY: Opcode = Opcode::new(group::LINK_CTRL, 0x03);
    #[doc(alias = "HCI_EXIT_PERIODIC_INQUIRY_OCF")]
    pub const EXIT_PERIODIC_INQUIRY: Opcode = Opcode::new(group::LINK_CTRL, 0x04);
    #[doc(alias = "HCI_CREATE_CONN_OCF")]
    pub const CREATE_CONNECTION: Opcode = Opcode::new(group::LINK_CTRL, 0x05);
    #[doc(alias = "HCI_DISCONN_OCF")]
    pub const DISCONNECT: Opcode = Opcode::new(group::LINK_CTRL, 0x06);
    #[doc(alias = "HCI_ACCEPT_CONN_REQ_OCF")]
    pub const ACCEPT_CONNECTION_REQUEST: Opcode = Opcode::new(group::LINK_CTRL, 0x09);
    #[doc(alias = "HCI_REJECT_CONN_REQ_OCF")]
    pub const REJECT_CONNECTION_REQUEST: Opcode = Opcode::new(group::LINK_CTRL, 0x0A);
    #[doc(alias = "HCI_LINK_KEY_REQ_REP_OCF")]
    pub const LINK_KEY_REQUEST_REPLY: Opcode = Opcode::new(group::LINK_CTRL, 0x0B);
    #[doc(alias = "HCI_LINK_KEY_REQ_NEG_REP_OCF")]
    pub const LINK_KEY_REQUEST_NEGATIVE_REPLY: Opcode = Opcode::new(group::LINK_CTRL, 0x0C);
    #[doc(alias = "HCI_PIN_CODE_REQ_REP_OCF")]
    pub const PIN_CODE_REQUEST_REPLY: Opcode = Opcode::new(group::LINK_CTRL, 0x0D);
    #[doc(alias = "HCI_PIN_CODE_REQ_NEG_REP_OCF")]
    pub const PIN_CODE_REQUEST_NEGATIVE_REPLY: Opcode = Opcode::new(group::LINK_CTRL, 0x0E);
    #[doc(alias = "HCI_CHANGE_CONN_PACKET_TYPE_OCF")]
    pub const CHANGE_CONNECTION_PACKET_TYPE: Opcode = Opcode::new(group::LINK_CTRL, 0x0F);
    #[doc(alias = "HCI_AUTH_REQUESTED_OCF")]
    pub const AUTHENTICATION_REQUESTED: Opcode = Opcode::new(group::LINK_CTRL, 0x11);
    #[doc(alias = "HCI_SET_CONN_ENCRYPT_OCF")]
    pub const SET_CONNECTION_ENCRYPTION: Opcode = Opcode::new(group::LINK_CTRL, 0x13);
    #[doc(alias = "HCI_R_REMOTE_NAME_OCF")]
    pub const READ_REMOTE_NAME: Opcode = Opcode::new(group::LINK_CTRL, 0x19);
    #[doc(alias = "HCI_R_REMOTE_FEATURES_OCF")]
    pub const READ_REMOTE_FEATURES: Opcode = Opcode::new(group::LINK_CTRL, 0x1B);
    #[doc(alias = "HCI_R_REMOTE_VERSION_INFO_OCF")]
    pub const READ_REMOTE_VERSION_INFORMATION: Opcode = Opcode::new(group::LINK_CTRL, 0x1D);
    #[doc(alias = "HCI_R_CLOCK_OFFSET_OCF")]
    pub const READ_CLOCK_OFFSET: Opcode = Opcode::new(group::LINK_CTRL, 0x1F);
    #[doc(alias = "HCI_HOLD_MODE_OCF")]
    pub const HOLD_MODE: Opcode = Opcode::new(group::LINK_POLICY, 0x01);
    #[doc(alias = "HCI_SNIFF_MODE_OCF")]
    pub const SNIFF_MODE: Opcode = Opcode::new(group::LINK_POLICY, 0x03);
    #[doc(alias = "HCI_EXIT_SNIFF_MODE_OCF")]
    pub const EXIT_SNIFF_MODE: Opcode = Opcode::new(group::LINK_POLICY, 0x04);
    #[doc(alias = "HCI_PARK_MODE_OCF")]
    pub const PARK_MODE: Opcode = Opcode::new(group::LINK_POLICY, 0x05);
    #[doc(alias = "HCI_EXIT_PARK_MODE_OCF")]
    pub const EXIT_PARK_MODE: Opcode = Opcode::new(group::LINK_POLICY, 0x06);
    #[doc(alias = "HCI_W_LINK_POLICY_OCF")]
    pub const WRITE_LINK_POLICY: Opcode = Opcode::new(group::LINK_POLICY, 0x0D);
    #[doc(alias = "HCI_SET_EV_MASK_OCF")]
    pub const SET_EVENT_MASK: Opcode = Opcode::new(group::HC_BB, 0x01);
    #[doc(alias = "HCI_RESET_OCF")]
    pub const RESET: Opcode = Opcode::new(group::HC_BB, 0x03);
    #[doc(alias = "HCI_SET_EV_FILTER_OCF")]
    pub const SET_EVENT_FILTER: Opcode = Opcode::new(group::HC_BB, 0x05);
    #[doc(alias = "HCI_W_PIN_TYPE_OCF")]
    pub const WRITE_PIN_TYPE: Opcode = Opcode::new(group::HC_BB, 0x0A);
    #[doc(alias = "HCI_R_STORED_LINK_KEY_OCF")]
    pub const READ_STORED_LINK_KEY: Opcode = Opcode::new(group::HC_BB, 0x0D);
    #[doc(alias = "HCI_W_STORED_LINK_KEY_OCF")]
    pub const WRITE_STORED_LINK_KEY: Opcode = Opcode::new(group::HC_BB, 0x11);
    #[doc(alias = "HCI_D_STORED_LINK_KEY_OCF")]
    pub const DELETE_STORED_LINK_KEY: Opcode = Opcode::new(group::HC_BB, 0x12);
    #[doc(alias = "HCI_W_LOCAL_NAME_OCF")]
    pub const WRITE_LOCAL_NAME: Opcode = Opcode::new(group::HC_BB, 0x13);
    #[doc(alias = "HCI_W_PAGE_TIMEOUT_OCF")]
    pub const WRITE_PAGE_TIMEOUT: Opcode = Opcode::new(group::HC_BB, 0x18);
    #[doc(alias = "HCI_W_SCAN_EN_OCF")]
    pub const WRITE_SCAN_ENABLE: Opcode = Opcode::new(group::HC_BB, 0x1A);
    #[doc(alias = "HCI_W_AUTH_ENABLE_OCF")]
    pub const WRITE_AUTHENTICATION_ENABLE: Opcode = Opcode::new(group::HC_BB, 0x20);
    #[doc(alias = "HCI_R_COD_OCF")]
    pub const READ_CLASS_OF_DEVICE: Opcode = Opcode::new(group::HC_BB, 0x23);
    #[doc(alias = "HCI_W_COD_OCF")]
    pub const WRITE_CLASS_OF_DEVICE: Opcode = Opcode::new(group::HC_BB, 0x24);
    #[doc(alias = "HCI_W_FLUSHTO_OCF")]
    pub const WRITE_FLUSH_TIMEOUT: Opcode = Opcode::new(group::HC_BB, 0x28);
    #[doc(alias = "HCI_SET_HC_TO_H_FC_OCF")]
    pub const SET_CONTROLLER_TO_HOST_FLOW_CONTROL: Opcode = Opcode::new(group::HC_BB, 0x31);
    #[doc(alias = "HCI_HOST_BUF_SIZE_OCF")]
    pub const HOST_BUFFER_SIZE: Opcode = Opcode::new(group::HC_BB, 0x33);
    #[doc(alias = "HCI_HOST_NUM_COMPL_OCF")]
    pub const HOST_NUMBER_COMPLETED_PACKETS: Opcode = Opcode::new(group::HC_BB, 0x35);
    #[doc(alias = "HCI_W_LINK_SUP_TIMEOUT_OCF")]
    pub const WRITE_LINK_SUPERVISION_TIMEOUT: Opcode = Opcode::new(group::HC_BB, 0x37);
    #[doc(alias = "HCI_R_CUR_IACLAP_OCF")]
    pub const READ_CURRENT_ACCESS_CODES: Opcode = Opcode::new(group::HC_BB, 0x39);
    #[doc(alias = "HCI_W_INQUIRY_SCAN_TYPE_OCF")]
    pub const WRITE_INQUIRY_SCAN_TYPE: Opcode = Opcode::new(group::HC_BB, 0x43);
    #[doc(alias = "HCI_W_INQUIRY_MODE_OCF")]
    pub const WRITE_INQUIRY_MODE: Opcode = Opcode::new(group::HC_BB, 0x45);
    #[doc(alias = "HCI_W_PAGE_SCAN_TYPE_OCF")]
    pub const WRITE_PAGE_SCAN_TYPE: Opcode = Opcode::new(group::HC_BB, 0x47);
    #[doc(alias = "HCI_R_LOC_VERS_INFO_OCF")]
    pub const READ_LOCAL_VERSION_INFORMATION: Opcode = Opcode::new(group::INFO_PARAM, 0x01);
    #[doc(alias = "HCI_R_LOC_FEAT_OCF")]
    pub const READ_LOCAL_FEATURES: Opcode = Opcode::new(group::INFO_PARAM, 0x03);
    #[doc(alias = "HCI_R_BUF_SIZE_OCF")]
    pub const READ_BUFFER_SIZE: Opcode = Opcode::new(group::INFO_PARAM, 0x05);
    #[doc(alias = "HCI_R_BD_ADDR_OCF")]
    pub const READ_DEVICE_ADDRESS: Opcode = Opcode::new(group::INFO_PARAM, 0x09);
    #[doc(alias = "HCI_READ_FAILED_CONTACT_COUNTER")]
    pub const READ_FAILED_CONTACT_COUNTER: Opcode = Opcode::new(group::STATUS_PARAM, 0x01);
    #[doc(alias = "HCI_RESET_FAILED_CONTACT_COUNTER")]
    pub const RESET_FAILED_CONTACT_COUNTER: Opcode = Opcode::new(group::STATUS_PARAM, 0x02);
    #[doc(alias = "HCI_GET_LINK_QUALITY")]
    pub const GET_LINK_QUALITY: Opcode = Opcode::new(group::STATUS_PARAM, 0x03);
    #[doc(alias = "HCI_READ_RSSI")]
    pub const READ_RSSI: Opcode = Opcode::new(group::STATUS_PARAM, 0x05);
    #[doc(alias = "HCI_VENDOR_PATCH_START_OCF")]
    pub const VENDOR_PATCH_START: Opcode = Opcode::new(group::VENDOR, 0x4F);
    #[doc(alias = "HCI_VENDOR_PATCH_CONT_OCF")]
    pub const VENDOR_PATCH_CONTINUE: Opcode = Opcode::new(group::VENDOR, 0x4C);
    #[doc(alias = "HCI_VENDOR_PATCH_END_OCF")]
    pub const VENDOR_PATCH_END: Opcode = Opcode::new(group::VENDOR, 0x4F);
}

/// Events of the controller.
pub mod event {
    #[doc(alias = "HCI_INQUIRY_COMPLETE")]
    pub const INQUIRY_COMPLETE: u8 = 0x01;
    #[doc(alias = "HCI_INQUIRY_RESULT")]
    pub const INQUIRY_RESULT: u8 = 0x02;
    #[doc(alias = "HCI_CONNECTION_COMPLETE")]
    pub const CONNECTION_COMPLETE: u8 = 0x03;
    #[doc(alias = "HCI_CONNECTION_REQUEST")]
    pub const CONNECTION_REQUEST: u8 = 0x04;
    #[doc(alias = "HCI_DISCONNECTION_COMPLETE")]
    pub const DISCONNECTION_COMPLETE: u8 = 0x05;
    #[doc(alias = "HCI_AUTH_COMPLETE")]
    pub const AUTH_COMPLETE: u8 = 0x06;
    #[doc(alias = "HCI_REMOTE_NAME_REQ_COMPLETE")]
    pub const REMOTE_NAME_REQ_COMPLETE: u8 = 0x07;
    #[doc(alias = "HCI_ENCRYPTION_CHANGE")]
    pub const ENCRYPTION_CHANGE: u8 = 0x08;
    #[doc(alias = "HCI_CHANGE_CONN_LINK_KEY_COMPLETE")]
    pub const CHANGE_CONNECTION_LINK_KEY_COMPLETE: u8 = 0x09;
    #[doc(alias = "HCI_MASTER_LINK_KEY_COMPLETE")]
    pub const MASTER_LINK_KEY_COMPLETE: u8 = 0x0A;
    #[doc(alias = "HCI_READ_REMOTE_FEATURES_COMPLETE")]
    pub const READ_REMOTE_FEATURES_COMPLETE: u8 = 0x0B;
    #[doc(alias = "HCI_READ_REMOTE_VERSION_COMPLETE")]
    pub const READ_REMOTE_VERSION_COMPLETE: u8 = 0x0C;
    #[doc(alias = "HCI_QOS_SETUP_COMPLETE")]
    pub const QOS_SETUP_COMPLETE: u8 = 0x0D;
    #[doc(alias = "HCI_COMMAND_COMPLETE")]
    pub const COMMAND_COMPLETE: u8 = 0x0E;
    #[doc(alias = "HCI_COMMAND_STATUS")]
    pub const COMMAND_STATUS: u8 = 0x0F;
    #[doc(alias = "HCI_HARDWARE_ERROR")]
    pub const HARDWARE_ERROR: u8 = 0x10;
    #[doc(alias = "HCI_FLUSH_OCCURRED")]
    pub const FLUSH_OCCURRED: u8 = 0x11;
    #[doc(alias = "HCI_ROLE_CHANGE")]
    pub const ROLE_CHANGE: u8 = 0x12;
    #[doc(alias = "HCI_NBR_OF_COMPLETED_PACKETS")]
    pub const NUMBER_OF_COMPLETED_PACKETS: u8 = 0x13;
    #[doc(alias = "HCI_MODE_CHANGE")]
    pub const MODE_CHANGE: u8 = 0x14;
    #[doc(alias = "HCI_RETURN_LINK_KEYS")]
    pub const RETURN_LINK_KEYS: u8 = 0x15;
    #[doc(alias = "HCI_PIN_CODE_REQUEST")]
    pub const PIN_CODE_REQUEST: u8 = 0x16;
    #[doc(alias = "HCI_LINK_KEY_REQUEST")]
    pub const LINK_KEY_REQUEST: u8 = 0x17;
    #[doc(alias = "HCI_LINK_KEY_NOTIFICATION")]
    pub const LINK_KEY_NOTIFICATION: u8 = 0x18;
    #[doc(alias = "HCI_LOOPBACK_COMMAND")]
    pub const LOOPBACK_COMMAND: u8 = 0x19;
    #[doc(alias = "HCI_DATA_BUFFER_OVERFLOW")]
    pub const DATA_BUFFER_OVERFLOW: u8 = 0x1A;
    #[doc(alias = "HCI_MAX_SLOTS_CHANGE")]
    pub const MAX_SLOTS_CHANGE: u8 = 0x1B;
    #[doc(alias = "HCI_READ_CLOCK_OFFSET_COMPLETE")]
    pub const READ_CLOCK_OFFSET_COMPLETE: u8 = 0x1C;
    #[doc(alias = "HCI_CONN_PTYPE_CHANGED")]
    pub const CONNECTION_PTYPE_CHANGED: u8 = 0x1D;
    #[doc(alias = "HCI_QOS_VIOLATION")]
    pub const QOS_VIOLATION: u8 = 0x1E;
    #[doc(alias = "HCI_PSCAN_REP_MODE_CHANGE")]
    pub const PSCAN_REP_MODE_CHANGE: u8 = 0x20;
    #[doc(alias = "HCI_FLOW_SPEC_COMPLETE")]
    pub const FLOW_SPEC_COMPLETE: u8 = 0x21;
    #[doc(alias = "HCI_INQUIRY_RESULT_WITH_RSSI")]
    pub const INQUIRY_RESULT_WITH_RSSI: u8 = 0x22;
    #[doc(alias = "HCI_READ_REMOTE_EXT_FEATURES_COMPLETE")]
    pub const READ_REMOTE_EXT_FEATURES_COMPLETE: u8 = 0x23;
    #[doc(alias = "HCI_SYNC_CONN_COMPLETE")]
    pub const SYNC_CONNECTION_COMPLETE: u8 = 0x2C;
    #[doc(alias = "HCI_SYNC_CONN_CHANGED")]
    pub const SYNC_CONNECTION_CHANGED: u8 = 0x2D;
    #[doc(alias = "HCI_SNIFF_SUBRATING")]
    pub const SNIFF_SUBRATING: u8 = 0x2E;
    #[doc(alias = "HCI_EXTENDED_INQUIRY_RESULT")]
    pub const EXTENDED_INQUIRY_RESULT: u8 = 0x2F;
    #[doc(alias = "HCI_ENCRYPTION_KEY_REFRESH_COMPLETE")]
    pub const ENCRYPTION_KEY_REFRESH_COMPLETE: u8 = 0x30;
    #[doc(alias = "HCI_IO_CAPABILITY_REQUEST")]
    pub const IO_CAPABILITY_REQUEST: u8 = 0x31;
    #[doc(alias = "HCI_IO_CAPABILITY_RESPONSE")]
    pub const IO_CAPABILITY_RESPONSE: u8 = 0x32;
    #[doc(alias = "HCI_USER_CONFIRM_REQUEST")]
    pub const USER_CONFIRM_REQUEST: u8 = 0x33;
    #[doc(alias = "HCI_USER_PASSKEY_REQUEST")]
    pub const USER_PASSKEY_REQUEST: u8 = 0x34;
    #[doc(alias = "HCI_REMOTE_OOB_DATA_REQUEST")]
    pub const REMOTE_OOB_DATA_REQUEST: u8 = 0x35;
    #[doc(alias = "HCI_SIMPLE_PAIRING_COMPLETE")]
    pub const SIMPLE_PAIRING_COMPLETE: u8 = 0x36;
    #[doc(alias = "HCI_LINK_SUPERVISION_TIMEOUT_CHANGED")]
    pub const LINK_SUPERVISION_TIMEOUT_CHANGED: u8 = 0x38;
    #[doc(alias = "HCI_ENHANCED_FLUSH_COMPLETE")]
    pub const ENHANCED_FLUSH_COMPLETE: u8 = 0x39;
    #[doc(alias = "HCI_USER_PASSKEY_NOTIFY")]
    pub const USER_PASSKEY_NOTIFY: u8 = 0x3B;
    #[doc(alias = "HCI_KEYPRESS_NOTIFY")]
    pub const KEYPRESS_NOTIFY: u8 = 0x3C;
    #[doc(alias = "HCI_REMOTE_HOST_FEATURES_NOTIFY")]
    pub const REMOTE_HOST_FEATURES_NOTIFY: u8 = 0x3D;
    #[doc(alias = "HCI_VENDOR_SPECIFIC_EVENT")]
    pub const VENDOR_SPECIFIC_EVENT: u8 = 0xFF;
}

/// First parameter of [`event::VENDOR_SPECIFIC_EVENT`].
pub mod vendor_event {
    /// The button next to the card slot was pressed.
    #[doc(alias = "HCI_VENDOR_BEGIN_PAIRING")]
    pub const BEGIN_PAIRING: u8 = 0x08;
    /// The button next to the card slot was held.
    #[doc(alias = "HCI_VENDOR_CLEAR_PAIRED_DEVICES")]
    pub const CLEAR_PAIRED_DEVICES: u8 = 0x09;
}

/// Result of a command, or the reason why a connection ended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status(pub u8);

impl Status {
    #[doc(alias = "HCI_SUCCESS")]
    pub const SUCCESS: Status = Status(0x00);
    #[doc(alias = "HCI_UNKNOWN_HCI_COMMAND")]
    pub const UNKNOWN_HCI_COMMAND: Status = Status(0x01);
    #[doc(alias = "HCI_NO_CONNECTION")]
    pub const NO_CONNECTION: Status = Status(0x02);
    #[doc(alias = "HCI_HW_FAILURE")]
    pub const HARDWARE_FAILURE: Status = Status(0x03);
    #[doc(alias = "HCI_PAGE_TIMEOUT")]
    pub const PAGE_TIMEOUT: Status = Status(0x04);
    #[doc(alias = "HCI_AUTHENTICATION_FAILURE")]
    pub const AUTHENTICATION_FAILURE: Status = Status(0x05);
    #[doc(alias = "HCI_KEY_MISSING")]
    pub const KEY_MISSING: Status = Status(0x06);
    #[doc(alias = "HCI_MEMORY_FULL")]
    pub const MEMORY_FULL: Status = Status(0x07);
    #[doc(alias = "HCI_CONN_TIMEOUT")]
    pub const CONNECTION_TIMEOUT: Status = Status(0x08);
    #[doc(alias = "HCI_MAX_NUMBER_OF_CONNECTIONS")]
    pub const MAX_NUMBER_OF_CONNECTIONS: Status = Status(0x09);
    #[doc(alias = "HCI_MAX_NUMBER_OF_SCO_CONNECTIONS_TO_DEVICE")]
    pub const MAX_NUMBER_OF_SCO_CONNECTIONS_TO_DEVICE: Status = Status(0x0A);
    #[doc(alias = "HCI_ACL_CONNECTION_EXISTS")]
    pub const ACL_CONNECTION_EXISTS: Status = Status(0x0B);
    #[doc(alias = "HCI_COMMAND_DISSALLOWED")]
    pub const COMMAND_DISALLOWED: Status = Status(0x0C);
    #[doc(alias = "HCI_HOST_REJECTED_DUE_TO_LIMITED_RESOURCES")]
    pub const HOST_REJECTED_DUE_TO_LIMITED_RESOURCES: Status = Status(0x0D);
    #[doc(alias = "HCI_HOST_REJECTED_DUE_TO_SECURITY_REASONS")]
    pub const HOST_REJECTED_DUE_TO_SECURITY_REASONS: Status = Status(0x0E);
    #[doc(alias = "HCI_HOST_REJECTED_DUE_TO_REMOTE_DEVICE_ONLY_PERSONAL_SERVICE")]
    pub const HOST_REJECTED_DUE_TO_REMOTE_DEVICE_ONLY_PERSONAL_SERVICE: Status = Status(0x0F);
    #[doc(alias = "HCI_HOST_TIMEOUT")]
    pub const HOST_TIMEOUT: Status = Status(0x10);
    #[doc(alias = "HCI_UNSUPPORTED_FEATURE_OR_PARAMETER_VALUE")]
    pub const UNSUPPORTED_FEATURE_OR_PARAMETER_VALUE: Status = Status(0x11);
    #[doc(alias = "HCI_INVALID_HCI_COMMAND_PARAMETERS")]
    pub const INVALID_HCI_COMMAND_PARAMETERS: Status = Status(0x12);
    #[doc(alias = "HCI_OTHER_END_TERMINATED_CONN_USER_ENDED")]
    pub const OTHER_END_TERMINATED_CONNECTION_USER_ENDED: Status = Status(0x13);
    #[doc(alias = "HCI_OTHER_END_TERMINATED_CONN_LOW_RESOURCES")]
    pub const OTHER_END_TERMINATED_CONNECTION_LOW_RESOURCES: Status = Status(0x14);
    #[doc(alias = "HCI_OTHER_END_TERMINATED_CONN_ABOUT_TO_POWER_OFF")]
    pub const OTHER_END_TERMINATED_CONNECTION_ABOUT_TO_POWER_OFF: Status = Status(0x15);
    #[doc(alias = "HCI_CONN_TERMINATED_BY_LOCAL_HOST")]
    pub const CONNECTION_TERMINATED_BY_LOCAL_HOST: Status = Status(0x16);
    #[doc(alias = "HCI_REPEATED_ATTEMPTS")]
    pub const REPEATED_ATTEMPTS: Status = Status(0x17);
    #[doc(alias = "HCI_PAIRING_NOT_ALLOWED")]
    pub const PAIRING_NOT_ALLOWED: Status = Status(0x18);
    #[doc(alias = "HCI_UNKNOWN_LMP_PDU")]
    pub const UNKNOWN_LMP_PDU: Status = Status(0x19);
    #[doc(alias = "HCI_UNSUPPORTED_REMOTE_FEATURE")]
    pub const UNSUPPORTED_REMOTE_FEATURE: Status = Status(0x1A);
    #[doc(alias = "HCI_SCO_OFFSET_REJECTED")]
    pub const SCO_OFFSET_REJECTED: Status = Status(0x1B);
    #[doc(alias = "HCI_SCO_INTERVAL_REJECTED")]
    pub const SCO_INTERVAL_REJECTED: Status = Status(0x1C);
    #[doc(alias = "HCI_SCO_AIR_MODE_REJECTED")]
    pub const SCO_AIR_MODE_REJECTED: Status = Status(0x1D);
    #[doc(alias = "HCI_INVALID_LMP_PARAMETERS")]
    pub const INVALID_LMP_PARAMETERS: Status = Status(0x1E);
    #[doc(alias = "HCI_UNSPECIFIED_ERROR")]
    pub const UNSPECIFIED_ERROR: Status = Status(0x1F);
    #[doc(alias = "HCI_UNSUPPORTED_LMP_PARAMETER_VALUE")]
    pub const UNSUPPORTED_LMP_PARAMETER_VALUE: Status = Status(0x20);
    #[doc(alias = "HCI_ROLE_CHANGE_NOT_ALLOWED")]
    pub const ROLE_CHANGE_NOT_ALLOWED: Status = Status(0x21);
    #[doc(alias = "HCI_LMP_RESPONSE_TIMEOUT")]
    pub const LMP_RESPONSE_TIMEOUT: Status = Status(0x22);
    #[doc(alias = "HCI_LMP_ERROR_TRANSACTION_COLLISION")]
    pub const LMP_ERROR_TRANSACTION_COLLISION: Status = Status(0x23);
    #[doc(alias = "HCI_LMP_PDU_NOT_ALLOWED")]
    pub const LMP_PDU_NOT_ALLOWED: Status = Status(0x24);
    #[doc(alias = "HCI_ENCRYPTION_MODE_NOT_ACCEPTABLE")]
    pub const ENCRYPTION_MODE_NOT_ACCEPTABLE: Status = Status(0x25);
    #[doc(alias = "HCI_UNIT_KEY_USED")]
    pub const UNIT_KEY_USED: Status = Status(0x26);
    #[doc(alias = "HCI_QOS_NOT_SUPPORTED")]
    pub const QOS_NOT_SUPPORTED: Status = Status(0x27);
    #[doc(alias = "HCI_INSTANT_PASSED")]
    pub const INSTANT_PASSED: Status = Status(0x28);
    #[doc(alias = "HCI_PAIRING_UNIT_KEY_NOT_SUPPORTED")]
    pub const PAIRING_UNIT_KEY_NOT_SUPPORTED: Status = Status(0x29);
}

impl fmt::Debug for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match *self {
            Status::SUCCESS => "SUCCESS",
            Status::UNKNOWN_HCI_COMMAND => "UNKNOWN_HCI_COMMAND",
            Status::NO_CONNECTION => "NO_CONNECTION",
            Status::HARDWARE_FAILURE => "HARDWARE_FAILURE",
            Status::PAGE_TIMEOUT => "PAGE_TIMEOUT",
            Status::AUTHENTICATION_FAILURE => "AUTHENTICATION_FAILURE",
            Status::KEY_MISSING => "KEY_MISSING",
            Status::MEMORY_FULL => "MEMORY_FULL",
            Status::CONNECTION_TIMEOUT => "CONNECTION_TIMEOUT",
            Status::MAX_NUMBER_OF_CONNECTIONS => "MAX_NUMBER_OF_CONNECTIONS",
            Status::MAX_NUMBER_OF_SCO_CONNECTIONS_TO_DEVICE => {
                "MAX_NUMBER_OF_SCO_CONNECTIONS_TO_DEVICE"
            }
            Status::ACL_CONNECTION_EXISTS => "ACL_CONNECTION_EXISTS",
            Status::COMMAND_DISALLOWED => "COMMAND_DISALLOWED",
            Status::HOST_REJECTED_DUE_TO_LIMITED_RESOURCES => {
                "HOST_REJECTED_DUE_TO_LIMITED_RESOURCES"
            }
            Status::HOST_REJECTED_DUE_TO_SECURITY_REASONS => {
                "HOST_REJECTED_DUE_TO_SECURITY_REASONS"
            }
            Status::HOST_REJECTED_DUE_TO_REMOTE_DEVICE_ONLY_PERSONAL_SERVICE => {
                "HOST_REJECTED_DUE_TO_REMOTE_DEVICE_ONLY_PERSONAL_SERVICE"
            }
            Status::HOST_TIMEOUT => "HOST_TIMEOUT",
            Status::UNSUPPORTED_FEATURE_OR_PARAMETER_VALUE => {
                "UNSUPPORTED_FEATURE_OR_PARAMETER_VALUE"
            }
            Status::INVALID_HCI_COMMAND_PARAMETERS => "INVALID_HCI_COMMAND_PARAMETERS",
            Status::OTHER_END_TERMINATED_CONNECTION_USER_ENDED => {
                "OTHER_END_TERMINATED_CONNECTION_USER_ENDED"
            }
            Status::OTHER_END_TERMINATED_CONNECTION_LOW_RESOURCES => {
                "OTHER_END_TERMINATED_CONNECTION_LOW_RESOURCES"
            }
            Status::OTHER_END_TERMINATED_CONNECTION_ABOUT_TO_POWER_OFF => {
                "OTHER_END_TERMINATED_CONNECTION_ABOUT_TO_POWER_OFF"
            }
            Status::CONNECTION_TERMINATED_BY_LOCAL_HOST => "CONNECTION_TERMINATED_BY_LOCAL_HOST",
            Status::REPEATED_ATTEMPTS => "REPEATED_ATTEMPTS",
            Status::PAIRING_NOT_ALLOWED => "PAIRING_NOT_ALLOWED",
            Status::UNKNOWN_LMP_PDU => "UNKNOWN_LMP_PDU",
            Status::UNSUPPORTED_REMOTE_FEATURE => "UNSUPPORTED_REMOTE_FEATURE",
            Status::SCO_OFFSET_REJECTED => "SCO_OFFSET_REJECTED",
            Status::SCO_INTERVAL_REJECTED => "SCO_INTERVAL_REJECTED",
            Status::SCO_AIR_MODE_REJECTED => "SCO_AIR_MODE_REJECTED",
            Status::INVALID_LMP_PARAMETERS => "INVALID_LMP_PARAMETERS",
            Status::UNSPECIFIED_ERROR => "UNSPECIFIED_ERROR",
            Status::UNSUPPORTED_LMP_PARAMETER_VALUE => "UNSUPPORTED_LMP_PARAMETER_VALUE",
            Status::ROLE_CHANGE_NOT_ALLOWED => "ROLE_CHANGE_NOT_ALLOWED",
            Status::LMP_RESPONSE_TIMEOUT => "LMP_RESPONSE_TIMEOUT",
            Status::LMP_ERROR_TRANSACTION_COLLISION => "LMP_ERROR_TRANSACTION_COLLISION",
            Status::LMP_PDU_NOT_ALLOWED => "LMP_PDU_NOT_ALLOWED",
            Status::ENCRYPTION_MODE_NOT_ACCEPTABLE => "ENCRYPTION_MODE_NOT_ACCEPTABLE",
            Status::UNIT_KEY_USED => "UNIT_KEY_USED",
            Status::QOS_NOT_SUPPORTED => "QOS_NOT_SUPPORTED",
            Status::INSTANT_PASSED => "INSTANT_PASSED",
            Status::PAIRING_UNIT_KEY_NOT_SUPPORTED => "PAIRING_UNIT_KEY_NOT_SUPPORTED",
            Status(code) => return write!(f, "Status({code:#04x})"),
        })
    }
}
