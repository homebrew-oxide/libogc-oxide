# Data you supply

For programs that use a feature which needs code or data of a console vendor. The library contains none of it. Your program embeds it, for example with `include_bytes!`, or reads it from a file, and passes it in.

| Data | Needed for | Without it |
|---|---|---|
| [Bluetooth firmware patch](#bluetooth-firmware-patch) | Updating the Bluetooth controller of the Wii | Remotes connect the same way |
| [Memory card unlock program](#memory-card-unlock-program) | GameCube memory cards that are still locked | `card::Error::Locked` |
| [Disc drive unlock](#disc-drive-unlock) | GameCube discs without the marks of a console maker | The drive does not read them |
| [DSP programs](#dsp-programs) | Your own work on the signal processor | Nothing to run |
| [Title data](#title-data) | Installing or taking the rights of a Wii title | Those calls cannot be made |

The two mixers, `ogc-asnd` and `ogc-aesnd`, contain their own DSP programs.

Whether you may use or distribute data of a vendor is for you to check.

## Bluetooth firmware patch

libogc carries an update for the firmware of the controller and always sends it. Here you pass it as its two parts, the body and the end, or `None`:

```rust
let patch: Option<(Vec<u8>, Vec<u8>)> = None;
let Ok(pads) = Pads::start(patch) else { return };
```

`Pads` is in `ogc_wiiuse::wpad`. With the Bluetooth stack alone, pass an `ogc_bt::FirmwarePatch` to `Stack::apply_patch`.

## Memory card unlock program

A card is locked after it is inserted, and the boot ROM unlocks only the cards that it uses. The unlock program runs on the signal processor. Creating it is `unsafe`, because the signal processor can write anywhere:

```rust
// SAFETY: the program comes from a source that is known to keep the rules.
let unlock = unsafe { UnlockProgram::new(include_bytes!("unlock.bin")) };
let owner = Owner {
    game: Some(*b"ABCD"),
    company: Some(*b"01"),
};
let _card = Card::mount(Slot::A, owner, Some(unlock));
```

Imports: `ogc::card::{Card, Owner, Slot, UnlockProgram}`. The documentation of `UnlockProgram::new` states the rules for the program. `Card::format` takes the same argument.

## Disc drive unlock

The drive needs two commands and then a program extension that depends on its release date. Pass both to `ogc::dvd::set_unlock` before you mount:

```rust
fn drive_extension(_release_date: u32) -> Option<&'static [u8]> {
    Some(include_bytes!("extension.bin"))
}

fn allow_other_discs(commands: [[u8; 12]; 2]) {
    dvd::init();
    dvd::set_unlock(Some(Unlock {
        commands,
        extension: drive_extension,
    }));
}
```

Imports: `ogc::dvd::{self, Unlock}`.

## DSP programs

`ogc::dsp` runs programs that you bring. `Task::start` and `bootstrap` are `unsafe`, and their documentation states what a program must do. You can assemble your own with `gcdsptool` from [gamecube-tools-oxide](https://github.com/homebrew-oxide/gamecube-tools-oxide) (`cargo install --locked --git https://github.com/homebrew-oxide/gamecube-tools-oxide gcdsp`).

libogc also loads a start program of the vendor in `DSP_Init` and `AUDIO_Init`. This library does not.

## Title data

`ogc::es` takes signed structures as bytes: certificates, tickets and title metadata, for example in `es::identify` and `es::add_ticket`. They come from the title that you work with.
