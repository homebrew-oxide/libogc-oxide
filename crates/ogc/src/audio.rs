// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Audio output from main memory, and streaming from discs on the GameCube.
//!
//! Sound is a sequence of blocks with 16-bit stereo samples. The hardware plays
//! the block of the last [`submit`] again and again until it gets another one.

use ogc_core::audio::{Blocks, converter_delay};
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

use crate::dsp::{self, AUDIO_DMA_LENGTH, Control as DspControl};
use crate::time::{self, CLOCK};

// SAFETY: these registers do not hold addresses.
#[allow(unsafe_code)]
const AI: Block = unsafe { Block::new(mem::IO_AI) };
const CONTROL: Reg<u32> = AI.word(0x00);
const STREAM_VOLUME: Reg<u32> = AI.word(0x04);
const SAMPLE_COUNT: Reg<u32> = AI.word(0x08);
const STREAM_TRIGGER: Reg<u32> = AI.word(0x0c);

const DMA_HIGH: Reg<u16> = dsp::DSP.half(0x30);
const DMA_LOW: Reg<u16> = dsp::DSP.half(0x32);
const DMA_LEFT: Reg<u16> = dsp::DSP.half(0x3a);
const DMA_ENABLE: u16 = 0x8000;

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Control: u32 {
        #[doc(alias = "AI_PSTAT")]
        const PLAY_STREAM = 0x01;
        #[doc(alias = "AI_AISFR")]
        const STREAM_RATE = 0x02;
        #[doc(alias = "AI_AIINTMSK")]
        const INTERRUPT_ENABLE = 0x04;
        #[doc(alias = "AI_AIINT")]
        const INTERRUPT = 0x08;
        #[doc(alias = "AI_AIINTVLD")]
        const INTERRUPT_VALID = 0x10;
        #[doc(alias = "AI_SCRESET")]
        const RESET_COUNT = 0x20;
        #[doc(alias = "AI_DMAFR")]
        const DMA_RATE_32KHZ = 0x40;
    }
}

/// Changes control bits and keeps an interrupt that waits.
fn change(clear: Control, set: Control) {
    let clear = clear | Control::INTERRUPT;
    interrupt::free(|| CONTROL.modify(|v| v & !clear.bits() | set.bits()));
}

fn is_set(flag: Control) -> bool {
    CONTROL.read() & flag.bits() != 0
}

/// Samples per second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleRate {
    #[doc(alias = "AI_SAMPLERATE_32KHZ")]
    Hz32000 = 0,
    #[doc(alias = "AI_SAMPLERATE_48KHZ")]
    Hz48000 = 1,
}

impl SampleRate {
    /// Samples per second as a number.
    pub const fn hertz(self) -> u32 {
        match self {
            SampleRate::Hz32000 => 32000,
            SampleRate::Hz48000 => 48000,
        }
    }
}

/// Function that is called when the hardware starts a block. It runs as an
/// interrupt handler.
#[doc(alias = "AIDCallback")]
pub type Callback = fn();

struct Output {
    is_ready: bool,
    callback: Option<Callback>,
    blocks: Blocks<DmaBuf>,
}

static OUTPUT: IrqCell<Output> = IrqCell::new(Output {
    is_ready: false,
    callback: None,
    blocks: Blocks::new(),
});

/// Prepares the hardware for output at 32 kHz. Later calls do nothing.
#[doc(alias = "AUDIO_Init")]
pub fn init() {
    if OUTPUT.with(|o| core::mem::replace(&mut o.is_ready, true)) {
        return;
    }
    change(
        Control::INTERRUPT_VALID | Control::INTERRUPT_ENABLE | Control::PLAY_STREAM,
        Control::empty(),
    );
    STREAM_VOLUME.write(0);
    STREAM_TRIGGER.write(0);
    change(Control::empty(), Control::RESET_COUNT);
    set_sample_rate(SampleRate::Hz32000);
    irq::set_handler(Irq::DspAi, Some(on_block));
    irq::enable(IrqMask::DSP_AI);
    #[cfg(not(feature = "wii"))]
    stream::init();
}

/// Starts the sample rate converter, which only works after a wait that depends
/// on how it came up.
#[doc(alias = "__AISRCINIT")]
fn start_converter() {
    // The top bit is not part of the count on the Wii.
    let count = || SAMPLE_COUNT.read() & 0x7fff_ffff;
    let next_sample = || {
        let before = count();
        while count() == before {}
        time::ticks()
    };
    let (measured, delay) = loop {
        change(Control::empty(), Control::RESET_COUNT);
        change(Control::STREAM_RATE, Control::empty());
        change(Control::empty(), Control::PLAY_STREAM);
        let first = next_sample();
        change(Control::empty(), Control::STREAM_RATE);
        change(Control::empty(), Control::PLAY_STREAM);
        let second = next_sample();
        change(Control::STREAM_RATE, Control::empty());
        change(Control::PLAY_STREAM, Control::empty());
        if let Some(delay) = converter_delay(CLOCK, second - first) {
            break (second, delay);
        }
    };
    while time::ticks() - measured < delay {}
}

/// Sets the sample rate of the output.
#[doc(alias = "AUDIO_SetDSPSampleRate")]
pub fn set_sample_rate(rate: SampleRate) {
    if sample_rate() == rate {
        return;
    }
    change(Control::DMA_RATE_32KHZ, Control::empty());
    if rate == SampleRate::Hz32000 {
        interrupt::free(|| {
            start_converter();
            change(Control::empty(), Control::DMA_RATE_32KHZ);
        });
    }
}

/// Sample rate of the output.
#[doc(alias = "AUDIO_GetDSPSampleRate")]
pub fn sample_rate() -> SampleRate {
    if is_set(Control::DMA_RATE_32KHZ) {
        SampleRate::Hz32000
    } else {
        SampleRate::Hz48000
    }
}

/// Sets the function for the start of a block, which is the time to submit the
/// next one. Returns the earlier function.
#[doc(alias = "AUDIO_RegisterDMACallback")]
pub fn set_callback(callback: Option<Callback>) -> Option<Callback> {
    OUTPUT.with(|o| core::mem::replace(&mut o.callback, callback))
}

#[doc(alias = "__AIDHandler")]
fn on_block(_: Irq) {
    let callback = OUTPUT.with(|o| {
        dsp::acknowledge(DspControl::AUDIO);
        o.blocks.on_interrupt();
        o.callback
    });
    if let Some(callback) = callback {
        callback();
    }
}

/// Sets the block that plays after the current one. The hardware plays whole
/// units of 32 bytes, at most 32767 of them. It keeps the block until
/// [`reclaim`] returns it.
///
/// # Panics
///
/// Panics when the block is empty or too long.
#[doc(alias = "AUDIO_InitDMA")]
#[track_caller]
pub fn submit(block: DmaBuf) {
    let units = block.padded().len() / 32;
    assert!((1..=0x7fff).contains(&units), "bad length of audio block");
    block.flush();
    let address = block.physical();
    OUTPUT.with(|o| {
        let is_pending = || dsp::is_set(DspControl::AUDIO);
        // The registers must not change while the hardware reads them, which it
        // does at the end of its block.
        while is_running() && DMA_LEFT.read() & 0x7fff == 0 && !is_pending() {}
        o.blocks.submit(block, is_pending());
        DMA_HIGH.modify(|v| v & !0x1fff | (address >> 16) as u16 & 0x1fff);
        DMA_LOW.modify(|v| v & !0xffe0 | address as u16);
        AUDIO_DMA_LENGTH.modify(|v| v & DMA_ENABLE | units as u16);
    });
}

/// Takes back the block that finished first.
pub fn reclaim() -> Option<DmaBuf> {
    OUTPUT.with(|o| o.blocks.reclaim())
}

/// Starts playing. Returns `false` when no block was submitted.
#[doc(alias = "AUDIO_StartDMA")]
pub fn start() -> bool {
    OUTPUT.with(|o| {
        let has_block = !o.blocks.is_empty();
        if has_block {
            AUDIO_DMA_LENGTH.modify(|v| v | DMA_ENABLE);
        }
        has_block
    })
}

/// Stops playing. All blocks are finished then, so the next [`start`] needs a new
/// one.
#[doc(alias = "AUDIO_StopDMA")]
pub fn stop() {
    OUTPUT.with(|o| {
        AUDIO_DMA_LENGTH.write(0);
        dsp::acknowledge(DspControl::AUDIO);
        o.blocks.stop();
    });
}

/// Whether the hardware plays.
#[doc(alias = "AUDIO_GetDMAEnableFlag")]
pub fn is_running() -> bool {
    AUDIO_DMA_LENGTH.read() & DMA_ENABLE != 0
}

/// Rest of the current block in bytes.
#[doc(alias = "AUDIO_GetDMABytesLeft")]
pub fn bytes_left() -> usize {
    usize::from(DMA_LEFT.read() & 0x7fff) * 32
}

/// Size in bytes of the block from the last [`submit`].
#[doc(alias = "AUDIO_GetDMALength")]
pub fn block_len() -> usize {
    usize::from(AUDIO_DMA_LENGTH.read() & 0x7fff) * 32
}

/// Physical address of the block from the last [`submit`].
#[doc(alias = "AUDIO_GetDMAStartAddr")]
pub fn block_address() -> u32 {
    u32::from(DMA_HIGH.read() & 0x1fff) << 16 | u32::from(DMA_LOW.read() & 0xffe0)
}

/// Sound that the disc drive sends to the audio hardware.
#[cfg(not(feature = "wii"))]
pub mod stream {
    use super::*;

    /// Function that is called when the sample count reaches the trigger. It runs
    /// as an interrupt handler and gets the count.
    #[doc(alias = "AISCallback")]
    pub type Callback = fn(u32);

    static CALLBACK: IrqCell<Option<Callback>> = IrqCell::new(None);

    pub(super) fn init() {
        irq::set_handler(Irq::Ai, Some(on_trigger));
        irq::enable(IrqMask::AI);
    }

    #[doc(alias = "__AISHandler")]
    fn on_trigger(_: Irq) {
        if let Some(callback) = CALLBACK.with(|c| *c) {
            callback(sample_count());
        }
        change(Control::empty(), Control::INTERRUPT);
    }

    /// Sets the function for the trigger. Returns the earlier one.
    #[doc(alias = "AUDIO_RegisterStreamCallback")]
    pub fn set_callback(callback: Option<Callback>) -> Option<Callback> {
        CALLBACK.with(|c| core::mem::replace(c, callback))
    }

    /// Volume of the left and right channel.
    #[doc(alias = "AUDIO_GetStreamVolLeft")]
    #[doc(alias = "AUDIO_GetStreamVolRight")]
    pub fn volume() -> (u8, u8) {
        let [.., right, left] = STREAM_VOLUME.read().to_be_bytes();
        (left, right)
    }

    /// Sets the volume of the left and right channel.
    #[doc(alias = "AUDIO_SetStreamVolLeft")]
    #[doc(alias = "AUDIO_SetStreamVolRight")]
    pub fn set_volume(left: u8, right: u8) {
        STREAM_VOLUME.modify(|v| v & !0xffff | u32::from(right) << 8 | u32::from(left));
    }

    /// Sample rate of the stream.
    #[doc(alias = "AUDIO_GetStreamSampleRate")]
    pub fn sample_rate() -> SampleRate {
        if is_set(Control::STREAM_RATE) {
            SampleRate::Hz48000
        } else {
            SampleRate::Hz32000
        }
    }

    /// Sets the sample rate of the stream.
    #[doc(alias = "AUDIO_SetStreamSampleRate")]
    pub fn set_sample_rate(rate: SampleRate) {
        match rate {
            SampleRate::Hz32000 => change(Control::STREAM_RATE, Control::empty()),
            SampleRate::Hz48000 => change(Control::empty(), Control::STREAM_RATE),
        }
    }

    /// Sets the sample count at which the callback is called.
    #[doc(alias = "AUDIO_SetStreamTrigger")]
    pub fn set_trigger(count: u32) {
        STREAM_TRIGGER.write(count);
    }

    /// Samples played since the last reset of the count.
    pub fn sample_count() -> u32 {
        SAMPLE_COUNT.read()
    }

    /// Sets the sample count to zero.
    #[doc(alias = "AUDIO_ResetStreamSampleCnt")]
    pub fn reset_sample_count() {
        change(Control::empty(), Control::RESET_COUNT);
    }

    /// Whether the stream plays.
    #[doc(alias = "AUDIO_GetStreamPlayState")]
    pub fn is_playing() -> bool {
        is_set(Control::PLAY_STREAM)
    }

    /// Starts or stops the stream.
    #[doc(alias = "AUDIO_SetStreamPlayState")]
    #[doc(alias = "AI_STREAM_START")]
    #[doc(alias = "AI_STREAM_STOP")]
    pub fn set_playing(play: bool) {
        if !play {
            change(Control::PLAY_STREAM, Control::empty());
        } else if is_playing() || sample_rate() == SampleRate::Hz48000 {
            change(Control::empty(), Control::PLAY_STREAM);
        } else {
            let (left, right) = volume();
            set_volume(0, 0);
            interrupt::free(|| {
                start_converter();
                change(Control::empty(), Control::RESET_COUNT);
                change(Control::empty(), Control::PLAY_STREAM);
            });
            set_volume(left, right);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn volume_has_one_byte_per_channel() {
            set_volume(0x12, 0x34);
            assert_eq!(volume(), (0x12, 0x34));
            assert_eq!(STREAM_VOLUME.read(), 0x3412);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_go_to_the_registers() {
        assert!(!start());
        DMA_LEFT.write(1);
        let block = DmaBuf::zeroed(100);
        let address = block.physical() & 0x1fff_ffe0;
        submit(block);
        assert_eq!((block_address(), block_len()), (address, 128));
        assert!(!is_running());
        assert!(start() && is_running());
        on_block(Irq::DspAi);
        submit(DmaBuf::zeroed(32));
        assert!(reclaim().is_none());
        // The register simulation keeps the flag that the hardware would clear.
        stop();
        assert_eq!(reclaim().map(|b| b.len()), Some(100));
        assert_eq!(reclaim().map(|b| b.len()), Some(32));
        assert!(!is_running());
    }
}
