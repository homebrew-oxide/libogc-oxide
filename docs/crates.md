# The crates

For people who choose what to link. This page says what each crate holds, under which license, and how to use the ones that `ogc` does not include.

## Contents and licenses

| Crate | Contents | License |
|---|---|---|
| `ogc` | System library: video, input, threads, storage, network, IOS | Zlib |
| `ogc-hw` | Registers, cache, interrupts, startup, linker scripts | Zlib |
| `ogc-core` | Logic that needs no hardware: formats, tables, scheduling | Zlib |
| `ogc-gx` | GPU command encoder | Zlib |
| `ogc-gu` | Matrix, vector and quaternion math | Zlib |
| `ogc-tpl` | TPL texture files | Zlib |
| `ogc-fs` | The file system trait and the device table | Zlib |
| `ogc-debug` | GDB stub | Zlib |
| `ogc-lwip` | TCP/IP stack and broadband adapter driver (lwIP) | BSD-3-Clause and Zlib |
| `ogc-iso9660` | ISO 9660 and Joliet reader | Zlib |
| `ogc-di` | Disc drive of the Wii | Zlib |
| `ogc-sd` | SD card slot of the Wii and SD Gecko | BSD-3-Clause and Zlib |
| `ogc-aesnd` | Mixer with 32 voices | Zlib |
| `ogc-asnd` | Mixer with 16 voices | BSD-3-Clause |
| `ogc-modplay` | MOD player | BSD-3-Clause |
| `ogc-mad` | MPEG audio layers I to III and player (libmad) | GPL-2.0-or-later |
| `ogc-bt` | Bluetooth stack (lwBT) | BSD-3-Clause and Zlib |
| `ogc-wiiuse` | Wii Remotes, extensions, Balance Board (wiiuse) | GPL-3.0-or-later with a linking exception, and Zlib |
| `ogc-keyboard` | USB keyboard and key maps | Zlib and BSD-2-Clause |
| `ogc-smb` | SMB client (TinySMB) | LGPL-2.1-or-later |

A crate with another license has its own `LICENSE` file in its folder. The others are under [the license of the repository](../LICENSE).

- `ogc` depends only on zlib and BSD crates. `ogc-lwip` is one of them, so its BSD notice goes with programs that you distribute.
- The GPL and LGPL crates are never pulled in unless you name them.
- Read [`ogc-wiiuse/LICENSE`](../crates/ogc-wiiuse/LICENSE) before you ship. It adds a linking exception to the GPL, and its first lines limit it to libogc and works combined with it.

## Add a crate

`ogc` covers seven crates. Use them as `ogc::hw`, `ogc::gx`, `ogc::gu`, `ogc::tpl`, `ogc::fs`, `ogc::debug` and, on the GameCube, `ogc::lwip`. Add the other crates next to `ogc` in `Cargo.toml`:

```toml
[features]
wii = ["ogc/wii", "ogc-asnd/wii"]

[dependencies]
ogc = { git = "https://github.com/homebrew-oxide/libogc-oxide" }
ogc-asnd = { git = "https://github.com/homebrew-oxide/libogc-oxide" }
```

| Crate | For the GameCube | For the Wii |
|---|---|---|
| `ogc-asnd`, `ogc-aesnd`, `ogc-sd` | No feature | `wii` |
| `ogc-modplay` | `aesnd` | `wii` |
| `ogc-mad` | `asnd` | `wii` |
| `ogc-smb` | `ogc` | `wii` |
| `ogc-di`, `ogc-wiiuse`, `ogc-keyboard`, `ogc-bt` | Not for this console | `wii` |
| `ogc-iso9660` | No feature | No feature |

The snippets below are function bodies. They assume `extern crate alloc;` in your crate.

## Files

`ogc::fs` works with devices that you mount under a name. These can be mounted:

| Device | How |
|---|---|
| Disc with ISO 9660 | `ogc_iso9660::Volume::mount(drive)` |
| Wii flash memory | `ogc::isfs::Flash::new()` |
| Contents of a title (Wii) | `ogc::es::Contents` |
| Windows share | `ogc_smb::mount` |

The disc drive is `ogc::dvd::DiscDrive` on the GameCube and `ogc_di::DiscDrive` on the Wii:

```rust
let Ok(drive) = DiscDrive::open() else { return };
let Ok(volume) = Volume::mount(drive) else {
    return;
};
if fs::mount("dvd", volume).is_ok() {
    if let Ok(entries) = fs::read_dir("dvd:/") {
        for entry in entries {
            println!("{}", entry.name);
        }
    }
}
```

Imports: `ogc::{fs, println}`, `ogc_iso9660::Volume` and the `DiscDrive` of your console.

SD cards (`ogc_sd::SdGecko`, `ogc_sd::SdSlot`) and USB disks (`ogc::usb_storage::UsbStorage`) implement `ogc::disc::Disc`, which reads and writes sectors. For the files on them, use [libfat-oxide](https://github.com/homebrew-oxide/libfat-oxide), which mounts FAT volumes for `ogc::fs`.

## Wii Remotes

`ogc_wiiuse::wpad::Pads` starts the Bluetooth controller and serves the remotes in a thread.

```rust
let patch: Option<(Vec<u8>, Vec<u8>)> = None;
let Ok(pads) = Pads::start(patch) else { return };
while system::main_loop() {
    let mut wpad = pads.lock();
    while let Some(event) = wpad.poll_event() {
        if let PadEvent::Connected(channel) = event {
            println!("{channel:?} connected");
        }
    }
    wpad.scan();
    let pressed = wpad.data(Channel::One).down;
    drop(wpad);
    if pressed.contains(PadButtons::HOME) {
        break;
    }
    video::wait_vsync();
}
```

Imports: `ogc::{println, system, video}`, `ogc_wiiuse::wpad::{Channel, PadButtons, PadEvent, Pads}`. See [the firmware patch](supplied-data.md#bluetooth-firmware-patch) for the argument of `start`.

For a USB keyboard, call `ogc::usb::init` and then `ogc_keyboard::Keyboards::start(Layout::for_console())`.

## Sound

`ogc-asnd` starts paused:

```rust
ogc_asnd::start();
ogc_asnd::set_paused(false);
let samples = Samples::copy_of(&[0; 4096]);
if let Some(voice) = Voice::first_unused() {
    voice.play(Sound::new(samples, Format::Mono16, 22050));
}
```

`ogc-aesnd` reports when it cannot start:

```rust
if ogc_aesnd::start().is_ok() {
    let samples = [0; 4096].into();
    if let Some(voice) = Voice::allocate() {
        voice.play(Sound::new(samples, Format::Mono16, 22050.0));
    }
}
```

The types `Format`, `Sound`, `Voice` and `Samples` come from the crate that you use. Do not run both mixers at once, because each takes over the audio hardware.

### Music

`ogc-mad` plays MP3 data with a voice of `ogc-asnd`:

```rust
ogc_asnd::start();
ogc_asnd::set_paused(false);
if let Some(voice) = Voice::first_unused() {
    let player = Player::play_data(voice, data, |_, _| {});
    while player.is_playing() {
        ogc::video::wait_vsync();
    }
}
```

`data` is a `Vec<u8>` with the file. `ogc-modplay` plays MOD files with `ogc-aesnd`:

```rust
if ogc_aesnd::start().is_err() {
    return;
}
let Ok(module) = Module::parse(file) else {
    return;
};
let player = Player::new(module, SampleRate::Hz48000, Clock::Ntsc);
if let Ok(music) = Music::start(player) {
    ogc::thread::sleep(core::time::Duration::from_secs(5));
    music.stop();
}
```

## Network

The GameCube runs `ogc-lwip` on the broadband adapter:

```rust
let Ok(sockets) = bba::start(Config::default(), Priority::new(100)) else {
    return;
};
if !sockets.host().wait_for_link(core::time::Duration::from_secs(5)) {
    return;
}
let Ok(addresses) = sockets.configure(AddressSource::Dhcp { tries: 20 }) else {
    return;
};
println!("{addresses:?}");
```

Imports: `ogc::bba`, `ogc::lwip::Config`, `ogc::lwip::blocking::AddressSource`, `ogc::thread::Priority`, `ogc::println`.

On the Wii the I/O processor runs the network. Call `ogc::network::init`, then use `ogc::network::Socket`.

### Windows shares

```rust
let login = Login {
    server: "192.168.0.2".into(),
    share: "games".into(),
    user: "me".into(),
    password: "secret".into(),
};
if ogc_smb::mount("smb", sockets.host().clone(), login).is_ok() {
    let _ = fs::read("smb:/list.txt");
    let _ = ogc_smb::unmount("smb");
}
```

Imports: `ogc::fs`, `ogc_smb::Login`. `sockets` is the value from the GameCube snippet above.

On the Wii, pass `ogc_smb::ConsoleNetwork` as the second argument, after `ogc::network::init`. On the GameCube the server has to be an IP address.

> [!WARNING]
> `ogc-smb` speaks only SMB 1 with the dialect `NT LM 0.12`, NTLMv1 and no signing. Current Windows and Samba servers turn this off, so you have to turn it on at the server. Anyone who listens can guess the password from the login. Use it only in a network that you trust.
