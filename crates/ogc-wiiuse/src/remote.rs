// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

use bitflags::bitflags;

use crate::expansion::{BalanceBoard, Classic, Guitar, MotionPlus, Nunchuk};
use crate::protocol::{
    EXPANSION_BLOCK_LEN, MAX_REPORT_LEN, address, command, expansion_id, ir_mode, report, status,
};
use crate::{
    Aspect, Buttons, Calibration, Error, Expansion, ExpansionKind, Ir, Keys, SensorBarPosition,
    Vector,
};

/// Commands from the program that can wait. The setup may add as many again.
const MAX_COMMANDS: usize = 256;
/// Attempts to get a calibration from an extension that has none yet.
const MAX_CALIBRATION_READS: u8 = 4;

bitflags! {
    /// Lights at the bottom of the remote.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    #[doc(alias = "WIIMOTE_LED_NONE")]
    pub struct Leds: u8 {
        #[doc(alias = "WIIMOTE_LED_1")]
        const ONE = 0x10;
        #[doc(alias = "WIIMOTE_LED_2")]
        const TWO = 0x20;
        #[doc(alias = "WIIMOTE_LED_3")]
        const THREE = 0x40;
        #[doc(alias = "WIIMOTE_LED_4")]
        const FOUR = 0x80;
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Options: u8 {
        /// Smooths the roll and the pitch.
        #[doc(alias = "WIIUSE_SMOOTHING")]
        const SMOOTHING = 0x01;
        /// Makes the remote send reports without a change as well.
        #[doc(alias = "WIIUSE_CONTINUOUS")]
        const CONTINUOUS = 0x02;
        /// Without effect, as in the C library.
        #[doc(alias = "WIIUSE_ACCEL_THRESH")]
        const ACCEL_THRESHOLD = 0x04;
        /// Without effect, as in the C library.
        #[doc(alias = "WIIUSE_IR_THRESH")]
        const IR_THRESHOLD = 0x08;
        /// Without effect, as in the C library.
        #[doc(alias = "WIIUSE_JS_THRESH")]
        const JOYSTICK_THRESHOLD = 0x10;
    }
}

/// [`Options`] of a new [`Remote`].
#[doc(alias = "WIIUSE_INIT_FLAGS")]
pub const OPTIONS: Options = Options::SMOOTHING;

bitflags! {
    /// What a remote is doing.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct State: u32 {
        const BATTERY_CRITICAL = 0x00_0002;
        /// Connected, but the calibration is still missing.
        const HANDSHAKE = 0x00_0004;
        /// Ready for use.
        const READY = 0x00_0008;
        const CONNECTED = 0x00_0010;
        /// The extension is being set up.
        const EXPANSION_HANDSHAKE = 0x00_0020;
        /// The extension did not answer.
        const EXPANSION_FAILED = 0x00_0040;
        const RUMBLE = 0x00_0080;
        #[doc(alias = "WIIUSE_USING_ACC")]
        const ACCEL = 0x00_0100;
        #[doc(alias = "WIIUSE_USING_EXP")]
        const EXPANSION = 0x00_0200;
        #[doc(alias = "WIIUSE_USING_IR")]
        const IR = 0x00_0400;
        #[doc(alias = "WIIUSE_USING_SPEAKER")]
        const SPEAKER = 0x00_0800;
        /// The camera starts once the remote is ready.
        const IR_REQUESTED = 0x02_0000;
        /// The speaker starts once the remote is ready.
        const SPEAKER_REQUESTED = 0x04_0000;
        /// The device is a Wii U Pro Controller.
        const WII_U_PRO = 0x08_0000;
        const HAS_MOTION_PLUS = 0x10_0000;
    }
}

bitflags! {
    /// Parts of a report.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Contents: u32 {
        #[doc(alias = "WPAD_DATA_BUTTONS")]
        const BUTTONS = 0x01;
        #[doc(alias = "WPAD_DATA_ACCEL")]
        const ACCEL = 0x02;
        #[doc(alias = "WPAD_DATA_EXPANSION")]
        const EXPANSION = 0x04;
        #[doc(alias = "WPAD_DATA_IR")]
        const IR = 0x08;
    }
}

/// Something that a remote did.
#[doc(alias = "WIIUSE_EVENT_TYPE")]
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// A report changed the public state of the [`Remote`].
    #[doc(alias = "WIIUSE_EVENT")]
    Input(Contents),
    /// The battery level is up to date.
    #[doc(alias = "WIIUSE_STATUS")]
    Status {
        /// Whether [`Remote::request_status`] asked for it.
        requested: bool,
    },
    /// The remote is ready for use.
    #[doc(alias = "WIIUSE_CONNECT")]
    Ready,
    /// Answer to [`Remote::read`], or the error number of the remote.
    #[doc(alias = "WIIUSE_READ_DATA")]
    Read {
        address: u32,
        result: Result<Vec<u8>, u8>,
    },
    /// Answer to [`Remote::write`], or the error number of the remote.
    #[doc(alias = "WIIUSE_ACK")]
    Written {
        address: u32,
        result: Result<(), u8>,
    },
    #[doc(alias(
        "WIIUSE_NUNCHUK_INSERTED",
        "WIIUSE_CLASSIC_CTRL_INSERTED",
        "WIIUSE_GUITAR_HERO_3_CTRL_INSERTED",
        "WIIUSE_WII_BOARD_INSERTED",
        "WIIUSE_MOTION_PLUS_ACTIVATED"
    ))]
    ExpansionInserted(ExpansionKind),
    #[doc(alias(
        "WIIUSE_NUNCHUK_REMOVED",
        "WIIUSE_CLASSIC_CTRL_REMOVED",
        "WIIUSE_GUITAR_HERO_3_CTRL_REMOVED",
        "WIIUSE_WII_BOARD_REMOVED",
        "WIIUSE_MOTION_PLUS_REMOVED"
    ))]
    ExpansionRemoved(ExpansionKind),
}

/// Report for the remote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReportData {
    data: [u8; 22],
    len: u8,
}

impl ReportData {
    fn new(command: u8, data: &[u8]) -> ReportData {
        let mut report = ReportData {
            data: [0; 22],
            len: 1 + data.len() as u8,
        };
        report.data[0] = command;
        report.data[1..=data.len()].copy_from_slice(data);
        report
    }

    /// The report from its number on.
    pub fn as_bytes(&self) -> &[u8] {
        &self.data[..self.len.into()]
    }
}

/// What to do with the answer to a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Nothing,
    Tell,
    CheckAttachment,
    CheckController,
    Calibrate,
    EnableExpansion,
    ReadExpansion,
    IdentifyExpansion,
    CheckMotionPlus,
    MotionPlusEnabled,
    ReadMotionPlusId,
    IdentifyMotionPlus,
    RestartExpansion,
    ExpansionRestarted,
}

#[derive(Debug)]
struct Command {
    report: ReportData,
    address: u32,
    then: Then,
    /// Room for the data of a read command and how much of it is missing.
    buffer: Vec<u8>,
    missing: usize,
}

impl Command {
    fn new(command: u8, data: &[u8]) -> Command {
        Command {
            report: ReportData::new(command, data),
            address: 0,
            then: Then::Nothing,
            buffer: Vec::new(),
            missing: 0,
        }
    }
}

/// Wii Remote, Wii U Pro Controller or Balance Board.
///
/// The value does no input or output. Send every report from
/// [`Remote::poll_output`] to the remote and give every report from there to
/// [`Remote::handle_report`].
#[doc(alias = "wiimote_t")]
#[derive(Debug)]
pub struct Remote {
    state: State,
    options: Options,
    leds: Leds,
    battery_level: u8,
    pub(crate) calibration: Calibration,
    buttons: Keys<Buttons>,
    accel: Vector<u16>,
    ir: Ir,
    ir_sensitivity: u8,
    expansion: Expansion,
    calibration_reads: u8,
    pub(crate) speaker_volume: u8,

    /// Commands without an answer. Only the first one can be on its way.
    commands: VecDeque<Command>,
    sent: bool,
    output: VecDeque<ReportData>,
    events: VecDeque<Event>,
}

impl Default for Remote {
    fn default() -> Remote {
        Remote {
            state: State::empty(),
            options: OPTIONS,
            leds: Leds::empty(),
            battery_level: 0,
            calibration: Calibration::default(),
            buttons: Keys::default(),
            accel: Vector::default(),
            ir: Ir::default(),
            ir_sensitivity: 3,
            expansion: Expansion::None,
            calibration_reads: 0,
            speaker_volume: 0x40,
            commands: VecDeque::new(),
            sent: false,
            output: VecDeque::new(),
            events: VecDeque::new(),
        }
    }
}

impl Remote {
    /// Remote that is not connected.
    #[doc(alias = "wiiuse_init")]
    pub fn new() -> Remote {
        Remote::default()
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn options(&self) -> Options {
        self.options
    }

    /// Lit lights.
    #[doc(alias = "WIIUSE_IS_LED_SET")]
    pub fn leds(&self) -> Leds {
        self.leds
    }

    /// Charge of the battery up to [`MAX_BATTERY`](crate::protocol::MAX_BATTERY).
    pub fn battery_level(&self) -> u8 {
        self.battery_level
    }

    pub fn calibration(&self) -> &Calibration {
        &self.calibration
    }

    pub fn buttons(&self) -> &Keys<Buttons> {
        &self.buttons
    }

    /// Acceleration as the sensor reports it.
    pub fn accel(&self) -> Vector<u16> {
        self.accel
    }

    /// What the camera sees. Only [`Wpad`](crate::wpad::Wpad) works out where the
    /// remote points.
    pub fn ir(&self) -> &Ir {
        &self.ir
    }

    /// Sensitivity of the camera from 1 to 5.
    #[doc(alias = "WIIUSE_GET_IR_SENSITIVITY")]
    pub fn ir_sensitivity(&self) -> u8 {
        self.ir_sensitivity
    }

    /// State of the extension as it reports it.
    pub fn expansion(&self) -> &Expansion {
        &self.expansion
    }

    /// Next report for the remote.
    pub fn poll_output(&mut self) -> Option<ReportData> {
        self.output.pop_front()
    }

    /// Next thing that happened.
    pub fn poll_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Sets the remote up after a connection to it was made.
    /// [`Event::Ready`] tells when it is ready.
    pub fn connect(&mut self) {
        self.disconnect();
        self.state.remove(State::WII_U_PRO | State::HAS_MOTION_PLUS);
        self.state.insert(State::CONNECTED | State::HANDSHAKE);
        self.set_leds(Leds::empty());
        self.push_status(Then::CheckAttachment);
    }

    /// Forgets everything that belongs to the connection.
    #[doc(alias = "wiiuse_disconnect")]
    pub fn disconnect(&mut self) {
        self.state &= State::RUMBLE | State::ACCEL | State::WII_U_PRO | State::HAS_MOTION_PLUS;
        self.expansion = Expansion::None;
        self.buttons = Keys::default();
        self.commands.clear();
        self.sent = false;
        self.output.clear();
        self.events.clear();
    }

    /// Changes options and returns the new ones. An option in both sets is turned
    /// off.
    #[doc(alias = "wiiuse_set_flags")]
    pub fn set_options(&mut self, enable: Options, disable: Options) -> Options {
        self.options = (self.options | enable) - disable;
        self.options
    }

    /// Sets how much of a change goes through the smoothing, from 0 to 1, and
    /// returns the old value.
    #[doc(alias = "wiiuse_set_smooth_alpha")]
    pub fn set_smooth_alpha(&mut self, alpha: f32) -> f32 {
        core::mem::replace(&mut self.calibration.alpha, alpha)
    }

    #[doc(alias = "wiiuse_rumble")]
    pub fn set_rumble(&mut self, on: bool) {
        if self.state.contains(State::RUMBLE) != on {
            self.toggle_rumble();
        }
    }

    #[doc(alias = "wiiuse_toggle_rumble")]
    pub fn toggle_rumble(&mut self) {
        self.state.toggle(State::RUMBLE);
        if self.state.contains(State::READY) {
            // Every command carries the state of the motor.
            self.set_leds(self.leds);
        }
    }

    #[doc(alias = "wiiuse_set_leds")]
    pub fn set_leds(&mut self, leds: Leds) {
        self.leds = leds;
        self.push_command(command::LEDS, &[leds.bits()]);
    }

    /// Turns the acceleration sensor on or off.
    #[doc(alias = "wiiuse_motion_sensing")]
    pub fn set_motion_sensing(&mut self, on: bool) {
        if self.state.contains(State::ACCEL) == on {
            return;
        }
        self.state.set(State::ACCEL, on);
        if self.state.contains(State::READY) {
            self.push_status(Then::Nothing);
        }
    }

    /// Asks for the battery level.
    #[doc(alias = "wiiuse_status")]
    pub fn request_status(&mut self) -> Result<(), Error> {
        self.check_room()?;
        self.push_status(Then::Tell);
        Ok(())
    }

    /// Reads from the memory or the registers of the remote.
    #[doc(alias = "wiiuse_read_data")]
    pub fn read(&mut self, address: u32, len: u16) -> Result<(), Error> {
        self.check_room()?;
        if len == 0 {
            return Err(Error::BadLength);
        }
        self.push_read(address, len, Then::Tell);
        Ok(())
    }

    /// Writes up to 16 bytes to the memory or the registers of the remote.
    #[doc(alias = "wiiuse_write_data")]
    pub fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Error> {
        self.check_room()?;
        if data.is_empty() || data.len() > 16 {
            return Err(Error::BadLength);
        }
        self.push_write_then(address, data, Then::Tell);
        Ok(())
    }

    /// Sends up to 20 bytes of sound to the speaker, from an
    /// [`Encoder`](crate::speaker::Encoder). It overtakes the commands that wait.
    #[doc(alias = "wiiuse_write_streamdata")]
    pub fn write_sound(&mut self, data: &[u8]) -> Result<(), Error> {
        if !self.state.contains(State::CONNECTED) {
            return Err(Error::NotConnected);
        }
        if self.output.len() >= MAX_COMMANDS {
            return Err(Error::QueueFull);
        }
        if data.is_empty() || data.len() > 20 {
            return Err(Error::BadLength);
        }
        let mut payload = [0; 21];
        payload[0] = (data.len() as u8) << 3 | u8::from(self.state.contains(State::RUMBLE));
        payload[1..=data.len()].copy_from_slice(data);
        self.output
            .push_back(ReportData::new(command::STREAM, &payload));
        Ok(())
    }

    /// Turns the camera on or off. Waits until the remote is ready.
    #[doc(alias = "wiiuse_set_ir")]
    pub fn set_ir(&mut self, on: bool) {
        if !self.state.contains(State::READY) {
            self.state.set(State::IR_REQUESTED, on);
            return;
        }
        let unavailable = on && self.state.contains(State::WII_U_PRO);
        if self.state.contains(State::IR) != on && !unavailable {
            let enable = if on { 0x04 } else { 0x00 };
            self.push_command(command::IR, &[enable]);
            self.push_command(command::IR_2, &[enable]);
            if on {
                self.push_write(address::IR, &[0x08]);
                self.write_ir_sensitivity();
                self.write_ir_mode();
            }
        }
        self.push_status(Then::Nothing);
    }

    /// Sets the sensitivity of the camera from 1 to 5.
    #[doc(alias = "wiiuse_set_ir_sensitivity")]
    pub fn set_ir_sensitivity(&mut self, level: u8) {
        self.ir_sensitivity = level.clamp(1, 5);
        if self.state.contains(State::IR) {
            self.write_ir_sensitivity();
        }
    }

    /// Sets the size of the screen in pixels.
    #[doc(alias = "wiiuse_set_ir_vres")]
    pub fn set_resolution(&mut self, width: u32, height: u32) {
        self.ir.resolution = (width.saturating_sub(1), height.saturating_sub(1));
    }

    #[doc(alias = "wiiuse_set_ir_position")]
    pub fn set_sensor_bar_position(&mut self, position: SensorBarPosition) {
        self.ir.sensor_bar_position = position;
    }

    /// Sets the shape of the screen and resets its size.
    #[doc(alias = "wiiuse_set_aspect_ratio")]
    pub fn set_aspect(&mut self, aspect: Aspect) {
        self.ir.set_aspect(aspect);
    }

    /// Turns the speaker on or off. Waits until the remote is ready.
    #[doc(alias = "wiiuse_set_speaker")]
    pub fn set_speaker(&mut self, on: bool) {
        if !self.state.contains(State::READY) {
            self.state.set(State::SPEAKER_REQUESTED, on);
            return;
        }
        if self.state.contains(State::SPEAKER) != on {
            match on {
                true => self.start_speaker(),
                false => self.stop_speaker(),
            }
        }
        self.push_status(Then::Nothing);
    }

    /// Sets the volume that the speaker gets when it starts.
    #[doc(alias = "set_speakervol")]
    pub fn set_speaker_volume(&mut self, volume: u8) {
        self.speaker_volume = volume;
    }

    /// Turns the Motion Plus on or off. It takes the place of any other
    /// extension.
    #[doc(alias = "wiiuse_set_motion_plus")]
    pub fn set_motion_plus(&mut self, on: bool) {
        if !self.state.contains(State::CONNECTED) || self.state.contains(State::EXPANSION_HANDSHAKE)
        {
            return;
        }
        self.state.insert(State::EXPANSION_HANDSHAKE);
        if !self.state.contains(State::HAS_MOTION_PLUS) {
            self.push_read(address::MOTION_PLUS_MODE, 2, Then::CheckMotionPlus);
        } else if on {
            self.push_write_then(address::MOTION_PLUS_MODE, &[0x04], Then::ReadMotionPlusId);
        } else {
            self.remove_expansion();
            self.push_write_then(address::EXPANSION_ENABLE_1, &[0x55], Then::RestartExpansion);
        }
    }

    /// Takes over a report from the remote, from its number on.
    #[doc(alias = "parse_event")]
    pub fn handle_report(&mut self, report: &[u8]) -> Result<(), Error> {
        let (&kind, data) = report.split_first().ok_or(Error::ShortReport)?;
        let len = match kind {
            report::STATUS => 6,
            report::READ | report::BUTTONS_EXPANSION | report::BUTTONS_ACCEL_EXPANSION => 21,
            report::BUTTONS_IR_EXPANSION | report::BUTTONS_ACCEL_IR_EXPANSION => 21,
            report::ACKNOWLEDGE => 4,
            report::BUTTONS => 2,
            report::BUTTONS_ACCEL => 5,
            report::BUTTONS_ACCEL_IR => 17,
            _ => return Err(Error::UnknownReport(kind)),
        };
        if data.len() < len {
            return Err(Error::ShortReport);
        }
        let mut padded = [0; MAX_REPORT_LEN];
        padded[..len].copy_from_slice(&data[..len]);
        let data = padded;

        self.buttons
            .update(Buttons::from_bits_truncate(u16::from_be_bytes([
                data[0], data[1],
            ])));
        match kind {
            report::STATUS => {
                self.handle_status(&data);
                return Ok(());
            }
            report::READ => return self.handle_data(&data),
            report::ACKNOWLEDGE => return self.handle_acknowledgement(data[2], data[3]),
            _ => {}
        }

        let mut contents = Contents::BUTTONS;
        let has_accel = !matches!(
            kind,
            report::BUTTONS | report::BUTTONS_EXPANSION | report::BUTTONS_IR_EXPANSION
        );
        if has_accel {
            contents |= Contents::ACCEL;
            let axis = |at: usize, low: u8| u16::from(data[at]) << 2 | u16::from(low);
            self.accel = Vector {
                x: axis(2, data[0] >> 5 & 3),
                y: axis(3, data[1] >> 4 & 2),
                z: axis(4, data[1] >> 5 & 2),
            };
        }
        let expansion_at = match kind {
            report::BUTTONS_ACCEL_IR => {
                contents |= Contents::IR;
                self.ir.read_extended(&array(&data, 5));
                None
            }
            report::BUTTONS_EXPANSION => Some(2),
            report::BUTTONS_ACCEL_EXPANSION => Some(5),
            // The position needs the acceleration, so that the dots alone do not
            // count.
            report::BUTTONS_IR_EXPANSION => {
                self.ir.read_basic(&array(&data, 2));
                Some(12)
            }
            report::BUTTONS_ACCEL_IR_EXPANSION => {
                contents |= Contents::IR;
                self.ir.read_basic(&array(&data, 5));
                Some(15)
            }
            _ => None,
        };
        if let Some(at) = expansion_at {
            contents |= Contents::EXPANSION;
            self.expansion.read(&array(&data, at));
        }
        self.events.push_back(Event::Input(contents));
        Ok(())
    }

    fn handle_status(&mut self, data: &[u8; MAX_REPORT_LEN]) {
        self.battery_level = data[5];
        let flags = data[2];
        self.follow_status(flags);

        let requested = matches!(
            self.commands.front(),
            Some(Command { report, .. }) if self.sent && report.data[0] == command::STATUS
        );
        let mut told = false;
        if requested && let Some(command) = self.finish_command() {
            match command.then {
                Then::Tell => told = true,
                Then::CheckAttachment if flags & status::ATTACHMENT != 0 => {
                    self.push_read(address::EXPANSION_ID, 6, Then::CheckController);
                }
                Then::CheckAttachment => self.read_calibration(),
                _ => {}
            }
        }
        self.events.push_back(Event::Status { requested: told });
        self.send_next();
    }

    /// Brings the camera, the speaker and the extension into the state that the
    /// program wants.
    fn follow_status(&mut self, flags: u8) {
        let has = |flag| flags & flag != 0;
        self.state
            .set(State::BATTERY_CRITICAL, has(status::BATTERY_CRITICAL));

        let ir = has(status::IR_ENABLED);
        if !ir && self.state.contains(State::IR_REQUESTED) {
            self.state.remove(State::IR_REQUESTED);
            self.set_ir(true);
            return;
        }
        self.state.set(State::IR, ir);

        let speaker = has(status::SPEAKER_ENABLED);
        if !speaker && self.state.contains(State::SPEAKER_REQUESTED) {
            self.state.remove(State::SPEAKER_REQUESTED);
            self.set_speaker(true);
            return;
        }
        self.state.set(State::SPEAKER, speaker);

        let known = State::EXPANSION | State::EXPANSION_FAILED | State::EXPANSION_HANDSHAKE;
        if has(status::ATTACHMENT) {
            if !self.state.intersects(known) {
                self.start_expansion();
                return;
            }
        } else {
            self.state.remove(State::EXPANSION_FAILED);
            if self.state.contains(State::EXPANSION) {
                self.remove_expansion();
                return;
            }
        }
        self.set_report_type();
    }

    fn handle_data(&mut self, data: &[u8; MAX_REPORT_LEN]) -> Result<(), Error> {
        let Some(command) = self.commands.front_mut() else {
            return Err(Error::Unexpected);
        };
        if !self.sent || command.report.data[0] != command::READ {
            return Err(Error::Unexpected);
        }
        let error = data[2] & 0x0f;
        if error == 0 {
            let len = usize::from(data[2] >> 4) + 1;
            let at = u16::from_be_bytes([data[3], data[4]]).wrapping_sub(command.address as u16);
            let at = usize::from(at);
            command
                .buffer
                .get_mut(at..at + len)
                .ok_or(Error::Unexpected)?
                .copy_from_slice(&data[5..5 + len]);
            command.missing = command.missing.saturating_sub(len);
            if command.missing > 0 {
                return Ok(());
            }
        }
        if let Some(command) = self.finish_command() {
            let result = match error {
                0 => Ok(command.buffer),
                error => Err(error),
            };
            self.use_data(command.then, command.address, result);
        }
        self.send_next();
        Ok(())
    }

    fn handle_acknowledgement(&mut self, report: u8, error: u8) -> Result<(), Error> {
        // The remote answers to sound only if it could not play it.
        if report == command::STREAM {
            if error != 0 {
                self.push_status(Then::Nothing);
            }
            return Ok(());
        }
        let expected = match self.commands.front() {
            Some(command) if self.sent => command.report.data[0],
            _ => return Err(Error::Unexpected),
        };
        // These have answers of their own.
        if report != expected || matches!(report, command::READ | command::STATUS) {
            return Err(Error::Unexpected);
        }
        if error != 0 {
            // The remote stays silent after an error until something asks for its
            // status.
            self.push_status(Then::Nothing);
        }
        if let Some(command) = self.finish_command() {
            match command.then {
                Then::Tell => self.events.push_back(Event::Written {
                    address: command.address,
                    result: match error {
                        0 => Ok(()),
                        error => Err(error),
                    },
                }),
                Then::EnableExpansion => {
                    self.push_write_then(address::EXPANSION_ENABLE_2, &[0x00], Then::ReadExpansion)
                }
                Then::ReadExpansion => self.read_expansion(),
                Then::MotionPlusEnabled => {
                    self.state.insert(State::HAS_MOTION_PLUS);
                    if self.state.contains(State::EXPANSION_HANDSHAKE) {
                        self.state.remove(State::EXPANSION_HANDSHAKE);
                        self.set_motion_plus(true);
                    }
                }
                Then::ReadMotionPlusId => {
                    self.push_read(address::EXPANSION_ID, 6, Then::IdentifyMotionPlus);
                }
                Then::RestartExpansion => self.push_write_then(
                    address::EXPANSION_ENABLE_1,
                    &[0x00],
                    Then::ExpansionRestarted,
                ),
                Then::ExpansionRestarted => {
                    self.forget_expansion();
                    self.write_ir_mode_if_on();
                    self.push_status(Then::Nothing);
                }
                _ => {}
            }
        }
        self.send_next();
        Ok(())
    }

    fn use_data(&mut self, then: Then, address: u32, result: Result<Vec<u8>, u8>) {
        match then {
            Then::Tell => self.events.push_back(Event::Read { address, result }),
            Then::CheckController => {
                let id = result.ok().map(|id| identifier(&id));
                if id == Some(expansion_id::WII_U_PRO) {
                    // It has no acceleration sensor to calibrate.
                    self.state.insert(State::WII_U_PRO);
                    self.calibrate(&[0; 8]);
                } else {
                    self.read_calibration();
                }
            }
            Then::Calibrate => {
                let mut data = [0; 8];
                if let Ok(calibration) = result {
                    data[..calibration.len()].copy_from_slice(&calibration);
                }
                self.calibrate(&data);
            }
            Then::IdentifyExpansion => self.identify_expansion(result.ok()),
            Then::CheckMotionPlus => {
                if result.is_ok_and(|mode| mode[1] == 0x05) {
                    self.push_write_then(
                        address::MOTION_PLUS_ENABLE,
                        &[0x55],
                        Then::MotionPlusEnabled,
                    );
                } else {
                    self.state
                        .remove(State::HAS_MOTION_PLUS | State::EXPANSION_HANDSHAKE);
                }
            }
            Then::IdentifyMotionPlus => {
                self.forget_expansion();
                if result.is_ok_and(|id| identifier(&id) == expansion_id::MOTION_PLUS) {
                    self.insert_expansion(Expansion::MotionPlus(MotionPlus::default()));
                }
            }
            _ => {}
        }
    }

    fn read_calibration(&mut self) {
        // The eighth byte only refines the gravity.
        self.push_read(address::CALIBRATION, 7, Then::Calibrate);
    }

    /// Ends the handshake.
    fn calibrate(&mut self, data: &[u8; 8]) {
        self.calibration.set_from_bytes(data);
        self.state.remove(State::HANDSHAKE);
        self.state.insert(State::READY);
        self.events.push_back(Event::Ready);
        self.push_status(Then::Nothing);
    }

    #[doc(alias = "wiiuse_handshake_expansion_start")]
    fn start_expansion(&mut self) {
        self.state.insert(State::EXPANSION_HANDSHAKE);
        self.calibration_reads = 0;
        // Both writes together turn the encryption off.
        self.push_write_then(address::EXPANSION_ENABLE_1, &[0x55], Then::EnableExpansion);
    }

    fn read_expansion(&mut self) {
        self.calibration_reads += 1;
        self.push_read(
            address::EXPANSION_CALIBRATION,
            EXPANSION_BLOCK_LEN,
            Then::IdentifyExpansion,
        );
    }

    #[doc(alias = "wiiuse_handshake_expansion")]
    fn identify_expansion(&mut self, block: Option<Vec<u8>>) {
        let block: Option<&[u8; 224]> = block.as_deref().and_then(|block| block.try_into().ok());
        let Some(block) = block else {
            self.fail_expansion();
            return;
        };
        let is_blank = block[0] == 0xff && block[16] == 0xff;
        let can_read_again = self.calibration_reads < MAX_CALIBRATION_READS;
        let expansion = match identifier(&block[218..]) {
            expansion_id::NUNCHUK => {
                if is_blank && can_read_again {
                    self.read_expansion();
                    return;
                }
                Expansion::Nunchuk(Nunchuk::new(block, self.calibration.alpha))
            }
            expansion_id::GUITAR => Expansion::Guitar(Guitar::new()),
            expansion_id::BALANCE_BOARD => match BalanceBoard::new(block) {
                Some(board) => Expansion::BalanceBoard(board),
                None if can_read_again => {
                    self.read_expansion();
                    return;
                }
                None => {
                    self.fail_expansion();
                    return;
                }
            },
            _ => Expansion::Classic(Classic::new(block)),
        };
        self.state.remove(State::EXPANSION_HANDSHAKE);
        self.insert_expansion(expansion);
    }

    fn fail_expansion(&mut self) {
        self.state.remove(State::EXPANSION_HANDSHAKE);
        self.state.insert(State::EXPANSION_FAILED);
        self.push_status(Then::Nothing);
    }

    fn insert_expansion(&mut self, expansion: Expansion) {
        self.events
            .push_back(Event::ExpansionInserted(expansion.kind()));
        self.expansion = expansion;
        self.state.insert(State::EXPANSION);
        self.write_ir_mode_if_on();
        self.push_status(Then::Nothing);
    }

    #[doc(alias = "wiiuse_disable_expansion")]
    fn remove_expansion(&mut self) {
        if !self.state.contains(State::EXPANSION) {
            return;
        }
        self.events
            .push_back(Event::ExpansionRemoved(self.expansion.kind()));
        self.expansion = Expansion::None;
        self.state.remove(State::EXPANSION);
        self.write_ir_mode_if_on();
        self.push_status(Then::Nothing);
    }

    fn forget_expansion(&mut self) {
        self.expansion = Expansion::None;
        self.state
            .remove(State::EXPANSION | State::EXPANSION_FAILED | State::EXPANSION_HANDSHAKE);
    }

    #[doc(alias = "wiiuse_set_ir_mode")]
    fn write_ir_mode_if_on(&mut self) {
        if self.state.contains(State::IR) {
            self.write_ir_mode();
        }
    }

    fn write_ir_mode(&mut self) {
        // An extension leaves less room in the reports.
        let mode = match self.state.contains(State::EXPANSION) {
            true => ir_mode::BASIC,
            false => ir_mode::EXTENDED,
        };
        self.push_write(address::IR_MODE, &[mode]);
    }

    fn write_ir_sensitivity(&mut self) {
        let (block_1, block_2): ([u8; 9], [u8; 2]) = match self.ir_sensitivity {
            1 => ([2, 0, 0, 0x71, 1, 0, 0x64, 0, 0xfe], [0xfd, 5]),
            2 => ([2, 0, 0, 0x71, 1, 0, 0x96, 0, 0xb4], [0xb3, 4]),
            3 => ([2, 0, 0, 0x71, 1, 0, 0xaa, 0, 0x64], [0x63, 3]),
            4 => ([2, 0, 0, 0x71, 1, 0, 0xc8, 0, 0x36], [0x35, 3]),
            _ => ([7, 0, 0, 0x71, 1, 0, 0x72, 0, 0x20], [0x1f, 3]),
        };
        self.push_write(address::IR_BLOCK_1, &block_1);
        self.push_write(address::IR_BLOCK_2, &block_2);
    }

    /// Asks for the reports that have everything that is on.
    #[doc(alias = "wiiuse_set_report_type")]
    fn set_report_type(&mut self) {
        let continuous = match self.options.contains(Options::CONTINUOUS) {
            true => 0x04,
            false => 0x00,
        };
        let ir = self.state.contains(State::IR);
        // The position on the screen needs the roll.
        let accel = ir || self.state.contains(State::ACCEL);
        let kind = match (accel, ir, self.state.contains(State::EXPANSION)) {
            (_, true, true) => report::BUTTONS_ACCEL_IR_EXPANSION,
            (_, true, false) => report::BUTTONS_ACCEL_IR,
            (true, false, true) => report::BUTTONS_ACCEL_EXPANSION,
            (false, false, true) => report::BUTTONS_EXPANSION,
            (true, false, false) => report::BUTTONS_ACCEL,
            (false, false, false) => report::BUTTONS,
        };
        self.push_command(command::REPORT_TYPE, &[continuous, kind]);
    }

    fn check_room(&self) -> Result<(), Error> {
        if !self.state.contains(State::CONNECTED) {
            return Err(Error::NotConnected);
        }
        if self.commands.len() >= MAX_COMMANDS {
            return Err(Error::QueueFull);
        }
        Ok(())
    }

    #[doc(alias = "wiiuse_sendcmd")]
    pub(crate) fn push_command(&mut self, command: u8, data: &[u8]) {
        let mut command = Command::new(command, data);
        // Asks for an answer.
        command.report.data[1] |= 0x02;
        self.push(command);
    }

    fn push_status(&mut self, then: Then) {
        self.push(Command {
            then,
            ..Command::new(command::STATUS, &[0])
        });
    }

    pub(crate) fn push_write(&mut self, address: u32, data: &[u8]) {
        self.push_write_then(address, data, Then::Nothing);
    }

    fn push_write_then(&mut self, address: u32, data: &[u8], then: Then) {
        let mut payload = [0; 21];
        payload[..4].copy_from_slice(&address.to_be_bytes());
        payload[4] = data.len() as u8;
        payload[5..5 + data.len()].copy_from_slice(data);
        self.push(Command {
            address,
            then,
            ..Command::new(command::WRITE, &payload)
        });
    }

    fn push_read(&mut self, address: u32, len: u16, then: Then) {
        let mut payload = [0; 6];
        payload[..4].copy_from_slice(&address.to_be_bytes());
        payload[4..].copy_from_slice(&len.to_be_bytes());
        self.push(Command {
            address,
            then,
            buffer: vec![0; len.into()],
            missing: len.into(),
            ..Command::new(command::READ, &payload)
        });
    }

    fn push(&mut self, command: Command) {
        let has_room = self.commands.len() < 2 * MAX_COMMANDS;
        if self.state.contains(State::CONNECTED) && has_room {
            self.commands.push_back(command);
            self.send_next();
        }
    }

    /// Takes the command that got its answer. The next one goes out with
    /// [`Remote::send_next`].
    fn finish_command(&mut self) -> Option<Command> {
        self.sent = false;
        self.commands.pop_front()
    }

    #[doc(alias = "wiiuse_send_next_command")]
    fn send_next(&mut self) {
        if self.sent {
            return;
        }
        if let Some(command) = self.commands.front_mut() {
            if self.state.contains(State::RUMBLE) {
                command.report.data[1] |= 0x01;
            }
            self.sent = true;
            self.output.push_back(command.report);
        }
    }
}

/// Last four of the six bytes that name an extension.
fn identifier(id: &[u8]) -> u32 {
    id.last_chunk().map_or(0, |id| u32::from_be_bytes(*id))
}

fn array<const N: usize>(data: &[u8; MAX_REPORT_LEN], at: usize) -> [u8; N] {
    core::array::from_fn(|i| data[at + i])
}
