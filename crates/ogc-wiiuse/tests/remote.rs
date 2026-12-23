// SPDX-License-Identifier: GPL-3.0-or-later WITH Classpath-exception-2.0
// SPDX-FileCopyrightText: Copyright 2006-2007 Michael Laforest

mod common;

use common::{BOARD, CLASSIC, Device, GUITAR, WII_U_PRO, block, nunchuk};
use ogc_wiiuse::protocol::{address, command, report};
use ogc_wiiuse::{
    Buttons, ClassicKind, Contents, Error, Event, Expansion, ExpansionKind, Leds, Options, Remote,
    State,
};

fn run(remote: &mut Remote, device: &mut Device) {
    while let Some(report) = remote.poll_output() {
        for answer in device.answer(report.as_bytes()) {
            remote.handle_report(&answer).unwrap();
        }
    }
}

fn events(remote: &mut Remote) -> Vec<Event> {
    std::iter::from_fn(|| remote.poll_event()).collect()
}

fn connected(mut device: Device) -> (Remote, Device) {
    let mut remote = Remote::new();
    remote.connect();
    run(&mut remote, &mut device);
    assert!(remote.state().contains(State::CONNECTED | State::READY));
    (remote, device)
}

fn device() -> Device {
    Device {
        battery: 150,
        ..Device::default()
    }
}

fn with(extension: [u8; 224]) -> Device {
    Device {
        extension: Some(extension),
        ..device()
    }
}

#[test]
fn handshake_reads_the_calibration() {
    let mut remote = Remote::new();
    let mut device = device();
    remote.set_leds(Leds::TWO);
    assert_eq!(remote.poll_output(), None);
    assert_eq!(remote.request_status(), Err(Error::NotConnected));

    remote.connect();
    assert_eq!(remote.state(), State::CONNECTED | State::HANDSHAKE);
    run(&mut remote, &mut device);
    assert_eq!(remote.state(), State::CONNECTED | State::READY);
    assert_eq!(remote.battery_level(), 150);
    assert_eq!(remote.calibration().zero.x, 0x200);
    assert_eq!(remote.calibration().gravity.z, 0x68);
    assert_eq!(device.report_type, (report::BUTTONS, false));
    assert!(events(&mut remote).contains(&Event::Ready));

    remote.set_motion_sensing(true);
    remote.set_options(Options::CONTINUOUS, Options::empty());
    remote.set_leds(Leds::ONE | Leds::FOUR);
    run(&mut remote, &mut device);
    assert_eq!(device.report_type, (report::BUTTONS_ACCEL, true));
    assert_eq!(device.leds, 0x90);
    assert_eq!(
        remote.set_options(Options::empty(), Options::CONTINUOUS),
        Options::SMOOTHING
    );
}

#[test]
fn reports_change_the_state() {
    let (mut remote, _) = connected(device());
    events(&mut remote);
    remote
        .handle_report(&[report::BUTTONS, 0x08, 0x08])
        .unwrap();
    assert_eq!(remote.buttons().pressed, Buttons::A | Buttons::UP);
    let accel = [report::BUTTONS_ACCEL, 0x60, 0x68, 0x80, 0x81, 0x82];
    remote.handle_report(&accel).unwrap();
    assert_eq!(remote.buttons().pressed, Buttons::A);
    assert_eq!(remote.buttons().released, Buttons::UP);
    let accel = remote.accel();
    assert_eq!((accel.x, accel.y, accel.z), (0x203, 0x206, 0x20a));

    let mut ir = vec![report::BUTTONS_ACCEL_IR, 0, 0, 0x80, 0x80, 0x9a];
    ir.extend([0x10, 0x20, 0x05]);
    ir.extend([0xff; 9]);
    remote.handle_report(&ir).unwrap();
    assert_eq!((remote.ir().dots[0].x, remote.ir().dots[0].size), (1007, 5));
    assert_eq!(
        events(&mut remote),
        [
            Event::Input(Contents::BUTTONS),
            Event::Input(Contents::BUTTONS | Contents::ACCEL),
            Event::Input(Contents::BUTTONS | Contents::ACCEL | Contents::IR),
        ]
    );
    assert_eq!(remote.handle_report(&[]), Err(Error::ShortReport));
    assert_eq!(
        remote.handle_report(&[0x99]),
        Err(Error::UnknownReport(0x99))
    );
    assert_eq!(remote.handle_report(&ir[..17]), Err(Error::ShortReport));
}

#[test]
fn camera_and_speaker_start_once_the_remote_is_ready() {
    let mut remote = Remote::new();
    let mut device = device();
    remote.connect();
    remote.set_ir(true);
    remote.set_speaker(true);
    assert!(
        remote
            .state()
            .contains(State::IR_REQUESTED | State::SPEAKER_REQUESTED)
    );
    run(&mut remote, &mut device);
    assert!(device.ir && device.speaker);
    assert!(remote.state().contains(State::IR | State::SPEAKER));
    assert_eq!(device.report_type.0, report::BUTTONS_ACCEL_IR);
    let level_3 = vec![2, 0, 0, 0x71, 1, 0, 0xaa, 0, 0x64];
    assert_eq!(
        device.writes,
        [
            (address::IR, vec![8]),
            (address::IR_BLOCK_1, level_3),
            (address::IR_BLOCK_2, vec![0x63, 3]),
            (address::IR_MODE, vec![3]),
            (address::SPEAKER_3, vec![1]),
            (address::SPEAKER_1, vec![8]),
            (address::SPEAKER_1, vec![0, 0, 0xd0, 7, 0x40, 0x0c, 0x0e]),
            (address::SPEAKER_2, vec![1]),
        ]
    );

    remote.write_sound(&[1, 2, 3]).unwrap();
    assert_eq!(remote.write_sound(&[0; 21]), Err(Error::BadLength));
    device.writes.clear();
    remote.set_ir_sensitivity(9);
    remote.set_ir(false);
    remote.set_speaker(false);
    run(&mut remote, &mut device);
    assert_eq!(device.sound, [1, 2, 3]);
    assert_eq!(remote.ir_sensitivity(), 5);
    assert_eq!(device.writes[1], (address::IR_BLOCK_2, vec![0x1f, 3]));
    assert!(!device.ir && !device.speaker);
    assert!(!remote.state().intersects(State::IR | State::SPEAKER));
}

#[test]
fn rumble_goes_along_with_every_command() {
    let (mut remote, mut device) = connected(device());
    remote.set_rumble(true);
    run(&mut remote, &mut device);
    assert!(device.rumble);
    remote.request_status().unwrap();
    run(&mut remote, &mut device);
    assert!(device.rumble);
    remote.toggle_rumble();
    run(&mut remote, &mut device);
    assert!(!device.rumble);
}

#[test]
fn extensions_come_and_go() {
    let (mut remote, mut device) = connected(with(nunchuk()));
    assert_eq!(remote.expansion().kind(), ExpansionKind::Nunchuk);
    assert_eq!(device.report_type.0, report::BUTTONS_EXPANSION);
    assert!(events(&mut remote).contains(&Event::ExpansionInserted(ExpansionKind::Nunchuk)));
    let mut report = vec![report::BUTTONS_EXPANSION, 0, 0];
    report.extend([128, 225, 0x80, 0x80, 0x9a, 0b0000_0010]);
    report.resize(22, 0);
    remote.handle_report(&report).unwrap();
    let Expansion::Nunchuk(nunchuk) = remote.expansion() else {
        panic!("no Nunchuk");
    };
    assert_eq!(nunchuk.joystick.position.y, 225);
    assert_eq!(nunchuk.buttons.pressed.bits(), 1);

    remote.handle_report(&device.attach(None)).unwrap();
    run(&mut remote, &mut device);
    assert_eq!(remote.expansion(), &Expansion::None);
    assert_eq!(device.report_type.0, report::BUTTONS);

    for (id, kind) in [
        (CLASSIC, ExpansionKind::Classic),
        (GUITAR, ExpansionKind::Guitar),
        ([1, 2, 3, 4, 5, 6], ExpansionKind::Classic),
    ] {
        remote
            .handle_report(&device.attach(Some(block(id, &[]))))
            .unwrap();
        run(&mut remote, &mut device);
        assert_eq!(remote.expansion().kind(), kind);
        remote.handle_report(&device.attach(None)).unwrap();
        run(&mut remote, &mut device);
        assert_eq!(remote.expansion().kind(), ExpansionKind::None);
    }
}

#[test]
fn extensions_leave_less_room_for_the_camera() {
    let (mut remote, mut device) = connected(device());
    remote.set_ir(true);
    run(&mut remote, &mut device);
    remote
        .handle_report(&device.attach(Some(nunchuk())))
        .unwrap();
    run(&mut remote, &mut device);
    assert_eq!(device.writes.last(), Some(&(address::IR_MODE, vec![1])));
    assert_eq!(device.report_type.0, report::BUTTONS_ACCEL_IR_EXPANSION);
}

#[test]
fn missing_calibration_is_read_again() {
    let mut blank = nunchuk();
    blank[..32].fill(0xff);
    let (remote, _) = connected(with(blank));
    let Expansion::Nunchuk(nunchuk) = remote.expansion() else {
        panic!("no Nunchuk");
    };
    assert_eq!(nunchuk.joystick.center.x, 126);

    // A board goes on until it has one.
    let mut device = with(block(BOARD, &[0xff; 32]));
    let mut remote = Remote::new();
    remote.connect();
    for _ in 0..500 {
        let report = remote.poll_output().expect("board is read again");
        for answer in device.answer(report.as_bytes()) {
            remote.handle_report(&answer).unwrap();
        }
    }
    assert_eq!(remote.expansion(), &Expansion::None);
    device.extension = Some(block(BOARD, &[1; 32]));
    run(&mut remote, &mut device);
    assert_eq!(remote.expansion().kind(), ExpansionKind::BalanceBoard);
}

#[test]
fn failed_extensions_wait_for_the_next_one() {
    let (mut remote, mut device) = connected(device());
    let attached = device.attach(Some(nunchuk()));
    // Gone before its calibration was read.
    device.extension = None;
    remote.handle_report(&attached).unwrap();
    while !remote.state().contains(State::EXPANSION_FAILED) {
        let report = remote.poll_output().expect("extension is set up");
        let answers = device.answer(report.as_bytes());
        // A read ends with the first error.
        remote.handle_report(&answers[0]).unwrap();
    }
    assert_eq!(remote.expansion(), &Expansion::None);
    remote.handle_report(&device.attach(None)).unwrap();
    assert!(!remote.state().contains(State::EXPANSION_FAILED));
    run(&mut remote, &mut device);
}

#[test]
fn wii_u_pro_controllers_have_no_camera() {
    let (mut remote, mut device) = connected(with(block(WII_U_PRO, &[])));
    assert!(remote.state().contains(State::WII_U_PRO));
    let Expansion::Classic(classic) = remote.expansion() else {
        panic!("no Classic Controller");
    };
    assert_eq!(classic.kind, ClassicKind::WiiU);
    remote.set_ir(true);
    run(&mut remote, &mut device);
    assert!(!device.ir);
}

#[test]
fn motion_plus_replaces_the_extension() {
    let (mut remote, mut device) = connected(Device {
        has_motion_plus: true,
        ..device()
    });
    remote.set_motion_plus(true);
    run(&mut remote, &mut device);
    assert!(remote.state().contains(State::HAS_MOTION_PLUS));
    assert_eq!(remote.expansion().kind(), ExpansionKind::MotionPlus);
    remote.set_motion_plus(false);
    run(&mut remote, &mut device);
    assert_eq!(remote.expansion().kind(), ExpansionKind::None);
    assert!(!remote.state().contains(State::EXPANSION_HANDSHAKE));

    let (mut remote, mut device) = connected(common::Device::default());
    remote.set_motion_plus(true);
    run(&mut remote, &mut device);
    assert!(!remote.state().contains(State::HAS_MOTION_PLUS));
    assert!(remote.state().contains(State::BATTERY_CRITICAL));
}

#[test]
fn programs_read_and_write_the_memory() {
    let (mut remote, mut device) = connected(with(nunchuk()));
    events(&mut remote);
    remote.read(address::EXPANSION_CALIBRATION, 20).unwrap();
    remote.read(0x1234, 2).unwrap();
    remote.write(address::IR, &[7; 16]).unwrap();
    assert_eq!(remote.read(0, 0), Err(Error::BadLength));
    assert_eq!(remote.write(0, &[0; 17]), Err(Error::BadLength));
    run(&mut remote, &mut device);
    device.broken = Some(command::WRITE);
    remote.write(address::IR, &[7]).unwrap();
    remote.request_status().unwrap();
    run(&mut remote, &mut device);
    let events: Vec<_> = events(&mut remote)
        .into_iter()
        .filter(|event| *event != Event::Status { requested: false })
        .collect();
    assert_eq!(
        events,
        [
            Event::Read {
                address: address::EXPANSION_CALIBRATION,
                result: Ok(nunchuk()[..20].to_vec()),
            },
            Event::Read {
                address: 0x1234,
                result: Err(7),
            },
            Event::Written {
                address: address::IR,
                result: Ok(()),
            },
            Event::Written {
                address: address::IR,
                result: Err(8),
            },
            Event::Status { requested: true },
        ]
    );
    assert_eq!(device.writes.last(), Some(&(address::IR, vec![7; 16])));
}

#[test]
fn commands_without_an_answer_pile_up_to_a_limit() {
    let (mut remote, _) = connected(device());
    let accepted = std::iter::repeat_with(|| remote.request_status())
        .take_while(Result::is_ok)
        .count();
    assert_eq!(accepted, 256);
    let sent = std::iter::from_fn(|| remote.poll_output()).count();
    assert_eq!(sent, 1);
    remote.disconnect();
    assert_eq!(remote.request_status(), Err(Error::NotConnected));
}

#[test]
fn unexpected_answers_are_refused() {
    let (mut remote, _) = connected(device());
    let mut data = vec![report::READ, 0, 0, 0x10, 0, 0x16, 1, 2];
    data.resize(22, 0);
    assert_eq!(remote.handle_report(&data), Err(Error::Unexpected));
    let acknowledgement = [report::ACKNOWLEDGE, 0, 0, command::LEDS, 0];
    assert_eq!(
        remote.handle_report(&acknowledgement),
        Err(Error::Unexpected)
    );
    remote.read(0x16, 4).unwrap();
    // Outside of what the command asked for.
    for at in [0x15, 0x19, 0x26] {
        data[5] = at;
        assert_eq!(remote.handle_report(&data), Err(Error::Unexpected));
    }
}

#[test]
fn damaged_reports_are_safe() {
    let mut seed = 7u32;
    let mut random = move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as usize
    };
    for round in 0..600 {
        let mut device = match round % 5 {
            0 => with(nunchuk()),
            1 => with(block(CLASSIC, &[])),
            2 => with(block(BOARD, &[])),
            3 => with(block(GUITAR, &[])),
            _ => device(),
        };
        device.has_motion_plus = round % 2 == 0;
        let mut remote = Remote::new();
        remote.connect();
        for step in 0..60 {
            match step {
                20 => remote.set_ir(true),
                30 => remote.set_motion_plus(true),
                40 => remote.set_speaker(true),
                50 => remote.set_motion_plus(false),
                _ => {}
            }
            let mut reports = match remote.poll_output() {
                Some(report) => device.answer(report.as_bytes()),
                None => vec![],
            };
            let mut stray: Vec<u8> = (0..random() % 26).map(|_| random() as u8).collect();
            if let Some(kind) = stray.first_mut() {
                *kind = 0x20 + *kind % 0x18;
            }
            reports.push(stray);
            for mut report in reports {
                if random() % 4 == 0 && !report.is_empty() {
                    let at = random() % report.len();
                    report[at] = random() as u8;
                }
                if random() % 8 == 0 {
                    report.truncate(random() % 22);
                }
                let _ = remote.handle_report(&report);
            }
            events(&mut remote);
        }
    }
}
