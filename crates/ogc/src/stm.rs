// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! State of the console: power, the buttons on the case and the light.

use ogc_hw::interrupt::IrqCell;
use ogc_hw::lowmem::RVL_LOW_MEM;
use ogc_hw::mmio::{Block, Reg};

pub use ogc_core::sysconf::LedMode;

use crate::ipc::{self, Device, Error, Fd, Mode, Result};

/// Error codes of this module.
pub mod error {
    use super::Error;

    #[doc(alias = "STM_EINVAL")]
    pub const INVALID: Error = Error(-0x2004);
    /// The system is not running, or shuts down.
    #[doc(alias = "STM_ENOTINIT")]
    pub const NOT_INITIALIZED: Error = Error(-0x2100);
    #[doc(alias = "STM_ENOHANDLER")]
    pub const NO_HANDLER: Error = Error(-0x2101);
}

/// Button on the case. The remote control has a power button as well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Event {
    #[doc(alias = "STM_EVENT_RESET")]
    Reset = 0x0002_0000,
    #[doc(alias = "STM_EVENT_POWER")]
    Power = 0x0000_0800,
}

/// Commands of the service.
#[allow(dead_code)]
mod command {
    pub const EVENT_HOOK: u32 = 0x1000;
    pub const HOT_RESET: u32 = 0x2001;
    pub const HOT_RESET_FOR_POWER_DOWN: u32 = 0x2002;
    pub const SHUT_DOWN: u32 = 0x2003;
    pub const IDLE: u32 = 0x2004;
    pub const WAKE_UP: u32 = 0x2005;
    pub const GET_IDLE_MODE: u32 = 0x3001;
    pub const RELEASE_HOOK: u32 = 0x3002;
    pub const READ_DDR_REGISTER: u32 = 0x4001;
    pub const READ_DDR_REGISTER_2: u32 = 0x4002;
    pub const VIDEO_DIMMING: u32 = 0x5001;
    pub const LED_FLASH: u32 = 0x6001;
    pub const LED_MODE: u32 = 0x6002;
    pub const READ_VERSION: u32 = 0x7001;
}

struct State {
    immediate: Option<Device>,
    hook: Option<Device>,
    /// The service answers when a button is pressed.
    is_armed: bool,
    is_released: bool,
    handler: Option<fn(Event)>,
}

static STATE: IrqCell<State> = IrqCell::new(State {
    immediate: None,
    hook: None,
    is_armed: false,
    is_released: false,
    handler: None,
});

/// Sends a command with one argument.
fn send(command: u32, argument: u32) -> Result<u32> {
    let fd = STATE.with(|s| s.immediate.as_ref().map(Device::fd));
    let fd = fd.ok_or(error::NOT_INITIALIZED)?;
    let mut input = ipc::buffer(32);
    input[..4].copy_from_slice(&argument.to_be_bytes());
    // SAFETY: the commands that this module uses take no address.
    #[allow(unsafe_code)]
    let reply = unsafe { fd.ioctl_request(command, input, ipc::buffer(32)) };
    reply.wait()?.result
}

/// Connects to the service and waits for button events.
#[doc(alias = "__STM_Init")]
pub(crate) fn init() -> Result<()> {
    if STATE.with(|s| s.immediate.is_some()) {
        return Ok(());
    }
    let immediate = ipc::open("/dev/stm/immediate", Mode::None)?;
    let hook = ipc::open("/dev/stm/eventhook", Mode::None)?;
    let fd = hook.fd();
    STATE.with(|s| {
        s.immediate = Some(immediate);
        s.hook = Some(hook);
        s.is_released = false;
    });
    arm(fd);
    Ok(())
}

/// Ends the connection.
#[doc(alias = "__STM_Close")]
pub(crate) fn close() {
    let _ = release();
    // Closing sleeps, so it must happen outside of the cell.
    let devices = STATE.with(|s| (s.immediate.take(), s.hook.take()));
    drop(devices);
}

#[doc(alias = "__STM_SetEventHook")]
fn arm(fd: Fd) {
    STATE.with(|s| s.is_armed = true);
    // SAFETY: the command only fills its output.
    #[allow(unsafe_code)]
    let request =
        unsafe { fd.ioctl_request(command::EVENT_HOOK, ipc::buffer(32), ipc::buffer(32)) };
    request.send(move |reply| {
        let is_released = STATE.with(|s| {
            s.is_armed = false;
            s.is_released
        });
        if reply.result.is_err() || is_released {
            return;
        }
        let mut code = [0; 4];
        code.copy_from_slice(&reply.outputs[0][..4]);
        let event = match u32::from_be_bytes(code) {
            0x0002_0000 => Some(Event::Reset),
            0x0000_0800 => Some(Event::Power),
            _ => None,
        };
        if let (Some(event), Some(handler)) = (event, STATE.with(|s| s.handler)) {
            handler(event);
        }
        arm(fd);
    });
}

#[doc(alias = "__STM_ReleaseEventHook")]
fn release() -> Result<()> {
    if STATE.with(|s| s.immediate.is_none()) {
        return Err(error::NOT_INITIALIZED);
    }
    if !STATE.with(|s| s.is_armed) {
        return Err(error::NO_HANDLER);
    }
    STATE.with(|s| s.is_released = true);
    send(command::RELEASE_HOOK, 0).map(drop)
}

/// Sets the function that interrupt handlers call for button events, and returns
/// the last one. [`system`](crate::system) uses this for its own callbacks.
#[doc(alias = "STM_RegisterEventHandler")]
#[doc(alias = "stmcallback")]
pub fn set_event_handler(handler: Option<fn(Event)>) -> Option<fn(Event)> {
    STATE.with(|s| core::mem::replace(&mut s.handler, handler))
}

fn blank_screen() {
    // SAFETY: this is the control register of the video interface. Zero stops it.
    #[allow(unsafe_code)]
    const CONTROL: Reg<u16> = unsafe { Block::new(0x0c00_2000) }.half(2);
    CONTROL.write(0);
}

/// Turns the console off. It only returns when that fails.
#[doc(alias = "STM_ShutdownToStandby")]
pub fn shut_down_to_standby() -> Result<()> {
    blank_screen();
    send(command::SHUT_DOWN, 0).map(drop)
}

/// Turns the console off, except for its network connection. It only returns when
/// that fails.
#[doc(alias = "STM_ShutdownToIdle")]
pub fn shut_down_to_idle() -> Result<()> {
    blank_screen();
    let argument = match RVL_LOW_MEM.read().hollywood_version {
        0..=2 => 0xfca0_8280,
        _ => 0xfce0_82c0,
    };
    send(command::IDLE, argument).map(drop)
}

/// Sets the light around the disc slot.
#[doc(alias = "STM_SetLedMode")]
pub fn set_led_mode(mode: LedMode) -> Result<()> {
    send(command::LED_MODE, mode as u32).map(drop)
}

/// Restarts the console. It only returns when that fails.
#[doc(alias = "STM_RebootSystem")]
pub fn reboot() -> Result<()> {
    blank_screen();
    send(command::HOT_RESET, 0).map(drop)
}

/// Same as [`reboot`] after a crash, without an answer.
#[cfg(target_arch = "powerpc")]
pub(crate) fn reboot_after_crash() {
    if let Some(fd) = STATE.with(|s| s.immediate.as_ref().map(Device::fd)) {
        blank_screen();
        ipc::send_after_crash(fd, command::HOT_RESET);
    }
}
