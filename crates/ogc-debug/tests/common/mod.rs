// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use std::num::NonZeroU32;

use ogc_debug::{Target, ThreadId};
use ogc_hw::context::Context;

pub const CODE: u32 = 0x8000_4000;
pub const PROGRAM: u32 = 7;

pub fn thread(id: u32) -> ThreadId {
    ThreadId(NonZeroU32::new(id).unwrap())
}

/// Program with some memory and a few threads, of which the second one runs.
pub struct Program {
    pub memory: Vec<u8>,
    pub threads: Vec<(u32, Context)>,
}

impl Program {
    pub fn new() -> Self {
        let mut saved = Context::zeroed();
        saved.gpr[3] = 0x1234_5678;
        saved.fpr[1] = 0x3ff0_0000_0000_0000;
        saved.fpscr = 0xfff8_0000_0000_0004;
        saved.pc = 0x8000_9000;
        Self {
            memory: (0..=255).cycle().take(4096).collect(),
            threads: [0x10, 0x2000, 0x3_0000]
                .map(|id| (id, saved.clone()))
                .into(),
        }
    }
}

impl Target for Program {
    fn read_memory(&mut self, address: u32, data: &mut [u8]) -> bool {
        let source = address
            .checked_sub(CODE)
            .and_then(|start| self.memory.get(start as usize..)?.get(..data.len()));
        source.map(|source| data.copy_from_slice(source)).is_some()
    }

    fn replace_instruction(&mut self, address: u32, instruction: u32) -> Option<u32> {
        let mut former = [0; 4];
        self.read_memory(address, &mut former).then(|| {
            let start = (address - CODE) as usize;
            self.memory[start..start + 4].copy_from_slice(&instruction.to_be_bytes());
            u32::from_be_bytes(former)
        })
    }

    fn current_thread(&self) -> ThreadId {
        thread(0x2000)
    }

    fn next_thread(&self, previous: Option<ThreadId>) -> Option<ThreadId> {
        let mut ids = self.threads.iter().map(|(id, _)| thread(*id));
        if let Some(previous) = previous {
            ids.find(|id| *id == previous);
        }
        ids.next()
    }

    fn context(&self, thread: ThreadId) -> Option<Context> {
        let saved = self.threads.iter().find(|(id, _)| *id == thread.0.get());
        saved.map(|(_, context)| context.clone())
    }
}

pub fn context() -> Context {
    let mut context = Context::zeroed();
    context.pc = CODE + 0x100;
    context.msr = 0xb032;
    context.lr = 0x8000_5555;
    context.gpr[1] = 0x8010_0000;
    context
}

pub fn packet(text: &str) -> Vec<u8> {
    let sum = text.bytes().fold(0u8, u8::wrapping_add);
    format!("${text}#{sum:02x}").into_bytes()
}
