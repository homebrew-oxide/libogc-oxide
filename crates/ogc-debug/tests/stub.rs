// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Sessions with a debugger whose side is written down before.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use common::{CODE, PROGRAM, Program, context, packet};
use ogc_debug::{BREAK_INSTRUCTION, Connection, Disconnected, Signal, Stub};
use ogc_hw::context::Context;

const TRACE: u32 = 13;

#[derive(Default)]
struct Line {
    incoming: VecDeque<u8>,
    outgoing: Vec<u8>,
    is_open: bool,
    is_missing: bool,
}

#[derive(Clone, Default)]
struct Script(Rc<RefCell<Line>>);

impl Connection for Script {
    fn open(&mut self) -> Result<(), Disconnected> {
        let mut line = self.0.borrow_mut();
        line.is_open = !line.is_missing;
        line.is_open.then_some(()).ok_or(Disconnected)
    }

    fn read(&mut self) -> Result<u8, Disconnected> {
        self.0.borrow_mut().incoming.pop_front().ok_or(Disconnected)
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Disconnected> {
        self.0.borrow_mut().outgoing.extend(data);
        Ok(())
    }

    fn close(&mut self) {
        self.0.borrow_mut().is_open = false;
    }
}

struct Session {
    line: Script,
    stub: Stub<Script>,
    program: Program,
    context: Context,
}

impl Session {
    fn new() -> Self {
        let line = Script::default();
        Self {
            stub: Stub::new(line.clone()),
            line,
            program: Program::new(),
            context: context(),
        }
    }

    /// Raises an exception, sends raw bytes and returns what comes back.
    fn raw(&mut self, exception: u32, bytes: &[u8]) -> String {
        self.line.0.borrow_mut().incoming = bytes.iter().copied().collect();
        self.stub
            .handle(&mut self.program, exception, &mut self.context)
            .unwrap();
        String::from_utf8(std::mem::take(&mut self.line.0.borrow_mut().outgoing)).unwrap()
    }

    /// Sends commands and returns the answers.
    fn run(&mut self, exception: u32, commands: &[&str]) -> Vec<String> {
        // Every answer gets confirmed. The first `+` is for the report of the stop,
        // and the stub skips it when there was none.
        let bytes: Vec<u8> = commands
            .iter()
            .flat_map(|command| [b"+".to_vec(), packet(command)].concat())
            .chain(*b"+")
            .collect();
        let output = self.raw(exception, &bytes);
        output
            .split('$')
            .skip(1)
            .map(|frame| {
                let text = frame.split('#').next().unwrap();
                assert!(frame.as_bytes().starts_with(&packet(text)[1..]));
                text.to_owned()
            })
            .collect()
    }

    fn instruction(&self, address: u32) -> u32 {
        let start = (address - CODE) as usize;
        u32::from_be_bytes(self.program.memory[start..start + 4].try_into().unwrap())
    }

    /// Answer to one command, followed by the end of the connection.
    fn ask(&mut self, command: &str) -> String {
        self.run(PROGRAM, &[command]).pop().unwrap()
    }
}

#[test]
fn a_session_with_breakpoint_and_step() {
    let mut session = Session::new();
    let original = session.instruction(CODE + 0x200);

    // The debugger asks for the reason of the first stop itself.
    let answers = session.run(PROGRAM, &["?", "Z0,80004200,4", "c"]);
    assert_eq!(answers, ["T0501:80100000;40:80004100;thread:2000;", "OK"]);
    assert_eq!(session.instruction(CODE + 0x200), BREAK_INSTRUCTION);
    assert!(session.line.0.borrow().is_open);
    assert_eq!(session.context.msr & 0x400, 0);

    // Later stops are reported. The breakpoint is not skipped.
    session.context.pc = CODE + 0x200;
    let answers = session.run(PROGRAM, &["z0,80004200,4", "s"]);
    assert_eq!(answers, ["T0501:80100000;40:80004200;thread:2000;", "OK"]);
    assert_eq!(session.instruction(CODE + 0x200), original);
    assert_eq!(session.context.pc, CODE + 0x200);
    assert_eq!(session.context.msr & 0x400, 0x400);

    session.context.pc = CODE + 0x204;
    let answers = session.run(TRACE, &["D"]);
    assert_eq!(answers, ["T0501:80100000;40:80004204;thread:2000;", "OK"]);
    assert_eq!(session.context.msr & 0x400, 0);
    assert!(!session.line.0.borrow().is_open);

    // Nobody waits for a report after that.
    assert_eq!(session.run(PROGRAM, &["k"]), [""; 0]);
    assert_eq!(session.context.pc, 0x8000_1800);
}

#[test]
fn a_trap_in_the_program_is_skipped() {
    let mut session = Session::new();
    let pc = session.context.pc;
    session.program.memory[0x100..0x104].copy_from_slice(&BREAK_INSTRUCTION.to_be_bytes());
    session.run(PROGRAM, &["c"]);
    assert_eq!(session.context.pc, pc + 4);
}

#[test]
fn floating_point_is_off_afterwards() {
    let mut session = Session::new();
    session.context.msr = 0xb032;
    session.run(PROGRAM, &["c"]);
    assert_eq!(session.context.msr, 0x9032);
    // Not after an exception that cannot be recovered from.
    session.context.msr = 0xb030;
    session.run(PROGRAM, &["c"]);
    assert_eq!(session.context.msr, 0xb030);
}

#[test]
fn registers_of_threads() {
    let mut session = Session::new();
    let answers = session.run(PROGRAM, &["g", "Hg10", "g", "Hg0", "g", "Hg-1", "Hc-1"]);
    let running = &answers[0];
    assert_eq!(running.len(), 32 * 8 + 32 * 16 + 7 * 8);
    let field = |text: &str, start: usize, len| text[start..start + len].to_owned();
    assert_eq!(field(running, 8, 8), "80100000");
    // Floating point values come from the saved state.
    assert_eq!(field(running, 32 * 8 + 16, 16), "3ff0000000000000");
    assert_eq!(
        field(running, 768, 56),
        "800041000000b0320000000080005555000000000000000000000004"
    );
    let other = &answers[2];
    assert_eq!(field(other, 3 * 8, 8), "12345678");
    assert_eq!(field(other, 768, 8), "80009000");
    assert_eq!(answers[4], *running);
    assert_eq!(
        [&answers[1], &answers[3], &answers[5], &answers[6]],
        ["OK"; 4]
    );
    assert_eq!(session.ask("Hg11"), "E02");
    assert_eq!(session.ask("Hg"), "E01");
}

#[test]
fn memory_is_checked() {
    let mut session = Session::new();
    assert_eq!(session.ask("m80004010,4"), "10111213");
    assert_eq!(session.ask("m80004010,0"), "");
    assert_eq!(session.ask("m80004000,3fe").len(), 2044);
    for refused in [
        "m80004000,3ff",
        "m80004000,ffffffff",
        "m80004000,100000000",
        "m80004ffe,4",
        "m00004000,4",
        "m40004000,4",
        "mffffffff,2",
        "m180004000,4",
        "m80004000",
        "m80004000,",
        "m,4",
        "m",
    ] {
        assert_eq!(session.ask(refused), "E00", "{refused}");
    }
}

#[test]
fn breakpoints_are_checked() {
    let mut session = Session::new();
    for (command, answer) in [
        ("Z0,80004200", "E01"),
        ("Z0,80004200,0", "E01"),
        ("Zx,80004200,4", "E01"),
        ("Z1,80004200,4", "E02"),
        ("Z0,80004200,2", "E03"),
        ("Z0,80004202,4", "E03"),
        ("Z0,90000000,4", "E04"),
        ("z0,80004200", "E01"),
        ("z1,80004200,4", ""),
        ("z0,80004200,2", "E02"),
        ("z0,80004200,4", "E03"),
    ] {
        assert_eq!(session.ask(command), answer, "{command}");
    }
    let before = session.program.memory.clone();
    let commands: Vec<String> = (0..257)
        .map(|n| format!("Z0,{:x},4", CODE + 4 * n))
        .collect();
    let mut commands: Vec<&str> = commands.iter().map(String::as_str).collect();
    // Setting one twice needs no second entry.
    commands.insert(1, commands[0]);
    let answers = session.run(PROGRAM, &commands);
    assert!(answers[..257].iter().all(|answer| answer == "OK"));
    assert_eq!(answers[257], "E04");
    // The connection has ended, which removes them all.
    assert_eq!(session.program.memory, before);
}

#[test]
fn threads_are_listed() {
    let mut session = Session::new();
    let answers = session.run(
        PROGRAM,
        &[
            "qC",
            "qfThreadInfo",
            "qsThreadInfo",
            "T10",
            "T11",
            "T0",
            "T",
        ],
    );
    assert_eq!(
        answers,
        ["QC2000", "m10,2000,30000", "l", "OK", "E02", "E02", "E01"]
    );
    let id = |id: u32| format!("{id:016x}");
    assert_eq!(
        session.ask(&format!("qL102{}", id(0))),
        format!("qM020{}{}{}", id(0), id(0x10), id(0x2000))
    );
    assert_eq!(
        session.ask(&format!("qL0ff{}", id(0x2000))),
        format!("qM011{}{}", id(0x2000), id(0x3_0000))
    );
    assert_eq!(session.ask(&format!("qL100{}", id(0))), "E02");
    assert_eq!(session.ask("qL102"), "E02");
    assert_eq!(
        session.ask(&format!("qP0000001f{}", id(0x10))),
        [
            &format!("qQ0000001f{}", id(0x10)),
            &format!("0000000110{}", id(0x10)),
            "00000002011",
            "0000000414libogc task 00000010",
            "0000000800",
            "0000001000",
        ]
        .concat()
    );
    assert_eq!(session.ask(&format!("qP00000020{}", id(0x10))), "E01");
    assert_eq!(session.ask(&format!("qP00000001{}", id(0x11))), "E02");
    assert_eq!(session.ask("qP1"), "E01");
    assert_eq!(session.ask("qSupported"), "");
}

#[test]
fn long_thread_lists_come_in_parts() {
    let mut session = Session::new();
    let saved = context();
    session.program.threads = (1..=1000)
        .map(|id| (0x100_0000 + id, saved.clone()))
        .chain([(0x2000, saved.clone())])
        .collect();
    let mut commands = vec!["qsThreadInfo"; 7];
    commands[0] = "qfThreadInfo";
    let answers = session.run(PROGRAM, &commands);
    let listed: Vec<u32> = answers
        .iter()
        .filter_map(|answer| answer.strip_prefix('m'))
        .flat_map(|part| part.split(','))
        .map(|id| u32::from_str_radix(id, 16).unwrap())
        .collect();
    let ids: Vec<u32> = session.program.threads.iter().map(|(id, _)| *id).collect();
    assert_eq!(listed, ids);
    assert_eq!(answers[6], "l");
}

#[test]
fn packets_are_repeated_until_they_are_intact() {
    let mut session = Session::new();
    assert_eq!(
        session.raw(PROGRAM, b"$qC#00$qC#b4-+$k#6b"),
        "-+$QC2000#56$QC2000#56+"
    );
    // Sequence numbers are sent back.
    assert_eq!(
        session.raw(PROGRAM, &[&b"noise"[..], &packet("07:qC"), b"+"].concat()),
        "+07$QC2000#56"
    );
    // A packet that is too long is not for this stub.
    let long = packet(&"m".repeat(2049));
    assert_eq!(
        session.raw(PROGRAM, &[&long[..], &packet("qC"), b"+"].concat()),
        "+$QC2000#56"
    );
    assert_eq!(session.raw(PROGRAM, &packet("")), "+$#00");
}

#[test]
fn nobody_answers() {
    let mut session = Session::new();
    session.line.0.borrow_mut().is_missing = true;
    let before = format!("{:?}", session.context);
    assert_eq!(
        session
            .stub
            .handle(&mut session.program, PROGRAM, &mut session.context),
        Err(Disconnected)
    );
    assert_eq!(format!("{:?}", session.context), before);
}

#[test]
fn signals_follow_the_exceptions() {
    let signals = [
        (1, Signal::Hangup),
        (2, Signal::Segmentation),
        (3, Signal::Segmentation),
        (4, Signal::Bus),
        (5, Signal::Interrupt),
        (6, Signal::Bus),
        (7, Signal::Trap),
        (8, Signal::FloatingPoint),
        (9, Signal::Alarm),
        (12, Signal::SystemCall),
        (13, Signal::Trap),
        (15, Signal::Hangup),
        (19, Signal::Trap),
        (99, Signal::Hangup),
    ];
    for (exception, signal) in signals {
        assert_eq!(Signal::from_exception(exception), signal);
    }
}

#[test]
fn damaged_commands_do_no_harm() {
    let commands = [
        "?",
        "g",
        "m80004010,4",
        "Z0,80004200,4",
        "z0,80004200,4",
        "Hg2000",
        "T2000",
        "qC",
        "qP0000001f0000000000000010",
        "qL1020000000000000000",
        "qfThreadInfo",
        "qsThreadInfo",
        "s",
        "c",
        "D",
        "k",
    ];
    let mut session = Session::new();
    let before = session.program.memory.clone();
    for command in commands {
        for end in 0..command.len() {
            session.run(PROGRAM, &[&command[..end], "D"]);
        }
        for index in 0..command.len() {
            for byte in (0x20..0x7f).filter(|byte| !b"$#".contains(byte)) {
                let mut damaged = command.as_bytes().to_vec();
                damaged[index] = byte;
                session.run(PROGRAM, &[std::str::from_utf8(&damaged).unwrap(), "D"]);
                session.context = context();
            }
        }
    }
    session.run(PROGRAM, &["D"]);
    assert_eq!(session.program.memory, before);

    let mut state = 1u32;
    for _ in 0..2000 {
        let noise: Vec<u8> = std::iter::repeat_with(|| {
            state = state.wrapping_mul(0x19660d).wrapping_add(0x3c6ef35f);
            b"$#+-0:,mZzgqLPf\x03\xff"[(state >> 16) as usize % 17]
        })
        .take(100)
        .collect();
        session.raw(PROGRAM, &noise);
    }
}
