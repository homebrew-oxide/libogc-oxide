// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008, 2009 DAVY Guillaume, dhewg

use ogc_core::usb::{DeviceDescriptor, ENDPOINT_INTERRUPT, class};

/// Length of the reports of a keyboard in the boot protocol.
pub const REPORT_LEN: usize = 8;

/// Code of the first of the eight modifier keys.
const FIRST_MODIFIER: u8 = 224;
/// Fills the report while too many keys are pressed.
const ROLL_OVER: u8 = 1;
/// Lower codes are errors.
const FIRST_KEY: u8 = 4;

/// Pressed keys.
#[doc(alias = "ukbd_data")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    modifiers: u8,
    keys: [u8; 6],
}

impl Report {
    /// Decodes a report, or `None` if it tells nothing about the keys.
    pub(crate) fn parse(data: &[u8; REPORT_LEN]) -> Option<Report> {
        let [modifiers, _, keys @ ..] = *data;
        (keys[0] != ROLL_OVER).then_some(Report { modifiers, keys })
    }

    fn has(&self, key: u8) -> bool {
        self.keys.contains(&key)
    }

    /// Keys that changed since the report before, and whether they are pressed
    /// now.
    #[doc(alias = "USBKeyboard_Scan")]
    pub(crate) fn changes(self, before: Report) -> impl Iterator<Item = (u8, bool)> {
        let modifiers = (0..8).filter_map(move |bit| {
            let is_pressed = self.modifiers >> bit & 1 != 0;
            let was_pressed = before.modifiers >> bit & 1 != 0;
            (is_pressed != was_pressed).then_some((FIRST_MODIFIER + bit, is_pressed))
        });
        let keys = (0..6).flat_map(move |i| {
            let (old, new) = (before.keys[i], self.keys[i]);
            let released = (old >= FIRST_KEY && !self.has(old)).then_some((old, false));
            let pressed = (new >= FIRST_KEY && !before.has(new)).then_some((new, true));
            released.into_iter().chain(pressed)
        });
        modifiers.chain(keys)
    }
}

/// Where a USB device has a keyboard.
#[doc(alias = "ukbd")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyboardInterface {
    /// Value for the request that selects the configuration.
    pub configuration: u8,
    pub interface: u8,
    pub alternate_setting: u8,
    /// Address of the endpoint with the reports.
    pub endpoint: u8,
    pub max_packet_size: u16,
}

impl KeyboardInterface {
    /// Finds the first keyboard that knows the boot protocol.
    pub fn find(device: &DeviceDescriptor) -> Option<KeyboardInterface> {
        device.configurations.iter().find_map(|configuration| {
            configuration.interfaces.iter().find_map(|interface| {
                let kind = (interface.class, interface.subclass, interface.protocol);
                if kind != (class::HID, class::SUBCLASS_BOOT, class::PROTOCOL_KEYBOARD) {
                    return None;
                }
                let endpoint = interface.endpoints.iter().find(|endpoint| {
                    endpoint.attributes == ENDPOINT_INTERRUPT && endpoint.is_to_host()
                })?;
                Some(KeyboardInterface {
                    configuration: configuration.value,
                    interface: interface.number,
                    alternate_setting: interface.alternate_setting,
                    endpoint: endpoint.address,
                    max_packet_size: endpoint.max_packet_size,
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn changes(before: [u8; 8], after: [u8; 8]) -> Vec<(u8, bool)> {
        let [before, after] = [before, after].map(|data| Report::parse(&data).unwrap());
        after.changes(before).collect()
    }

    #[test]
    fn changes_are_found() {
        let none = [0; 8];
        assert_eq!(changes(none, none), []);
        let two = [0x22, 0, 4, 5, 0, 0, 0, 0];
        assert_eq!(
            changes(none, two),
            [(225, true), (229, true), (4, true), (5, true)]
        );
        // Keys move up when an earlier one is released.
        let one = [0x20, 0, 5, 0, 0, 0, 0, 0];
        assert_eq!(changes(two, one), [(225, false), (4, false)]);
        assert_eq!(changes(one, two), [(225, true), (4, true)]);
        assert_eq!(Report::parse(&[0, 0, 1, 1, 1, 1, 1, 1]), None);
        assert_eq!(changes(none, [0, 0, 2, 3, 0, 0, 0, 0]), []);
    }

    #[test]
    fn keyboards_are_found_in_descriptors() {
        let mut data = Vec::new();
        data.extend([18, 1, 0, 2, 0, 0, 0, 8, 0x5e, 4, 1, 0, 0, 1, 0, 0, 0, 1]);
        data.extend([9, 2, 59, 0, 2, 7, 0, 0xa0, 50]);
        // A mouse comes first.
        data.extend([9, 4, 0, 0, 1, 3, 1, 2, 0, 7, 5, 0x81, 3, 4, 0, 10]);
        data.extend([9, 4, 1, 0, 2, 3, 1, 1, 0]);
        data.extend([7, 5, 0x02, 3, 8, 0, 10, 7, 5, 0x83, 3, 8, 0, 10]);
        let (device, configuration) = data.split_at(18);
        let mut device = DeviceDescriptor::parse(device).unwrap();
        assert_eq!(KeyboardInterface::find(&device), None);
        device
            .configurations
            .extend(ogc_core::usb::Configuration::parse(configuration));
        assert_eq!(
            KeyboardInterface::find(&device),
            Some(KeyboardInterface {
                configuration: 7,
                interface: 1,
                alternate_setting: 0,
                endpoint: 0x83,
                max_packet_size: 8,
            })
        );
    }
}
