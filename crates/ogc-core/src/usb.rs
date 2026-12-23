// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! USB descriptors and the messages for the USB services of the Wii.

use alloc::string::String;
use alloc::vec::Vec;

/// Values for the class, subclass and protocol of an interface.
pub mod class {
    #[doc(alias = "USB_CLASS_HID")]
    pub const HID: u8 = 0x03;
    #[doc(alias = "USB_SUBCLASS_NONE")]
    pub const SUBCLASS_NONE: u8 = 0;
    #[doc(alias = "USB_SUBCLASS_BOOT")]
    pub const SUBCLASS_BOOT: u8 = 1;
    #[doc(alias = "USB_PROTOCOL_NONE")]
    pub const PROTOCOL_NONE: u8 = 0;
    #[doc(alias = "USB_PROTOCOL_KEYBOARD")]
    pub const PROTOCOL_KEYBOARD: u8 = 1;
    #[doc(alias = "USB_PROTOCOL_MOUSE")]
    pub const PROTOCOL_MOUSE: u8 = 2;
}

/// Kinds of reports of an input device.
pub mod report {
    #[doc(alias = "USB_REPTYPE_INPUT")]
    pub const INPUT: u8 = 1;
    #[doc(alias = "USB_REPTYPE_OUTPUT")]
    pub const OUTPUT: u8 = 2;
    #[doc(alias = "USB_REPTYPE_FEATURE")]
    pub const FEATURE: u8 = 3;
}

/// Kinds of descriptors.
pub mod descriptor {
    #[doc(alias = "USB_DT_DEVICE")]
    pub const DEVICE: u8 = 0x01;
    #[doc(alias = "USB_DT_CONFIG")]
    pub const CONFIGURATION: u8 = 0x02;
    #[doc(alias = "USB_DT_STRING")]
    pub const STRING: u8 = 0x03;
    #[doc(alias = "USB_DT_INTERFACE")]
    pub const INTERFACE: u8 = 0x04;
    #[doc(alias = "USB_DT_ENDPOINT")]
    pub const ENDPOINT: u8 = 0x05;
    #[doc(alias = "USB_DT_DEVICE_QUALIFIER")]
    pub const DEVICE_QUALIFIER: u8 = 0x06;
    #[doc(alias = "USB_DT_OTHER_SPEED_CONFIG")]
    pub const OTHER_SPEED_CONFIGURATION: u8 = 0x07;
    #[doc(alias = "USB_DT_INTERFACE_POWER")]
    pub const INTERFACE_POWER: u8 = 0x08;
    #[doc(alias = "USB_DT_OTG")]
    pub const OTG: u8 = 0x09;
    #[doc(alias = "USB_DT_DEBUG")]
    pub const DEBUG: u8 = 0x10;
    #[doc(alias = "USB_DT_INTERFACE_ASSOCIATION")]
    pub const INTERFACE_ASSOCIATION: u8 = 0x11;
    #[doc(alias = "USB_DT_HID")]
    pub const HID: u8 = 0x21;
    #[doc(alias = "USB_DT_REPORT")]
    pub const REPORT: u8 = 0x22;
    #[doc(alias = "USB_DT_PHYSICAL")]
    pub const PHYSICAL: u8 = 0x23;
    #[doc(alias = "USB_DT_CLASS_SPECIFIC_INTERFACE")]
    pub const CLASS_INTERFACE: u8 = 0x24;
    #[doc(alias = "USB_DT_CLASS_SPECIFIC_ENDPOINT")]
    pub const CLASS_ENDPOINT: u8 = 0x25;
    #[doc(alias = "USB_DT_HUB")]
    pub const HUB: u8 = 0x29;
}

/// Sizes of descriptors in bytes.
pub mod descriptor_size {
    #[doc(alias = "USB_DT_DEVICE_SIZE")]
    pub const DEVICE: usize = 18;
    #[doc(alias = "USB_DT_CONFIG_SIZE")]
    pub const CONFIGURATION: usize = 9;
    #[doc(alias = "USB_DT_INTERFACE_SIZE")]
    pub const INTERFACE: usize = 9;
    #[doc(alias = "USB_DT_ENDPOINT_SIZE")]
    pub const ENDPOINT: usize = 7;
    #[doc(alias = "USB_DT_ENDPOINT_AUDIO_SIZE")]
    pub const AUDIO_ENDPOINT: usize = 9;
    #[doc(alias = "USB_DT_HID_SIZE")]
    pub const HID: usize = 9;
    #[doc(alias = "USB_DT_MINREPORT_SIZE")]
    pub const MIN_REPORT: usize = 8;
    /// Fixed part of a hub descriptor.
    #[doc(alias = "USB_DT_HUB_NONVAR_SIZE")]
    pub const HUB: usize = 7;
}

/// Numbers of requests.
pub mod request {
    #[doc(alias = "USB_REQ_GETSTATUS")]
    pub const GET_STATUS: u8 = 0x00;
    #[doc(alias = "USB_REQ_CLEARFEATURE")]
    pub const CLEAR_FEATURE: u8 = 0x01;
    #[doc(alias = "USB_REQ_SETFEATURE")]
    pub const SET_FEATURE: u8 = 0x03;
    #[doc(alias = "USB_REQ_SETADDRESS")]
    pub const SET_ADDRESS: u8 = 0x05;
    #[doc(alias = "USB_REQ_GETDESCRIPTOR")]
    pub const GET_DESCRIPTOR: u8 = 0x06;
    #[doc(alias = "USB_REQ_SETDESCRIPTOR")]
    pub const SET_DESCRIPTOR: u8 = 0x07;
    #[doc(alias = "USB_REQ_GETCONFIG")]
    pub const GET_CONFIGURATION: u8 = 0x08;
    #[doc(alias = "USB_REQ_SETCONFIG")]
    pub const SET_CONFIGURATION: u8 = 0x09;
    #[doc(alias = "USB_REQ_GETINTERFACE")]
    pub const GET_INTERFACE: u8 = 0x0a;
    #[doc(alias = "USB_REQ_SETINTERFACE")]
    pub const SET_INTERFACE: u8 = 0x0b;
    #[doc(alias = "USB_REQ_SYNCFRAME")]
    pub const SYNC_FRAME: u8 = 0x0c;
    #[doc(alias = "USB_REQ_GETREPORT")]
    pub const GET_REPORT: u8 = 0x01;
    #[doc(alias = "USB_REQ_GETIDLE")]
    pub const GET_IDLE: u8 = 0x02;
    #[doc(alias = "USB_REQ_GETPROTOCOL")]
    pub const GET_PROTOCOL: u8 = 0x03;
    #[doc(alias = "USB_REQ_SETREPORT")]
    pub const SET_REPORT: u8 = 0x09;
    #[doc(alias = "USB_REQ_SETIDLE")]
    pub const SET_IDLE: u8 = 0x0a;
    #[doc(alias = "USB_REQ_SETPROTOCOL")]
    pub const SET_PROTOCOL: u8 = 0x0b;
}

/// Parts of the request type, to be combined.
pub mod request_type {
    #[doc(alias = "USB_CTRLTYPE_DIR_HOST2DEVICE")]
    pub const TO_DEVICE: u8 = 0;
    #[doc(alias = "USB_CTRLTYPE_DIR_DEVICE2HOST")]
    pub const TO_HOST: u8 = 1 << 7;
    #[doc(alias = "USB_CTRLTYPE_TYPE_STANDARD")]
    pub const STANDARD: u8 = 0;
    #[doc(alias = "USB_CTRLTYPE_TYPE_CLASS")]
    pub const CLASS: u8 = 1 << 5;
    #[doc(alias = "USB_CTRLTYPE_TYPE_VENDOR")]
    pub const VENDOR: u8 = 2 << 5;
    #[doc(alias = "USB_CTRLTYPE_TYPE_RESERVED")]
    pub const RESERVED: u8 = 3 << 5;
    #[doc(alias = "USB_CTRLTYPE_REC_DEVICE")]
    pub const DEVICE: u8 = 0;
    #[doc(alias = "USB_CTRLTYPE_REC_INTERFACE")]
    pub const INTERFACE: u8 = 1;
    #[doc(alias = "USB_CTRLTYPE_REC_ENDPOINT")]
    pub const ENDPOINT: u8 = 2;
    #[doc(alias = "USB_CTRLTYPE_REC_OTHER")]
    pub const OTHER: u8 = 3;
    #[doc(alias = "USB_REQTYPE_INTERFACE_GET")]
    pub const INTERFACE_GET: u8 = TO_HOST | CLASS | INTERFACE;
    #[doc(alias = "USB_REQTYPE_INTERFACE_SET")]
    pub const INTERFACE_SET: u8 = TO_DEVICE | CLASS | INTERFACE;
    #[doc(alias = "USB_REQTYPE_ENDPOINT_GET")]
    pub const ENDPOINT_GET: u8 = TO_HOST | CLASS | ENDPOINT;
    #[doc(alias = "USB_REQTYPE_ENDPOINT_SET")]
    pub const ENDPOINT_SET: u8 = TO_DEVICE | CLASS | ENDPOINT;
}

/// Feature of an endpoint that is set while it does not transfer.
#[doc(alias = "USB_FEATURE_ENDPOINT_HALT")]
pub const ENDPOINT_HALT: u16 = 0;
/// Attribute of endpoints for bulk transfers.
#[doc(alias = "USB_ENDPOINT_BULK")]
pub const ENDPOINT_BULK: u8 = 0x02;
/// Attribute of endpoints for interrupt transfers.
#[doc(alias = "USB_ENDPOINT_INTERRUPT")]
pub const ENDPOINT_INTERRUPT: u8 = 0x03;
/// Direction bit in the address of endpoints that send to the host.
#[doc(alias = "USB_ENDPOINT_IN")]
pub const ENDPOINT_IN: u8 = 0x80;
/// The same bit of endpoints that receive from the host.
#[doc(alias = "USB_ENDPOINT_OUT")]
pub const ENDPOINT_OUT: u8 = 0x00;

/// First part of a control transfer. The length follows from its data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// Direction, type and recipient from [`request_type`].
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
}

impl Setup {
    /// Request for a descriptor.
    #[doc(alias = "__usb_getdesc")]
    pub fn get_descriptor(kind: u8, number: u8, index: u16) -> Self {
        let recipient = match kind {
            descriptor::HID | descriptor::REPORT | descriptor::PHYSICAL => request_type::INTERFACE,
            _ => request_type::DEVICE,
        };
        Self {
            request_type: request_type::TO_HOST | recipient,
            request: request::GET_DESCRIPTOR,
            value: u16::from_be_bytes([kind, number]),
            index,
        }
    }

    /// Whether the device sends the data.
    pub fn is_to_host(&self) -> bool {
        self.request_type & request_type::TO_HOST != 0
    }
}

/// What a message to version 5 of the services asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    Control(Setup),
    Bulk {
        endpoint: u8,
    },
    Interrupt {
        endpoint: u8,
    },
    /// Interrupt transfer of the service for input devices.
    InputInterrupt {
        endpoint: u8,
    },
    Isochronous {
        endpoint: u8,
        packets: u8,
        sizes: u32,
    },
}

/// Size of a [`Message`] for the services.
pub const MESSAGE_SIZE: usize = 64;

impl Message {
    /// Encodes the message for a device, with the address and length of its data.
    #[doc(alias = "_usb_msg")]
    pub fn encode(&self, device: i32, data: u32, len: u16) -> [u8; MESSAGE_SIZE] {
        let mut out = [0; MESSAGE_SIZE];
        let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, &device.to_be_bytes());
        let data = data.to_be_bytes();
        let len = len.to_be_bytes();
        match *self {
            Message::Control(setup) => {
                put(8, &[setup.request_type, setup.request]);
                put(10, &setup.value.to_be_bytes());
                put(12, &setup.index.to_be_bytes());
                put(14, &len);
                put(16, &data);
            }
            Message::Bulk { endpoint } => {
                put(8, &data);
                put(12, &len);
                put(18, &[endpoint]);
            }
            Message::Interrupt { endpoint } => {
                put(8, &data);
                put(12, &len);
                put(14, &[endpoint]);
            }
            Message::InputInterrupt { endpoint } => {
                let is_output = u32::from(endpoint & ENDPOINT_IN == 0);
                put(8, &is_output.to_be_bytes());
            }
            Message::Isochronous {
                endpoint,
                packets,
                sizes,
            } => {
                put(8, &data);
                put(12, &sizes.to_be_bytes());
                put(16, &[packets, endpoint]);
            }
        }
        out
    }
}

/// Device that a service knows.
#[doc(alias = "usb_device_entry")]
#[doc(alias = "_usb_device_entry")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceEntry {
    /// Number of the device. It is zero in the list of the old service.
    pub id: i32,
    pub vendor: u16,
    pub product: u16,
    /// Changes when the device is attached again.
    pub token: u32,
}

impl DeviceEntry {
    /// Decodes the list of version 5 of the services.
    pub fn list(data: &[u8]) -> Vec<Self> {
        let (entries, _) = data.as_chunks::<12>();
        entries
            .iter()
            .map(|e| Self {
                id: i32::from_be_bytes([e[0], e[1], e[2], e[3]]),
                vendor: u16::from_be_bytes([e[4], e[5]]),
                product: u16::from_be_bytes([e[6], e[7]]),
                token: u32::from_be_bytes([e[8], e[9], e[10], e[11]]),
            })
            .take_while(|e| e.id != 0)
            .collect()
    }

    /// Decodes the list of the old service.
    pub fn old_list(data: &[u8]) -> Vec<Self> {
        let (entries, _) = data.as_chunks::<8>();
        entries
            .iter()
            .map(|e| Self {
                vendor: u16::from_be_bytes([e[4], e[5]]),
                product: u16::from_be_bytes([e[6], e[7]]),
                ..Self::default()
            })
            .collect()
    }
}

/// How a service hands out descriptors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// As the device sends them, with little endian numbers.
    Packed,
    /// Each descriptor starts at a multiple of four bytes, and numbers are big
    /// endian.
    Padded,
}

/// Reads descriptors one after another.
struct Reader<'a> {
    rest: &'a [u8],
    layout: Layout,
}

impl<'a> Reader<'a> {
    fn half(&self, bytes: [u8; 2]) -> u16 {
        match self.layout {
            Layout::Packed => u16::from_le_bytes(bytes),
            Layout::Padded => u16::from_be_bytes(bytes),
        }
    }

    fn skip(&mut self, len: usize) {
        let len = match self.layout {
            Layout::Packed => len,
            Layout::Padded => len.next_multiple_of(4),
        };
        self.rest = self.rest.get(len..).unwrap_or(&[]);
    }

    /// Takes a descriptor and moves on by the length that it states.
    fn take<const N: usize>(&mut self) -> Option<&'a [u8; N]> {
        let descriptor = self.rest.first_chunk::<N>()?;
        self.skip(usize::from(descriptor[0]).max(1));
        Some(descriptor)
    }

    /// Takes all descriptors before the next interface or endpoint.
    #[doc(alias = "__find_next_endpoint")]
    fn others(&mut self) -> &'a [u8] {
        let start = self.rest;
        // A length of zero would never end.
        while let [len @ (1..), kind, _, ..] = *self.rest {
            if matches!(kind, descriptor::ENDPOINT | descriptor::INTERFACE) {
                break;
            }
            self.skip(len.into());
        }
        &start[..start.len() - self.rest.len()]
    }
}

/// Description of a device.
#[doc(alias = "usb_devdesc")]
#[doc(alias = "_usbdevdesc")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceDescriptor {
    /// Supported version of the standard, as a binary coded decimal.
    pub usb_version: u16,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    /// Largest packet of endpoint zero.
    pub max_packet_size: u8,
    pub vendor: u16,
    pub product: u16,
    /// Version of the device, as a binary coded decimal.
    pub version: u16,
    /// Number of the string with the manufacturer.
    pub manufacturer_string: u8,
    /// Number of the string with the product name.
    pub product_string: u8,
    /// Number of the string with the serial number.
    pub serial_string: u8,
    /// How many configurations the device has.
    pub configuration_count: u8,
    /// Configurations that were read.
    pub configurations: Vec<Configuration>,
}

/// One way to use a device.
#[doc(alias = "usb_configurationdesc")]
#[doc(alias = "_usbconfdesc")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Configuration {
    /// Size of the descriptor with all that belong to it.
    pub total_len: u16,
    /// Value that selects the configuration.
    pub value: u8,
    /// Number of the string with the name.
    pub string: u8,
    pub attributes: u8,
    /// Current in units of 2 mA.
    pub max_power: u8,
    /// Interfaces and their alternate settings.
    pub interfaces: Vec<Interface>,
}

/// One function of a device.
#[doc(alias = "usb_interfacedesc")]
#[doc(alias = "_usbinterfacedesc")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub alternate_setting: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    /// Number of the string with the name.
    pub string: u8,
    /// Descriptors of the class or vendor, one after another.
    pub extra: Vec<u8>,
    pub endpoints: Vec<Endpoint>,
}

/// Source or target of transfers.
#[doc(alias = "usb_endpointdesc")]
#[doc(alias = "_usbendpointdesc")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Endpoint {
    pub address: u8,
    pub attributes: u8,
    pub max_packet_size: u16,
    pub interval: u8,
}

impl Endpoint {
    /// Whether the endpoint sends to the host.
    pub fn is_to_host(&self) -> bool {
        self.address & ENDPOINT_IN != 0
    }
}

impl DeviceDescriptor {
    fn read(reader: &mut Reader<'_>) -> Option<Self> {
        let d = reader.take::<{ descriptor_size::DEVICE }>()?;
        Some(Self {
            usb_version: reader.half([d[2], d[3]]),
            class: d[4],
            subclass: d[5],
            protocol: d[6],
            max_packet_size: d[7],
            vendor: reader.half([d[8], d[9]]),
            product: reader.half([d[10], d[11]]),
            version: reader.half([d[12], d[13]]),
            manufacturer_string: d[14],
            product_string: d[15],
            serial_string: d[16],
            configuration_count: d[17],
            configurations: Vec::new(),
        })
    }

    /// Decodes a descriptor as the device sends it, without configurations.
    pub fn parse(data: &[u8]) -> Option<Self> {
        Self::read(&mut Reader {
            rest: data,
            layout: Layout::Packed,
        })
    }

    /// Decodes the padded descriptors of version 5 of the services.
    #[doc(alias = "USBV5_GetDescriptors")]
    pub fn parse_padded(data: &[u8]) -> Option<Self> {
        let reader = &mut Reader {
            rest: data,
            layout: Layout::Padded,
        };
        let mut device = Self::read(reader)?;
        for _ in 0..device.configuration_count {
            let (mut configuration, interfaces) = Configuration::read(reader)?;
            // The services show each interface as a device of its own, whatever
            // the count says.
            if interfaces != 0 {
                let interface = Interface::read(reader)?;
                configuration.interfaces.push(interface);
            }
            device.configurations.push(configuration);
        }
        Some(device)
    }
}

impl Configuration {
    /// Returns the configuration without interfaces, and how many there are.
    fn read(reader: &mut Reader<'_>) -> Option<(Self, u8)> {
        let d = reader.take::<{ descriptor_size::CONFIGURATION }>()?;
        let configuration = Self {
            total_len: reader.half([d[2], d[3]]),
            value: d[5],
            string: d[6],
            attributes: d[7],
            max_power: d[8],
            interfaces: Vec::new(),
        };
        Some((configuration, d[4]))
    }

    /// Decodes a descriptor as the device sends it. Interfaces are missing when
    /// the data ends early.
    pub fn parse(data: &[u8]) -> Option<Self> {
        let reader = &mut Reader {
            rest: data,
            layout: Layout::Packed,
        };
        let (mut configuration, _) = Self::read(reader)?;
        loop {
            reader.others();
            match reader.rest.get(1) {
                // More endpoints than the interface announced.
                Some(&descriptor::ENDPOINT) => {
                    reader.take::<1>();
                }
                Some(&descriptor::INTERFACE) => match Interface::read(reader) {
                    Some(interface) => configuration.interfaces.push(interface),
                    None => return Some(configuration),
                },
                _ => return Some(configuration),
            }
        }
    }
}

impl Interface {
    fn read(reader: &mut Reader<'_>) -> Option<Self> {
        let d = reader.take::<{ descriptor_size::INTERFACE }>()?;
        let mut interface = Self {
            number: d[2],
            alternate_setting: d[3],
            class: d[5],
            subclass: d[6],
            protocol: d[7],
            string: d[8],
            extra: reader.others().to_vec(),
            endpoints: Vec::new(),
        };
        for _ in 0..d[4] {
            let e = reader.take::<{ descriptor_size::ENDPOINT }>()?;
            interface.endpoints.push(Endpoint {
                address: e[2],
                attributes: e[3],
                max_packet_size: reader.half([e[4], e[5]]),
                interval: e[6],
            });
        }
        Some(interface)
    }
}

/// Description of an input device.
#[doc(alias = "usb_hiddesc")]
#[doc(alias = "_usbhiddesc")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HidDescriptor {
    /// Supported version of the standard, as a binary coded decimal.
    pub version: u16,
    pub country: u8,
    /// Kind and size of the descriptors that belong to it.
    pub descriptors: Vec<(u8, u16)>,
}

impl HidDescriptor {
    /// Decodes a descriptor as the device sends it.
    pub fn parse(data: &[u8]) -> Option<Self> {
        let (head, rest) = data.split_first_chunk::<6>()?;
        let (entries, _) = rest.as_chunks::<3>();
        Some(Self {
            version: u16::from_le_bytes([head[2], head[3]]),
            country: head[4],
            descriptors: entries
                .iter()
                .take(head[5].into())
                .map(|e| (e[0], u16::from_le_bytes([e[1], e[2]])))
                .collect(),
        })
    }

    /// Size of the report descriptor.
    pub fn report_len(&self) -> Option<u16> {
        let report = |(kind, _): &&(u8, u16)| *kind == descriptor::REPORT;
        self.descriptors.iter().find(report).map(|(_, len)| *len)
    }
}

/// UTF-16 units of a string descriptor, or the languages in string zero.
pub fn string_units(data: &[u8]) -> Vec<u16> {
    let end = data.first().map_or(0, |&len| data.len().min(len.into()));
    let (units, _) = data.get(2..end).unwrap_or(&[]).as_chunks::<2>();
    units.iter().map(|u| u16::from_le_bytes(*u)).collect()
}

/// Text of a string descriptor.
pub fn string(data: &[u8]) -> String {
    String::from_utf16_lossy(&string_units(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: [u8; 18] = [
        18, 1, 0x10, 0x01, 0, 0, 0, 8, 0x5e, 0x04, 0x40, 0x00, 0x00, 0x03, 1, 3, 0, 1,
    ];
    const MOUSE: [u8; 34] = [
        9, 2, 34, 0, 1, 1, 0, 0xa0, 50, // configuration
        9, 4, 0, 0, 1, 3, 1, 2, 0, // interface
        9, 0x21, 0x10, 0x01, 0, 1, 0x22, 72, 0, // input device
        7, 5, 0x81, 3, 4, 0, 10, // endpoint
    ];

    fn endpoint(address: u8, max_packet_size: u16) -> Endpoint {
        Endpoint {
            address,
            attributes: 3,
            max_packet_size,
            interval: 10,
        }
    }

    #[test]
    fn descriptors_of_a_mouse() {
        let device = DeviceDescriptor::parse(&DEVICE).unwrap();
        assert_eq!(
            (device.vendor, device.product, device.version),
            (0x45e, 0x40, 0x300)
        );
        assert_eq!(device.configuration_count, 1);
        assert_eq!(DeviceDescriptor::parse(&DEVICE[..17]), None);

        let configuration = Configuration::parse(&MOUSE).unwrap();
        assert_eq!((configuration.total_len, configuration.max_power), (34, 50));
        let [mouse] = &configuration.interfaces[..] else {
            panic!("one interface");
        };
        assert_eq!(
            (mouse.class, mouse.subclass, mouse.protocol),
            (class::HID, class::SUBCLASS_BOOT, class::PROTOCOL_MOUSE)
        );
        assert_eq!(mouse.extra, MOUSE[18..27]);
        assert_eq!(mouse.endpoints, [endpoint(0x81, 4)]);
        assert!(mouse.endpoints[0].is_to_host());
        let output = Endpoint {
            address: ENDPOINT_OUT | 1,
            ..Endpoint::default()
        };
        assert!(!output.is_to_host());
        let hid = HidDescriptor::parse(&mouse.extra).unwrap();
        assert_eq!((hid.version, hid.report_len()), (0x110, Some(72)));
    }

    #[test]
    fn alternate_settings_are_kept() {
        let mut data = MOUSE.to_vec();
        data.extend([9, 4, 0, 1, 0, 3, 0, 0, 0]);
        // Not enough for another interface.
        data.extend([9, 4, 1]);
        let configuration = Configuration::parse(&data).unwrap();
        assert_eq!(configuration.interfaces.len(), 2);
        assert_eq!(configuration.interfaces[1].alternate_setting, 1);
        // A length of zero must not hang.
        assert!(Configuration::parse(&[9, 2, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0]).is_some());
        let zero_endpoint = [9, 2, 0, 0, 1, 1, 0, 0, 0, 0, 5, 0, 0];
        assert!(Configuration::parse(&zero_endpoint).is_some());
    }

    #[test]
    fn padded_descriptors_are_big_endian() {
        let mut data = Vec::new();
        let mut put = |bytes: &[u8]| {
            data.extend(bytes);
            data.resize(data.len().next_multiple_of(4), 0);
        };
        put(&[
            18, 1, 0x01, 0x10, 0, 0, 0, 8, 0x04, 0x5e, 0x00, 0x40, 0x03, 0x00, 1, 3, 0, 1,
        ]);
        put(&[9, 2, 0, 34, 2, 1, 0, 0xa0, 50]);
        put(&MOUSE[9..18]);
        put(&MOUSE[18..27]);
        put(&[7, 5, 0x81, 3, 0, 4, 10]);
        let device = DeviceDescriptor::parse_padded(&data).unwrap();
        assert_eq!((device.vendor, device.version), (0x45e, 0x300));
        let mouse = &device.configurations[0].interfaces[0];
        assert_eq!(mouse.extra.len(), 12);
        assert_eq!(mouse.endpoints, [endpoint(0x81, 4)]);
        assert_eq!(DeviceDescriptor::parse_padded(&data[..40]), None);
    }

    #[test]
    fn messages_match_the_service() {
        let setup = Setup::get_descriptor(descriptor::REPORT, 0, 2);
        let message = Message::Control(setup).encode(-2, 0x8012_3440, 0x48);
        assert_eq!(
            message[..20],
            [
                0xff, 0xff, 0xff, 0xfe, 0, 0, 0, 0, 0x81, 6, 0x22, 0, 0, 2, 0, 0x48, 0x80, 0x12,
                0x34, 0x40
            ]
        );
        let bulk = Message::Bulk { endpoint: 0x82 }.encode(1, 2, 3);
        assert_eq!(bulk[8..19], [0, 0, 0, 2, 0, 3, 0, 0, 0, 0, 0x82]);
        let interrupt = Message::Interrupt { endpoint: 0x82 }.encode(1, 2, 3);
        assert_eq!(interrupt[8..15], [0, 0, 0, 2, 0, 3, 0x82]);
        let input = Message::InputInterrupt { endpoint: 0x01 }.encode(1, 2, 3);
        assert_eq!(input[8..14], [0, 0, 0, 1, 0, 0]);
        let isochronous = Message::Isochronous {
            endpoint: 0x83,
            packets: 4,
            sizes: 5,
        };
        assert_eq!(
            isochronous.encode(1, 2, 3)[8..18],
            [0, 0, 0, 2, 0, 0, 0, 5, 4, 0x83]
        );
    }

    #[test]
    fn device_lists_and_strings() {
        let mut data = [0; 36];
        data[..12].copy_from_slice(&[0xff, 0xff, 0xff, 0xf0, 4, 0x5e, 0, 0x40, 0, 0, 0, 7]);
        let entry = DeviceEntry {
            id: -16,
            vendor: 0x45e,
            product: 0x40,
            token: 7,
        };
        assert_eq!(DeviceEntry::list(&data), [entry]);
        let old = DeviceEntry::old_list(&data[..8]);
        assert_eq!((old[0].id, old[0].vendor), (0, 0x45e));
        assert_eq!(string(&[8, 3, b'a', 0, 0xe4, 0, b'b', 0, b'c', 0]), "aäb");
        assert_eq!(string(&[]), "");
        assert_eq!(string_units(&[4, 3, 9, 4]), [0x409]);
    }
}
