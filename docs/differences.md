# Differences from libogc

For people who know libogc. Rust items carry the C name as a documentation alias, so you can search `cargo doc` for `VIDEO_Init` or `LWP_CreateThread`.

## In C and here

| In C | Here |
|---|---|
| `main` | `ogc::entry!(main)` |
| `VIDEO_Init`, `VIDEO_GetPreferredMode` | `video::init()`, `video::preferred_mode()` |
| `SYS_AllocateFramebuffer`, `MEM_K0_TO_K1` | `video::Framebuffer::new(&mode)` |
| `CON_Init` or `consoleInit`, `printf` | `console::init(framebuffer, x, y)`, `ogc::println!` |
| `SYS_Report` | `ogc::reportln!` |
| `SYS_MainLoop` | `system::main_loop()` |
| `PAD_ScanPads`, `PAD_ButtonsDown(0)` | `pad::scan()`, `pad::pad(Port::One)?.pressed` |
| `GX_Init` | `gx::Graphics::new(&mode, fifo_size)` |
| `guMtxIdentity` | `gu::Mtx::IDENTITY` |
| `LWP_CreateThread`, `LWP_JoinThread` | `thread::spawn` or `thread::Builder`, `join` |
| `LWP_Mutex*`, `LWP_Cond*`, `LWP_Sem*`, `MQ_*` | `sync::Mutex`, `sync::Condvar`, `sync::Semaphore`, `sync::MessageQueue` |
| `SYS_CreateAlarm` | `time::Alarm` |
| `usleep` | `thread::sleep` |
| `fatInitDefault`, `fopen` | `ogc::fs` with [a mounted device](crates.md#files) |
| `DVD_Mount` | `dvd::mount().wait()` |
| `CARD_Mount` | `card::Card::mount` |
| `WPAD_Init` | `ogc_wiiuse::wpad::Pads::start` |
| `if_config` | `Sockets::configure` (GameCube), `network::configure` (Wii) |
| `ASND_Init`, `AESND_Init` | `ogc_asnd::start`, `ogc_aesnd::start` |
| `smbInit` | `ogc_smb::mount` |
| Functions that return a negative number | `Result` |
| `xxx_Close`, `free` | Drop |

## How it is built differently

- **No newlib.** There is no `FILE`, no device table of newlib and no device numbers. `ogc::fs` mounts devices by name, so paths such as `smb:/list.txt` work.
- **Objects are values.** Threads, queues and the like are not numbers in a table, so there is no limit of 64 of a kind.
- **Buffers have an owner.** Asynchronous requests take a buffer and give it back. Sound voices keep their samples.
- **Weak symbols are gone.** To run code before the rest of the program, call it at the start of `main` instead of defining `__SYS_PreInit` or `SYS_PreMain`.
- **`unsafe` marks what hardware can reach.** Functions that run your program on the signal processor or hand an address to the hardware are `unsafe`.
- **Separate crates.** Sound mixers, players, Wii Remotes, SD cards and SMB are [crates of their own](crates.md).

## Missing

There is no FAT file system. libogc has none either. As C programs take it from libfat, Rust programs take it from [libfat-oxide](https://github.com/homebrew-oxide/libfat-oxide).

| Upstream | What to do |
|---|---|
| `CARD_*Async` | The card functions wait. Call them from a thread |
| `net_gethostbyname` on the GameCube | Resolve elsewhere. The addresses of the DNS servers come with the lease |
| `net_getsockopt` on the Wii | Nothing. libogc does not implement it |
| `InitializeUART`, `WriteUARTN` | Use a USB Gecko or the network |
| `mad_decoder_message`, `MAD_DECODER_MODE_ASYNC`, `mad_bit_write` | They do not work or do not exist in libmad |
| `GX_SetVCacheMetric`, `PAD_Recalibrate`, `MQ_Jam`, `LWP_Reschedule`, `DI_LoadDVDX`, `consoleDebugInit` | Nothing. They are empty or not defined in libogc |
| `VIDEO_SetNextRightFramebuffer`, `VIPositionCallback` | Nothing. libogc does not use them |
| `DVD_SetAutoInvalidation` | Nothing. Buffers belong to the request |
| Equalizer of the MP3 player | Nothing. All its gains are 1 |
| `mfdcr`, `mtdcr` | Nothing. The processor has no such instructions |
| Firmware and DSP programs of the vendor | [Supply them](supplied-data.md) |

## Behaves differently

### System and graphics

- A new thread has 32 KiB of stack instead of 8 KiB.
- `MQ_Send` can wait for a free place, and the maximum of a semaphore counts.
- Waiting in an interrupt handler panics.
- GX functions check sizes and alignment, and return an error or panic.
- The console font is another one and covers ASCII. Bright colors end with the next normal color.
- `IOS_ReloadIOS` ends lost requests with an error.
- `DVD_Pause` pauses and `DVD_CancelAllAsync` cancels. Requests continue after the cover is closed again.
- `AR_*` and `ARQ_*` exist only on the GameCube.
- Directory listings of discs leave out `.` and `..`.
- One user at a time can have the SD slot, a USB disk or the drive of the Wii.

### Network and sound

- TCP options on a UDP socket are an error, and port and sequence numbers are random.
- `net_recv` returns the error after a reset of the connection.
- `if_config` does not wait for the cable. Call `wait_for_link` first.
- Loops of `AESND` have no gap, and sounds are heard to the end.
- `ASND_AddVoice` plays each block of samples once.
- Several MP3 players (`ogc_mad::Player`) can play, each with its own voice.
- Handles of files on a share are refused after the client connects again.

## Problems of libogc that are not here

| libogc | Problem there |
|---|---|
| `DVD_*` | The time limit tests the wrong register and can turn off the drive interrupt for good |
| `GX_PokeZMode`, `GX_SetScissor`, `GX_InitTlutRegion` | Bits or sizes are lost |
| `GX_GetTexBufferSize`, `GX_InitTexObj` with Z8 | Wrong tile sizes |
| `GX_PreloadEntireTexture` | Mipmapped textures load wrong |
| `guQuatInverse`, `guQuatMtx`, `guMtxQuat` | Wrong or unset results in some cases |
| `CARD_Open`, `CARD_Create` | A short name can miss its file and create a second one |
| `ISO9660_Mount`, `ISO9660_GetVolumeLabel` | Reads near the end of a disc fail, Joliet labels are empty |
| `USBStorage_Read`, `USBStorage_Write` | Errors of the device are not reported |
| `ES_DiGetTMDView`, `CONF_GetParentalPassword`, `SHA_Input`, `WD_Scan` | Fail or return the wrong data |
| `EXI_Attach` | Wrong interrupts for channels 1 and 2 |
| Wii Remote | Angles of the Nunchuk at 30 percent, writes of 16 bytes send nothing |
| Bluetooth | Damaged packets are read past their end |
| TCP/IP | Damaged packets are read past their end, a closed window can stall for good |
| `SMB_ReadFile`, `SMB_Connect` | Wrong length, port 139 never works, passwords end at 14 characters |
| MOD player | Arpeggio reads outside of its table, samples of 64 KiB and more fail |
| libmad | Damaged streams can write outside of a buffer |
