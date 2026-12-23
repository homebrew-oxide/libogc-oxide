// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Start of the program.

/// Declares the main function of the program.
///
/// The program goes back to the loader or the menu when the function returns. Its
/// crate needs the attributes `#![no_std]` and `#![no_main]`.
///
/// ```no_run
/// ogc::entry!(main);
///
/// fn main() {
///     ogc::reportln!("hello");
/// }
/// ```
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[unsafe(no_mangle)]
        extern "Rust" fn __ogc_main() {
            $main()
        }
    };
}

#[cfg(target_arch = "powerpc")]
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "C" fn __ogc_start(arena_lo: usize) -> ! {
    unsafe extern "Rust" {
        safe fn __ogc_main();
    }
    crate::system::init(arena_lo);
    __ogc_main();
    crate::system::exit()
}
