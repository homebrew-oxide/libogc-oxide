// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Identifiers of the devices in the controller ports, and how often the ports
//! are read.

use crate::video::TvFormat;

/// Number of controller ports.
#[doc(alias = "SI_MAX_CHAN")]
#[doc(alias = "PAD_CHANMAX")]
pub const PORTS: usize = 4;

/// One of the four controller ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Port {
    #[doc(alias = "SI_CHAN0")]
    #[doc(alias = "PAD_CHAN0")]
    One = 0,
    #[doc(alias = "SI_CHAN1")]
    #[doc(alias = "PAD_CHAN1")]
    Two = 1,
    #[doc(alias = "SI_CHAN2")]
    #[doc(alias = "PAD_CHAN2")]
    Three = 2,
    #[doc(alias = "SI_CHAN3")]
    #[doc(alias = "PAD_CHAN3")]
    Four = 3,
}

impl Port {
    /// All ports in order.
    pub const ALL: [Port; PORTS] = [Port::One, Port::Two, Port::Three, Port::Four];

    /// Set with only this port.
    #[doc(alias = "SI_CHAN_BIT")]
    pub const fn set(self) -> PortSet {
        PortSet::from_bits_retain(0x8000_0000 >> self as u32)
    }
}

bitflags::bitflags! {
    /// Set of controller ports.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PortSet: u32 {
        #[doc(alias = "SI_CHAN0_BIT")]
        #[doc(alias = "PAD_CHAN0_BIT")]
        const ONE = 0x8000_0000;
        #[doc(alias = "SI_CHAN1_BIT")]
        #[doc(alias = "PAD_CHAN1_BIT")]
        const TWO = 0x4000_0000;
        #[doc(alias = "SI_CHAN2_BIT")]
        #[doc(alias = "PAD_CHAN2_BIT")]
        const THREE = 0x2000_0000;
        #[doc(alias = "SI_CHAN3_BIT")]
        #[doc(alias = "PAD_CHAN3_BIT")]
        const FOUR = 0x1000_0000;
    }
}

impl PortSet {
    /// First port of the set.
    pub fn first(self) -> Option<Port> {
        Port::ALL.into_iter().find(|port| self.contains(port.set()))
    }
}

bitflags::bitflags! {
    /// Problems of a transfer.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Errors: u32 {
        #[doc(alias = "SI_ERROR_UNDER_RUN")]
        const UNDER_RUN = 0x01;
        #[doc(alias = "SI_ERROR_OVER_RUN")]
        const OVER_RUN = 0x02;
        #[doc(alias = "SI_ERROR_COLLISION")]
        #[doc(alias = "SISR_COLLISION")]
        const COLLISION = 0x04;
        #[doc(alias = "SI_ERROR_NO_RESPONSE")]
        #[doc(alias = "SISR_NORESPONSE")]
        const NO_RESPONSE = 0x08;
        /// A command waits to be sent.
        #[doc(alias = "SI_ERROR_WRST")]
        #[doc(alias = "SISR_WRST")]
        const COMMAND_PENDING = 0x10;
        /// New input has arrived.
        #[doc(alias = "SI_ERROR_RDST")]
        #[doc(alias = "SISR_RDST")]
        const INPUT_READY = 0x20;
        #[doc(alias = "SI_ERROR_UNKNOWN")]
        const UNKNOWN = 0x40;
        /// The device has not answered yet.
        #[doc(alias = "SI_ERROR_BUSY")]
        const BUSY = 0x80;
    }
}

impl Errors {
    /// The errors that end a transfer.
    pub const FAILURE: Errors = Errors::from_bits_retain(0x0f);
}

bitflags::bitflags! {
    /// Answer of a device that was asked for its type.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Type: u32 {
        const _ = !0;

        /// The two bits that tell the families of devices apart.
        #[doc(alias = "SI_TYPE_MASK")]
        const FAMILY = 0x1800_0000;
        /// Devices made for the GameCube.
        #[doc(alias = "SI_TYPE_GC")]
        #[doc(alias = "SI_TYPE_DOLPHIN")]
        const GAMECUBE = 0x0800_0000;
        #[doc(alias = "SI_GC_WIRELESS")]
        const WIRELESS = 0x8000_0000;
        /// The device has no rumble motor.
        #[doc(alias = "SI_GC_NOMOTOR")]
        const NO_MOTOR = 0x2000_0000;
        /// Standard controller.
        #[doc(alias = "SI_GC_STANDARD")]
        const STANDARD = 0x0100_0000;
        /// The receiver has heard from a controller.
        #[doc(alias = "SI_WIRELESS_RECEIVED")]
        const RECEIVED = 0x4000_0000;
        /// Infrared instead of radio.
        #[doc(alias = "SI_WIRELESS_IR")]
        const INFRARED = 0x0400_0000;
        /// The state of the wireless device is fixed.
        #[doc(alias = "SI_WIRELESS_STATE")]
        const STATE_FIXED = 0x0200_0000;
        #[doc(alias = "SI_WIRELESS_ORIGIN")]
        const ORIGIN_VALID = 0x0020_0000;
        /// The receiver only listens to one controller.
        #[doc(alias = "SI_WIRELESS_FIX_ID")]
        const ID_FIXED = 0x0010_0000;
        #[doc(alias = "SI_WIRELESS_TYPE")]
        const WIRELESS_TYPE = 0x000f_0000;
        #[doc(alias = "SI_WIRELESS_LITE_MASK")]
        const LITE_MASK = 0x000c_0000;
        #[doc(alias = "SI_WIRELESS_LITE")]
        const LITE = 0x0004_0000;
        /// Clear for wireless controllers.
        #[doc(alias = "SI_WIRELESS_CONT_MASK")]
        #[doc(alias = "SI_WIRELESS_CONT")]
        const NOT_CONTROLLER = 0x0008_0000;
        #[doc(alias = "SI_WIRELESS_ID")]
        const WIRELESS_ID = 0x00c0_ff00;
        #[doc(alias = "SI_WIRELESS_TYPE_ID")]
        const WIRELESS_TYPE_ID = 0x00cf_ff00;
    }
}

impl Type {
    /// The device did not answer.
    pub const NO_RESPONSE: Type = Type::from_bits_retain(Errors::NO_RESPONSE.bits());
    /// The device has not answered yet.
    pub const BUSY: Type = Type::from_bits_retain(Errors::BUSY.bits());

    /// The errors in the lower bits.
    pub fn errors(self) -> Errors {
        Errors::from_bits_retain(self.bits() & 0xff)
    }

    /// Whether the device belongs to the GameCube family.
    pub fn is_gamecube(self) -> bool {
        self.intersection(Type::FAMILY) == Type::GAMECUBE
    }
}

/// Known devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum DeviceType {
    #[doc(alias = "SI_N64_CONTROLLER")]
    N64Controller = 0x0500_0000,
    #[doc(alias = "SI_N64_MIC")]
    N64Microphone = 0x0001_0000,
    #[doc(alias = "SI_N64_KEYBOARD")]
    N64Keyboard = 0x0002_0000,
    #[doc(alias = "SI_N64_MOUSE")]
    N64Mouse = 0x0200_0000,
    /// Game Boy Advance with a link cable.
    #[doc(alias = "SI_GBA")]
    GameBoyAdvance = 0x0004_0000,
    #[doc(alias = "SI_GC_CONTROLLER")]
    Controller = 0x0900_0000,
    /// Receiver of a wireless controller that is turned off.
    #[doc(alias = "SI_GC_RECEIVER")]
    Receiver = 0x8800_0000,
    #[doc(alias = "SI_GC_WAVEBIRD")]
    WaveBird = 0x8b10_0000,
    #[doc(alias = "SI_GC_KEYBOARD")]
    Keyboard = 0x0820_0000,
    #[doc(alias = "SI_GC_STEERING")]
    Steering = 0x0800_0000,
}

impl DeviceType {
    /// Decodes the answer of a device.
    #[doc(alias = "SI_DecodeType")]
    #[doc(alias = "SI_TYPE_N64")]
    pub fn decode(answer: Type) -> Result<DeviceType, Errors> {
        let errors = answer.errors();
        if errors.contains(Errors::NO_RESPONSE) {
            return Err(Errors::NO_RESPONSE);
        }
        if errors.intersects(Errors::FAILURE) {
            return Err(Errors::UNKNOWN);
        }
        if !errors.is_empty() {
            return Err(Errors::BUSY);
        }
        let id = answer.bits() & !0xffff;
        let answer = Type::from_bits_retain(id);
        if !answer.intersects(Type::FAMILY) {
            use DeviceType::*;
            return [
                N64Controller,
                N64Microphone,
                N64Keyboard,
                N64Mouse,
                GameBoyAdvance,
            ]
            .into_iter()
            .find(|d| *d as u32 == id)
            .ok_or(Errors::UNKNOWN);
        }
        if !answer.is_gamecube() {
            return Err(Errors::UNKNOWN);
        }
        let has = |device: DeviceType| id & device as u32 == device as u32;
        if id == DeviceType::Steering as u32 {
            return Ok(DeviceType::Steering);
        }
        if id == DeviceType::Keyboard as u32 {
            return Ok(DeviceType::Keyboard);
        }
        if answer.contains(Type::WIRELESS) && !answer.contains(Type::INFRARED) {
            if has(DeviceType::WaveBird) {
                return Ok(DeviceType::WaveBird);
            }
            if !answer.contains(Type::STATE_FIXED) {
                return Ok(DeviceType::Receiver);
            }
        }
        if has(DeviceType::Controller) {
            Ok(DeviceType::Controller)
        } else {
            Err(Errors::UNKNOWN)
        }
    }
}

/// Lines between two polls and polls per field for a rate from 0 (once per
/// field) to 11 (most often).
pub fn sampling(format: TvFormat, progressive: bool, rate: usize) -> (u16, u8) {
    const NTSC: [(u16, u8); 12] = [
        (0xf6, 2),
        (0x0f, 0x12),
        (0x1e, 9),
        (0x2c, 6),
        (0x34, 5),
        (0x41, 4),
        (0x57, 3),
        (0x57, 3),
        (0x57, 3),
        (0x83, 2),
        (0x83, 2),
        (0x83, 2),
    ];
    const PAL: [(u16, u8); 12] = [
        (0x128, 2),
        (0x0f, 0x15),
        (0x1d, 0x0b),
        (0x2d, 7),
        (0x34, 6),
        (0x3f, 5),
        (0x4e, 4),
        (0x68, 3),
        (0x68, 3),
        (0x68, 3),
        (0x68, 3),
        (0x9c, 2),
    ];
    let table = if format.effective() == TvFormat::Pal {
        &PAL
    } else {
        &NTSC
    };
    let (lines, count) = table[rate.min(11)];
    (if progressive { 2 * lines } else { lines }, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_devices() {
        let decode = |bits| DeviceType::decode(Type::from_bits_retain(bits));
        assert_eq!(decode(0x0900_0000), Ok(DeviceType::Controller));
        assert_eq!(decode(0xebb0_1200), Ok(DeviceType::WaveBird));
        assert_eq!(decode(0xa800_0000), Ok(DeviceType::Receiver));
        assert_eq!(decode(0x0004_0000), Ok(DeviceType::GameBoyAdvance));
        assert_eq!(decode(0x0820_0000), Ok(DeviceType::Keyboard));
        assert_eq!(decode(0x0800_0000), Ok(DeviceType::Steering));
        assert_eq!(decode(0x0000_0008), Err(Errors::NO_RESPONSE));
        assert_eq!(decode(0x0900_0080), Err(Errors::BUSY));
        assert_eq!(decode(0x0900_0001), Err(Errors::UNKNOWN));
        assert_eq!(decode(0x1000_0000), Err(Errors::UNKNOWN));
    }

    #[test]
    fn sampling_depends_on_the_television() {
        assert_eq!(sampling(TvFormat::Ntsc, false, 0), (246, 2));
        assert_eq!(sampling(TvFormat::EuRgb60, true, 1), (30, 18));
        assert_eq!(sampling(TvFormat::Pal, false, 99), (156, 2));
    }

    #[test]
    fn first_port_of_a_set() {
        assert_eq!((PortSet::FOUR | PortSet::TWO).first(), Some(Port::Two));
        assert_eq!(PortSet::empty().first(), None);
        assert_eq!(Port::Three.set(), PortSet::THREE);
    }
}
