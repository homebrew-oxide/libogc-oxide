// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

//! Simulated remote.

// Not every test uses all of it.
#![allow(dead_code)]

use ogc_wiiuse::protocol::{address, command, report, status};

pub const NUNCHUK: [u8; 6] = [0, 0, 0xa4, 0x20, 0, 0];
pub const CLASSIC: [u8; 6] = [0, 0, 0xa4, 0x20, 1, 1];
pub const WII_U_PRO: [u8; 6] = [0, 0, 0xa4, 0x20, 1, 0x20];
pub const GUITAR: [u8; 6] = [0, 0, 0xa4, 0x20, 1, 3];
pub const BOARD: [u8; 6] = [0, 0, 0xa4, 0x20, 4, 2];
pub const MOTION_PLUS: [u8; 6] = [0, 0, 0xa4, 0x20, 4, 5];

const CALIBRATION: [u8; 8] = [0x80, 0x80, 0x80, 0, 0x9a, 0x9a, 0x9a, 0];

/// Calibration of an extension with its identifier.
pub fn block(id: [u8; 6], calibration: &[u8]) -> [u8; 224] {
    let mut block = [0; 224];
    block[..calibration.len()].copy_from_slice(calibration);
    block[218..].copy_from_slice(&id);
    block
}

pub fn nunchuk() -> [u8; 224] {
    let mut calibration = CALIBRATION.to_vec();
    calibration.extend([220, 30, 128, 225, 35, 130]);
    let copy = calibration.clone();
    calibration.resize(16, 0);
    calibration.extend(copy);
    block(NUNCHUK, &calibration)
}

#[derive(Default)]
pub struct Device {
    pub extension: Option<[u8; 224]>,
    pub battery: u8,
    pub leds: u8,
    pub rumble: bool,
    pub ir: bool,
    pub speaker: bool,
    /// Last report type and whether reports come without a change.
    pub report_type: (u8, bool),
    pub writes: Vec<(u32, Vec<u8>)>,
    pub sound: Vec<u8>,
    pub has_motion_plus: bool,
    /// Report number that fails.
    pub broken: Option<u8>,
    pub unlocked: bool,
}

impl Device {
    fn read(&self, at: u32) -> Option<u8> {
        let within = |start: u32, data: &[u8]| {
            let at = at.checked_sub(start)? as usize;
            data.get(at).copied()
        };
        within(address::CALIBRATION, &CALIBRATION[..7])
            .or_else(|| {
                let block = self.extension.as_ref()?;
                let value = within(address::EXPANSION_CALIBRATION, block)?;
                Some(if self.unlocked || at >= 0x04a4_00fa {
                    value
                } else {
                    value ^ 0x55
                })
            })
            .or_else(|| {
                let mode = [0, 5];
                within(address::MOTION_PLUS_MODE, &mode).filter(|_| self.has_motion_plus)
            })
    }

    fn status(&self) -> Vec<u8> {
        let flag = |on, flag| if on { flag } else { 0 };
        let flags = flag(self.extension.is_some(), status::ATTACHMENT)
            | flag(self.speaker, status::SPEAKER_ENABLED)
            | flag(self.ir, status::IR_ENABLED)
            | flag(self.battery < 10, status::BATTERY_CRITICAL);
        vec![report::STATUS, 0, 0, flags | self.leds, 0, 0, self.battery]
    }

    /// Changes the extension. The remote reports that by itself.
    pub fn attach(&mut self, extension: Option<[u8; 224]>) -> Vec<u8> {
        self.extension = extension;
        self.unlocked = false;
        self.status()
    }

    /// Reports that the remote sends as an answer.
    pub fn answer(&mut self, output: &[u8]) -> Vec<Vec<u8>> {
        self.rumble = output[1] & 1 != 0;
        let acknowledge = |error| vec![vec![report::ACKNOWLEDGE, 0, 0, output[0], error]];
        if self.broken == Some(output[0]) {
            return acknowledge(8);
        }
        let is_on = output[1] & 4 != 0;
        match output[0] {
            command::STATUS => return vec![self.status()],
            command::READ => {
                let start = u32::from_be_bytes([0, output[2], output[3], output[4]]);
                let start = start | u32::from(output[1] & 4) << 24;
                let len = u32::from(u16::from_be_bytes([output[5], output[6]]));
                let ends = (start..start + len).step_by(16);
                return ends
                    .map(|at| {
                        let len = (start + len - at).min(16);
                        let mut packet = vec![report::READ, 0, 0, (len as u8 - 1) << 4];
                        packet.extend((at as u16).to_be_bytes());
                        let data: Option<Vec<u8>> =
                            (at..at + len).map(|at| self.read(at)).collect();
                        match data {
                            Some(data) => packet.extend(data),
                            None => packet[3] |= 7,
                        }
                        packet.resize(22, 0);
                        packet
                    })
                    .collect();
            }
            command::WRITE => {
                let at = u32::from_be_bytes([output[1] & 4, output[2], output[3], output[4]]);
                let data = output[6..6 + usize::from(output[5])].to_vec();
                match (at, &data[..]) {
                    (address::EXPANSION_ENABLE_2, [0]) => self.unlocked = true,
                    (address::MOTION_PLUS_MODE, [4]) => {
                        self.extension = Some(block(MOTION_PLUS, &[]));
                    }
                    (address::EXPANSION_ENABLE_1, [0x55])
                        if self.extension == Some(block(MOTION_PLUS, &[])) =>
                    {
                        self.extension = None;
                    }
                    _ => {}
                }
                self.writes.push((at, data));
            }
            command::STREAM => {
                self.sound
                    .extend(&output[2..2 + usize::from(output[1] >> 3)]);
                return vec![];
            }
            command::LEDS => self.leds = output[1] & 0xf0,
            command::REPORT_TYPE => self.report_type = (output[2], is_on),
            command::IR => self.ir = is_on,
            command::SPEAKER_ENABLE => self.speaker = is_on,
            command::IR_2 | command::SPEAKER_MUTE => {}
            command => panic!("unexpected report {command:#x}"),
        }
        // Only writes have an answer in any case.
        assert!(output[0] == command::WRITE || output[1] & 2 != 0);
        acknowledge(0)
    }
}
