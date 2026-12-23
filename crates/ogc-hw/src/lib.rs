// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Processor and register access for the GameCube and Wii.
//!
//! This is the crate that touches hardware. On any target other than PowerPC
//! the registers are backed by plain memory, so drivers can be tested on the
//! host.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

pub mod interrupt;
pub mod mem;
pub mod mmio;
pub mod spr;
pub mod wgpipe;

pub use wgpipe::WriteGatherPipe;
