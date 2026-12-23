// SPDX-License-Identifier: Zlib

//! Checks the basic parts of the library on a console or an emulator. Every result is
//! a line on the screen and in the log. The last one is "basics: ok" if all is well.

#![cfg_attr(target_arch = "powerpc", no_std, no_main)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use core::hint::black_box;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use core::time::Duration;

use ogc::console::{self, escape};
use ogc::hw::quant::{self, Gqr, QuantType};
use ogc::pad::{self, Port};
use ogc::sync::{Condvar, MessageQueue, Mutex};
use ogc::thread::{self, Priority};
use ogc::time::{self, Alarm};
use ogc::video::{self, Framebuffer, ScanMode};
use ogc::{heap, println, reportln, system};

#[cfg(not(feature = "wii"))]
#[path = "gamecube.rs"]
mod hardware;
#[cfg(feature = "wii")]
#[path = "wii.rs"]
mod hardware;

#[cfg(target_arch = "powerpc")]
ogc::entry!(main);

const MILLISECOND: Duration = Duration::from_millis(1);

/// Shows the result of a check and passes it on.
fn show(name: &str, ok: bool, details: fmt::Arguments<'_>) -> bool {
    let (color, mark) = if ok {
        (escape::GREEN, "")
    } else {
        (escape::RED, " (WRONG)")
    };
    println!("{color}{name}{}: {details}{mark}", escape::RESET);
    reportln!("{name}: {details}{mark}");
    ok
}

/// Bytes that differ from place to place.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i ^ i >> 8 ^ i >> 16) as u8).collect()
}

/// Threads that are ready run in the order of their priority, and threads with the same
/// one take turns.
fn check_threads() -> bool {
    static ORDER: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    static TURNS: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

    let me = thread::current();
    me.set_priority(Priority::MAX);
    let threads = [30, 10, 20].map(|priority| {
        thread::Builder::new()
            .priority(Priority::new(priority))
            .spawn(move || {
                ORDER.lock().push(priority);
                u32::from(priority)
            })
    });
    let sum: u32 = threads.into_iter().map(|thread| thread.join()).sum();

    let spin = |mine: usize| {
        move || {
            TURNS[mine].store(true, Relaxed);
            while !TURNS[1 - mine].load(Relaxed) {
                core::hint::spin_loop();
            }
        }
    };
    let threads = [thread::spawn(spin(0)), thread::spawn(spin(1))];
    threads.into_iter().for_each(|thread| thread.join());
    me.set_priority(Priority::MAIN);

    let order = ORDER.lock();
    let ok = *order == [10, 20, 30] && sum == 60;
    show(
        "threads",
        ok,
        format_args!("ran in the order {order:?}, returned {sum}, took turns"),
    )
}

/// Only one thread at a time has the mutex, and its owner inherits the priority of a
/// thread that waits.
fn check_mutex() -> bool {
    static COUNT: Mutex<u32> = Mutex::new(0);

    let threads = [(); 4].map(|()| {
        thread::spawn(|| {
            for _ in 0..50 {
                let mut count = COUNT.lock();
                let before = *count;
                thread::yield_now();
                *count = before + 1;
            }
        })
    });
    threads.into_iter().for_each(|thread| thread.join());

    let me = thread::current();
    let guard = COUNT.lock();
    let count = *guard;
    let urgent = thread::Builder::new()
        .priority(Priority::new(10))
        .spawn(|| *COUNT.lock());
    let raised = me.priority();
    drop(guard);
    let seen = urgent.join();
    let ok = count == 200
        && seen == 200
        && raised == Some(Priority::new(10))
        && me.priority() == Some(Priority::MAIN);
    let raised = raised.map_or(0, Priority::get);
    show(
        "mutex",
        ok,
        format_args!("counted to {count}, priority {raised} while another waits"),
    )
}

fn check_condvar() -> bool {
    static STEP: Mutex<u32> = Mutex::new(0);
    static CHANGED: Condvar = Condvar::new();

    fn next(from: u32) {
        let mut step = STEP.lock();
        while *step != from {
            step = CHANGED.wait(step);
        }
        *step += 1;
        CHANGED.notify_all();
    }

    let worker = thread::spawn(|| (0..10).for_each(|i| next(2 * i + 1)));
    (0..10).for_each(|i| next(2 * i));
    worker.join();

    let start = time::ticks();
    let (step, notified) = CHANGED.wait_timeout(STEP.lock(), 20 * MILLISECOND);
    let waited = time::between(start, time::ticks());
    let ok = *step == 20 && !notified && is_close(waited, 20 * MILLISECOND);
    show(
        "condvar",
        ok,
        format_args!("{} steps in turn, gave up after {waited:?}", *step),
    )
}

fn check_messages() -> bool {
    static NUMBERS: MessageQueue<u32> = MessageQueue::new(4);
    static SUMS: MessageQueue<u32> = MessageQueue::new(1);

    let worker = thread::spawn(|| {
        let mut sum = 0;
        loop {
            match NUMBERS.receive() {
                0 => return SUMS.send(sum),
                number => sum += number,
            }
        }
    });
    (1..=100).chain([0]).for_each(|number| NUMBERS.send(number));
    let sum = SUMS.receive();
    worker.join();
    show(
        "messages",
        sum == 5050 && NUMBERS.is_empty(),
        format_args!("sum of 100 numbers through a queue of 4 is {sum}"),
    )
}

/// Whether a time is not shorter than expected and at most a millisecond longer.
fn is_close(time: Duration, expected: Duration) -> bool {
    (expected..expected + MILLISECOND).contains(&time)
}

fn check_alarms() -> bool {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    static DELAY: AtomicU32 = AtomicU32::new(0);

    let periodic = Alarm::new(|| {
        CALLS.fetch_add(1, Relaxed);
    });
    let start = time::ticks();
    let once = Alarm::new(move || {
        let delay = time::between(start, time::ticks());
        DELAY.store(delay.as_micros() as u32, Relaxed);
    });
    periodic.set_periodic(MILLISECOND, MILLISECOND);
    once.set(10 * MILLISECOND);
    thread::sleep(50 * MILLISECOND);
    periodic.cancel();
    let calls = CALLS.load(Relaxed);
    thread::sleep(5 * MILLISECOND);
    let late = CALLS.load(Relaxed) - calls;
    let delay = Duration::from_micros(DELAY.load(Relaxed).into());
    let ok = (49..=51).contains(&calls) && late == 0 && is_close(delay, 10 * MILLISECOND);
    show(
        "alarms",
        ok,
        format_args!("{calls} in 50 ms, one after {delay:?}, {late} when canceled"),
    )
}

/// Compares sleeping and the screen with the time base.
fn check_time() -> bool {
    const FRAMES: u32 = 30;
    static RAN: AtomicBool = AtomicBool::new(false);

    let other = thread::spawn(|| RAN.store(true, Relaxed));
    thread::sleep(Duration::ZERO);
    let ran = RAN.load(Relaxed);
    other.join();
    let start = time::ticks();
    thread::sleep(50 * MILLISECOND);
    let slept = time::between(start, time::ticks());
    video::wait_vsync();
    let (start, count) = (time::ticks(), video::retrace_count());
    for _ in 0..FRAMES {
        video::wait_vsync();
    }
    let frame = time::between(start, time::ticks()) / FRAMES;
    let count = video::retrace_count() - count;
    // 60 or 50 frames per second.
    let ok = ran
        && is_close(slept, 50 * MILLISECOND)
        && count == FRAMES
        && [16_683, 20_000]
            .iter()
            .any(|&expected| frame.as_micros().abs_diff(expected) < 200);
    show(
        "time",
        ok,
        format_args!("slept {slept:?} of 50 ms, a frame takes {frame:?}"),
    )
}

#[inline(never)]
fn calculate(seed: u32) -> (u32, f64) {
    let (mut word, mut number) = (seed, f64::from(seed));
    for _ in 0..64 {
        word = black_box(word)
            .wrapping_mul(0x0019_660d)
            .wrapping_add(0x3c6e_f35f);
        number = black_box(number) * 1.25 - f64::from(word >> 24);
    }
    (word, number)
}

/// Interrupts must not change the registers of a thread that is running.
fn check_interrupts() -> bool {
    static CALLS: AtomicU32 = AtomicU32::new(0);

    let expected = calculate(1);
    let alarm = Alarm::new(|| {
        black_box(calculate(CALLS.fetch_add(1, Relaxed)));
    });
    let period = Duration::from_micros(200);
    alarm.set_periodic(period, period);
    let (mut rounds, mut wrong) = (0, 0);
    while CALLS.load(Relaxed) < 200 {
        wrong += u32::from(calculate(1) != expected);
        rounds += 1;
    }
    drop(alarm);
    show(
        "interrupts",
        wrong == 0,
        format_args!("200 during {rounds} calculations, {wrong} wrong results"),
    )
}

/// The processor converts between integers and floats with a scale.
fn check_casts() -> bool {
    quant::init();
    let plain = (quant::u8_to_f32(200), quant::f32_to_i8(black_box(-300.0)));
    quant::set(Gqr::Gqr5, QuantType::S16, 8);
    let scaled = (quant::i16_to_f32(-384), quant::f32_to_i16(black_box(1.25)));
    // This format has four bytes, and the ones after the value are zero.
    quant::set(Gqr::Gqr2, QuantType::F32, 0);
    let float = quant::u8_to_f32(0x3f);
    quant::init();
    show(
        "casts",
        plain == (200.0, -128) && scaled == (-1.5, 320) && float == 0.5,
        format_args!("{plain:?}, scaled {scaled:?}, as a float {float}"),
    )
}

fn check_heap() -> bool {
    let before = heap::heap_info().used_size;
    let mut blocks = Vec::new();
    // More than the first memory of a Wii, which has 24 MB.
    let count = if cfg!(feature = "wii") { 40 } else { 8 };
    for i in 0..count {
        blocks.push(vec![i as u8; 1 << 20]);
    }
    let in_second = |block: &&Vec<u8>| block.as_ptr().addr() >= 0x9000_0000;
    let second = blocks.iter().filter(in_second).count();
    let intact = blocks
        .iter()
        .enumerate()
        .all(|(i, block)| block.iter().all(|&byte| byte == i as u8));
    drop(blocks);
    let left = heap::heap_info().used_size - before;
    let ok = intact && left == 0 && (second != 0 && second != count) == cfg!(feature = "wii");
    show(
        "heap",
        ok,
        format_args!("{count} MB, {second} of them in MEM2, {left} bytes left over"),
    )
}

/// It is fine if an emulator has no font.
fn check_font() -> bool {
    let Some(font) = system::load_font() else {
        return show("font", true, format_args!("none"));
    };
    let (width, height) = font.cell_size();
    let glyph = font.glyph(b'A'.into());
    let ok = glyph.is_some_and(|glyph| {
        u16::from(glyph.width) <= width
            && glyph.sheet.as_ptr().addr().is_multiple_of(32)
            && glyph.sheet.iter().any(|&texels| texels != 0)
    });
    show(
        "font",
        ok,
        format_args!("characters of up to {width} by {height} pixels"),
    )
}

/// It is fine if nothing is connected.
fn check_pads() -> bool {
    let mut connected = pad::scan();
    // Controllers need a moment after the start.
    for _ in 0..10 {
        video::wait_vsync();
        connected |= pad::scan();
    }
    match Port::ALL.into_iter().find_map(pad::pad) {
        Some(pad) => {
            let (x, y) = pad.input.stick;
            // Nobody touches the stick yet.
            let ok = x.unsigned_abs() < 30 && y.unsigned_abs() < 30;
            show(
                "pads",
                ok,
                format_args!("{} connected, stick at {x}, {y}", connected.iter().count()),
            )
        }
        None => show("pads", true, format_args!("none connected")),
    }
}

fn main() {
    video::init();
    pad::init();

    let mode = video::preferred_mode();
    let framebuffer = Framebuffer::new(&mode);
    video::configure(&mode);
    video::set_next_framebuffer(&framebuffer);
    console::init(framebuffer, 20, 20);
    video::set_black(false);
    video::flush();
    video::wait_vsync();
    if mode.tv_mode.scan == ScanMode::Interlaced {
        video::wait_vsync();
    }
    // Emulators show messages of their own at the top.
    println!("\n\n\n\n\n");

    // Every check runs, also after one that failed.
    let ok = check_threads()
        & check_mutex()
        & check_condvar()
        & check_messages()
        & check_alarms()
        & check_time()
        & check_interrupts()
        & check_casts()
        & check_heap()
        & check_font()
        & hardware::check()
        & check_pads();
    show(
        "basics",
        ok,
        format_args!("{}", if ok { "ok" } else { "failed" }),
    );

    while system::main_loop() {
        pad::scan();
        for port in Port::ALL {
            if let Some(pad) = pad::pad(port)
                && !(pad.pressed | pad.released).is_empty()
            {
                reportln!(
                    "{port:?}: pressed {:?}, released {:?}",
                    pad.pressed,
                    pad.released
                );
            }
        }
        video::wait_vsync();
    }
}
