// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Stub for the GNU debugger.
//!
//! [`Stub::handle`] runs when the processor stops with an exception. It talks to
//! a debugger on another computer until that lets the program continue. The
//! system library provides the [`Target`] and calls the stub from its panic
//! handler, see [`set_panic_handler`](ogc_hw::exception::set_panic_handler).
//!
//! The debugger connects through a USB Gecko ([`GeckoConnection`]) or the
//! broadband adapter ([`TcpConnection`]).
#![no_std]
#![deny(
    unsafe_code,
    unsafe_op_in_unsafe_fn,
    clippy::undocumented_unsafe_blocks
)]

#[cfg(test)]
extern crate alloc;

mod breakpoints;
mod gecko;
mod packet;
mod stub;
mod tcp;

pub use breakpoints::BREAK_INSTRUCTION;
pub use gecko::{DEFAULT_CHANNEL, GeckoConnection, GeckoPort};
pub use packet::{Connection, Disconnected};
pub use stub::{Signal, Stub, Target, ThreadId};
pub use tcp::{DEFAULT_PORT, TcpConnection};

/// Stops the program and enters the debugger.
///
/// This raises a program exception. Without a stub in the panic handler it ends
/// the program like any other crash.
#[doc(alias = "_break")]
#[cfg(target_arch = "powerpc")]
#[inline(always)]
pub fn breakpoint() {
    // SAFETY: the trap changes neither memory nor registers. The stub continues
    // behind it.
    #[allow(unsafe_code)]
    unsafe {
        core::arch::asm!(".long {}", const BREAK_INSTRUCTION)
    };
}
