// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008-2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan), Zarithya

//! Up to six pads together with the Bluetooth stack.
//!
//! [`Wpad`] finds remotes, remembers those that belong to the console and
//! collects their reports. It does no input or output of its own: packets from
//! the controller go in with [`Wpad::handle_event`] and [`Wpad::handle_acl`],
//! packets to the controller go to the [`Transport`], and two timers drive
//! [`Wpad::tick`] and [`Wpad::tick_sound`]. On a Wii, `Pads` from the feature
//! `wii` does all of that in a thread.

#[cfg(feature = "wii")]
mod console;
mod data;

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::fmt;

use ogc_bt::hci::{Condition, EventFilter, LinkKey, MAX_INQUIRY_DEVICES, Status, StoredLinkKey};
use ogc_bt::{
    Address, Channel as HidChannel, ConnectionId, Event as LinkEvent, FirmwarePatch, Operation,
    PairMode, Stack, Transport,
};
use ogc_core::sysconf::{PadDevice, PadDevices, PadGuest, PadGuests, SensorBar};

use crate::speaker::CHUNK_LEN;
use crate::{Contents, Event, ExpansionKind, Leds, Options, Remote, SensorBarPosition, State};

#[cfg(feature = "wii")]
pub use console::Pads;
pub use data::{PadButtons, PadData, Thresholds};

const DEFAULT_QUEUE_LEN: usize = 16;
const DEFAULT_IDLE_TIMEOUT: u32 = 300;

/// Places for pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Channel {
    #[doc(alias = "WPAD_CHAN_0")]
    One = 0,
    #[doc(alias = "WPAD_CHAN_1")]
    Two = 1,
    #[doc(alias = "WPAD_CHAN_2")]
    Three = 2,
    #[doc(alias = "WPAD_CHAN_3")]
    Four = 3,
    #[doc(alias = "WPAD_BALANCE_BOARD")]
    BalanceBoard = 4,
    #[doc(alias = "WPAD_CHAN_UNKNOWN")]
    Unknown = 5,
}

impl Channel {
    #[doc(alias("WPAD_CHAN_ALL", "WPAD_MAX_DEVICES", "WPAD_MAX_WIIMOTES"))]
    pub const ALL: [Channel; 6] = [
        Channel::One,
        Channel::Two,
        Channel::Three,
        Channel::Four,
        Channel::BalanceBoard,
        Channel::Unknown,
    ];
    /// The places for remotes.
    pub const REMOTES: [Channel; 4] = [Channel::One, Channel::Two, Channel::Three, Channel::Four];
}

/// What the pads report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DataFormat {
    /// Buttons and extensions, and only when they change.
    #[doc(alias = "WPAD_FMT_BTNS")]
    #[default]
    Buttons = 0,
    #[doc(alias = "WPAD_FMT_BTNS_ACC")]
    ButtonsAccel = 1,
    #[doc(alias = "WPAD_FMT_BTNS_ACC_IR")]
    ButtonsAccelIr = 2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum WpadState {
    #[doc(alias = "WPAD_STATE_DISABLED")]
    #[default]
    Disabled = 0,
    /// The controller is being set up.
    #[doc(alias = "WPAD_STATE_ENABLING")]
    Enabling = 1,
    #[doc(alias = "WPAD_STATE_ENABLED")]
    Enabled = 2,
}

/// Reason for a failure, with the codes of the C library.
#[doc(alias("WPAD_ERR_NONE", "WPAD_ERR_BAD_CHANNEL"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Error {
    #[doc(alias = "WPAD_ERR_NO_CONTROLLER")]
    NoController = -1,
    /// The pad or the Bluetooth controller is still being set up.
    #[doc(alias = "WPAD_ERR_NOT_READY")]
    NotReady = -2,
    #[doc(alias = "WPAD_ERR_TRANSFER")]
    Transfer = -3,
    #[doc(alias = "WPAD_ERR_NONEREGISTERED")]
    NoneRegistered = -4,
    #[doc(alias = "WPAD_ERR_UNKNOWN")]
    Unknown = -5,
    #[doc(alias = "WPAD_ERR_QUEUE_EMPTY")]
    QueueEmpty = -7,
    #[doc(alias = "WPAD_ERR_BADVALUE")]
    BadValue = -8,
    /// The system settings make no sense.
    #[doc(alias = "WPAD_ERR_BADCONF")]
    BadConfiguration = -9,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::NoController => "no controller is connected",
            Error::NotReady => "controller is not ready",
            Error::Transfer => "transfer failed",
            Error::NoneRegistered => "no controller is registered",
            Error::Unknown => "unknown error",
            Error::QueueEmpty => "no more reports",
            Error::BadValue => "bad value",
            Error::BadConfiguration => "bad system settings",
        })
    }
}

impl core::error::Error for Error {}

impl From<ogc_bt::Error> for Error {
    fn from(_: ogc_bt::Error) -> Error {
        Error::Transfer
    }
}

/// Reasons in [`PadEvent::Disconnected`].
pub mod disconnect_reason {
    use ogc_bt::hci::Status;

    #[doc(alias = "WPAD_DISCON_AUTH_FAILURE")]
    pub const AUTHENTICATION_FAILURE: Status = Status(0x05);
    /// The remote went out of reach.
    #[doc(alias = "WPAD_DISCON_TIMEOUT")]
    pub const TIMEOUT: Status = Status(0x08);
    /// Somebody pressed the pairing button of the remote.
    #[doc(alias = "WPAD_DISCON_SYNC_PRESSED")]
    pub const SYNC_PRESSED: Status = Status(0x13);
    #[doc(alias = "WPAD_DISCON_BATTERY_DIED")]
    pub const BATTERY_DIED: Status = Status(0x14);
    /// Somebody turned the remote off. The console should turn off as well.
    #[doc(alias = "WPAD_DISCON_POWER_OFF")]
    pub const POWER_OFF: Status = Status(0x15);
    /// The console ended the connection, for example after the idle timeout.
    #[doc(alias = "WPAD_DISCON_IDLE_TIMEOUT")]
    pub const IDLE_TIMEOUT: Status = Status(0x16);
    #[doc(alias = "WPAD_DISCON_REPEATED_ATTEMPTS")]
    pub const REPEATED_ATTEMPTS: Status = Status(0x17);
}

/// What the system settings say about pads.
#[derive(Clone, Debug)]
pub struct Settings {
    pub devices: PadDevices,
    pub guests: PadGuests,
    pub sensor_bar: SensorBar,
    /// Sensitivity of the camera from 1 to 5.
    pub ir_sensitivity: u8,
    /// Update for the firmware of the Bluetooth controller: its body and its end.
    /// The C library contains one and always sends it. This crate does not
    /// contain it, so that a program without its own copy passes `None`. The
    /// controller then keeps the firmware that it has, and pads connect in the
    /// same way.
    pub patch: Option<(Vec<u8>, Vec<u8>)>,
}

/// Something that the program should know about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PadEvent {
    /// The controller is set up, or failed.
    Enabled(Result<(), ogc_bt::Error>),
    /// The controller is reset after [`Wpad::shut_down`].
    ShutDown,
    /// A pad is ready for use.
    Connected(Channel),
    /// The connection to a pad ended.
    Closed(Channel),
    /// The link to a pad ended.
    #[doc(alias(
        "WPAD_SetDisconnectCallback",
        "WPAD_SetPowerButtonCallback",
        "WPAD_SetBatteryDeadCallback",
        "WPADDisconnectCallback",
        "WPADShutdownCallback"
    ))]
    Disconnected { channel: Channel, reason: Status },
    /// Answer to [`Wpad::request_status`].
    #[doc(alias("WPAD_SetStatusCallback", "WPADStatusCallback"))]
    Status(Channel),
    /// Somebody pressed the pairing button of the console, or held it. Comes only
    /// without [`Wpad::handles_sync_button`].
    #[doc(alias("WPAD_SetHostSyncButtonCallback", "WPADHostSyncBtnCallback"))]
    SyncButton { held: bool },
}

struct Pad {
    remote: Remote,
    address: Address,
    name: [u8; 64],
    connection: Option<ConnectionId>,
    /// Whether the slot belongs to a device, even without a connection.
    used: bool,
    /// Whether the device started the connection.
    incoming: bool,
    /// Whether both channels are open.
    open: bool,

    format: DataFormat,
    speaker: bool,
    thresholds: Thresholds,
    idle_seconds: u32,
    /// State when somebody last used the pad.
    active: PadData,
    queue: VecDeque<PadData>,
    queue_len: usize,
    dropped: u32,
    /// State after the last report that was read.
    last: PadData,
    /// State after [`Wpad::read_pending`].
    current: PadData,
    sound: VecDeque<u8>,
}

impl Pad {
    fn new() -> Pad {
        Pad {
            remote: Remote::new(),
            address: Address::ANY,
            name: [0; 64],
            connection: None,
            used: false,
            incoming: false,
            open: false,
            format: DataFormat::Buttons,
            speaker: false,
            thresholds: Thresholds::default(),
            idle_seconds: 0,
            active: PadData::default(),
            queue: VecDeque::new(),
            queue_len: DEFAULT_QUEUE_LEN,
            dropped: 0,
            last: PadData::default(),
            current: PadData::default(),
            sound: VecDeque::new(),
        }
    }

    fn is_ready(&self) -> bool {
        self.remote
            .state()
            .contains(State::CONNECTED | State::READY)
    }

    fn forget_reports(&mut self) {
        self.queue.clear();
        self.idle_seconds = 0;
        self.active = PadData::default();
        self.last = PadData::default();
        self.current = PadData::default();
    }

    fn apply_format(&mut self, channel: Channel) {
        let (continuous, disabled) = match self.format {
            DataFormat::Buttons => (Options::empty(), Options::CONTINUOUS),
            _ => (Options::CONTINUOUS, Options::empty()),
        };
        self.remote.set_options(continuous, disabled);
        self.remote
            .set_motion_sensing(self.format != DataFormat::Buttons);
        if channel != Channel::BalanceBoard {
            self.remote
                .set_ir(self.format == DataFormat::ButtonsAccelIr);
        }
    }

    fn collect(&mut self, contents: Contents) {
        let data = PadData {
            contents,
            battery_level: self.remote.battery_level(),
            held: PadButtons::from_bits_retain(self.remote.buttons().pressed.bits().into()),
            ir: *self.remote.ir(),
            accel: self.remote.accel(),
            expansion: *self.remote.expansion(),
            ..PadData::default()
        };
        if self.queue.len() >= self.queue_len {
            self.queue.pop_front();
            self.dropped += 1;
        }
        self.queue.push_back(data);
        if self.thresholds.are_exceeded(&data, &self.active) {
            self.idle_seconds = 0;
            self.active = data;
        }
    }
}

/// All pads of the console.
pub struct Wpad<T> {
    stack: Stack<T>,
    state: WpadState,
    pads: Vec<Pad>,
    settings: Settings,
    settings_changed: bool,
    /// Keys of registered pads, which the controller stores.
    keys: Vec<StoredLinkKey>,
    guest_keys: Vec<StoredLinkKey>,
    idle_timeout: u32,
    events: VecDeque<PadEvent>,
    /// Whether the pairing button of the console starts a pairing, or wipes the
    /// saved pads if somebody holds it. Otherwise it only causes
    /// [`PadEvent::SyncButton`].
    pub handles_sync_button: bool,
    /// Whether turning a remote off counts as the power button of the console.
    /// Otherwise it only causes [`PadEvent::Disconnected`]. `Pads` takes care of
    /// both.
    pub handles_power_button: bool,
}

impl<T: Transport> Wpad<T> {
    /// Starts to set up the controller. Turn the sensor bar on as well.
    ///
    /// Save the settings from [`Wpad::changed_devices`] and empty guests at once.
    /// The guests go back into the settings after [`Wpad::shut_down`].
    #[doc(alias = "WPAD_Init")]
    pub fn new(transport: T, settings: Settings) -> Result<Wpad<T>, Error> {
        if usize::from(settings.devices.registered_count) > PadDevices::MAX_REGISTERED
            || usize::from(settings.guests.count) > PadDevices::MAX_ACTIVE
        {
            return Err(Error::BadConfiguration);
        }
        let mut stack = Stack::new(transport);
        stack.init_core()?;
        Ok(Wpad {
            stack,
            state: WpadState::Enabling,
            pads: Channel::ALL.iter().map(|_| Pad::new()).collect(),
            settings,
            settings_changed: true,
            keys: Vec::new(),
            guest_keys: Vec::new(),
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            events: VecDeque::new(),
            handles_sync_button: true,
            handles_power_button: true,
        })
    }

    pub fn transport(&mut self) -> &mut T {
        self.stack.transport()
    }

    pub fn into_transport(self) -> T {
        self.stack.into_transport()
    }

    #[doc(alias = "WPAD_GetStatus")]
    pub fn state(&self) -> WpadState {
        self.state
    }

    /// Next thing that happened.
    pub fn poll_event(&mut self) -> Option<PadEvent> {
        self.events.pop_front()
    }

    /// Known pads for the system settings, if they changed since the last call.
    pub fn changed_devices(&mut self) -> Option<&PadDevices> {
        core::mem::take(&mut self.settings_changed).then_some(&self.settings.devices)
    }

    /// Takes a packet from the event endpoint of the controller.
    pub fn handle_event(&mut self, packet: &[u8]) -> Result<(), ogc_bt::Error> {
        let result = self.stack.handle_event(packet);
        result.and(self.follow_stack())
    }

    /// Takes a packet from the data endpoint of the controller.
    pub fn handle_acl(&mut self, packet: &[u8]) -> Result<(), ogc_bt::Error> {
        let result = self.stack.handle_acl(packet);
        result.and(self.follow_stack())
    }

    /// Runs the timers. Call it once per second.
    pub fn tick(&mut self) -> Result<(), ogc_bt::Error> {
        let mut result = self.stack.tick();
        for channel in Channel::ALL {
            let pad = &mut self.pads[channel as usize];
            if !pad.open {
                continue;
            }
            pad.idle_seconds += 1;
            if pad.idle_seconds >= self.idle_timeout {
                pad.idle_seconds = 0;
                result = result.and(self.close(channel));
            }
        }
        result.and(self.follow_stack())
    }

    /// Sends the next part of the sounds. Call it every
    /// [`CHUNK_INTERVAL`](crate::speaker::CHUNK_INTERVAL) nanoseconds.
    pub fn tick_sound(&mut self) -> Result<(), ogc_bt::Error> {
        let mut result = Ok(());
        for channel in Channel::ALL {
            let pad = &mut self.pads[channel as usize];
            if pad.sound.is_empty() {
                continue;
            }
            let mut chunk = [0; CHUNK_LEN];
            for (out, byte) in chunk
                .iter_mut()
                .zip(core::iter::from_fn(|| pad.sound.pop_front()))
            {
                *out = byte;
            }
            // A remote that does not answer loses sound.
            if pad.remote.write_sound(&chunk).is_ok() {
                result = result.and(self.flush(channel));
            }
        }
        result
    }

    /// Whether a sound is still playing.
    pub fn is_playing(&self) -> bool {
        self.pads.iter().any(|pad| !pad.sound.is_empty())
    }

    /// Next report of a pad with everything that follows from it.
    #[doc(alias = "WPAD_ReadEvent")]
    pub fn read_event(&mut self, channel: Channel) -> Result<PadData, Error> {
        let pad = self.ready_pad(channel)?;
        let mut data = pad.queue.pop_front().ok_or(Error::QueueEmpty)?;
        let smooth = pad.remote.options().contains(Options::SMOOTHING);
        data.update(&pad.last, &mut pad.remote.calibration, smooth);
        pad.last = data;
        Ok(data)
    }

    /// Reads all waiting reports, calls `read` with each one and leaves the sum
    /// in [`Wpad::data`]. Returns how many there were.
    #[doc(alias("WPAD_ReadPending", "WPADDataCallback"))]
    pub fn read_pending(
        &mut self,
        channel: Channel,
        mut read: impl FnMut(&PadData),
    ) -> Result<usize, Error> {
        let before = self.pads[channel as usize].current.held;
        let mut previous = before;
        let mut held = before;
        let mut changed = PadButtons::empty();
        let mut count = 0;
        let result = loop {
            match self.read_event(channel) {
                Ok(data) => {
                    read(&data);
                    // The first change of each button counts, so that a short press
                    // is not lost.
                    let changes = (data.held ^ previous) - changed;
                    previous = data.held;
                    held = (held - changes) | (data.held & changes);
                    changed |= changes;
                    self.pads[channel as usize].current = data;
                    count += 1;
                }
                Err(Error::QueueEmpty) => break Ok(count),
                Err(error) => break Err(error),
            }
        };
        let current = &mut self.pads[channel as usize].current;
        current.held = held;
        current.compare_buttons(before);
        result
    }

    /// Reads all waiting reports of all pads and returns how many there were.
    #[doc(alias = "WPAD_ScanPads")]
    pub fn scan(&mut self) -> usize {
        let count = |channel| self.read_pending(channel, |_| {}).unwrap_or(0);
        Channel::ALL.into_iter().map(count).sum()
    }

    /// State of a pad after [`Wpad::scan`] or [`Wpad::read_pending`].
    #[doc(alias = "WPAD_Data")]
    pub fn data(&self, channel: Channel) -> &PadData {
        &self.pads[channel as usize].current
    }

    /// Drops all waiting reports and returns how many there were.
    #[doc(alias = "WPAD_Flush")]
    pub fn discard_reports(&mut self, channel: Channel) -> Result<usize, Error> {
        let pad = self.ready_pad(channel)?;
        let count = pad.queue.len();
        pad.queue.clear();
        Ok(count)
    }

    /// Reports that did not fit the queue since the last call.
    #[doc(alias = "WPAD_DroppedEvents")]
    pub fn take_dropped_reports(&mut self, channel: Channel) -> u32 {
        core::mem::take(&mut self.pads[channel as usize].dropped)
    }

    /// Sets how many reports can wait and drops the waiting ones. The default is
    /// 16, to which a pad returns when it disconnects.
    #[doc(alias = "WPAD_SetEventBufs")]
    pub fn set_queue_len(&mut self, channel: Channel, len: usize) {
        let pad = &mut self.pads[channel as usize];
        pad.queue.clear();
        pad.queue_len = len.max(1);
    }

    /// Kind of the extension of a pad.
    #[doc(alias = "WPAD_Probe")]
    pub fn probe(&self, channel: Channel) -> Result<ExpansionKind, Error> {
        self.check_ready(channel)?;
        Ok(self.pads[channel as usize].remote.expansion().kind())
    }

    /// The remote behind a channel.
    pub fn remote(&self, channel: Channel) -> &Remote {
        &self.pads[channel as usize].remote
    }

    #[doc(alias = "WPAD_SetDataFormat")]
    pub fn set_data_format(&mut self, channel: Channel, format: DataFormat) -> Result<(), Error> {
        self.change(channel, |pad| {
            pad.format = format;
            pad.apply_format(channel);
        })
    }

    #[doc(alias = "WPAD_SetMotionPlus")]
    pub fn set_motion_plus(&mut self, channel: Channel, on: bool) -> Result<(), Error> {
        self.change(channel, |pad| pad.remote.set_motion_plus(on))
    }

    /// Sets the size of the screen in pixels.
    #[doc(alias = "WPAD_SetVRes")]
    pub fn set_resolution(
        &mut self,
        channel: Channel,
        width: u32,
        height: u32,
    ) -> Result<(), Error> {
        self.change(channel, |pad| pad.remote.set_resolution(width, height))
    }

    #[doc(alias = "WPAD_Rumble")]
    pub fn set_rumble(&mut self, channel: Channel, on: bool) -> Result<(), Error> {
        self.change(channel, |pad| pad.remote.set_rumble(on))
    }

    #[doc(alias = "WPAD_ControlSpeaker")]
    pub fn set_speaker(&mut self, channel: Channel, on: bool) -> Result<(), Error> {
        self.change(channel, |pad| {
            pad.speaker = on;
            pad.remote.set_speaker(on);
        })
    }

    #[doc(alias = "WPAD_IsSpeakerEnabled")]
    pub fn is_speaker_enabled(&self, channel: Channel) -> bool {
        let pad = &self.pads[channel as usize];
        pad.is_ready() && pad.remote.state().contains(State::SPEAKER)
    }

    /// Plays a sound from an [`Encoder`](crate::speaker::Encoder) in place of the
    /// current one.
    #[doc(alias = "WPAD_SendStreamData")]
    pub fn play_sound(&mut self, channel: Channel, sound: &[u8]) -> Result<(), Error> {
        self.ready_pad(channel)?;
        if !self.is_speaker_enabled(channel) {
            return Err(Error::NotReady);
        }
        self.pads[channel as usize].sound = sound.iter().copied().collect();
        Ok(())
    }

    /// Asks for the battery level. [`PadEvent::Status`] tells when it is there.
    #[doc(alias = "WPAD_PadStatus")]
    pub fn request_status(&mut self, channel: Channel) -> Result<(), Error> {
        let remote = &mut self.pads[channel as usize].remote;
        remote.request_status().map_err(|error| match error {
            crate::Error::NotConnected => Error::NoController,
            _ => Error::Transfer,
        })?;
        Ok(self.flush(channel)?)
    }

    #[doc(alias = "WPAD_IsBatteryCritical")]
    pub fn is_battery_critical(&self, channel: Channel) -> bool {
        self.remote(channel)
            .state()
            .contains(State::BATTERY_CRITICAL)
    }

    /// Sets the seconds without use after which a pad turns off.
    #[doc(alias = "WPAD_SetIdleTimeout")]
    pub fn set_idle_timeout(&mut self, seconds: u32) {
        self.idle_timeout = seconds;
    }

    #[doc(alias = "WPAD_SetIdleThresholds")]
    pub fn set_idle_thresholds(&mut self, channel: Channel, thresholds: Thresholds) {
        self.pads[channel as usize].thresholds = thresholds;
    }

    /// Turns a pad off. [`PadEvent::Disconnected`] follows.
    #[doc(alias = "WPAD_Disconnect")]
    pub fn disconnect(&mut self, channel: Channel) -> Result<(), Error> {
        if self.state != WpadState::Enabled {
            return Err(Error::NotReady);
        }
        if self.pads[channel as usize].open {
            self.close(channel)?;
        }
        Ok(self.follow_stack()?)
    }

    /// Looks for a pad whose pairing button was pressed and registers it.
    #[doc(alias = "WPAD_StartPairing")]
    pub fn start_pairing(&mut self) -> Result<(), Error> {
        Ok(self.stack.start_inquiry(MAX_INQUIRY_DEVICES, true)?)
    }

    /// Disconnects all pads and looks for guests until [`Wpad::stop_search`].
    /// Guests connect when somebody presses 1 and 2.
    #[doc(alias = "WPAD_Search")]
    pub fn search(&mut self) -> Result<(), Error> {
        self.close_all()?;
        self.settings.devices.active = Default::default();
        self.settings.guests = PadGuests::default();
        self.guest_keys.clear();
        Ok(self
            .stack
            .start_periodic_inquiry(MAX_INQUIRY_DEVICES, true)?)
    }

    #[doc(alias = "WPAD_StopSearch")]
    pub fn stop_search(&mut self) -> Result<(), Error> {
        Ok(self.stack.stop_periodic_inquiry()?)
    }

    /// Disconnects and forgets all pads.
    #[doc(alias = "WPAD_WipeSavedControllers")]
    pub fn wipe_saved_controllers(&mut self) -> Result<(), Error> {
        self.close_all()?;
        self.settings.devices = PadDevices::default();
        self.settings.guests = PadGuests::default();
        self.settings_changed = true;
        self.keys.clear();
        self.guest_keys.clear();
        Ok(self.stack.clear_stored_link_keys()?)
    }

    /// Forgets which pads were connected and all guests. For the settings that
    /// are saved when the console turns off.
    #[doc(alias = "__WPADClearActiveList")]
    pub fn clear_active_list(&mut self) {
        self.settings.devices.active = Default::default();
        self.settings.guests = PadGuests::default();
        self.settings_changed = true;
        self.guest_keys.clear();
    }

    /// Resets the controller, which turns all pads off, and returns the guests
    /// for the system settings. Turn the sensor bar off as well. Close the
    /// transport after [`PadEvent::ShutDown`].
    #[doc(alias = "WPAD_Shutdown")]
    pub fn shut_down(&mut self) -> Result<PadGuests, Error> {
        self.state = WpadState::Disabled;
        for pad in &mut self.pads {
            *pad = Pad::new();
        }
        self.stack.cancel();
        self.stack.shutdown()?;
        Ok(self.settings.guests)
    }

    fn check_ready(&self, channel: Channel) -> Result<(), Error> {
        if self.state == WpadState::Disabled {
            return Err(Error::NotReady);
        }
        let state = self.pads[channel as usize].remote.state();
        if !state.contains(State::CONNECTED) {
            return Err(Error::NoController);
        }
        if !state.contains(State::READY) {
            return Err(Error::NotReady);
        }
        Ok(())
    }

    fn ready_pad(&mut self, channel: Channel) -> Result<&mut Pad, Error> {
        self.check_ready(channel)?;
        Ok(&mut self.pads[channel as usize])
    }

    fn change(&mut self, channel: Channel, change: impl FnOnce(&mut Pad)) -> Result<(), Error> {
        if self.state == WpadState::Disabled {
            return Err(Error::NotReady);
        }
        change(&mut self.pads[channel as usize]);
        Ok(self.flush(channel)?)
    }

    /// Hands the commands of a remote to the stack.
    fn flush(&mut self, channel: Channel) -> Result<(), ogc_bt::Error> {
        let pad = &mut self.pads[channel as usize];
        while let Some(report) = pad.remote.poll_output() {
            if let Some(connection) = pad.connection {
                self.stack.send_data(connection, report.as_bytes())?;
            }
        }
        Ok(())
    }

    fn close(&mut self, channel: Channel) -> Result<(), ogc_bt::Error> {
        let pad = &mut self.pads[channel as usize];
        pad.remote.disconnect();
        match pad.connection {
            Some(connection) => self.stack.disconnect(connection),
            None => Ok(()),
        }
    }

    fn close_all(&mut self) -> Result<(), ogc_bt::Error> {
        let mut result = Ok(());
        for channel in Channel::ALL {
            result = result.and(self.close(channel));
        }
        result.and(self.follow_stack())
    }

    fn follow_stack(&mut self) -> Result<(), ogc_bt::Error> {
        let mut result = Ok(());
        while let Some(event) = self.stack.poll_event() {
            result = result.and(self.follow(event));
        }
        result
    }

    fn follow(&mut self, event: LinkEvent) -> Result<(), ogc_bt::Error> {
        match event {
            LinkEvent::Completed { operation, result } => self.set_up(operation, result),
            LinkEvent::InquiryComplete => {
                let results = self.stack.inquiry_results().iter();
                let mut addresses = results.map(|result| result.address);
                match addresses.find(|&address| address != Address::ANY) {
                    Some(address) => self.stack.read_remote_name(address),
                    None => Ok(()),
                }
            }
            LinkEvent::RemoteName {
                address,
                name: Ok(name),
            } => self.connect(address, &name),
            LinkEvent::ConnectionRequest { address, .. } => self.answer(address),
            LinkEvent::LinkKeyRequest(address) => {
                let key = self
                    .keys
                    .iter()
                    .chain(&self.guest_keys)
                    .find(|key| key.address == address)
                    .map(|key| key.key);
                self.stack.reply_link_key(address, key)
            }
            LinkEvent::LinkKeyNotification(key) => match self.stack.pair_mode() {
                PairMode::Normal => {
                    store_key(&mut self.keys, key, PadDevices::MAX_REGISTERED);
                    self.stack.write_stored_link_key(key)
                }
                PairMode::Temporary => {
                    store_key(&mut self.guest_keys, key, PadDevices::ACTIVE_AND_OTHER);
                    Ok(())
                }
            },
            LinkEvent::SyncButton { held } if self.state == WpadState::Enabled => {
                let result = match held {
                    _ if !self.handles_sync_button => {
                        self.events.push_back(PadEvent::SyncButton { held });
                        Ok(())
                    }
                    true => self.wipe_saved_controllers(),
                    false => self.start_pairing(),
                };
                result.map_err(|_| ogc_bt::Error::Interface)
            }
            LinkEvent::ChannelOpen {
                connection,
                channel,
                result: Ok(()),
            } => {
                let Some(slot) = self.slot_of(connection) else {
                    return Ok(());
                };
                let incoming = self.pads[slot as usize].incoming;
                match channel {
                    HidChannel::Control if incoming => self.stack.listen_interrupt(connection),
                    HidChannel::Control => self.stack.connect_interrupt(connection),
                    HidChannel::Interrupt => self.opened(slot),
                }
            }
            LinkEvent::Report { connection, data } => {
                let Some(channel) = self.slot_of(connection) else {
                    return Ok(());
                };
                let pad = &mut self.pads[channel as usize];
                // Errors concern this report only.
                let _ = pad.remote.handle_report(&data);
                self.follow_remote(channel);
                self.flush(channel)
            }
            LinkEvent::Disconnected { connection } => {
                if let Some(channel) = self.slot_of(connection) {
                    self.closed(channel);
                }
                Ok(())
            }
            LinkEvent::LinkLost { address, reason } => {
                if let Some(channel) = Channel::ALL
                    .into_iter()
                    .find(|&channel| self.pads[channel as usize].address == address)
                {
                    let pad = &mut self.pads[channel as usize];
                    pad.address = Address::ANY;
                    pad.used = false;
                    self.events
                        .push_back(PadEvent::Disconnected { channel, reason });
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Starts the next step of the setup.
    fn set_up(
        &mut self,
        operation: Operation,
        result: Result<(), ogc_bt::Error>,
    ) -> Result<(), ogc_bt::Error> {
        if operation == Operation::Shutdown {
            self.events.push_back(PadEvent::ShutDown);
            return Ok(());
        }
        if self.state != WpadState::Enabling {
            return Ok(());
        }
        let patch = self.settings.patch.take();
        let started = match operation {
            Operation::InitCore => result.and_then(|()| self.stack.read_stored_link_keys()),
            Operation::ReadStoredLinkKeys => {
                self.load_keys();
                match &patch {
                    Some((body, end)) => self.stack.apply_patch(FirmwarePatch { body, end }),
                    None => self.stack.init_sub(),
                }
            }
            // The controller also works without the patch.
            Operation::ApplyPatch => self.stack.init_sub(),
            Operation::InitSub => self
                .stack
                .set_event_filter(EventFilter::InquiryResult(Condition::All)),
            Operation::SetEventFilter => {
                if result.is_ok() {
                    self.state = WpadState::Enabled;
                    self.events.push_back(PadEvent::Enabled(Ok(())));
                }
                result
            }
            _ => Ok(()),
        };
        if operation == Operation::InitCore {
            self.settings.patch = patch;
        }
        if let Err(error) = started {
            self.state = WpadState::Disabled;
            self.events.push_back(PadEvent::Enabled(Err(error)));
        }
        started
    }

    fn load_keys(&mut self) {
        let stored = self.stack.stored_link_keys().iter().copied();
        self.keys = stored.take(PadDevices::MAX_REGISTERED).collect();
        let guests = &self.settings.guests;
        self.guest_keys = guests.guests[..guests.count.into()]
            .iter()
            .map(|guest| StoredLinkKey {
                address: Address::from_bytes(guest.device.address),
                key: LinkKey(guest.link_key).reversed(),
            })
            .collect();
    }

    fn slot_of(&self, connection: ConnectionId) -> Option<Channel> {
        Channel::ALL
            .into_iter()
            .find(|&channel| self.pads[channel as usize].connection == Some(connection))
    }

    fn free_remote_slot(&self) -> Option<Channel> {
        Channel::REMOTES
            .into_iter()
            .find(|&channel| !self.pads[channel as usize].used)
    }

    fn free_board_slot(&self) -> Option<Channel> {
        (!self.pads[Channel::BalanceBoard as usize].used).then_some(Channel::BalanceBoard)
    }

    fn active_slot(&self, address: Address) -> Option<Channel> {
        let mut active = Channel::REMOTES
            .into_iter()
            .zip(&self.settings.devices.active);
        let is_same = |device: &PadDevice| Address::from_bytes(device.address) == address;
        active.find_map(|(channel, device)| is_same(device).then_some(channel))
    }

    /// Slot of a device that the user wants to pair.
    fn slot_for_pairing(&self, address: Address, name: &[u8]) -> Option<Channel> {
        if name.starts_with(b"Nintendo RVL-CNT-") {
            self.active_slot(address)
                .or_else(|| self.free_remote_slot())
        } else if name.starts_with(b"Nintendo RVL-") {
            let board = &self.settings.devices.balance_board;
            if Address::from_bytes(board.address) == address {
                return Some(Channel::BalanceBoard);
            }
            self.free_board_slot()
        } else {
            None
        }
    }

    /// Connects to a device that an inquiry found.
    #[doc(alias = "wiiuse_connect")]
    fn connect(&mut self, address: Address, name: &[u8]) -> Result<(), ogc_bt::Error> {
        let Some(channel) = self.slot_for_pairing(address, name) else {
            return Ok(());
        };
        if self.pads[channel as usize].connection.is_some() {
            return Ok(());
        }
        let connection = self.stack.connect(address)?;
        let mut stored = [0; 64];
        let len = name.len().min(stored.len() - 1);
        stored[..len].copy_from_slice(&name[..len]);
        self.assign(channel, address, stored, connection, false);
        Ok(())
    }

    /// Answers a device that wants to connect. Only known ones may.
    #[doc(alias = "wiiuse_accept")]
    fn answer(&mut self, address: Address) -> Result<(), ogc_bt::Error> {
        let slot = match self.stack.pair_mode() {
            PairMode::Normal if address != Address::ANY => self.slot_for_known(address),
            _ => None,
        };
        let Some((channel, name)) = slot else {
            return self.stack.reject(address);
        };
        if self.pads[channel as usize].connection.is_some() {
            return self.stack.reject(address);
        }
        let connection = self.stack.listen(address)?;
        self.assign(channel, address, name, connection, true);
        self.stack.accept(address)
    }

    fn slot_for_known(&self, address: Address) -> Option<(Channel, [u8; 64])> {
        let devices = &self.settings.devices;
        if let Some(channel) = self.active_slot(address) {
            return Some((channel, devices.active[channel as usize].name));
        }
        let device = devices.registered[..devices.registered_count.into()]
            .iter()
            .find(|device| Address::from_bytes(device.address) == address)?;
        let slot = match device.name.starts_with(b"Nintendo RVL-CNT-") {
            true => self.free_remote_slot(),
            false => self.free_board_slot(),
        };
        slot.map(|channel| (channel, device.name))
    }

    fn assign(
        &mut self,
        channel: Channel,
        address: Address,
        name: [u8; 64],
        connection: ConnectionId,
        incoming: bool,
    ) {
        // A failed attempt can leave the address behind in another slot.
        for pad in self.pads.iter_mut().filter(|pad| pad.address == address) {
            pad.address = Address::ANY;
        }
        let pad = &mut self.pads[channel as usize];
        pad.address = address;
        pad.name = name;
        pad.connection = Some(connection);
        pad.incoming = incoming;
        pad.used = true;
    }

    /// Remembers a device whose channels are open and sets it up.
    fn opened(&mut self, channel: Channel) -> Result<(), ogc_bt::Error> {
        let pad = &mut self.pads[channel as usize];
        pad.open = true;
        pad.idle_seconds = 0;
        let device = PadDevice {
            address: pad.address.to_bytes(),
            name: pad.name,
        };
        let (address, incoming) = (pad.address, pad.incoming);
        pad.remote.connect();
        let devices = &mut self.settings.devices;
        match channel {
            Channel::BalanceBoard | Channel::Unknown => devices.balance_board = device,
            _ => devices.active[channel as usize].address = device.address,
        }
        self.settings_changed = true;
        if !incoming {
            self.register(address, device);
        }
        self.flush(channel)
    }

    fn register(&mut self, address: Address, device: PadDevice) {
        let PadDevices {
            registered,
            registered_count,
            ..
        } = &mut self.settings.devices;
        let registered_len = usize::from(*registered_count);
        let is_same = |other: &PadDevice| other.address == device.address;
        if registered[..registered_len].iter().any(is_same) {
            return;
        }
        let PadGuests { count, guests, .. } = &mut self.settings.guests;
        let guest = guests[..usize::from(*count)]
            .iter()
            .position(|guest| is_same(&guest.device));
        match (self.stack.pair_mode(), guest) {
            (PairMode::Normal, guest) => {
                if let Some(guest) = guest {
                    guests[guest..].rotate_left(1);
                    guests[guests.len() - 1] = PadGuest::default();
                    *count -= 1;
                }
                registered.rotate_right(1);
                registered[0] = device;
                *registered_count = (registered_len + 1).min(registered.len()) as u8;
            }
            (PairMode::Temporary, None) => {
                let key = self.guest_keys.iter().find(|key| key.address == address);
                guests.rotate_right(1);
                guests[0] = PadGuest {
                    device,
                    link_key: key.map_or([0; 16], |key| key.key.reversed().0),
                };
                *count = (*count + 1).min(guests.len() as u8);
            }
            (PairMode::Temporary, Some(_)) => {}
        }
    }

    fn closed(&mut self, channel: Channel) {
        let pad = &mut self.pads[channel as usize];
        pad.connection = None;
        // Otherwise the slot stays used until the link ends.
        if !self.stack.is_connected(pad.address) {
            pad.used = false;
        }
        pad.remote.disconnect();
        pad.forget_reports();
        pad.queue_len = DEFAULT_QUEUE_LEN;
        pad.sound.clear();
        if core::mem::take(&mut pad.open) {
            self.events.push_back(PadEvent::Closed(channel));
        }
    }

    fn follow_remote(&mut self, channel: Channel) {
        let pad = &mut self.pads[channel as usize];
        while let Some(event) = pad.remote.poll_event() {
            match event {
                Event::Input(contents) if pad.is_ready() => pad.collect(contents),
                Event::Status { requested: true } => {
                    self.events.push_back(PadEvent::Status(channel));
                }
                Event::Ready => {
                    pad.forget_reports();
                    let remote = &mut pad.remote;
                    remote.set_sensor_bar_position(match self.settings.sensor_bar {
                        SensorBar::Top => SensorBarPosition::AboveScreen,
                        SensorBar::Bottom => SensorBarPosition::BelowScreen,
                    });
                    remote.set_ir_sensitivity(self.settings.ir_sensitivity);
                    remote.set_leds(Leds::from_bits_retain(0x10 << (channel as u8 % 4)));
                    remote.set_speaker(pad.speaker);
                    pad.apply_format(channel);
                    self.events.push_back(PadEvent::Connected(channel));
                }
                _ => {}
            }
        }
    }
}

/// Replaces the key of a device or adds one while there is room.
fn store_key(keys: &mut Vec<StoredLinkKey>, key: StoredLinkKey, max: usize) {
    if let Some(old) = keys.iter_mut().find(|old| old.address == key.address) {
        *old = key;
    } else if keys.len() < max {
        keys.push(key);
    }
}
