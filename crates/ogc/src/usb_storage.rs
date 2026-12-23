// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Sven Peter (svpe)
// SPDX-FileCopyrightText: Copyright (C) 2009-2010 tueidj, rodries, Tantric

//! USB disks, sticks and optical drives.
//!
//! [`UsbStorage`] is the first disk that works, as a [`Disc`]. [`Storage`] gives
//! access to all units of a device.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::time::Duration;

pub use ogc_core::mass_storage::{Capacity, Data, Error, Motion, interface};
use ogc_core::mass_storage::{MAX_TRANSFER, MAX_TRANSFER_OLD, Pipe, Transport};

use crate::disc::{DeviceType, Disc, Features};
use crate::ipc::{self, DmaBuf, Request, buffer};
use crate::usb::{
    self, Device, DeviceEntry, ENDPOINT_BULK, Endpoint, Interface, Moved, Setup, request_type,
};
use crate::{thread, time};

/// Requests of the class.
mod request {
    pub const MAX_UNIT: u8 = 0xfe;
    pub const RESET: u8 = 0xff;
}

impl From<ipc::Error> for Error {
    fn from(error: ipc::Error) -> Self {
        Error::Service(error.0)
    }
}

/// Endpoints of an open device.
struct Endpoints {
    device: Device,
    interface: u8,
    input: u8,
    output: u8,
    is_suspended: bool,
    /// Memory for the next transfer.
    spare: Option<DmaBuf>,
}

/// Waits for a transfer. One that takes too long keeps its buffer until the service
/// gives up as well.
#[doc(alias = "__USB_CtrlMsgTimeout")]
fn wait(request: Request<Moved>, timeout: Duration) -> Result<Moved, Error> {
    let result = request.wait_timeout(timeout).ok_or(Error::TimedOut)?;
    Ok(result?)
}

impl Endpoints {
    /// Memory for a transfer of up to [`MAX_TRANSFER`] bytes.
    fn buffer(&mut self, len: usize) -> DmaBuf {
        let mut buf = self.spare.take().unwrap_or_else(|| buffer(MAX_TRANSFER));
        buf.set_len(len);
        buf
    }

    #[doc(alias = "__USB_BlkMsgTimeout")]
    fn transfer(&mut self, endpoint: u8, data: DmaBuf, timeout: Duration) -> Result<Moved, Error> {
        if self.is_suspended {
            self.is_suspended = false;
            let _ = self.device.resume();
        }
        let result = wait(self.device.bulk(endpoint, data), timeout);
        if result.is_err() {
            let _ = self.device.clear_halt(endpoint);
        }
        result
    }

    fn class_request(&self, request: u8, direction: u8) -> Setup {
        Setup {
            request_type: direction | request_type::CLASS | request_type::INTERFACE,
            request,
            value: 0,
            index: self.interface.into(),
        }
    }

    fn unit_count(&self) -> Result<u8, Error> {
        let setup = self.class_request(request::MAX_UNIT, request_type::TO_HOST);
        match wait(
            self.device.control(setup, buffer(1)),
            Duration::from_secs(2),
        ) {
            Ok((_, last)) => Ok(last[0].saturating_add(1)),
            Err(Error::TimedOut) => Err(Error::TimedOut),
            // Devices with one unit may refuse this.
            Err(_) => Ok(1),
        }
    }
}

impl Pipe for Endpoints {
    fn send(&mut self, data: &[u8], timeout: Duration) -> Result<usize, Error> {
        let mut buf = self.buffer(data.len());
        buf.copy_from_slice(data);
        let (moved, buf) = self.transfer(self.output, buf, timeout)?;
        self.spare = Some(buf);
        Ok(moved)
    }

    fn receive(&mut self, data: &mut [u8], timeout: Duration) -> Result<usize, Error> {
        let buf = self.buffer(data.len());
        let (moved, buf) = self.transfer(self.input, buf, timeout)?;
        let moved = moved.min(data.len());
        data[..moved].copy_from_slice(&buf[..moved]);
        self.spare = Some(buf);
        Ok(moved)
    }

    #[doc(alias = "__usbstorage_reset")]
    fn reset(&mut self) -> Result<(), Error> {
        let setup = self.class_request(request::RESET, request_type::TO_DEVICE);
        let result = wait(
            self.device.control(setup, buffer(0)),
            Duration::from_secs(1),
        );
        thread::sleep(Duration::from_millis(60));
        for endpoint in [self.input, self.output] {
            let _ = self.device.clear_halt(endpoint);
            thread::sleep(Duration::from_millis(10));
        }
        result.map(drop)
    }
}

/// Finds the bulk endpoints of a storage interface, input first.
fn endpoints(interface: &Interface) -> Option<[Endpoint; 2]> {
    if interface.class != interface::CLASS || interface.protocol != interface::BULK_ONLY {
        return None;
    }
    // Later endpoints win, as in other drivers for these devices.
    let find = |is_to_host| {
        let mut endpoints = interface.endpoints.iter().rev();
        endpoints.find(|e| e.attributes == ENDPOINT_BULK && e.is_to_host() == is_to_host)
    };
    Some([*find(true)?, *find(false)?])
}

/// Time after which a drive may have fallen asleep.
const SLEEP_TIME: Duration = Duration::from_secs(60);

/// Open storage device. It can have several units, such as the slots of a card
/// reader.
#[doc(alias = "usbstorage_handle")]
pub struct Storage {
    transport: Transport<Endpoints>,
    /// Sector sizes of the units, or zero for the ones that are not mounted.
    sector_sizes: Vec<u32>,
    last_use: Option<u64>,
    is_removed: Arc<AtomicBool>,
}

impl Storage {
    /// Opens a device from [`usb::devices`].
    #[doc(alias = "USBStorage_Open")]
    #[doc(alias = "USBStorage_Initialize")]
    pub fn open(entry: &DeviceEntry) -> Result<Storage, Error> {
        let device = Device::open(entry.id, entry.vendor, entry.product)?;
        let descriptor = device.descriptors()?;
        let (configuration, interface, [input, output]) = descriptor
            .configurations
            .iter()
            .flat_map(|c| c.interfaces.iter().map(move |i| (c, i)))
            .find_map(|(c, i)| endpoints(i).map(|endpoints| (c, i, endpoints)))
            .ok_or(Error::NoInterface)?;

        // Some devices refuse these requests and work anyway.
        if device.configuration() != Ok(configuration.value) {
            let _ = device.set_configuration(configuration.value);
        }
        if interface.alternate_setting != 0 {
            let _ = device.set_alternate_setting(interface.number, interface.alternate_setting);
        }
        let is_fast = output.max_packet_size > 64 && device.has_new_service();

        let mut pipe = Endpoints {
            device,
            interface: interface.number,
            input: input.address,
            output: output.address,
            is_suspended: false,
            spare: None,
        };
        if !is_fast {
            let _ = pipe.reset();
        }
        let unit_count = pipe.unit_count()?;

        let is_removed = Arc::new(AtomicBool::new(false));
        let flag = is_removed.clone();
        let _ = pipe.device.on_removal(move |_| flag.store(true, Relaxed));
        let max_transfer = if is_fast {
            MAX_TRANSFER
        } else {
            MAX_TRANSFER_OLD
        };
        Ok(Storage {
            transport: Transport::new(pipe, max_transfer),
            sector_sizes: vec![0; unit_count.into()],
            last_use: None,
            is_removed,
        })
    }

    /// Number of units.
    #[doc(alias = "USBStorage_GetMaxLUN")]
    pub fn unit_count(&self) -> u8 {
        self.sector_sizes.len() as u8
    }

    /// Whether the device was removed.
    pub fn is_removed(&self) -> bool {
        self.is_removed.load(Relaxed)
    }

    /// Resets the device after an error.
    #[doc(alias = "USBStorage_Reset")]
    pub fn reset(&mut self) -> Result<(), Error> {
        self.transport.pipe.reset()
    }

    fn check_unit(&self, unit: u8) -> Result<(), Error> {
        if unit < self.unit_count() {
            Ok(())
        } else {
            Err(Error::InvalidUnit)
        }
    }

    /// Makes a unit ready for use and returns the size of its medium.
    #[doc(alias = "USBStorage_MountLUN")]
    pub fn mount(&mut self, unit: u8) -> Result<Capacity, Error> {
        self.check_unit(unit)?;
        let capacity = self.transport.mount(unit)?;
        self.sector_sizes[usize::from(unit)] = capacity.sector_size;
        Ok(capacity)
    }

    /// Reads the size of the medium in a unit.
    #[doc(alias = "USBStorage_ReadCapacity")]
    pub fn capacity(&mut self, unit: u8) -> Result<Capacity, Error> {
        self.check_unit(unit)?;
        self.transport.capacity(unit)
    }

    /// Reads the kind of a unit. Zero is a disk, and 5 and 7 are optical drives.
    #[doc(alias = "USBStorage_Inquiry")]
    pub fn kind(&mut self, unit: u8) -> Result<u8, Error> {
        self.check_unit(unit)?;
        self.transport.kind(unit)
    }

    /// Moves the medium of a unit. With `wait` this returns when the medium is
    /// ready. Stop disks before the console goes to standby, which still powers
    /// them.
    #[doc(alias = "USBStorage_StartStop")]
    pub fn move_medium(&mut self, unit: u8, motion: Motion, wait: bool) -> Result<(), Error> {
        self.check_unit(unit)?;
        self.transport.move_medium(unit, motion, wait)
    }

    /// Lets the device save power until the next command.
    #[doc(alias = "USBStorage_Suspend")]
    pub fn suspend(&mut self) {
        let pipe = &mut self.transport.pipe;
        if !pipe.is_suspended {
            let _ = pipe.device.suspend();
            pipe.is_suspended = true;
        }
    }

    /// Sends a SCSI command of up to 16 bytes and returns its status, which is zero
    /// on success.
    #[doc(alias = "USBStorage_ioctl")]
    pub fn command(&mut self, unit: u8, command: &[u8], data: Data<'_>) -> Result<u8, Error> {
        self.check_unit(unit)?;
        self.transport.execute(unit, command, data)
    }

    /// Prepares a transfer of sectors and returns their size.
    fn prepare(&mut self, unit: u8) -> Result<usize, Error> {
        let sector_size = match self.sector_sizes.get(usize::from(unit)) {
            Some(&size @ 1..) => size as usize,
            _ => return Err(Error::InvalidUnit),
        };
        let is_sleeping = self
            .last_use
            .is_none_or(|last| time::between(last, time::ticks()) > SLEEP_TIME);
        self.transport.expect_sleeping(is_sleeping);
        if is_sleeping {
            // The transfer tells whether this worked.
            let _ = self.mount(unit);
        }
        Ok(sector_size)
    }

    fn finish(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        self.last_use = Some(time::ticks());
        self.transport.expect_sleeping(false);
        result
    }

    /// Reads sectors of a mounted unit.
    ///
    /// # Panics
    ///
    /// When the buffer is not a whole number of sectors.
    #[doc(alias = "USBStorage_Read")]
    pub fn read(&mut self, unit: u8, sector: u32, data: &mut [u8]) -> Result<(), Error> {
        let sector_size = self.prepare(unit)?;
        assert!(data.len().is_multiple_of(sector_size));
        let result = self.transport.read(unit, sector, sector_size, data);
        self.finish(result)
    }

    /// Writes sectors of a mounted unit.
    ///
    /// # Panics
    ///
    /// When the buffer is not a whole number of sectors.
    #[doc(alias = "USBStorage_Write")]
    pub fn write(&mut self, unit: u8, sector: u32, data: &[u8]) -> Result<(), Error> {
        let sector_size = self.prepare(unit)?;
        assert!(data.len().is_multiple_of(sector_size));
        let result = self.transport.write(unit, sector, sector_size, data);
        self.finish(result)
    }
}

/// Network adapter that shows up as storage.
const NETWORK_ADAPTER: (u16, u16) = (0x0b95, 0x7720);

/// Bytes per sector of optical media.
const OPTICAL_SECTOR_SIZE: u32 = 2048;

struct Mounted {
    storage: Storage,
    unit: u8,
}

/// The first storage device that works.
#[doc(alias = "__io_usbstorage")]
pub struct UsbStorage {
    mounted: Option<Mounted>,
    sector_size: u32,
}

impl UsbStorage {
    /// Connects to the USB services and finds a device.
    ///
    /// Devices need some time after the console starts. Try again for a few seconds
    /// before you give up.
    pub fn open() -> Result<UsbStorage, Error> {
        usb::init();
        let (mounted, sector_size) = find()?;
        Ok(UsbStorage {
            mounted: Some(mounted),
            sector_size,
        })
    }

    fn mounted(&mut self) -> Result<&mut Mounted, Error> {
        self.mounted
            .as_mut()
            .filter(|m| !m.storage.is_removed())
            .ok_or(Error::NoMedium)
    }

    /// The device and the number of the unit in it.
    pub fn storage(&mut self) -> Option<(&mut Storage, u8)> {
        let mounted = self.mounted.as_mut()?;
        Some((&mut mounted.storage, mounted.unit))
    }

    /// Whether the unit is an optical drive with a medium.
    #[doc(alias = "USBStorage_IsDVD")]
    pub fn is_optical(&mut self) -> bool {
        self.sector_size == OPTICAL_SECTOR_SIZE
            && self.mounted().is_ok_and(|m| {
                let capacity = m.storage.capacity(m.unit);
                capacity.is_ok_and(|c| c.sector_size == OPTICAL_SECTOR_SIZE)
            })
    }
}

fn find() -> Result<(Mounted, u32), Error> {
    let entries = usb::devices(interface::CLASS)?;
    thread::sleep(Duration::from_micros(100));
    let entries = entries.iter().filter(|entry| {
        let id = (entry.vendor, entry.product);
        entry.vendor != 0 && entry.product != 0 && id != NETWORK_ADAPTER
    });
    for entry in entries {
        let Ok(mut storage) = Storage::open(entry) else {
            continue;
        };
        for unit in 0..storage.unit_count() {
            match storage.mount(unit) {
                Ok(capacity) => {
                    thread::sleep(Duration::from_millis(10));
                    return Ok((Mounted { storage, unit }, capacity.sector_size));
                }
                Err(Error::NoMedium) => {}
                Err(_) => {
                    let _ = storage.reset();
                }
            }
        }
    }
    Err(Error::NoMedium)
}

impl Disc for UsbStorage {
    type Error = Error;

    fn device_type(&self) -> DeviceType {
        DeviceType::WII_USB
    }

    fn features(&self) -> Features {
        Features::READ | Features::WRITE | Features::WII_USB
    }

    /// Bytes per sector, which can change with the device.
    #[doc(alias = "__io_usbstorage_sector_size")]
    fn sector_size(&self) -> usize {
        self.sector_size as usize
    }

    /// Whether a device is ready. This returns `false` at least once when the device
    /// was removed, and later looks for another one.
    fn is_inserted(&mut self) -> bool {
        let Some(mounted) = &mut self.mounted else {
            let Ok((mounted, sector_size)) = find() else {
                return false;
            };
            (self.mounted, self.sector_size) = (Some(mounted), sector_size);
            return true;
        };
        if mounted.storage.is_removed() {
            self.mounted = None;
            return false;
        }
        self.sector_size != OPTICAL_SECTOR_SIZE || mounted.storage.capacity(mounted.unit).is_ok()
    }

    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Error> {
        let mounted = self.mounted()?;
        mounted.storage.read(mounted.unit, sector, buffer)
    }

    fn write_sectors(&mut self, sector: u32, buffer: &[u8]) -> Result<(), Error> {
        let mounted = self.mounted()?;
        mounted.storage.write(mounted.unit, sector, buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_interfaces_need_two_bulk_endpoints() {
        let endpoint = |address, attributes| Endpoint {
            address,
            attributes,
            ..Endpoint::default()
        };
        let mut interface = Interface {
            class: 8,
            subclass: 6,
            protocol: 0x50,
            endpoints: vec![endpoint(0x81, 2), endpoint(0x83, 3)],
            ..Interface::default()
        };
        assert_eq!(endpoints(&interface), None);
        interface.endpoints.push(endpoint(0x02, 2));
        let found = endpoints(&interface).unwrap();
        assert_eq!(found.map(|e| e.address), [0x81, 0x02]);
        interface.protocol = 0;
        assert_eq!(endpoints(&interface), None);
    }
}
