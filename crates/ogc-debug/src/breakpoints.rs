// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use crate::Target;

/// Trap that stands in for an instruction with a breakpoint (`twge r2, r2`).
#[doc(alias = "BPCODE")]
pub const BREAK_INSTRUCTION: u32 = 0x7d82_1008;

#[doc(alias = "GEKKO_MAX_BP")]
const MAX: usize = 256;

#[derive(Clone, Copy, Debug)]
struct Breakpoint {
    address: u32,
    instruction: u32,
}

/// Breakpoints that are in memory now.
#[derive(Debug)]
pub(crate) struct Breakpoints([Option<Breakpoint>; MAX]);

impl Breakpoints {
    pub const fn new() -> Self {
        Self([None; MAX])
    }

    fn contains(&self, address: u32) -> bool {
        self.0.iter().flatten().any(|b| b.address == address)
    }

    /// Returns whether the breakpoint is in place.
    #[doc(alias = "insert_bp")]
    pub fn insert(&mut self, target: &mut impl Target, address: u32) -> bool {
        if self.contains(address) {
            return true;
        }
        let Some(slot) = self.0.iter_mut().find(|slot| slot.is_none()) else {
            return false;
        };
        *slot = target
            .replace_instruction(address, BREAK_INSTRUCTION)
            .map(|instruction| Breakpoint {
                address,
                instruction,
            });
        slot.is_some()
    }

    /// Returns whether there was such a breakpoint.
    #[doc(alias = "remove_bp")]
    pub fn remove(&mut self, target: &mut impl Target, address: u32) -> bool {
        let slot = self
            .0
            .iter_mut()
            .find(|slot| slot.is_some_and(|b| b.address == address));
        slot.and_then(Option::take)
            .is_some_and(|b| target.replace_instruction(address, b.instruction).is_some())
    }

    pub fn clear(&mut self, target: &mut impl Target) {
        for breakpoint in self.0.iter_mut().filter_map(Option::take) {
            target.replace_instruction(breakpoint.address, breakpoint.instruction);
        }
    }

    /// Whether a trap at `address` belongs to the program itself.
    pub fn is_foreign(&self, target: &mut impl Target, address: u32) -> bool {
        let mut code = [0; 4];
        !self.contains(address)
            && target.read_memory(address, &mut code)
            && u32::from_be_bytes(code) == BREAK_INSTRUCTION
    }
}
