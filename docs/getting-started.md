# Getting started

This page takes you from nothing to your own program in the Dolphin emulator and on a GameCube or Wii.

## Install the tools

1. Install [rustup](https://rustup.rs/).
2. Install `elf2dol` from [gamecube-tools-oxide](https://github.com/homebrew-oxide/gamecube-tools-oxide), and for the Wii also `wiiload` from [wiiload-oxide](https://github.com/homebrew-oxide/wiiload-oxide):

   ```sh
   cargo install --locked --git https://github.com/homebrew-oxide/gamecube-tools-oxide elf2dol
   cargo install --locked --git https://github.com/homebrew-oxide/wiiload-oxide wiiload
   ```

   Cargo puts them into `~/.cargo/bin`, which rustup adds to your `PATH`.
3. Install [Dolphin](https://dolphin-emu.org/).

You do not need devkitPro. Rust links the program with its own linker.

## Create the project

Make a folder with these files:

```text
my-app/
  .cargo/config.toml
  targets/powerpc-nintendo-eabi.json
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
ogc = { git = "https://github.com/homebrew-oxide/libogc-oxide" }

[profile.dev]
panic = "abort"

[profile.release]
panic = "abort"
opt-level = "s"
lto = "fat"
codegen-units = 1
```

Cargo records the commit of the library in `Cargo.lock`. `cargo update` takes a newer one.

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

Rust has no built-in target for these consoles. `my-app/targets/powerpc-nintendo-eabi.json` describes it, as the [file of the library](../targets/powerpc-nintendo-eabi.json) does:

```json
{
  "arch": "powerpc",
  "data-layout": "E-m:e-p:32:32-Fn32-i64:64-n32",
  "target-endian": "big",
  "target-pointer-width": 32,
  "max-atomic-width": 32,
  "llvm-target": "powerpc-unknown-eabi",
  "cpu": "750",
  "os": "none",
  "linker-flavor": "ld.lld",
  "linker": "rust-lld",
  "panic-strategy": "abort",
  "relocation-model": "static",
  "executables": true
}
```

`my-app/.cargo/config.toml` uses that file:

```toml
[alias]
build-ppc = "build -Zjson-target-spec --target targets/powerpc-nintendo-eabi.json -Zbuild-std=core,alloc -Zbuild-std-features=compiler-builtins-mem"
```

`my-app/rust-toolchain.toml` names the nightly toolchain that the library is tested with:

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

- **Wii:** [wii.hacks.guide](https://wii.hacks.guide/) explains how to install the Homebrew Channel. Copy the file to the SD card as `apps/my-app/boot.dol`, or send it over the network. The Homebrew Channel shows the address of the console:

  ```sh
  WIILOAD=tcp:192.168.0.30 wiiload my-app.dol
  ```
- **GameCube:** use a loader such as [Swiss](https://github.com/emukidid/swiss-gc) and start the `.dol` from it.

The program goes back to the loader when `main` returns.

## Find errors

- A crash or a panic shows registers and a stack dump on the screen. Press RESET, or Z on a GameCube controller, to reload.
- `ogc::reportln!` writes to the log of Dolphin. Enable the OSReport log type to see it. Retail consoles have nowhere to send these messages.
- `ogc::debug::init_gecko` lets the GNU debugger connect through a USB Gecko. On the GameCube `ogc::debug::init_network` does the same through the broadband adapter.
- `ogc::panic::reload_after` ends a crashed program after a delay.

## More examples

The examples are built in the folder of the library:

```sh
git clone https://github.com/homebrew-oxide/libogc-oxide
cd libogc-oxide
```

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
