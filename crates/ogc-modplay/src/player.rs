// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2002,2003, Christian Nowak <chnowak@web.de>
// SPDX-FileCopyrightText: Modified by Francisco Muñoz 'Hermes' MAY 2008

//! Turns modules into samples.

use alloc::vec::Vec;

use crate::module::{Cell, Instrument, LINES, Module};

/// Most voices of music and sound effects together.
pub const MAX_VOICES: usize = 32;
/// Highest period of a note.
const MAX_PERIOD: u16 = 4095;
const MAX_VOLUME: u8 = 64;

/// Shape of vibrato and tremolo.
#[rustfmt::skip]
const WAVES: [[i16; 64]; 4] = [
    // Sine
    [
        0, 24, 49, 74, 97, 120, 141, 161, 180, 197, 212, 224, 235, 244, 250, 253,
        255, 253, 250, 244, 235, 224, 212, 197, 180, 161, 141, 120, 97, 74, 49, 24,
        0, -24, -49, -74, -97, -120, -141, -161, -180, -197, -212, -224, -235, -244, -250, -253,
        -255, -253, -250, -244, -235, -224, -212, -197, -180, -161, -141, -120, -97, -74, -49, -24,
    ],
    // Ramp down
    [
        255, 247, 239, 231, 223, 215, 207, 199, 191, 183, 175, 167, 159, 151, 143, 135,
        127, 119, 111, 103, 95, 87, 79, 71, 63, 55, 47, 39, 31, 23, 15, 7,
        -1, -9, -17, -25, -33, -41, -49, -57, -65, -73, -81, -89, -97, -105, -113, -121,
        -129, -137, -145, -153, -161, -169, -177, -185, -193, -201, -209, -217, -225, -233, -241, -249,
    ],
    // Square
    [
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255,
        -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255, -255,
    ],
    // Random
    [
        -26, -251, -198, -46, -96, 198, 168, 228, -49, -153, -236, -174, -37, 61, 187, 120,
        56, -197, 248, -58, -204, 172, 58, 253, -155, 57, 62, -62, 60, -137, -101, -184,
        66, -160, 160, -29, -91, 243, 175, -175, 149, 97, 3, -113, 7, 249, -241, -247,
        110, -180, -139, -20, 246, -86, -80, -134, 219, 117, -143, -226, -166, 120, -47, 29,
    ],
];

/// Factors that make a period 0 to 15 semitones higher, times 65536.
const SEMITONES: [u32; 16] = [
    65536, 61858, 58386, 55109, 52016, 49097, 46341, 43740, 41285, 38968, 36781, 34716, 32768,
    30929, 29193, 27554,
];

/// Samples per second of the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleRate {
    Hz32000 = 32000,
    Hz48000 = 48000,
}

impl SampleRate {
    fn hertz(self) -> f32 {
        self as u32 as f32
    }
}

/// Sound clock of the Amiga, which depends on the television standard. Music is a
/// bit faster and higher on NTSC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    Pal,
    Ntsc,
}

impl Clock {
    fn hertz(self) -> f32 {
        match self {
            Clock::Pal => 7_093_789.0 / 2.0,
            Clock::Ntsc => 7_159_090.5 / 2.0,
        }
    }
}

/// The voices of the music and the effects are more than [`MAX_VOICES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyVoices;

impl core::fmt::Display for TooManyVoices {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "more than {MAX_VOICES} voices")
    }
}

impl core::error::Error for TooManyVoices {}

/// Why a sound effect did not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriggerError {
    /// The voice is not reserved for effects.
    BadVoice,
    /// The instrument does not exist or has no samples.
    BadInstrument,
}

impl core::fmt::Display for TriggerError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            TriggerError::BadVoice => "the voice is not reserved for effects",
            TriggerError::BadInstrument => "the instrument has no samples",
        })
    }
}

impl core::error::Error for TriggerError {}

/// Changes to the voice of a sound effect. Missing values stay as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    /// Starts this instrument, counted from zero.
    pub instrument: Option<u8>,
    /// Pitch as a period of the Amiga sound clock. 428 is a C in the middle.
    pub period: Option<u16>,
    /// Loudness from 0 to 64.
    pub volume: Option<u8>,
}

#[derive(Clone, Debug, Default)]
struct Voice {
    is_active: bool,
    instrument: usize,
    /// Position in the samples.
    index: usize,
    fraction: u32,
    period: u16,
    /// Period of the last note.
    note: u16,
    volume: u8,
    /// Effect for each tick, if any.
    effect: Option<u8>,
    operand: u8,
    last_effect: u8,
    slide_target: u16,
    slide_speed: u8,
    retriggers: u8,
    wave_position: u8,
    vibrato: Wave,
    vibrato_period: u16,
    tremolo: Wave,
    tremolo_volume: u8,
    /// Cell of the current line, for late notes.
    cell: Cell,
}

#[derive(Clone, Debug, Default)]
struct Wave {
    shape: u8,
    speed: u8,
    depth: u8,
}

impl Wave {
    /// Changes the speed and the depth unless they are zero.
    fn set(&mut self, operand: u8) {
        if operand >> 4 != 0 {
            self.speed = operand >> 4;
        }
        if operand & 15 != 0 {
            self.depth = operand & 15;
        }
    }

    /// Next value of the wave times the depth.
    fn next(&self, position: &mut u8) -> i32 {
        let value = WAVES[usize::from(self.shape & 3)][usize::from(*position)];
        *position = (*position + self.speed) & 63;
        i32::from(value) * i32::from(self.depth)
    }
}

impl Voice {
    /// Starts a note. Returns whether there was one.
    #[doc(alias = "triggerNote")]
    fn start(&mut self, cell: Cell, effect: u8, instruments: &[Instrument]) -> bool {
        let slides = matches!(effect, 3 | 5);
        if cell.instrument != 0 && cell.period != 0 && !slides {
            self.rewind();
            self.instrument = usize::from(cell.instrument) - 1;
            self.wave_position = 0;
        }
        if cell.period != 0 {
            self.note = cell.period;
            if slides {
                self.slide_target = cell.period;
            } else {
                if matches!(effect, 4 | 6) {
                    self.vibrato_period = cell.period;
                }
                self.rewind();
                self.period = cell.period;
            }
        }
        if cell.instrument != 0 {
            self.volume = instruments.get(self.instrument).map_or(0, |i| i.volume);
        }
        cell.instrument != 0 || cell.period != 0
    }

    fn rewind(&mut self) {
        self.index = 0;
        self.fraction = 0;
    }

    fn raise_volume(&mut self, amount: u8) {
        self.volume = (self.volume + amount).min(MAX_VOLUME);
    }

    fn lower_volume(&mut self, amount: u8) {
        self.volume = self.volume.saturating_sub(amount);
    }

    fn slide_volume(&mut self) {
        match (self.operand >> 4, self.operand & 15) {
            (0, down) => self.lower_volume(down),
            (up, _) => self.raise_volume(up),
        }
    }

    fn raise_period(&mut self, amount: u8) {
        self.period = self.period.saturating_add(amount.into()).min(MAX_PERIOD);
    }

    fn lower_period(&mut self, amount: u8) {
        self.period = self.period.saturating_sub(amount.into());
    }

    fn slide_to_target(&mut self) {
        let speed = u16::from(self.slide_speed);
        if self.period == self.slide_target {
            self.note = self.period;
        } else if self.period < self.slide_target {
            self.period = self.slide_target.min(self.period + speed);
        } else {
            self.period = self.slide_target.max(self.period.saturating_sub(speed));
        }
    }

    fn vibrate(&mut self) {
        let change = self.vibrato.next(&mut self.wave_position) >> 7;
        let period = i32::from(self.vibrato_period) + change;
        self.period = period.clamp(0, MAX_PERIOD.into()) as u16;
    }
}

/// Plays a module over and over.
///
/// The output is mono or has the left and the right samples in turn.
#[doc(alias = "MOD")]
#[doc(alias = "_mod")]
pub struct Player {
    module: Module,
    /// Copies of the instruments, because effects change them.
    instruments: Vec<Instrument>,
    voices: Vec<Voice>,
    rate: SampleRate,
    clock: Clock,
    is_stereo: bool,
    music_volume: u8,
    effect_volume: u8,
    /// Position in the arrangement and line there.
    position: usize,
    line: usize,
    loop_line: usize,
    loop_count: u8,
    /// Ticks per line and beats per minute.
    speed: u8,
    tempo: u8,
    tick: u32,
    /// Extra ticks for the current line.
    line_delay: u32,
    arpeggio_step: u8,
    /// Samples since the last tick.
    samples: usize,
    has_ended: bool,
}

impl Player {
    /// Prepares a module for stereo output at full volume.
    #[doc(alias = "MODPlay_SetMOD")]
    pub fn new(module: Module, rate: SampleRate, clock: Clock) -> Player {
        let mut player = Player {
            instruments: Vec::new(),
            voices: alloc::vec![Voice::default(); module.voices()],
            module,
            rate,
            clock,
            is_stereo: true,
            music_volume: MAX_VOLUME,
            effect_volume: MAX_VOLUME,
            position: 0,
            line: 0,
            loop_line: 0,
            loop_count: 0,
            speed: 0,
            tempo: 0,
            tick: 0,
            line_delay: 0,
            arpeggio_step: 0,
            samples: 0,
            has_ended: false,
        };
        player.restart();
        player
    }

    /// Goes back to the start and silences all voices.
    #[doc(alias = "MOD_Start")]
    pub fn restart(&mut self) {
        self.instruments = self.module.instruments().to_vec();
        self.voices.fill(Voice::default());
        self.position = 0;
        self.line = 0;
        self.loop_line = 0;
        self.loop_count = 0;
        self.speed = 6;
        self.tempo = 125;
        self.tick = 0;
        self.line_delay = 0;
        self.samples = 0;
        self.has_ended = false;
    }

    pub fn module(&self) -> &Module {
        &self.module
    }

    /// Gives the module back.
    #[doc(alias = "MOD_Free")]
    pub fn into_module(self) -> Module {
        self.module
    }

    pub fn sample_rate(&self) -> SampleRate {
        self.rate
    }

    #[doc(alias = "MODPlay_SetFrequency")]
    pub fn set_sample_rate(&mut self, rate: SampleRate) {
        self.rate = rate;
        self.samples = 0;
    }

    pub fn is_stereo(&self) -> bool {
        self.is_stereo
    }

    #[doc(alias = "MODPlay_SetStereo")]
    pub fn set_stereo(&mut self, is_stereo: bool) {
        self.is_stereo = is_stereo;
    }

    /// Reserves voices for sound effects. They make the music quieter, so that all
    /// voices fit in the output.
    #[doc(alias = "MOD_AllocSFXChannels")]
    #[doc(alias = "MODPlay_AllocSFXChannels")]
    pub fn set_effect_voices(&mut self, count: usize) -> Result<(), TooManyVoices> {
        if count > MAX_VOICES - self.module.voices() {
            return Err(TooManyVoices);
        }
        self.voices
            .resize(self.module.voices() + count, Voice::default());
        Ok(())
    }

    /// Changes a voice for sound effects, counted from zero.
    #[doc(alias = "MOD_TriggerNote")]
    #[doc(alias = "MODPlay_TriggerNote")]
    pub fn trigger(&mut self, voice: usize, trigger: Trigger) -> Result<(), TriggerError> {
        let voice = self.module.voices().checked_add(voice);
        let voice = voice
            .and_then(|voice| self.voices.get_mut(voice))
            .ok_or(TriggerError::BadVoice)?;
        if let Some(instrument) = trigger.instrument.map(usize::from) {
            if self
                .instruments
                .get(instrument)
                .is_none_or(Instrument::is_empty)
            {
                return Err(TriggerError::BadInstrument);
            }
            voice.is_active = true;
            voice.rewind();
            voice.instrument = instrument;
        }
        if let Some(period) = trigger.period {
            voice.period = period;
        }
        if let Some(volume) = trigger.volume {
            voice.volume = volume.min(MAX_VOLUME);
        }
        Ok(())
    }

    /// Sets the loudness of music and sound effects, from 0 to 64.
    #[doc(alias = "MODPlay_SetVolume")]
    pub fn set_volume(&mut self, music: u8, effects: u8) {
        self.music_volume = music.min(MAX_VOLUME);
        self.effect_volume = effects.min(MAX_VOLUME);
    }

    /// Position in the arrangement and the next line there.
    pub fn position(&self) -> (usize, usize) {
        (self.position, self.line)
    }

    /// Whether the music reached its end or jumped since the last call. It goes on
    /// anyway.
    pub fn take_end(&mut self) -> bool {
        core::mem::take(&mut self.has_ended)
    }

    /// Plays the next samples. Returns a bit for each voice of the music that
    /// started a note.
    #[doc(alias = "MOD_Player")]
    #[doc(alias = "mix_mono_16bit")]
    #[doc(alias = "mix_stereo_16bit")]
    pub fn render(&mut self, output: &mut [i16]) -> u32 {
        let channels = if self.is_stereo { 2 } else { 1 };
        output.fill(0);
        let mut started = 0;
        let mut rest = output;
        while rest.len() >= channels {
            let tick_len = (self.rate.hertz() / (f32::from(self.tempo) * 0.4)) as usize;
            let frames = (tick_len - self.samples).min(rest.len() / channels);
            let (part, later) = rest.split_at_mut(frames * channels);
            rest = later;
            self.mix(part);
            self.samples += frames;
            if self.samples == tick_len {
                self.samples = 0;
                started |= self.advance();
            }
        }
        started
    }

    fn mix(&mut self, output: &mut [i16]) {
        let count = self.voices.len();
        // Each doubling of the voices takes one bit.
        let shift = match count {
            0..=2 => 7,
            3..=4 => 6,
            5..=8 => 5,
            9..=16 => 4,
            _ => 3,
        };
        let music_voices = self.module.voices();
        let scale = self.clock.hertz();
        for (at, voice) in self.voices.iter_mut().enumerate() {
            let Some(instrument) = self.instruments.get(voice.instrument) else {
                continue;
            };
            if !voice.is_active || instrument.is_empty() {
                continue;
            }
            let group = if at < music_voices {
                self.music_volume
            } else {
                self.effect_volume
            };
            let volume = (i32::from(voice.volume) * i32::from(group)) >> 6;
            let period = i32::from(voice.period);
            let period = period - period * 2 * i32::from(instrument.finetune) / 256;
            // The fraction has 18 bits at first, like the tables of upstream.
            let step = (scale / period as f32) / self.rate.hertz() * 262_144.0;
            let step = step as u32 >> 2;
            let samples = self.module.samples(instrument);
            if self.is_stereo {
                // Left, right, right, left.
                let side = usize::from(at % 4 == 1 || at % 4 == 2);
                let output = output[side..].iter_mut().step_by(2);
                voice.mix(output, samples, instrument, step, volume, shift + 1);
            } else {
                voice.mix(output.iter_mut(), samples, instrument, step, volume, shift);
            }
        }
    }

    /// Goes to the next tick.
    fn advance(&mut self) -> u32 {
        let mut started = 0;
        self.tick += 1;
        if self.tick >= u32::from(self.speed) + self.line_delay {
            self.line_delay = 0;
            started = self.start_line();
            self.tick = 0;
        }
        started | self.run_effects()
    }

    /// Effects that change something in every tick.
    #[doc(alias = "effect_handler")]
    fn run_effects(&mut self) -> u32 {
        if self.tick == 0 {
            self.arpeggio_step = 0;
            return 0;
        }
        self.arpeggio_step = self.arpeggio_step % 3 + 1;
        let mut started = 0;
        for (at, voice) in self.voices[..self.module.voices()].iter_mut().enumerate() {
            let (high, low) = (voice.operand >> 4, voice.operand & 15);
            match voice.effect {
                Some(0) if voice.operand != 0 => {
                    let semitones = match self.arpeggio_step {
                        1 => high,
                        2 => low,
                        _ => 0,
                    };
                    let factor = SEMITONES[usize::from(semitones)];
                    voice.period = ((u32::from(voice.note) * factor + 0x8000) >> 16) as u16;
                }
                Some(1) => voice.lower_period(voice.operand),
                Some(2) => voice.raise_period(voice.operand),
                Some(3) => voice.slide_to_target(),
                Some(4) => voice.vibrate(),
                Some(5) => {
                    voice.slide_to_target();
                    voice.slide_volume();
                }
                Some(6) => {
                    voice.vibrate();
                    voice.slide_volume();
                }
                Some(7) => {
                    let change = voice.tremolo.next(&mut voice.wave_position) >> 6;
                    let volume = i32::from(voice.tremolo_volume) + change;
                    voice.volume = volume.clamp(0, MAX_VOLUME.into()) as u8;
                }
                Some(10) => voice.slide_volume(),
                Some(14) => match high {
                    9 => {
                        voice.retriggers = voice.retriggers.wrapping_add(1);
                        if voice.retriggers >= low {
                            voice.retriggers = 0;
                            voice.rewind();
                            voice.is_active = true;
                            started |= 1 << at;
                        }
                    }
                    12 if self.tick == low.into() => voice.volume = 0,
                    13 if self.tick == low.into() => {
                        voice.start(voice.cell, 14, &self.instruments);
                        voice.is_active = true;
                        started |= 1 << at;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        started
    }

    /// Starts the notes and effects of the next line.
    #[doc(alias = "process")]
    fn start_line(&mut self) -> u32 {
        let mut started = 0;
        let mut breaks = false;
        let mut repeats = false;
        let cells = self.module.line(self.position, self.line);
        for (at, (voice, cell)) in self.voices.iter_mut().zip(cells).enumerate() {
            let Cell {
                effect,
                mut operand,
                ..
            } = cell;
            let low = operand & 15;
            let was_vibrating = matches!(voice.last_effect, 4 | 6);
            if was_vibrating && !matches!(effect, 4 | 6) {
                voice.period = voice.vibrato_period;
            }
            if voice.last_effect == 7 && effect != 7 {
                voice.volume = voice.tremolo_volume;
            }
            if voice.effect == Some(0) && voice.operand != 0 && (effect != 0 || operand == 0) {
                voice.period = voice.note;
            }
            voice.cell = cell;
            let is_late = effect == 14 && operand >> 4 == 13;
            if !is_late && voice.start(cell, effect, &self.instruments) {
                started |= 1 << at;
                voice.is_active = true;
            }

            voice.effect = None;
            let mut runs = false;
            match effect {
                3 | 5 => {
                    if operand != 0 {
                        voice.slide_speed = operand;
                    }
                    runs = true;
                }
                4 | 6 => {
                    if !was_vibrating {
                        voice.vibrato_period = voice.period;
                    }
                    if effect == 4 {
                        voice.vibrato.set(operand);
                    }
                    runs = true;
                }
                7 => {
                    if voice.last_effect != 7 {
                        voice.tremolo_volume = voice.volume;
                    }
                    voice.tremolo.set(operand);
                    runs = true;
                }
                9 => {
                    let len = self
                        .instruments
                        .get(voice.instrument)
                        .map_or(0, |i| i.len());
                    voice.index = (usize::from(operand) << 8).min(len);
                    voice.fraction = 0;
                }
                11 => {
                    if operand < 128 {
                        self.has_ended = true;
                        self.position = operand.into();
                        self.line = 0;
                        return started;
                    }
                }
                12 => {
                    operand = operand.min(MAX_VOLUME);
                    voice.volume = operand;
                }
                13 => breaks = true,
                14 => match operand >> 4 {
                    1 => voice.lower_period(low),
                    2 => voice.raise_period(low),
                    4 if low < 8 => voice.vibrato.shape = low,
                    5 => {
                        if let Some(instrument) = self.instruments.get_mut(voice.instrument) {
                            instrument.finetune = (low << 4) as i8 >> 4;
                        }
                    }
                    6 if low == 0 => self.loop_line = self.line,
                    6 => {
                        repeats = true;
                        if self.loop_count == 0 {
                            self.loop_count = low;
                        } else {
                            self.loop_count -= 1;
                            repeats = self.loop_count != 0;
                        }
                    }
                    7 if low < 8 => voice.tremolo.shape = low,
                    9 => {
                        voice.retriggers = 0;
                        runs = true;
                    }
                    10 => voice.raise_volume(low),
                    11 => voice.lower_volume(low),
                    12 | 13 => runs = true,
                    14 => self.line_delay = u32::from(self.speed) * u32::from(low),
                    _ => {}
                },
                15 if operand < 32 => self.speed = operand,
                15 => self.tempo = operand,
                _ => runs = true,
            }
            if runs {
                voice.effect = Some(effect);
                voice.operand = operand;
            }
            voice.last_effect = effect;
        }

        if repeats && !breaks {
            self.line = self.loop_line;
            return started;
        }
        self.line += 1;
        if breaks || self.line == LINES {
            self.line = 0;
            self.position += 1;
            self.loop_line = 0;
            self.loop_count = 0;
        }
        if self.position >= self.module.arrangement().len() {
            self.has_ended = true;
            self.position = 0;
            self.line = 0;
        }
        started
    }
}

impl Voice {
    /// Adds the voice to the output.
    fn mix<'a>(
        &mut self,
        output: impl Iterator<Item = &'a mut i16>,
        samples: &[u8],
        instrument: &Instrument,
        step: u32,
        volume: i32,
        shift: u32,
    ) {
        let end = instrument.repeat.as_ref().map_or(samples.len(), |r| r.end);
        for out in output {
            let sample = samples.get(self.index).map_or(0, |&s| i32::from(s as i8));
            let mixed = i32::from(*out) + (((sample * volume) >> 6) << shift);
            *out = mixed.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
            self.fraction += step & 0xffff;
            self.index += (step >> 16) as usize + (self.fraction >> 16) as usize;
            self.fraction &= 0xffff;
            if self.index >= end {
                let Some(repeat) = &instrument.repeat else {
                    // An instrument without a note continues here.
                    self.index = end - 1;
                    self.fraction = 0;
                    self.is_active = false;
                    break;
                };
                self.index = repeat.start + (self.index - repeat.start) % repeat.len();
            }
        }
    }
}
