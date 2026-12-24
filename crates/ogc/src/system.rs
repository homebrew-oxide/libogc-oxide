// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Settings, buttons and reset of the console.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use ogc_hw::cache;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};
use ogc_hw::spr::{self, num};

pub use ogc_core::rom_font::{Encoding, Glyph, RomFont};
pub use ogc_core::sram::{Language, SoundMode, Sram, VideoMode};

pub use crate::rom::{
    clock_counter, font_encoding, load_font, read_rom, settings, settings_saved, update_settings,
};

// SAFETY: these registers only report and acknowledge interrupts.
#[allow(unsafe_code)]
pub(crate) const PI: Block = unsafe { Block::new(mem::IO_PI) };
const CAUSE: Reg<u32> = PI.word(0);
const RESET_BUTTON: u32 = 0x0001_0000;
#[cfg(not(feature = "wii"))]
const RESET_BUTTON_CAUSE: u32 = 0x2;

// SAFETY: the protection of memory is only changed by an unsafe function.
#[allow(unsafe_code)]
const MI: Block = unsafe { Block::new(mem::IO_MI) };
const PROTECTION: Reg<u16> = MI.half(0x10);
const PROTECTION_CAUSE: Reg<u16> = MI.half(0x20);

/// Function that prepares a device for the end of the program. It is called with
/// `false` until it returns `true`, and then once with `true`.
#[doc(alias = "resetfunction")]
pub type ResetFunction = fn(last: bool) -> bool;

static RESET_FUNCTIONS: IrqCell<Vec<(u32, ResetFunction)>> = IrqCell::new(Vec::new());

/// Adds a function that is called before a reset or the end of the program.
/// Functions with a low `order` are called first.
#[doc(alias = "SYS_RegisterResetFunc")]
#[doc(alias = "sys_resetinfo")]
#[doc(alias = "_sys_resetinfo")]
pub fn on_reset(order: u32, function: ResetFunction) {
    RESET_FUNCTIONS.with(|f| {
        let at = f.partition_point(|(other, _)| *other <= order);
        f.insert(at, (order, function));
    });
}

/// Undoes [`on_reset`].
#[doc(alias = "SYS_UnregisterResetFunc")]
pub fn remove_reset_function(function: ResetFunction) {
    RESET_FUNCTIONS.with(|f| {
        if let Some(at) = f
            .iter()
            .position(|(_, other)| core::ptr::fn_addr_eq(*other, function))
        {
            f.remove(at);
        }
    });
}

#[cfg(feature = "wii")]
static IS_POWERING_OFF: AtomicBool = AtomicBool::new(false);

/// Tells a [`ResetFunction`] whether the Wii turns off. Otherwise another program
/// follows.
#[cfg(feature = "wii")]
pub fn is_powering_off() -> bool {
    IS_POWERING_OFF.load(Relaxed)
}

#[doc(alias = "__call_resetfuncs")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
fn call_reset_functions(last: bool) -> bool {
    let functions = RESET_FUNCTIONS.with(|f| f.clone());
    // Every function has to run, so this must not stop at the first one that is
    // not ready.
    let ready = functions
        .iter()
        .fold(true, |ready, (_, function)| function(last) & ready);
    ready & settings_saved()
}

/// Function that is called about a button. It runs as an interrupt handler.
#[doc(alias = "resetcallback")]
#[doc(alias = "powercallback")]
pub type ButtonCallback = fn();

static ON_RESET_BUTTON: IrqCell<Option<ButtonCallback>> = IrqCell::new(None);
static LOOP_ENDED: AtomicBool = AtomicBool::new(false);

/// Whether the reset button is held down.
#[doc(alias = "SYS_ResetButtonDown")]
pub fn is_reset_button_down() -> bool {
    CAUSE.read() & RESET_BUTTON == 0
}

/// Sets the function that is called when the reset button is pressed, and returns
/// the one before.
#[doc(alias = "SYS_SetResetCallback")]
pub fn set_reset_callback(callback: Option<ButtonCallback>) -> Option<ButtonCallback> {
    let old = ON_RESET_BUTTON.with(|c| core::mem::replace(c, callback));
    #[cfg(not(feature = "wii"))]
    if callback.is_some() {
        CAUSE.write(RESET_BUTTON_CAUSE);
        irq::enable(IrqMask::PI_RESET_SWITCH);
    } else {
        irq::mask(IrqMask::PI_RESET_SWITCH);
    }
    old
}

#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
fn call_reset_callback() {
    if let Some(callback) = ON_RESET_BUTTON.with(|c| *c) {
        callback();
    }
}

#[doc(alias = "__RSWHandler")]
#[cfg(not(feature = "wii"))]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
fn on_reset_button(_: Irq) {
    use crate::time::{CLOCK, ticks};
    // The contact bounces, and the button counts when it is down after that.
    let start = ticks();
    let settled = CLOCK.duration_to_ticks(core::time::Duration::from_micros(100));
    while !is_reset_button_down() && ticks().wrapping_sub(start) < settled {}
    if is_reset_button_down() {
        call_reset_callback();
    }
    CAUSE.write(RESET_BUTTON_CAUSE);
}

/// Whether the program should go on. Turns `false` for good after the reset
/// button was pressed, or the power button on a Wii.
#[doc(alias = "SYS_MainLoop")]
pub fn main_loop() -> bool {
    #[cfg(feature = "wii")]
    let ended = buttons::pressed().is_some();
    #[cfg(not(feature = "wii"))]
    let ended = is_reset_button_down();
    if ended {
        LOOP_ENDED.store(true, Relaxed);
    }
    !LOOP_ENDED.load(Relaxed)
}

/// The buttons of the Wii, which the I/O processor reports.
#[cfg(feature = "wii")]
pub(crate) mod buttons {
    use core::time::Duration;

    use ogc_hw::interrupt::IrqCell;

    use super::ButtonCallback;
    use crate::stm::Event;
    use crate::time::{CLOCK, ticks};

    struct State {
        first: Option<Event>,
        on_power: Option<ButtonCallback>,
        /// Events before this time belong to the last press.
        quiet_until: u64,
    }

    static STATE: IrqCell<State> = IrqCell::new(State {
        first: None,
        on_power: None,
        quiet_until: 0,
    });

    /// The button that was pressed first.
    pub fn pressed() -> Option<Event> {
        STATE.with(|s| s.first)
    }

    pub fn set_power_callback(callback: Option<ButtonCallback>) -> Option<ButtonCallback> {
        STATE.with(|s| core::mem::replace(&mut s.on_power, callback))
    }

    pub fn ignore_power(time: Duration) {
        STATE.with(|s| s.quiet_until = ticks() + CLOCK.duration_to_ticks(time));
    }

    #[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
    fn note(event: Event) {
        STATE.with(|s| {
            s.first.get_or_insert(event);
        });
    }

    #[doc(alias = "__STMEventHandler")]
    #[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
    pub fn on_event(event: Event) {
        match event {
            Event::Reset if super::is_reset_button_down() => {
                note(event);
                super::call_reset_callback();
            }
            Event::Reset => {}
            Event::Power => {
                note(event);
                power_pressed();
            }
        }
    }

    pub fn power_pressed() {
        let callback = STATE.with(|s| s.on_power.filter(|_| ticks() >= s.quiet_until));
        if let Some(callback) = callback {
            callback();
        }
        // The event repeats for a second after the button was pressed.
        ignore_power(Duration::from_millis(50));
    }
}

/// Sets the function that is called when the power button is pressed, and returns
/// the one before.
#[doc(alias = "SYS_SetPowerCallback")]
#[cfg(feature = "wii")]
pub fn set_power_callback(callback: Option<ButtonCallback>) -> Option<ButtonCallback> {
    buttons::set_power_callback(callback)
}

/// Acts as if the power button was pressed, for buttons on other devices.
#[doc(alias = "SYS_DoPowerCB")]
#[cfg(feature = "wii")]
pub fn press_power_button() {
    buttons::power_pressed();
}

/// Ignores the power button for some time.
#[doc(alias = "__SYS_DisablePowerButton")]
#[cfg(feature = "wii")]
pub fn ignore_power_button(time: core::time::Duration) {
    buttons::ignore_power(time);
}

/// Revision of the chipset, which the operating system stored during the start.
#[doc(alias = "SYS_GetHollywoodRevision")]
#[cfg(feature = "wii")]
pub fn hollywood_revision() -> u32 {
    ogc_hw::lowmem::RVL_LOW_MEM.read().hollywood_version
}

/// Turns the lights of the sensor bar on or off.
#[doc(alias = "wiiuse_sensorbar_enable")]
#[doc(alias = "__wiiuse_sensorbar_enable")]
#[cfg(feature = "wii")]
pub fn set_sensor_bar(on: bool) {
    // SAFETY: these registers only drive the pins of the console.
    #[allow(unsafe_code)]
    const PINS: Block = unsafe { Block::new(0x0d00_00c0) };
    const SENSOR_BAR: u32 = 0x100;
    let _guard = interrupt::disable();
    PINS.word(0)
        .modify(|v| v & !SENSOR_BAR | if on { SENSOR_BAR } else { 0 });
}

/// How to leave the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// Turns the console off and on again.
    #[doc(alias = "SYS_RESTART")]
    Restart = 0,
    /// Resets a GameCube without turning it off. A Wii shows its menu.
    #[doc(alias = "SYS_HOTRESET")]
    HotReset = 1,
    /// Shows the menu of the console.
    #[doc(alias = "SYS_RETURNTOMENU")]
    ReturnToMenu = 3,
    /// Turns the Wii off, or lets it idle if its owner chose that.
    #[doc(alias = "SYS_POWEROFF")]
    #[cfg(feature = "wii")]
    PowerOff = 4,
    /// Turns the Wii off.
    #[doc(alias = "SYS_POWEROFF_STANDBY")]
    #[cfg(feature = "wii")]
    Standby = 5,
    /// Turns the Wii off, except for its I/O processor.
    #[doc(alias = "SYS_POWEROFF_IDLE")]
    #[cfg(feature = "wii")]
    Idle = 6,
}

#[cfg(target_arch = "powerpc")]
mod reset {
    use ogc_hw::boot;
    use ogc_hw::lowmem::{self, BOOTSTUB};

    use super::*;

    fn finish_devices() {
        while !call_reset_functions(false) {}
    }

    /// Stops interrupts for good and calls the reset functions a last time.
    fn finish_program() {
        core::mem::forget(interrupt::disable());
        call_reset_functions(true);
        // SAFETY: the program ends, so nothing uses the locked cache any more.
        #[allow(unsafe_code)]
        unsafe {
            cache::disable_locked()
        };
    }

    /// Stops all devices and leaves the console to the caller, with interrupts
    /// off. This is for programs that start another one.
    #[doc(alias = "SYS_SHUTDOWN")]
    pub fn shut_down() {
        crate::dsp::shut_down();
        let before = crate::pad::disable_recalibration(true);
        finish_devices();
        #[cfg(feature = "wii")]
        crate::ios::shut_down_subsystems();
        finish_program();
        lowmem::clear_for_reset();
        crate::pad::disable_recalibration(before);
    }

    /// Leaves the program. A GameCube passes `code` to the next program.
    #[doc(alias = "SYS_ResetSystem")]
    #[cfg(not(feature = "wii"))]
    pub fn reset(reset: Reset, code: u32) -> ! {
        crate::dsp::shut_down();
        finish_devices();
        if reset == Reset::ReturnToMenu {
            update_settings(|s| s.set_boot_to_menu());
            while !settings_saved() {}
        }
        finish_program();
        if reset == Reset::Restart {
            lowmem::prepare_restart();
        }
        hot_reset(code)
    }

    #[doc(alias = "__dohotreset")]
    #[cfg(not(feature = "wii"))]
    fn hot_reset(code: u32) -> ! {
        crate::video::shut_down();
        cache::flash_invalidate_instructions();
        boot::hot_reset(code << 3)
    }

    /// Leaves the program.
    #[doc(alias = "SYS_ResetSystem")]
    #[cfg(feature = "wii")]
    pub fn reset(reset: Reset, _code: u32) -> ! {
        use crate::conf::{self, ShutdownMode};
        use crate::{stm, wiilaunch};

        crate::dsp::shut_down();
        let turns_off = matches!(reset, Reset::PowerOff | Reset::Standby | Reset::Idle);
        IS_POWERING_OFF.store(turns_off, Relaxed);
        finish_devices();
        let idle = || {
            if let Ok(mode) = conf::idle_led_mode() {
                let _ = stm::set_led_mode(mode);
            }
            stm::shut_down_to_idle()
        };
        // These only return when they fail.
        let _ = match reset {
            Reset::Restart => stm::reboot(),
            Reset::PowerOff if conf::shutdown_mode() == Ok(ShutdownMode::Idle) => idle(),
            Reset::PowerOff | Reset::Standby => stm::shut_down_to_standby(),
            Reset::Idle => idle(),
            Reset::HotReset | Reset::ReturnToMenu => wiilaunch::return_to_menu(),
        };
        crate::ios::shut_down_subsystems();
        finish_program();
        hang()
    }

    /// Ends the program and goes back to the loader that started it, or to the
    /// menu when there is none or a button asked for it.
    #[doc(alias = "__syscall_exit")]
    pub fn exit() -> ! {
        if !LOOP_ENDED.load(Relaxed) && BOOTSTUB.read().is_present() {
            shut_down();
            // SAFETY: the stub is present and all devices have stopped.
            #[allow(unsafe_code)]
            unsafe {
                boot::jump_to_stub()
            }
        }
        #[cfg(feature = "wii")]
        if buttons::pressed() == Some(crate::stm::Event::Power) {
            reset(Reset::PowerOff, 0);
        }
        reset(Reset::HotReset, 0)
    }

    /// Goes back to the loader after a crash, without a proper end.
    #[doc(alias = "__reload")]
    pub(crate) fn reload() -> ! {
        static STARTED: AtomicBool = AtomicBool::new(false);

        core::mem::forget(interrupt::disable());
        // Another crash on the way out would come back here.
        if STARTED.swap(true, Relaxed) {
            hang();
        }
        if BOOTSTUB.read().is_present() {
            // SAFETY: the stub is present. Devices may still run, but the
            // alternative is a console that hangs.
            #[allow(unsafe_code)]
            unsafe {
                boot::jump_to_stub()
            }
        }
        #[cfg(feature = "wii")]
        {
            crate::stm::reboot_after_crash();
            loop {
                crate::ipc::skip_events();
            }
        }
        #[cfg(not(feature = "wii"))]
        hot_reset(0)
    }

    fn hang() -> ! {
        loop {
            core::hint::spin_loop();
        }
    }
}

#[cfg(target_arch = "powerpc")]
pub(crate) use reset::reload;
#[cfg(target_arch = "powerpc")]
pub use reset::{exit, reset, shut_down};

bitflags::bitflags! {
    /// Accesses to protected memory that are allowed.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[doc(alias = "SYS_PROTECTNONE")]
    pub struct Access: u16 {
        #[doc(alias = "SYS_PROTECTREAD")]
        const READ = 1;
        #[doc(alias = "SYS_PROTECTWRITE")]
        const WRITE = 2;
        #[doc(alias = "SYS_PROTECTRDWR")]
        const READ_WRITE = 3;
    }
}

/// One of the four ranges that the memory interface can protect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(alias = "SYS_PROTECTCHANMAX")]
pub enum ProtectionChannel {
    #[doc(alias = "SYS_PROTECTCHAN0")]
    Zero,
    #[doc(alias = "SYS_PROTECTCHAN1")]
    One,
    #[doc(alias = "SYS_PROTECTCHAN2")]
    Two,
    #[doc(alias = "SYS_PROTECTCHAN3")]
    Three,
}

/// Limits the access to a range of memory. The range is widened to pages of 1 KB.
/// Other accesses have no effect and cause an interrupt.
///
/// # Safety
///
/// Nothing may access the range in a way that is not allowed.
#[doc(alias = "SYS_ProtectRange")]
#[allow(unsafe_code)]
pub unsafe fn protect_range(channel: ProtectionChannel, start: usize, len: usize, allow: Access) {
    let first = start & !0x3ff;
    let end = (start + len).next_multiple_of(0x400);
    cache::flush(first, end - first);
    let index = channel as u32;
    let interrupt = [IrqMask::MEM0, IrqMask::MEM1, IrqMask::MEM2, IrqMask::MEM3][channel as usize];
    interrupt::free(|| {
        irq::enable(interrupt);
        MI.half(4 * index).write((first >> 10) as u16);
        MI.half(4 * index + 2).write((end >> 10) as u16);
        PROTECTION.modify(|v| v & !(3 << (2 * index)) | allow.bits() << (2 * index));
        if allow == Access::READ_WRITE {
            irq::mask(interrupt);
        }
    });
}

#[doc(alias = "__memprotect_init")]
#[cfg_attr(not(target_arch = "powerpc"), allow(dead_code))]
fn init_protection() {
    let ranges = IrqMask::MEM0 | IrqMask::MEM1 | IrqMask::MEM2 | IrqMask::MEM3;
    irq::mask(ranges);
    PROTECTION_CAUSE.write(0);
    PROTECTION.write(0xff);
    for irq in [Irq::Mem0, Irq::Mem1, Irq::Mem2, Irq::Mem3, Irq::MemAddress] {
        irq::set_handler(irq, Some(|_| PROTECTION_CAUSE.write(0)));
    }
    on_reset(127, |last| {
        if last {
            PROTECTION.write(0xff);
        }
        true
    });
    irq::enable(IrqMask::MEM_ADDRESS);
}

/// Values of the performance counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counters(pub [u32; 4]);

/// Selects what the performance counters count, and starts them.
#[doc(alias = "SYS_StartPMC")]
pub fn start_counters(mmcr0: u32, mmcr1: u32) {
    // SAFETY: the counters do not affect the program. Their interrupt has a
    // handler.
    #[allow(unsafe_code)]
    unsafe {
        spr::write::<{ num::MMCR0 }>(mmcr0);
        spr::write::<{ num::MMCR1 }>(mmcr1);
    }
}

/// Stops the performance counters.
#[doc(alias = "SYS_StopPMC")]
pub fn stop_counters() {
    start_counters(0, 0);
}

/// Sets the performance counters to zero.
#[doc(alias = "SYS_ResetPMC")]
pub fn reset_counters() {
    // SAFETY: see `start_counters`.
    #[allow(unsafe_code)]
    unsafe {
        spr::write::<{ num::PMC1 }>(0);
        spr::write::<{ num::PMC2 }>(0);
        spr::write::<{ num::PMC3 }>(0);
        spr::write::<{ num::PMC4 }>(0);
    }
}

/// Reads the performance counters.
#[doc(alias = "SYS_DumpPMC")]
pub fn counters() -> Counters {
    Counters([
        spr::read::<{ num::PMC1 }>(),
        spr::read::<{ num::PMC2 }>(),
        spr::read::<{ num::PMC3 }>(),
        spr::read::<{ num::PMC4 }>(),
    ])
}

/// Sets up everything before the main function of the program.
#[doc(alias = "SYS_Init")]
#[cfg(target_arch = "powerpc")]
pub(crate) fn init(arena_lo: usize) {
    let in_ipl = ogc_hw::boot::replaces_ipl();
    if in_ipl {
        ogc_hw::lowmem::init_for_ipl(1 + (PI.word(0x2c).read() >> 28));
    }
    crate::heap::init(arena_lo);
    crate::panic::install();
    // SAFETY: this runs once, before anything could use exceptions or interrupts.
    #[allow(unsafe_code)]
    unsafe {
        ogc_hw::exception::init();
        crate::kernel::init();
        irq::init();
    }
    crate::exi::init();
    crate::rom::init();
    crate::si::init();
    crate::dsp::shut_down();
    if !in_ipl {
        init_protection();
    }
    #[cfg(not(feature = "wii"))]
    {
        irq::set_handler(Irq::PiResetSwitch, Some(on_reset_button));
        irq::mask(IrqMask::PI_RESET_SWITCH);
    }
    #[cfg(feature = "wii")]
    crate::ios::init();
    crate::rom::set_boot_time();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_functions_run_in_order_until_all_are_ready() {
        static CALLS: IrqCell<Vec<(u32, bool)>> = IrqCell::new(Vec::new());
        fn call(id: u32, last: bool) {
            CALLS.with(|c| c.push((id, last)));
        }
        let late: ResetFunction = |last| {
            call(2, last);
            true
        };
        let slow: ResetFunction = |last| {
            call(1, last);
            CALLS.with(|c| c.len()) > 2
        };
        on_reset(50, late);
        on_reset(10, slow);
        assert!(!call_reset_functions(false));
        assert!(call_reset_functions(false));
        remove_reset_function(slow);
        assert!(call_reset_functions(true));
        remove_reset_function(late);
        let calls = CALLS.with(core::mem::take);
        assert_eq!(
            calls,
            [(1, false), (2, false), (1, false), (2, false), (2, true)]
        );
    }
}
