// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2008 Hermes <www.entuwii.net>

//! Sound mixer with 16 voices for the GameCube and Wii.
//!
//! A program on the signal processor mixes all voices to 16-bit stereo at 48 kHz.
//! [`start`] takes over the audio hardware and starts paused, so call
//! [`set_paused`] to hear something.
//!
//! ```no_run
//! use ogc_asnd::{Format, Samples, Sound, Voice};
//!
//! ogc_asnd::start();
//! ogc_asnd::set_paused(false);
//! let samples = Samples::copy_of(&[0; 4096]);
//! if let Some(voice) = Voice::first_unused() {
//!     voice.play(Sound::new(samples, Format::Mono16, 22050));
//! }
//! ```

#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod mixer;
mod note;
mod program;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::time::Duration;

use ogc::audio::{self, SampleRate};
use ogc::dsp::{self, Event, Program, State, Task};
use ogc::time;
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::IrqCell;

pub use mixer::{
    Format, MAX_PITCH, QueueError, SAMPLE_RATE, SAMPLES_PER_BLOCK, Samples, Sound, Status, VOICES,
    Volume,
};
use mixer::{Mail, Mixer, Mode, PARAMETERS_LEN};
pub use note::Note;

/// Size of a block of output in bytes.
const BLOCK_LEN: usize = SAMPLES_PER_BLOCK as usize * 4;

/// Function that is called before each block is mixed. It runs as an interrupt
/// handler.
pub type Callback = fn();

struct Engine {
    mixer: Mixer,
    task: Option<Task>,
    /// The program started and knows where the parameters are.
    is_ready: bool,
    is_paused: bool,
    /// The last block for the audio hardware is silence, which it repeats.
    is_silent: bool,
    callback: Option<Callback>,
    /// Parameters that the program reads and writes.
    parameters: Option<DmaBuf>,
    /// Block that the program writes at the end of the mix.
    output: Option<DmaBuf>,
    spare: Vec<DmaBuf>,
    samples: u64,
    mix_start: u64,
    mix_ticks: u64,
}

static ENGINE: IrqCell<Engine> = IrqCell::new(Engine::new());

impl Engine {
    const fn new() -> Engine {
        Engine {
            mixer: Mixer::new(),
            task: None,
            is_ready: false,
            is_paused: true,
            is_silent: true,
            callback: None,
            parameters: None,
            output: None,
            spare: Vec::new(),
            samples: 0,
            mix_start: 0,
            mix_ticks: 0,
        }
    }

    fn set_parameters(&mut self, bytes: &[u8; PARAMETERS_LEN]) {
        if let Some(parameters) = &mut self.parameters {
            parameters.copy_from_slice(bytes);
            parameters.flush();
        }
    }

    /// Prepares the hardware for the next block. Returns whether to mix one.
    fn next_block(&mut self) -> bool {
        self.spare.extend(core::iter::from_fn(audio::reclaim));
        if self.is_ready && !self.is_paused {
            return self.mixer.is_idle() && !self.spare.is_empty();
        }
        if !self.is_silent
            && let Some(mut block) = self.spare.pop()
        {
            block.fill(0);
            audio::submit(block);
            self.is_silent = true;
        }
        false
    }

    fn begin(&mut self) -> Option<Mail> {
        let output = self.spare.pop()?;
        // Later nothing in the cache may overwrite what the program writes.
        output.flush();
        let (mail, parameters) = self.mixer.begin(output.physical());
        self.output = Some(output);
        self.set_parameters(&parameters);
        self.mix_start = time::ticks();
        Some(mail)
    }

    fn advance(&mut self) -> Option<Mail> {
        let parameters = self.parameters.as_mut()?;
        parameters.invalidate();
        let bytes = *parameters.first_chunk()?;
        if let Some((mail, next)) = self.mixer.advance(&bytes) {
            if let Some(next) = next {
                self.set_parameters(&next);
            }
            return Some(mail);
        }
        if let Some(block) = self.output.take() {
            audio::submit(block);
            self.is_silent = false;
            self.samples += u64::from(SAMPLES_PER_BLOCK);
            self.mix_ticks = time::ticks() - self.mix_start;
        }
        None
    }
}

#[allow(unsafe_code)]
fn send(mail: u32) {
    // SAFETY: the program writes to its parameters and to the output block. The
    // engine owns both and does not touch them before the program answers.
    unsafe { dsp::send_mail(mail) };
    while dsp::is_mail_pending() {}
}

/// Lets the feeder of the next voice run, so that its samples are there in time.
fn feed() {
    let Some((at, id, mut feeder)) = ENGINE.with(|e| e.mixer.take_feeder()) else {
        return;
    };
    feeder(Voice(at));
    let unused = ENGINE.with(|e| e.mixer.return_feeder(at, id, feeder));
    drop(unused);
}

fn on_block() {
    let (is_due, callback) = ENGINE.with(|e| (e.next_block(), e.callback));
    if !is_due {
        return;
    }
    if let Some(callback) = callback {
        callback();
    }
    feed();
    if let Some(mail) = ENGINE.with(Engine::begin) {
        send(mail as u32);
        feed();
    }
}

fn on_event(_: Task, event: Event) {
    match event {
        Event::Started => {
            let address = ENGINE.with(|e| e.parameters.as_ref().map(DmaBuf::physical));
            if let Some(address) = address {
                send(Mail::Parameters as u32);
                send(address);
                ENGINE.with(|e| e.is_ready = true);
            }
        }
        Event::Request => {
            if let Some(mail) = ENGINE.with(Engine::advance) {
                send(mail as u32);
                feed();
            }
        }
        Event::Resumed | Event::Finished => {}
    }
}

/// Starts the mixer and takes over the audio hardware. The sound is paused at
/// first. Later calls do nothing until [`stop`].
#[doc(alias = "ASND_Init")]
#[doc(alias = "SND_Init")]
pub fn start() {
    if ENGINE.with(|e| e.parameters.is_some()) {
        return;
    }
    dsp::init();
    audio::init();
    audio::stop();
    audio::set_sample_rate(SampleRate::Hz48000);
    while audio::reclaim().is_some() {}

    let parameters = DmaBuf::zeroed(PARAMETERS_LEN);
    let spare = Vec::from([DmaBuf::zeroed(BLOCK_LEN)]);
    ENGINE.with(|e| {
        e.parameters = Some(parameters);
        e.spare = spare;
        e.is_paused = true;
        e.is_silent = true;
        e.samples = 0;
    });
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
    ENGINE.with(|e| e.task = Some(task));

    audio::set_callback(Some(on_block));
    audio::submit(DmaBuf::zeroed(BLOCK_LEN));
    audio::start();
}

/// Stops all voices, the mixer and the audio hardware. Waits for the signal
/// processor, so interrupt handlers and feeders must not call this.
#[doc(alias = "ASND_End")]
#[doc(alias = "SND_End")]
pub fn stop() {
    let Some(task) = ENGINE.with(|e| e.task.take()) else {
        return;
    };
    audio::stop();
    audio::set_callback(None);
    while !ENGINE.with(|e| e.is_ready && e.mixer.is_idle()) {}
    send(Mail::End as u32);
    while task.state() != State::Finished {}
    let ended = ENGINE.with(|e| core::mem::replace(e, Engine::new()));
    drop(ended);
}

/// Pauses or continues all sound.
#[doc(alias = "ASND_Pause")]
#[doc(alias = "SND_Pause")]
pub fn set_paused(is_paused: bool) {
    ENGINE.with(|e| e.is_paused = is_paused);
}

#[doc(alias = "ASND_Is_Paused")]
#[doc(alias = "SND_Is_Paused")]
pub fn is_paused() -> bool {
    ENGINE.with(|e| e.is_paused)
}

/// Samples of output since [`start`], without pauses. This grows in steps of
/// [`SAMPLES_PER_BLOCK`].
#[doc(alias = "ASND_GetSampleCounter")]
#[doc(alias = "SND_GetSampleCounter")]
pub fn sample_count() -> u64 {
    ENGINE.with(|e| e.samples)
}

fn duration_of(samples: u64) -> Duration {
    Duration::from_micros(samples * 1_000_000 / u64::from(SAMPLE_RATE))
}

/// Length of the output since [`start`] or [`set_time`], without pauses.
#[doc(alias = "ASND_GetTime")]
#[doc(alias = "SND_GetTime")]
pub fn time() -> Duration {
    duration_of(sample_count())
}

/// Changes the time that [`time`] counts from, and with it [`sample_count`].
#[doc(alias = "ASND_SetTime")]
#[doc(alias = "SND_SetTime")]
pub fn set_time(time: Duration) {
    let samples = time.as_millis() as u64 * u64::from(SAMPLE_RATE / 1000);
    ENGINE.with(|e| e.samples = samples);
}

/// Sets the function that is called before each block.
#[doc(alias = "ASND_SetCallback")]
#[doc(alias = "SND_SetCallback")]
pub fn set_callback(callback: Option<Callback>) {
    ENGINE.with(|e| e.callback = callback);
}

/// How long the signal processor took for the last block.
#[doc(alias = "ASND_GetDSP_ProcessTime")]
pub fn mixing_time() -> Duration {
    time::between(0, ENGINE.with(|e| e.mix_ticks))
}

/// Load of the signal processor in percent.
#[doc(alias = "ASND_GetDSP_PercentUse")]
pub fn mixing_load() -> u32 {
    let block = duration_of(SAMPLES_PER_BLOCK.into());
    (mixing_time().as_micros() * 100 / block.as_micros()) as u32
}

/// One of the voices of the mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Voice(usize);

impl Voice {
    /// Voice with a number below [`VOICES`].
    pub const fn new(number: usize) -> Option<Voice> {
        if number < VOICES {
            Some(Voice(number))
        } else {
            None
        }
    }

    /// Finds a free voice. Voice 0 comes last, which keeps it free for music.
    #[doc(alias = "ASND_GetFirstUnusedVoice")]
    #[doc(alias = "SND_GetFirstUnusedVoice")]
    pub fn first_unused() -> Option<Voice> {
        ENGINE.with(|e| e.mixer.first_unused()).map(Voice)
    }

    /// Number of the voice.
    pub const fn number(self) -> usize {
        self.0
    }

    fn start(self, sound: Sound, mode: Mode) {
        // Feeders can do anything when they are dropped, so that happens outside.
        let earlier = ENGINE.with(|e| e.mixer.play(self.0, sound, mode));
        drop(earlier);
    }

    /// Plays a sound once and drops what the voice did before.
    #[doc(alias = "ASND_SetVoice")]
    #[doc(alias = "SND_SetVoice")]
    pub fn play(self, sound: Sound) {
        self.start(sound, Mode::Once);
    }

    /// Plays a sound again and again.
    #[doc(alias = "ASND_SetInfiniteVoice")]
    pub fn play_looped(self, sound: Sound) {
        self.start(sound, Mode::Loop);
    }

    /// Plays a sound and calls `feeder` whenever there is room for more samples.
    /// It should call [`queue`](Self::queue), and runs as an interrupt handler.
    /// The voice waits for more samples until [`stop`](Self::stop).
    #[doc(alias = "ASNDVoiceCallback")]
    pub fn play_fed(self, sound: Sound, feeder: impl FnMut(Voice) + Send + 'static) {
        self.start(sound, Mode::Feed(Box::new(feeder)));
    }

    /// Adds samples that play after the current ones. They need the same format.
    #[doc(alias = "ASND_AddVoice")]
    #[doc(alias = "SND_AddVoice")]
    pub fn queue(self, samples: Samples) -> Result<(), QueueError> {
        ENGINE.with(|e| e.mixer.queue(self.0, samples))
    }

    /// Whether no samples wait after the current ones.
    #[doc(alias = "ASND_TestVoiceBufferReady")]
    pub fn has_room(self) -> bool {
        ENGINE.with(|e| e.mixer.has_room(self.0))
    }

    /// Whether the voice plays these samples or has them queued.
    #[doc(alias = "ASND_TestPointer")]
    #[doc(alias = "SND_TestPointer")]
    pub fn uses(self, samples: &Samples) -> bool {
        ENGINE.with(|e| e.mixer.uses(self.0, samples))
    }

    #[doc(alias = "ASND_StopVoice")]
    #[doc(alias = "SND_StopVoice")]
    pub fn stop(self) {
        let earlier = ENGINE.with(|e| e.mixer.stop(self.0));
        drop(earlier);
    }

    /// Pauses or continues the voice.
    #[doc(alias = "ASND_PauseVoice")]
    #[doc(alias = "SND_PauseVoice")]
    pub fn set_paused(self, is_paused: bool) {
        ENGINE.with(|e| e.mixer.set_paused(self.0, is_paused));
    }

    #[doc(alias = "ASND_StatusVoice")]
    #[doc(alias = "SND_StatusVoice")]
    pub fn status(self) -> Status {
        ENGINE.with(|e| e.mixer.status(self.0))
    }

    #[doc(alias = "ASND_ChangeVolumeVoice")]
    #[doc(alias = "SND_ChangeVolumeVoice")]
    pub fn set_volume(self, volume: Volume) {
        ENGINE.with(|e| e.mixer.set_volume(self.0, volume));
    }

    /// Changes the samples per second, up to [`MAX_PITCH`].
    #[doc(alias = "ASND_ChangePitchVoice")]
    #[doc(alias = "SND_ChangePitchVoice")]
    pub fn set_pitch(self, pitch: u32) {
        ENGINE.with(|e| e.mixer.set_pitch(self.0, pitch));
    }

    /// Samples of output since the voice started, without its delay and pauses.
    #[doc(alias = "ASND_GetTickCounterVoice")]
    #[doc(alias = "SND_GetTickCounterVoice")]
    pub fn samples_played(self) -> u32 {
        ENGINE.with(|e| e.mixer.samples_played(self.0))
    }

    /// Time since the voice started, without its delay and pauses.
    #[doc(alias = "ASND_GetTimerVoice")]
    #[doc(alias = "SND_GetTimerVoice")]
    pub fn time_played(self) -> Duration {
        duration_of(self.samples_played().into())
    }
}
