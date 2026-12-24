# libogc-oxide

[![Sponsor](https://img.shields.io/badge/Sponsor-DevYukine-EA4AAA?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/DevYukine)

libogc-oxide is a library for GameCube and Wii homebrew, a Rust rewrite of [libogc](https://github.com/devkitPro/libogc) and not a binding to it.

[Features](#supported-features) · [Install](#install) · [Quick start](#quick-start) · [Documentation](#documentation)

## Supported features

| Area | What is there |
|---|---|
| Video | `ogc::video` modes and frame buffers, `ogc::console` text output |
| Graphics | `ogc::gx`, `ogc::gu` math, `ogc::tpl` textures |
| Input | `ogc::pad` controllers, `ogc::si`, Wii Remotes (`ogc-wiiuse`), USB keyboard and mouse |
| Sound | `ogc::audio`, `ogc::dsp`, two mixers (`ogc-asnd`, `ogc-aesnd`) |
| Music | MOD player (`ogc-modplay`), MP3 decoder and player (`ogc-mad`) |
| Storage | Memory cards, SD and USB sectors, discs, ISO 9660, the Wii flash memory |
| Network | TCP/IP for the GameCube broadband adapter, Wii sockets and Wi-Fi scan, SMB (`ogc-smb`) |
| Bluetooth | `ogc-bt` for the Wii |
| Threads | `ogc::thread`, `ogc::sync`, `ogc::time` alarms |
| Wii system | IOS requests, installed titles, settings, AES, SHA-1, power and reset |
| Debugging | Crash screen, `ogc::report!` log, GDB over USB Gecko or network |

The library is `no_std`. The Rust standard library is not available. [The crates](docs/crates.md) lists every crate and its license, and not all of them are zlib.

## Install

You need:

- [rustup](https://rustup.rs/). It reads `rust-toolchain.toml` and installs the nightly toolchain that the project names.
- `elf2dol` from [gamecube-tools-oxide](https://github.com/homebrew-oxide/gamecube-tools-oxide). devkitPro and its compiler are not needed.

```sh
# elf2dol, into ~/.cargo/bin
cargo install --locked --git https://github.com/homebrew-oxide/gamecube-tools-oxide elf2dol
```

The crates are not on crates.io. A program takes the library from GitHub:

```toml
[dependencies]
ogc = { git = "https://github.com/homebrew-oxide/libogc-oxide" }
```

## Quick start

Set up `my-app` as [Getting started](docs/getting-started.md#create-the-project) shows, with this `src/main.rs`:

```rust
#![no_std]
#![no_main]

use ogc::pad::{self, Buttons, Port};
use ogc::video::{self, Framebuffer, ScanMode};
use ogc::{console, println, system};

ogc::entry!(main);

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

    println!("\n\nHello from Rust. Press START to exit.");
    while system::main_loop() {
        pad::scan();
        if pad::pad(Port::One).is_some_and(|pad| pad.pressed.contains(Buttons::START)) {
            break;
        }
        video::wait_vsync();
    }
}
```

Build and pack it in `my-app`:

```sh
# Build for the GameCube. Add --features wii to build for the Wii.
cargo build-ppc --release

# Pack it for loaders and emulators
elf2dol target/powerpc-nintendo-eabi/release/my-app my-app.dol
```

Open `my-app.dol` in [Dolphin](https://dolphin-emu.org/). [Getting started](docs/getting-started.md#run-on-a-console) covers the consoles.

The library is tested in the Dolphin emulator and has not run on a real console. By itself it reads and writes SD cards and USB disks only by sector. [libfat-oxide](https://github.com/homebrew-oxide/libfat-oxide) adds the files on them.

## Options

| Option | Use it to |
|---|---|
| Feature `wii` of `ogc` | Build for the Wii. Without it the target is the GameCube |
| Features of [the other crates](docs/crates.md#add-a-crate) | Connect a driver or player to the console |

## Documentation

| Guide | Contents |
|---|---|
| [Docs index](docs/README.md) | Every guide |
| [Getting started](docs/getting-started.md) | From nothing to a program in the emulator and on the console |
| [The crates](docs/crates.md) | What each crate holds, its license and how to use it |
| [Differences from libogc](docs/differences.md) | What to write instead of the C calls, what behaves differently |
| [Data you supply](docs/supplied-data.md) | Firmware and programs that some features need |
| [Architecture](docs/architecture.md) | Dependencies, `unsafe` code, tests |

## Development

```sh
cargo test
```

The tests run on your computer and need no console.

## Built with

- **Rust** nightly with `build-std` for the target in `targets/powerpc-nintendo-eabi.json`.
- **bitflags** for flags and **libm** for math.

## Contributing

Issues are welcome, and so are changes with a test. Run `cargo test` first. Commit subjects follow [Conventional Commits](https://www.conventionalcommits.org/).

## License

[Zlib](LICENSE), the license of libogc. [Some crates](docs/crates.md) have other licenses, and [NOTICE](NOTICE) names the upstream version.

## Acknowledgments

The design and behavior come from [libogc](https://github.com/devkitPro/libogc) by Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute) and its contributors. Other crates rewrite lwIP, lwBT, wiiuse, ASND, TinySMB and libmad. Their license files name the authors.
