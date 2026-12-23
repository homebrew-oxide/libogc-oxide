// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! USB devices.
//!
//! Call [`init`] first. On programs of the I/O processor with version 5 of the
//! USB services, each interface of a device shows up as a device of its own.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use ogc_core::usb::Message;
pub use ogc_core::usb::{
    Configuration, DeviceDescriptor, DeviceEntry, ENDPOINT_BULK, ENDPOINT_HALT, ENDPOINT_IN,
    ENDPOINT_INTERRUPT, ENDPOINT_OUT, Endpoint, HidDescriptor, Interface, Setup, class, descriptor,
    descriptor_size, report, request, request_type,
};
use ogc_hw::interrupt::IrqCell;
use ogc_hw::mem;

use crate::ipc::{self, DmaBuf, Error, Fd, Mode, Reply, Request, Result, buffer, buffer_of};

/// Commands of the old service.
mod old {
    pub const CONTROL: u32 = 0;
    pub const BULK: u32 = 1;
    pub const INTERRUPT: u32 = 2;
    pub const SUSPEND: u32 = 5;
    pub const RESUME: u32 = 6;
    pub const ISOCHRONOUS: u32 = 9;
    pub const DEVICE_LIST: u32 = 12;
    pub const REMOVAL: u32 = 26;
    pub const CLASS_CHANGE: u32 = 28;
}

/// Commands of version 5 of the services.
mod v5 {
    pub const VERSION: u32 = 0;
    pub const DEVICE_CHANGE: u32 = 1;
    pub const SHUT_DOWN: u32 = 2;
    pub const DEVICE_PARAMETERS: u32 = 3;
    /// Version command of the one before.
    pub const OLD_VERSION: u32 = 6;
    pub const ATTACH_FINISH: u32 = 6;
    pub const SUSPEND_RESUME: u32 = 16;
    pub const CANCEL_ENDPOINT: u32 = 17;
    pub const CONTROL: u32 = 18;
    pub const INTERRUPT: u32 = 19;
    pub const ISOCHRONOUS: u32 = 20;
    pub const BULK: u32 = 21;
}

/// Number of the controller that the Bluetooth module is connected to. Pass it to
/// [`Device::open`] with the vendor and product.
#[doc(alias = "USB_OH1_DEVICE_ID")]
pub const INTERNAL_CONTROLLER: i32 = 0x0020_0000;
/// Number for devices from the list of the old service.
#[doc(alias = "USB_OH0_DEVICE_ID")]
pub const EXTERNAL_CONTROLLER: i32 = 0;

/// Most devices that a service handles.
const MAX_DEVICES: usize = 32;

/// Function that is called once about an attached or removed device. It can run as
/// an interrupt handler.
#[doc(alias = "usbcallback")]
type Notice = Box<dyn FnOnce(Result<()>) + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Service {
    Vendor = 0,
    /// Input devices.
    Input = 1,
}

impl Service {
    const ALL: [Service; 2] = [Service::Vendor, Service::Input];

    fn path(self) -> &'static str {
        match self {
            Service::Vendor => "/dev/usb/ven",
            Service::Input => "/dev/usb/hid",
        }
    }
}

/// Connection to version 5 of a service.
struct Host {
    device: ipc::Device,
    attached: Vec<DeviceEntry>,
    on_removal: Vec<(i32, Notice)>,
    on_change: Vec<Notice>,
}

static HOSTS: IrqCell<[Option<Host>; 2]> = IrqCell::new([None, None]);

fn with_host<R>(service: Service, f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    HOSTS.with(|hosts| hosts[service as usize].as_mut().map(f))
}

/// Finds the service that knows a device.
#[doc(alias = "__find_device_on_host")]
fn find(id: i32) -> Option<(Service, Fd)> {
    Service::ALL.into_iter().find_map(|service| {
        with_host(service, |host| {
            let is_attached = host.attached.iter().any(|d| d.id == id);
            is_attached.then(|| (service, host.device.fd()))
        })
        .flatten()
    })
}

// These wrappers hold for all commands of this module.
fn command(fd: Fd, command: u32, input: &[u8], output: &mut [u8]) -> Result<u32> {
    // SAFETY: the commands of the services only access their buffers.
    #[allow(unsafe_code)]
    unsafe {
        fd.ioctl(command, input, output)
    }
}

fn command_request(fd: Fd, command: u32, output: DmaBuf) -> Request<Reply> {
    // SAFETY: see `command`.
    #[allow(unsafe_code)]
    unsafe {
        fd.ioctl_request(command, buffer(0), output)
    }
}

fn vector_request(
    fd: Fd,
    command: u32,
    inputs: Vec<DmaBuf>,
    outputs: Vec<DmaBuf>,
) -> Request<Reply> {
    // SAFETY: see `command`. The addresses in messages are those of the buffers.
    #[allow(unsafe_code)]
    unsafe {
        fd.ioctlv_request(command, inputs, outputs)
    }
}

fn is_version_5(fd: Fd, service: Service) -> bool {
    // The version before misunderstands the newer command.
    if service == Service::Input && command(fd, v5::OLD_VERSION, &[], &mut []) == Ok(0x4_0001) {
        return false;
    }
    let mut version = buffer(0x20);
    command(fd, v5::VERSION, &[], &mut version) == Ok(0) && version[..4] == [0, 5, 0, 1]
}

/// Connects to the USB services. Later calls only do this for services that are
/// not connected, such as after a restart of the I/O processor.
#[doc(alias = "USB_Initialize")]
pub fn init() {
    for service in Service::ALL {
        if with_host(service, |host| !host.device.is_stale()) == Some(true) {
            continue;
        }
        let device = ipc::open(service.path(), Mode::None)
            .ok()
            .filter(|device| is_version_5(device.fd(), service));
        let host = device.map(|device| Host {
            device,
            attached: Vec::new(),
            on_removal: Vec::new(),
            on_change: Vec::new(),
        });
        let earlier = HOSTS.with(|hosts| core::mem::replace(&mut hosts[service as usize], host));
        drop(earlier);
        watch(service);
    }
}

/// Disconnects from the USB services. Do this before the I/O processor restarts.
#[doc(alias = "USB_Deinitialize")]
pub fn shut_down() {
    for service in Service::ALL {
        let host = HOSTS.with(|hosts| hosts[service as usize].take());
        if let Some(host) = host.filter(|host| !host.device.is_stale()) {
            let _ = command(host.device.fd(), v5::SHUT_DOWN, &[], &mut []);
        }
    }
}

/// Asks a service to answer when devices come or go. The first answer comes right
/// away.
fn watch(service: Service) {
    if let Some(fd) = with_host(service, |host| host.device.fd()) {
        command_request(fd, v5::DEVICE_CHANGE, buffer(MAX_DEVICES * 12))
            .then(move |reply| on_devices(service, reply));
    }
}

#[doc(alias = "__usbv5_devicechangeCB")]
fn on_devices(service: Service, reply: Result<Reply>) {
    let Ok(Reply {
        result: Ok(count),
        outputs,
        ..
    }) = reply
    else {
        return;
    };
    let len = outputs[0].len().min(count as usize * 12);
    let attached = DeviceEntry::list(&outputs[0][..len]);
    let changed = with_host(service, |host| {
        host.attached = attached;
        let attached = &host.attached;
        let removed: Vec<_> = host
            .on_removal
            .extract_if(.., |(id, _)| !attached.iter().any(|d| d.id == *id))
            .collect();
        (host.device.fd(), removed)
    });
    let Some((fd, removed)) = changed else { return };
    for (_, notice) in removed {
        notice(Ok(()));
    }
    command_request(fd, v5::ATTACH_FINISH, buffer(0))
        .then(move |reply| on_attached(service, reply.and_then(|r| r.result)));
}

#[doc(alias = "__usbv5_attachfinishCB")]
fn on_attached(service: Service, result: Result<u32>) {
    // The functions may ask for the next change, so the list is taken first.
    let notices = with_host(service, |host| core::mem::take(&mut host.on_change));
    for notice in notices.into_iter().flatten() {
        notice(result.map(drop));
    }
    if result == Ok(0) {
        watch(service);
    }
}

/// Calls a function once, the next time that a device of the class is attached or
/// that devices change. Services of version 5 only tell input devices from others.
#[doc(alias = "USB_DeviceChangeNotifyAsync")]
pub fn on_change(class: u8, notice: impl FnOnce(Result<()>) + Send + 'static) -> Result<()> {
    if with_host(Service::Vendor, |_| ()).is_none() {
        let device = ipc::open("/dev/usb/oh0", Mode::None)?;
        let inputs = Vec::from([buffer_of(&[class])]);
        vector_request(device.fd(), old::CLASS_CHANGE, inputs, Vec::new()).then(move |reply| {
            notice(reply.and_then(|r| r.result).map(drop));
            drop(device);
        });
        return Ok(());
    }
    let service = if class == class::HID {
        Service::Input
    } else {
        Service::Vendor
    };
    with_host(service, |host| host.on_change.push(Box::new(notice))).ok_or(Error::NOT_FOUND)
}

/// Attached devices with an interface of the class, or all for class zero.
/// Services of version 5 only tell input devices from others.
#[doc(alias = "USB_GetDeviceList")]
pub fn devices(class: u8) -> Result<Vec<DeviceEntry>> {
    let attached = |service| with_host(service, |host| host.attached.clone());
    let Some(others) = attached(Service::Vendor) else {
        let device = ipc::open("/dev/usb/oh0", Mode::None)?;
        let inputs = [[MAX_DEVICES as u8], [class]];
        let (mut count, mut list) = ([0], buffer(MAX_DEVICES * 8));
        // SAFETY: see `command`.
        #[allow(unsafe_code)]
        unsafe {
            let inputs = [&inputs[0][..], &inputs[1]];
            device.ioctlv(old::DEVICE_LIST, &inputs, &mut [&mut count, &mut list])?
        };
        let len = list.len().min(usize::from(count[0]) * 8);
        return Ok(DeviceEntry::old_list(&list[..len]));
    };
    let mut devices = Vec::new();
    if class != class::HID {
        devices.extend(others);
    }
    if class == 0 || class == class::HID {
        devices.extend(attached(Service::Input).into_iter().flatten());
    }
    Ok(devices)
}

#[derive(Debug)]
enum Handle {
    Old(ipc::Device),
    /// Number of a device that a service of version 5 knows.
    New(Service, i32),
}

/// Open USB device.
#[derive(Debug)]
pub struct Device(Handle);

/// Bytes that moved, and the buffer.
pub type Moved = (usize, DmaBuf);

fn moved(result: Result<u32>, buffers: &mut Vec<DmaBuf>) -> Result<Moved> {
    let buffer = buffers.pop().expect("the data comes last");
    Ok((result? as usize, buffer))
}

fn moved_output(mut reply: Reply) -> Result<Moved> {
    moved(reply.result, &mut reply.outputs)
}

fn moved_input(mut reply: Reply) -> Result<Moved> {
    moved(reply.result, &mut reply.inputs)
}

impl Device {
    /// Opens a device from [`devices`], or one of a controller by its vendor and
    /// product.
    #[doc(alias = "USB_OpenDevice")]
    pub fn open(id: i32, vendor: u16, product: u16) -> Result<Device> {
        if id != EXTERNAL_CONTROLLER
            && id != INTERNAL_CONTROLLER
            && let Some((service, _)) = find(id)
        {
            let device = Device(Handle::New(service, id));
            let _ = device.resume();
            // The service for input devices wants its descriptors read first.
            if service == Service::Input
                && let Err(error) = device.descriptors()
            {
                let _ = device.suspend();
                return Err(error);
            }
            return Ok(device);
        }
        let controller = u8::from(id == INTERNAL_CONTROLLER);
        let path = format!("/dev/usb/oh{controller}/{vendor:x}/{product:x}");
        ipc::open(&path, Mode::None).map(|device| Device(Handle::Old(device)))
    }

    /// Whether the device is still attached. The old service does not tell.
    pub fn is_attached(&self) -> bool {
        match &self.0 {
            Handle::Old(device) => !device.is_stale(),
            Handle::New(_, id) => find(*id).is_some(),
        }
    }

    /// Whether version 5 of a service handles the device.
    pub(crate) fn has_new_service(&self) -> bool {
        matches!(self.0, Handle::New(..))
    }

    fn transfer(&self, message: Message, data: DmaBuf) -> Request<Moved> {
        let Ok(len) = u16::try_from(data.len()) else {
            return Request::failed(Error::INVALID);
        };
        let (service, id) = match &self.0 {
            Handle::Old(device) => {
                let (command, inputs) = old_message(message, len);
                let inputs = inputs.iter().map(|input| buffer_of(input)).collect();
                return vector_request(device.fd(), command, inputs, Vec::from([data]))
                    .decode(moved_output);
            }
            Handle::New(service, id) => (*service, *id),
        };
        let Some((_, fd)) = find(id) else {
            return Request::failed(Error::NOT_FOUND);
        };
        let (command, message, is_to_host) = match message {
            Message::Control(setup) => (v5::CONTROL, message, setup.is_to_host()),
            Message::Interrupt { endpoint } if service == Service::Input => {
                let message = Message::InputInterrupt { endpoint };
                (v5::INTERRUPT, message, endpoint & ENDPOINT_IN != 0)
            }
            Message::Interrupt { endpoint } | Message::InputInterrupt { endpoint } => {
                (v5::INTERRUPT, message, endpoint & ENDPOINT_IN != 0)
            }
            Message::Bulk { endpoint } => (v5::BULK, message, endpoint & ENDPOINT_IN != 0),
            Message::Isochronous { .. } => unreachable!("`isochronous` sends these"),
        };
        let head = buffer_of(&message.encode(id, address(&data), len));
        if is_to_host {
            vector_request(fd, command, Vec::from([head]), Vec::from([data])).decode(moved_output)
        } else {
            vector_request(fd, command, Vec::from([head, data]), Vec::new()).decode(moved_input)
        }
    }

    /// Transfer on endpoint zero. The direction is in the request type.
    #[doc(alias = "USB_ReadCtrlMsg")]
    #[doc(alias = "USB_ReadCtrlMsgAsync")]
    #[doc(alias = "USB_WriteCtrlMsg")]
    #[doc(alias = "USB_WriteCtrlMsgAsync")]
    #[doc(alias = "__usb_control_message")]
    pub fn control(&self, setup: Setup, data: DmaBuf) -> Request<Moved> {
        self.transfer(Message::Control(setup), data)
    }

    /// Bulk transfer. The direction is in the endpoint address.
    #[doc(alias = "USB_ReadBlkMsg")]
    #[doc(alias = "USB_ReadBlkMsgAsync")]
    #[doc(alias = "USB_WriteBlkMsg")]
    #[doc(alias = "USB_WriteBlkMsgAsync")]
    #[doc(alias = "__usb_interrupt_bulk_message")]
    pub fn bulk(&self, endpoint: u8, data: DmaBuf) -> Request<Moved> {
        self.transfer(Message::Bulk { endpoint }, data)
    }

    /// Interrupt transfer. The direction is in the endpoint address.
    #[doc(alias = "USB_ReadIntrMsg")]
    #[doc(alias = "USB_ReadIntrMsgAsync")]
    #[doc(alias = "USB_WriteIntrMsg")]
    #[doc(alias = "USB_WriteIntrMsgAsync")]
    pub fn interrupt(&self, endpoint: u8, data: DmaBuf) -> Request<Moved> {
        self.transfer(Message::Interrupt { endpoint }, data)
    }

    /// Isochronous transfer of packets with these sizes. The direction is in the
    /// endpoint address. Returns the new sizes and the data.
    #[doc(alias = "USB_ReadIsoMsg")]
    #[doc(alias = "USB_ReadIsoMsgAsync")]
    #[doc(alias = "USB_WriteIsoMsg")]
    #[doc(alias = "USB_WriteIsoMsgAsync")]
    #[doc(alias = "__usb_isochronous_message")]
    pub fn isochronous(
        &self,
        endpoint: u8,
        packet_sizes: &[u16],
        mut data: DmaBuf,
    ) -> Request<(Vec<u16>, DmaBuf)> {
        let total: usize = packet_sizes.iter().map(|&size| usize::from(size)).sum();
        let (Ok(len), Ok(packets)) = (u16::try_from(total), u8::try_from(packet_sizes.len()))
        else {
            return Request::failed(Error::INVALID);
        };
        if total == 0 || total > data.len() {
            return Request::failed(Error::INVALID);
        }
        data.truncate(total);
        let encoded: Vec<u8> = packet_sizes.iter().flat_map(|s| s.to_be_bytes()).collect();
        let sizes = buffer_of(&encoded);
        let id = match &self.0 {
            Handle::Old(device) => {
                let inputs = [&[endpoint][..], &len.to_be_bytes(), &[packets]];
                let inputs = inputs.into_iter().map(buffer_of).collect();
                let outputs = Vec::from([sizes, data]);
                return vector_request(device.fd(), old::ISOCHRONOUS, inputs, outputs).decode(
                    |mut reply| {
                        reply.result?;
                        let data = reply.outputs.remove(1);
                        Ok((decode_sizes(&reply.outputs[0]), data))
                    },
                );
            }
            Handle::New(_, id) => *id,
        };
        let Some((_, fd)) = find(id) else {
            return Request::failed(Error::NOT_FOUND);
        };
        let message = Message::Isochronous {
            endpoint,
            packets,
            sizes: address(&sizes),
        };
        let head = buffer_of(&message.encode(id, address(&data), len));
        // The service reads the sizes from one buffer and writes them to another.
        let new_sizes = buffer_of(&encoded);
        let (inputs, outputs) = if endpoint & ENDPOINT_IN != 0 {
            (Vec::from([head]), Vec::from([sizes, data, new_sizes]))
        } else {
            (Vec::from([head, sizes]), Vec::from([data, new_sizes]))
        };
        vector_request(fd, v5::ISOCHRONOUS, inputs, outputs).decode(|mut reply| {
            reply.result?;
            let sizes = reply.outputs.pop().expect("sizes come last");
            let data = reply.outputs.pop().expect("data comes before the sizes");
            Ok((decode_sizes(&sizes), data))
        })
    }

    /// Reads a descriptor of at most `len` bytes. `index` is the interface or the
    /// language, depending on the kind.
    #[doc(alias = "USB_GetGenericDescriptor")]
    pub fn descriptor(&self, kind: u8, number: u8, index: u16, len: usize) -> Result<DmaBuf> {
        let setup = Setup::get_descriptor(kind, number, index);
        let (moved, mut data) = self.control(setup, buffer(len)).wait()?;
        data.truncate(moved);
        Ok(data)
    }

    /// Reads the description of the device without its configurations.
    #[doc(alias = "USB_GetDeviceDescription")]
    pub fn device_descriptor(&self) -> Result<DeviceDescriptor> {
        let data = self.descriptor(descriptor::DEVICE, 0, 0, descriptor_size::DEVICE)?;
        DeviceDescriptor::parse(&data).ok_or(Error::INVALID)
    }

    /// Reads the description of the device with all configurations.
    #[doc(alias = "USB_GetDescriptors")]
    #[doc(alias = "USB_FreeDescriptors")]
    pub fn descriptors(&self) -> Result<DeviceDescriptor> {
        if let Handle::New(service, id) = self.0 {
            let (_, fd) = find(id).ok_or(Error::NOT_FOUND)?;
            let (len, start) = match service {
                Service::Vendor => (0xc0, 20),
                Service::Input => (0x60, 36),
            };
            let mut data = buffer(len);
            command(fd, v5::DEVICE_PARAMETERS, &id_message(id, 0), &mut data)?;
            return DeviceDescriptor::parse_padded(&data[start..]).ok_or(Error::INVALID);
        }
        let mut device = self.device_descriptor()?;
        for number in 0..device.configuration_count {
            let read = |len| self.descriptor(descriptor::CONFIGURATION, number, 0, len);
            let head = read(descriptor_size::CONFIGURATION)?;
            let total = Configuration::parse(&head).ok_or(Error::INVALID)?.total_len;
            let configuration = Configuration::parse(&read(total.into())?);
            device
                .configurations
                .push(configuration.ok_or(Error::INVALID)?);
        }
        Ok(device)
    }

    /// Reads the description of an input device.
    #[doc(alias = "USB_GetHIDDescriptor")]
    #[doc(alias = "USB_GetReportDescriptorSize")]
    pub fn hid_descriptor(&self, interface: u8) -> Result<HidDescriptor> {
        // Room for more than one entry, which few devices have.
        let len = descriptor_size::HID + 3 * 3;
        let data = self.descriptor(descriptor::HID, 0, interface.into(), len)?;
        HidDescriptor::parse(&data).ok_or(Error::INVALID)
    }

    /// Reads the description of the reports of an input device.
    #[doc(alias = "USB_GetReportDescriptor")]
    pub fn report_descriptor(&self, interface: u8, len: u16) -> Result<DmaBuf> {
        self.descriptor(descriptor::REPORT, 0, interface.into(), len.into())
    }

    /// Languages of the strings.
    pub fn languages(&self) -> Result<Vec<u16>> {
        let data = self.descriptor(descriptor::STRING, 0, 0, 255)?;
        Ok(ogc_core::usb::string_units(&data))
    }

    /// Reads a string.
    #[doc(alias = "USB_GetAsciiString")]
    pub fn string(&self, number: u8, language: u16) -> Result<String> {
        let data = self.descriptor(descriptor::STRING, number, language, 255)?;
        Ok(ogc_core::usb::string(&data))
    }

    fn set(&self, recipient: u8, request: u8, value: u16, index: u16) -> Result<()> {
        let setup = Setup {
            request_type: request_type::TO_DEVICE | request_type::STANDARD | recipient,
            request,
            value,
            index,
        };
        self.control(setup, buffer(0)).wait().map(drop)
    }

    /// Value of the active configuration.
    #[doc(alias = "USB_GetConfiguration")]
    pub fn configuration(&self) -> Result<u8> {
        let setup = Setup {
            request_type: request_type::TO_HOST,
            request: request::GET_CONFIGURATION,
            ..Setup::default()
        };
        let (_, data) = self.control(setup, buffer(1)).wait()?;
        Ok(data[0])
    }

    /// Selects a configuration by its value.
    #[doc(alias = "USB_SetConfiguration")]
    pub fn set_configuration(&self, value: u8) -> Result<()> {
        self.set(
            request_type::DEVICE,
            request::SET_CONFIGURATION,
            value.into(),
            0,
        )
    }

    /// Selects an alternate setting of an interface.
    #[doc(alias = "USB_SetAlternativeInterface")]
    pub fn set_alternate_setting(&self, interface: u8, setting: u8) -> Result<()> {
        self.set(
            request_type::INTERFACE,
            request::SET_INTERFACE,
            setting.into(),
            interface.into(),
        )
    }

    /// Lets a halted endpoint transfer again. Services of version 5 cancel all
    /// control and interrupt transfers of the device instead.
    #[doc(alias = "USB_ClearHalt")]
    pub fn clear_halt(&self, endpoint: u8) -> Result<()> {
        let Handle::New(_, id) = self.0 else {
            return self.set(
                request_type::ENDPOINT,
                request::CLEAR_FEATURE,
                ENDPOINT_HALT,
                endpoint.into(),
            );
        };
        let (_, fd) = find(id).ok_or(Error::NOT_FOUND)?;
        for transfers in 0..3 {
            let message = id_message(id, transfers << 24);
            command(fd, v5::CANCEL_ENDPOINT, &message, &mut [])?;
        }
        Ok(())
    }

    fn set_power(&self, on: bool) -> Result<()> {
        match &self.0 {
            Handle::Old(device) => {
                let number = if on { old::RESUME } else { old::SUSPEND };
                command(device.fd(), number, &[], &mut [])
            }
            Handle::New(_, id) => {
                let (_, fd) = find(*id).ok_or(Error::NOT_FOUND)?;
                let message = id_message(*id, on.into());
                command(fd, v5::SUSPEND_RESUME, &message, &mut [])
            }
        }
        .map(drop)
    }

    /// Lets the device save power.
    #[doc(alias = "USB_SuspendDevice")]
    pub fn suspend(&self) -> Result<()> {
        self.set_power(false)
    }

    /// Wakes the device after [`suspend`](Self::suspend).
    #[doc(alias = "USB_ResumeDevice")]
    pub fn resume(&self) -> Result<()> {
        self.set_power(true)
    }

    /// Calls a function once when the device is removed, or when this value is
    /// dropped before. It can run as an interrupt handler.
    #[doc(alias = "USB_DeviceRemovalNotifyAsync")]
    pub fn on_removal(&self, notice: impl FnOnce(Result<()>) + Send + 'static) -> Result<()> {
        match &self.0 {
            Handle::Old(device) => {
                command_request(device.fd(), old::REMOVAL, buffer(0))
                    .then(move |reply| notice(reply.and_then(|r| r.result).map(drop)));
                Ok(())
            }
            Handle::New(service, id) => with_host(*service, |host| {
                if !host.attached.iter().any(|d| d.id == *id) {
                    return Err(Error::NOT_FOUND);
                }
                host.on_removal.push((*id, Box::new(notice)));
                Ok(())
            })
            .unwrap_or(Err(Error::NOT_FOUND)),
        }
    }
}

impl Drop for Device {
    #[doc(alias = "USB_CloseDevice")]
    #[doc(alias = "USB_CloseDeviceAsync")]
    fn drop(&mut self) {
        let Handle::New(service, id) = self.0 else {
            return;
        };
        let notices = with_host(service, |host| {
            let of_device = host.on_removal.extract_if(.., |(other, _)| *other == id);
            of_device.collect::<Vec<_>>()
        });
        for (_, notice) in notices.into_iter().flatten() {
            notice(Ok(()));
        }
    }
}

/// Address of a buffer as this processor sees it, which is what messages hold.
fn address(data: &DmaBuf) -> u32 {
    if data.is_empty() {
        0
    } else {
        mem::cached(data.physical())
    }
}

fn id_message(id: i32, value: u32) -> [u8; 32] {
    let mut message = [0; 32];
    message[..4].copy_from_slice(&id.to_be_bytes());
    message[8..12].copy_from_slice(&value.to_be_bytes());
    message
}

fn decode_sizes(data: &[u8]) -> Vec<u16> {
    let (sizes, _) = data.as_chunks::<2>();
    sizes.iter().map(|s| u16::from_be_bytes(*s)).collect()
}

/// Command and buffers of a message to the old service.
fn old_message(message: Message, len: u16) -> (u32, Vec<Vec<u8>>) {
    match message {
        Message::Control(setup) => (
            old::CONTROL,
            Vec::from([
                Vec::from([setup.request_type]),
                Vec::from([setup.request]),
                setup.value.to_le_bytes().to_vec(),
                setup.index.to_le_bytes().to_vec(),
                len.to_le_bytes().to_vec(),
                Vec::from([0]),
            ]),
        ),
        Message::Bulk { endpoint } => (
            old::BULK,
            Vec::from([Vec::from([endpoint]), len.to_be_bytes().to_vec()]),
        ),
        Message::Isochronous { .. } => unreachable!("`isochronous` sends these"),
        Message::Interrupt { endpoint } | Message::InputInterrupt { endpoint } => (
            old::INTERRUPT,
            Vec::from([Vec::from([endpoint]), len.to_be_bytes().to_vec()]),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_messages_mix_byte_orders() {
        let setup = Setup::get_descriptor(descriptor::DEVICE, 0, 0x102);
        let (command, inputs) = old_message(Message::Control(setup), 0x12);
        assert_eq!(command, old::CONTROL);
        let expected: [&[u8]; 6] = [&[0x80], &[6], &[0, 1], &[2, 1], &[0x12, 0], &[0]];
        assert_eq!(inputs, expected);
        let (command, inputs) = old_message(Message::Bulk { endpoint: 0x81 }, 0x40);
        assert_eq!(command, old::BULK);
        assert_eq!(inputs, [&[0x81][..], &[0, 0x40]]);
    }

    #[test]
    fn devices_without_a_service_fail() {
        assert!(find(-1).is_none());
        let device = Device(Handle::New(Service::Vendor, -1));
        assert_eq!(device.on_removal(|_| ()), Err(Error::NOT_FOUND));
        assert_eq!(
            device.bulk(0x81, buffer(4)).wait().unwrap_err(),
            Error::NOT_FOUND
        );
        assert_eq!(
            device
                .isochronous(0x81, &[4], buffer(2))
                .wait()
                .unwrap_err(),
            Error::INVALID
        );
    }
}
