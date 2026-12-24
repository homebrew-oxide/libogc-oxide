# Architecture

For contributors: how the crates depend on each other, where `unsafe` code is and how it is tested.

## Dependencies

Programs depend on `ogc` and add [other crates](crates.md) as they need them. An arrow means "depends on".

```mermaid
flowchart LR
    ogc --> core[ogc-core]
    ogc --> gx[ogc-gx]
    ogc --> gu[ogc-gu]
    ogc --> tpl[ogc-tpl]
    ogc --> fs[ogc-fs]
    ogc --> hw[ogc-hw]
    ogc --> lwip[ogc-lwip]
    ogc --> debug[ogc-debug]
    gx --> core
    tpl --> gx
    hw --> gx
    debug --> hw
    debug --> lwip
    iso[ogc-iso9660] --> core
    iso --> fs
    wiiuse[ogc-wiiuse] --> bt[ogc-bt]
    wiiuse --> core
    keyboard[ogc-keyboard] --> core
    smb[ogc-smb] --> fs
```

`ogc-sd`, `ogc-asnd` and `ogc-aesnd` depend on `ogc` and `ogc-hw`. The player of `ogc-mad` uses `ogc-asnd`, and the one of `ogc-modplay` uses `ogc-aesnd`. `ogc-di`, `ogc-bt`, `ogc-wiiuse`, `ogc-keyboard`, `ogc-mad`, `ogc-modplay` and `ogc-smb` use `ogc` only with a feature, so their logic runs on the host.

The other dependencies are `bitflags` and `libm`.

## Unsafe code

| Crates | Rule |
|---|---|
| `ogc-core`, `ogc-gu`, `ogc-tpl`, `ogc-fs`, `ogc-iso9660`, `ogc-lwip`, `ogc-bt`, `ogc-wiiuse`, `ogc-keyboard`, `ogc-mad`, `ogc-modplay`, `ogc-smb` | Forbidden |
| `ogc`, `ogc-gx`, `ogc-debug`, `ogc-di`, `ogc-sd`, `ogc-asnd`, `ogc-aesnd` | Denied, with single exceptions |
| `ogc-hw` | The place for registers, cache, interrupts, context switches and startup |

Every `unsafe` block has a `SAFETY` comment. These promises carry the safe interface:

- **Devices get only owned memory.** DMA buffers are `ogc::hw::dma::DmaBuf` values, which start on a cache line and share it with no other data.
- **The GPU writes only where you allowed it.** `ogc-gx` is safe except for `CopyTarget::new`, `Gx::call_display_list` and the `GpFifo` methods that take memory.
- **Foreign programs are unsafe to start.** The signal processor can access all memory.

## Tests

`cargo test` runs on the host.

- On other targets than PowerPC, `ogc-hw` backs the registers with plain memory, so drivers are testable.
- `ogc-gx/tests` compares the bytes that the encoder writes with recorded streams.
- `ogc-lwip`, `ogc-smb`, `ogc-debug`, `ogc-bt` and `ogc-wiiuse` talk to a second party that the tests play.

Code that needs the hardware is not covered. Build `basics` and run it in Dolphin. Its last line is `basics: ok`.

```sh
cargo build-ppc --release -p basics
elf2dol target/powerpc-nintendo-eabi/release/basics basics.dol
```
