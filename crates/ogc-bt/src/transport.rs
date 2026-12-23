// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Connection to the Bluetooth controller, which is a USB device.

use crate::Error;

/// USB vendor of the controller in the console.
pub const VENDOR: u16 = 0x057e;
/// USB product of the controller in the console.
pub const PRODUCT: u16 = 0x0305;
/// Bulk endpoint for data to the controller.
pub const ENDPOINT_DATA_OUT: u8 = 0x02;
/// Bulk endpoint for data from the controller. Goes to
/// [`Stack::handle_acl`](crate::Stack::handle_acl).
pub const ENDPOINT_DATA_IN: u8 = 0x82;
/// Interrupt endpoint for events. Goes to
/// [`Stack::handle_event`](crate::Stack::handle_event).
pub const ENDPOINT_EVENT: u8 = 0x81;
/// Request type of the control transfers that carry commands. Request, value
/// and index are zero.
pub const COMMAND_REQUEST_TYPE: u8 = 0x20;
/// Buffer size that holds any data packet.
#[doc(alias = "ACL_BUF_SIZE")]
pub const DATA_BUFFER_SIZE: usize = 1800;
/// Buffer size that holds any command or event.
#[doc(alias = "CTRL_BUF_SIZE")]
pub const EVENT_BUFFER_SIZE: usize = 660;

/// Way to the controller.
pub trait Transport {
    /// Sends a command, from the opcode on.
    fn send_command(&mut self, command: &[u8]) -> Result<(), Error>;

    /// Sends a data packet, from the connection handle on.
    fn send_data(&mut self, packet: &[u8]) -> Result<(), Error>;
}

impl<T: Transport + ?Sized> Transport for &mut T {
    fn send_command(&mut self, command: &[u8]) -> Result<(), Error> {
        (**self).send_command(command)
    }

    fn send_data(&mut self, packet: &[u8]) -> Result<(), Error> {
        (**self).send_data(packet)
    }
}
