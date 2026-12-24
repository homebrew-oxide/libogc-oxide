# Getting started

This page takes you from nothing to your own program in the Dolphin emulator and on a GameCube or Wii.

## Install the tools

1. Install [rustup](https://rustup.rs/).
2. Install the devkitPro package `gamecube-tools`, which has `elf2dol`. See [devkitPro pacman](https://devkitpro.org/wiki/devkitPro_pacman). Add `/opt/devkitpro/tools/bin` to your `PATH`.
3. Install [Dolphin](https://dolphin-emu.org/).

You do not need devkitPPC. Rust links the program with its own linker.

## Create the project

Put your project next to the library:

```text
work/
  libogc-oxide/        the library
  my-app/
    .cargo/config.toml
    Cargo.toml
    build.rs
    rust-toolchain.toml
    src/main.rs
```

`my-app/Cargo.toml`:

```toml
[package]
name = "my-app"
version = "0.1.0"
edition = "2024"

[features]
# Builds for the Wii. Without it the program targets the GameCube.
wii = ["ogc/wii"]

[dependencies]
ogc = { path = "../libogc-oxide/crates/ogc" }

[profile.dev]
panic = "abort"

[profile.release]
panic = "abort"
opt-level = "s"
lto = "fat"
codegen-units = 1
```

`my-app/build.rs` selects the memory layout of the console:

```rust
fn main() {
    let script = if std::env::var_os("CARGO_FEATURE_WII").is_some() {
        "wii.ld"
    } else {
        "gamecube.ld"
    };
    println!("cargo::rustc-link-arg=-T{script}");
}
```

`my-app/.cargo/config.toml` uses the target description of the library:

```toml
[alias]
build-ppc = "build -Zjson-target-spec --target ../libogc-oxide/targets/powerpc-nintendo-eabi.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem"
```

`my-app/rust-toolchain.toml` has to match the one of the library:

```toml
[toolchain]
channel = "nightly-2026-12-15"
components = ["rust-src", "rustfmt", "clippy"]
```

Take `src/main.rs` from the [quick start](../README.md#quick-start).

A program for the console has three things that a desktop program does not:

- `#![no_std]`, because there is no standard library. Add `extern crate alloc;` to use `Box`, `Vec` and `String`.
- `#![no_main]` together with `ogc::entry!(main)`, which names the function that runs after startup.
- `panic = "abort"` in the profiles.

## Build and pack

In `my-app`, for the GameCube:

```sh
cargo build-ppc --release
elf2dol target/powerpc-nintendo-eabi/release/my-app my-app.dol
```

For the Wii, add the feature:

```sh
cargo build-ppc --release --features wii
elf2dol target/powerpc-nintendo-eabi/release/my-app my-app.dol
```

The first build also builds `core` and `alloc`. A GameCube program and a Wii program are different binaries.

## Run in Dolphin

Open `my-app.dol` with **File**, **Open**. The screen shows:

```text
Hello from Rust. Press START to exit.
```

START is the button of a GameCube controller in port 1, on both consoles. [Wii Remotes](crates.md#wii-remotes) need another crate.

## Run on a console

You need a console that starts homebrew.

- **Wii:** [wii.hacks.guide](https://wii.hacks.guide/) explains how to install the Homebrew Channel. Copy the file to the SD card as `apps/my-app/boot.dol`.
- **GameCube:** use a loader such as [Swiss](https://github.com/emukidid/swiss-gc) and start the `.dol` from it.

The program goes back to the loader when `main` returns.

## Find errors

- A crash or a panic shows registers and a stack dump on the screen. Press RESET, or Z on a GameCube controller, to reload.
- `ogc::reportln!` writes to the log of Dolphin. Enable the OSReport log type to see it. Retail consoles have nowhere to send these messages.
- `ogc::debug::init_gecko` lets the GNU debugger connect through a USB Gecko. On the GameCube `ogc::debug::init_network` does the same through the broadband adapter.
- `ogc::panic::reload_after` ends a crashed program after a delay.

## More examples

The examples are built in the library folder:

| Example | Shows |
|---|---|
| [`hello`](../examples/hello/src/main.rs) | Text on the screen and in the log |
| [`triangle`](../examples/triangle/src/main.rs) | A colored triangle with GX |
| [`basics`](../examples/basics/src/main.rs) | Threads, locks, alarms, memory, storage |

```sh
cargo build-ppc --release -p hello
elf2dol target/powerpc-nintendo-eabi/release/hello hello.dol
```

Add `--features wii` for the Wii.
