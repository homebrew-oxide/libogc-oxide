// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Sound mixer with 32 voices and streams for the GameCube and Wii.
//!
//! A program on the signal processor mixes all voices to 16-bit stereo in blocks
//! of 2 ms. The processor copies the samples to it, so they can be anywhere in
//! memory. [`start`] takes over the audio hardware.
//!
//! ```no_run
//! use ogc_aesnd::{Format, Sound, Voice};
//!
//! ogc_aesnd::start()?;
//! let samples = [0; 4096].into();
//! if let Some(voice) = Voice::allocate() {
//!     voice.play(Sound::new(samples, Format::Mono16, 22050.0));
//! }
//! # Ok::<(), ogc_aesnd::StartError>(())
//! ```

#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod mixer;
mod program;
mod rings;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::mem::ManuallyDrop;
use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;

use ogc::audio::{self, SampleRate};
use ogc::dsp::{self, Program, State, Task};
use ogc::time;
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::IrqCell;

pub use mixer::{BLOCK_LEN, Event, Format, SAMPLE_RATE, Sound, VOICES, Volume};
use mixer::{Mail, Mixed, Mixer, PARAMETERS_LEN};
use rings::Rings;

type AudioCallback = Box<dyn FnMut(&mut [u8]) + Send>;

struct Engine {
    mixer: Mixer,
    rings: Rings,
    task: Option<Task>,
    /// The program started and knows where the parameters are.
    is_ready: bool,
    is_paused: bool,
    /// The last block for the audio hardware is silence, which it repeats.
    is_silent: bool,
    has_callback: bool,
    /// Missing while it runs.
    callback: Option<AudioCallback>,
    /// Parameters that the program reads and writes.
    parameters: DmaBuf,
    /// Block that the program writes at the end of the mix.
    output: Option<DmaBuf>,
    /// Block that is ready for the audio hardware.
    mixed: Option<DmaBuf>,
    spare: Vec<DmaBuf>,
    mix_start: u64,
    mix_ticks: u64,
}

static ENGINE: IrqCell<Option<Engine>> = IrqCell::new(None);

/// Accesses the engine if it runs.
fn with_engine<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|e| e.as_mut().map(f))
}

impl Engine {
    /// Next block for the audio hardware, unless it can repeat the last one.
    fn next_block(&mut self) -> Option<DmaBuf> {
        self.spare.extend(core::iter::from_fn(audio::reclaim));
        if let Some(mut mixed) = self.mixed.take() {
            mixed.invalidate();
            self.is_silent = false;
            return Some(mixed);
        }
        if self.output.is_some() || self.is_silent && !self.has_callback {
            return None;
        }
        let mut block = self.spare.pop()?;
        block.fill(0);
        self.is_silent = !self.has_callback;
        Some(block)
    }

    fn begin(&mut self) -> bool {
        if self.is_paused || !self.is_ready || self.output.is_some() {
            return false;
        }
        let Some(output) = self.spare.pop() else {
            return false;
        };
        // Later nothing in the cache may overwrite what the program writes.
        output.flush();
        self.mixer.begin(output.physical());
        self.output = Some(output);
        self.mix_start = time::ticks();
        true
    }

    fn hand_over(&mut self, voice: usize) -> Option<Mail> {
        let (mail, parameters) = self.mixer.hand_over(voice)?;
        self.parameters.copy_from_slice(&parameters);
        self.parameters.flush();
        Some(mail)
    }

    fn take_back(&mut self) -> Option<Mixed> {
        self.parameters.invalidate();
        let mixed = self.mixer.take_back(self.parameters.first_chunk()?);
        if mixed.is_none() {
            self.mixed = self.output.take();
            self.mix_ticks = time::ticks() - self.mix_start;
        }
        mixed
    }

    /// Fills the ring of a voice. Returns whether the voice stopped.
    fn refill(&mut self, mixed: Mixed) -> bool {
        let (due, is_over) = self.mixer.refill(mixed);
        if let Some(part) = due {
            self.rings.fill(&mut self.mixer, mixed.voice, part);
        }
        is_over
    }
}

#[allow(unsafe_code)]
fn send(mail: u32) {
    // SAFETY: the program writes to its parameters and to the output block. The
    // engine owns both and does not touch them before the program answers.
    unsafe { dsp::send_mail(mail) };
    while dsp::is_mail_pending() {}
}

fn call(voice: usize, event: Event) {
    let Some((owner, mut callback)) = with_engine(|e| e.mixer.take_callback(voice)).flatten()
    else {
        return;
    };
    let handle = ManuallyDrop::new(Voice {
        number: voice,
        owner,
    });
    callback(&handle, event);
    let unused = with_engine(|e| e.mixer.return_callback(voice, callback));
    drop(unused);
}

fn on_block() {
    let Some((block, callback)) = with_engine(|e| {
        let block = e.next_block();
        let callback = block.as_ref().and_then(|_| e.callback.take());
        (block, callback)
    }) else {
        return;
    };
    if let Some(mut block) = block {
        if let Some(mut callback) = callback {
            callback(&mut block);
            let unused = with_engine(|e| {
                if e.has_callback && e.callback.is_none() {
                    e.callback.replace(callback)
                } else {
                    Some(callback)
                }
            });
            drop(unused);
        }
        audio::submit(block);
    }
    if with_engine(Engine::begin) == Some(true) {
        mix_next();
    }
}

/// Hands the next voice to the program, or ends the mix.
fn mix_next() {
    while let Some(voice) = with_engine(|e| e.mixer.next_voice()).flatten() {
        call(voice, Event::Mixing);
        if let Some(mail) = with_engine(|e| e.hand_over(voice)).flatten() {
            send(mail as u32);
            return;
        }
        // Its callback just stopped the voice.
        call(voice, Event::Stopped);
    }
    let has_voice = with_engine(|e| {
        let has_voice = e.mixer.has_voice();
        if !has_voice {
            e.spare.extend(e.output.take());
        }
        has_voice
    });
    if has_voice == Some(true) {
        send(Mail::Output as u32);
    }
}

fn on_event(_: Task, event: dsp::Event) {
    match event {
        dsp::Event::Started => {
            if let Some(address) = with_engine(|e| e.parameters.physical()) {
                send(Mail::Parameters as u32);
                send(address);
                with_engine(|e| e.is_ready = true);
            }
        }
        dsp::Event::Request => {
            let Some(mixed) = with_engine(Engine::take_back).flatten() else {
                return;
            };
            if mixed.is_drained {
                call(mixed.voice, Event::Drained);
            }
            if with_engine(|e| e.refill(mixed)) == Some(true) {
                call(mixed.voice, Event::Stopped);
            }
            mix_next();
        }
        dsp::Event::Resumed | dsp::Event::Finished => {}
    }
}

/// The audio memory of the GameCube has no room for the mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartError;

impl core::fmt::Display for StartError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("not enough audio memory")
    }
}

impl core::error::Error for StartError {}

/// Starts the mixer and takes over the audio hardware. Later calls do nothing
/// until [`stop`].
#[doc(alias = "AESND_Init")]
pub fn start() -> Result<(), StartError> {
    if with_engine(|_| ()).is_some() {
        return Ok(());
    }
    let (rings, address) = Rings::new().ok_or(StartError)?;
    dsp::init();
    audio::init();
    audio::stop();
    audio::set_sample_rate(SampleRate::Hz48000);
    while audio::reclaim().is_some() {}

    let engine = Engine {
        mixer: Mixer::new(address),
        rings,
        task: None,
        is_ready: false,
        is_paused: false,
        is_silent: true,
        has_callback: false,
        callback: None,
        parameters: DmaBuf::zeroed(PARAMETERS_LEN),
        output: None,
        mixed: None,
        spare: Vec::from([DmaBuf::zeroed(BLOCK_LEN), DmaBuf::zeroed(BLOCK_LEN)]),
        mix_start: 0,
        mix_ticks: 0,
    };
    ENGINE.with(|e| *e = Some(engine));
    let mut code = DmaBuf::zeroed(program::PROGRAM.len() * 2);
    for (bytes, word) in code.chunks_mut(2).zip(program::PROGRAM) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let program = Program {
        priority: 255,
        code,
        code_address: 0,
        data: DmaBuf::zeroed(0),
        data_address: 0,
        start: program::START,
        resume: 0,
    };
    // SAFETY: the program writes only to the addresses that `send` gives it.
    #[allow(unsafe_code)]
    let task = unsafe { Task::start(program, on_event) };
    with_engine(|e| e.task = Some(task));

    audio::set_callback(Some(on_block));
    audio::submit(DmaBuf::zeroed(BLOCK_LEN));
    audio::start();
    Ok(())
}

/// Stops all voices, the mixer and the audio hardware. Voices from before do
/// nothing after this. Waits for the signal processor, so callbacks must not call
/// this.
///
/// On the GameCube this gives back the last block of audio memory, so free blocks
/// that you took after [`start`] before.
#[doc(alias = "AESND_Reset")]
pub fn stop() {
    let Some(task) = with_engine(|e| e.task.take()).flatten() else {
        return;
    };
    audio::stop();
    audio::set_callback(None);
    let is_busy = |e: &mut Engine| !e.is_ready || e.output.is_some() || e.rings.is_busy();
    while with_engine(is_busy) == Some(true) {}
    send(Mail::End as u32);
    while task.state() != State::Finished {}
    if let Some(ended) = ENGINE.with(Option::take) {
        ended.rings.free();
    }
}

/// Pauses or continues all voices.
#[doc(alias = "AESND_Pause")]
pub fn set_paused(is_paused: bool) {
    with_engine(|e| e.is_paused = is_paused);
}

/// How long the signal processor took for the last block.
#[doc(alias = "AESND_GetDSPProcessTime")]
pub fn mixing_time() -> Duration {
    time::between(0, with_engine(|e| e.mix_ticks).unwrap_or(0))
}

/// Load of the signal processor in percent.
#[doc(alias = "AESND_GetDSPProcessUsage")]
pub fn mixing_load() -> f32 {
    mixing_time().as_micros() as f32 * 100.0 / 2000.0
}

/// Sets a function that can change each block of [`BLOCK_LEN`] bytes before it
/// plays. The block has 16-bit stereo samples in big endian order. The function
/// runs as an interrupt handler.
#[doc(alias = "AESND_RegisterAudioCallback")]
#[doc(alias = "AESND_RegisterAudioCallbackWithArg")]
#[doc(alias = "AESNDAudioCallback")]
#[doc(alias = "AESNDAudioCallbackArg")]
pub fn set_callback(callback: impl FnMut(&mut [u8]) + Send + 'static) {
    replace_callback(Some(Box::new(callback)));
}

/// Removes the function of [`set_callback`].
pub fn clear_callback() {
    replace_callback(None);
}

fn replace_callback(callback: Option<AudioCallback>) {
    let earlier = with_engine(|e| {
        e.has_callback = callback.is_some();
        core::mem::replace(&mut e.callback, callback)
    });
    drop(earlier);
}

/// One of the voices of the mixer. It is free again when this is dropped.
#[doc(alias = "AESNDPB")]
#[derive(Debug)]
pub struct Voice {
    number: usize,
    owner: u32,
}

impl Voice {
    /// Takes a free voice. Returns `None` when all are in use or the mixer does
    /// not run.
    #[doc(alias = "AESND_AllocateVoice")]
    #[doc(alias = "AESND_AllocateVoiceWithArg")]
    pub fn allocate() -> Option<Voice> {
        static LAST_OWNER: AtomicU32 = AtomicU32::new(0);
        let owner = LAST_OWNER.fetch_add(1, Ordering::Relaxed);
        let number = with_engine(|e| e.mixer.allocate(owner)).flatten()?;
        Some(Voice { number, owner })
    }

    /// Accesses the voice if the mixer did not stop since.
    fn with<R>(&self, f: impl FnOnce(&mut Mixer, usize) -> R) -> Option<R> {
        with_engine(|e| {
            let is_valid = e.mixer.is_owner(self.number, self.owner);
            is_valid.then(|| f(&mut e.mixer, self.number))
        })
        .flatten()
    }

    /// Plays a sound instead of the current one.
    #[doc(alias = "AESND_PlayVoice")]
    pub fn play(&self, sound: Sound) {
        self.with(|mixer, voice| mixer.play(voice, sound));
    }

    /// Changes the samples. They play after the ones that the mixer already took,
    /// which are at most 2304 bytes.
    #[doc(alias = "AESND_SetVoiceBuffer")]
    pub fn set_samples(&self, samples: Arc<[u8]>) {
        self.with(|mixer, voice| mixer.set_samples(voice, samples));
    }

    #[doc(alias = "AESND_SetVoiceFormat")]
    pub fn set_format(&self, format: Format) {
        self.with(|mixer, voice| mixer.set_format(voice, format));
    }

    /// Changes the samples per second, up to 144000.
    #[doc(alias = "AESND_SetVoiceFrequency")]
    pub fn set_frequency(&self, frequency: f32) {
        self.with(|mixer, voice| mixer.set_frequency(voice, frequency));
    }

    #[doc(alias = "AESND_SetVoiceVolume")]
    pub fn set_volume(&self, volume: Volume) {
        self.with(|mixer, voice| mixer.set_volume(voice, volume));
    }

    /// Adds silence before the next sample, at most 174 seconds.
    #[doc(alias = "AESND_SetVoiceDelay")]
    pub fn set_delay(&self, delay: Duration) {
        self.with(|mixer, voice| mixer.set_delay(voice, delay));
    }

    /// Whether the callback gets [`Event::Drained`] and brings new samples. When it
    /// does not, looped voices repeat the last ones and others stop.
    #[doc(alias = "AESND_SetVoiceStream")]
    pub fn set_stream(&self, is_stream: bool) {
        self.with(|mixer, voice| mixer.set_stream(voice, is_stream));
    }

    #[doc(alias = "AESND_SetVoiceLoop")]
    pub fn set_looped(&self, is_looped: bool) {
        self.with(|mixer, voice| mixer.set_looped(voice, is_looped));
    }

    /// Holds the voice, which still gets [`Event::Mixing`].
    #[doc(alias = "AESND_SetVoiceMute")]
    pub fn set_paused(&self, is_paused: bool) {
        self.with(|mixer, voice| mixer.set_paused(voice, is_paused));
    }

    /// Takes the voice out of the mix, or lets it go on where it was.
    #[doc(alias = "AESND_SetVoiceStop")]
    pub fn set_stopped(&self, is_stopped: bool) {
        self.with(|mixer, voice| mixer.set_stopped(voice, is_stopped));
    }

    /// Whether the voice is not in the mix.
    pub fn is_stopped(&self) -> bool {
        self.with(|mixer, voice| mixer.is_stopped(voice))
            .unwrap_or(true)
    }

    /// Sets the function for events of the voice. It runs as an interrupt handler.
    #[doc(alias = "AESND_RegisterVoiceCallback")]
    #[doc(alias = "AESND_RegisterVoiceCallbackWithArg")]
    #[doc(alias = "AESNDVoiceCallback")]
    #[doc(alias = "AESNDVoiceCallbackArg")]
    pub fn set_callback(&self, callback: impl FnMut(&Voice, Event) + Send + 'static) {
        let callback = Some(Box::new(callback) as mixer::Callback);
        let earlier = self.with(|mixer, voice| mixer.set_callback(voice, callback));
        drop(earlier);
    }
}

impl Drop for Voice {
    #[doc(alias = "AESND_FreeVoice")]
    fn drop(&mut self) {
        // The callback can do anything when it is dropped, so that happens outside.
        let channel = self.with(|mixer, voice| mixer.free(voice));
        drop(channel);
    }
}
