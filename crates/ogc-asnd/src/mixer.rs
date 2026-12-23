// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2008 Hermes <www.entuwii.net>

//! Voices and the talk with the program on the signal processor.
//!
//! For every block of output the program gets the parameters of one voice after
//! the other. After each voice it returns the parameters with the new position,
//! and at the end it writes the mixed block to main memory.

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::time::Duration;

use ogc_hw::dma::DmaBuf;

use crate::Voice;

/// Number of voices.
#[doc(alias = "MAX_SND_VOICES")]
pub const VOICES: usize = 16;
/// Samples per second of the output.
#[doc(alias = "ASND_GetAudioRate")]
#[doc(alias = "SND_GetAudioRate")]
#[doc(alias = "INIT_RATE_48000")]
pub const SAMPLE_RATE: u32 = 48000;
/// Samples that are mixed at a time.
#[doc(alias = "ASND_GetSamplesPerTick")]
#[doc(alias = "SND_GetSamplesPerTick")]
pub const SAMPLES_PER_BLOCK: u32 = 1024;
/// Highest pitch in Hz.
pub const MAX_PITCH: u32 = 144_000;

/// Size of the parameters of a voice in bytes.
pub const PARAMETERS_LEN: usize = 64;

const FLAG_LOOP: u32 = 1 << 8;
const FLAG_PAUSE: u32 = 1 << 9;

/// The program has 24 bits with a sign for the delay.
const MAX_DELAY: u32 = 0x7f_ffff;

/// Mails to the program on the signal processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Mail {
    /// Clear the mix and add a voice.
    First = 0x111,
    /// The next mail is the address of the parameters.
    Parameters = 0x123,
    /// Add a voice to the mix.
    Next = 0x222,
    /// Write the mix to main memory.
    Output = 0x666,
    /// End the program.
    End = 0x999,
}

/// Layout of samples. Stereo samples start with the left one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Format {
    /// Signed bytes.
    #[default]
    #[doc(alias = "VOICE_MONO_8BIT")]
    Mono8 = 0,
    /// Signed 16-bit samples in big endian order.
    #[doc(alias = "VOICE_MONO_16BIT")]
    #[doc(alias = "VOICE_MONO_16BIT_BE")]
    Mono16 = 1,
    /// Signed bytes.
    #[doc(alias = "VOICE_STEREO_8BIT")]
    Stereo8 = 2,
    /// Signed 16-bit samples in big endian order.
    #[doc(alias = "VOICE_STEREO_16BIT")]
    #[doc(alias = "VOICE_STEREO_16BIT_BE")]
    Stereo16 = 3,
    /// Unsigned bytes.
    #[doc(alias = "VOICE_MONO_8BIT_U")]
    MonoU8 = 4,
    /// Signed 16-bit samples in little endian order.
    #[doc(alias = "VOICE_MONO_16BIT_LE")]
    Mono16Le = 5,
    /// Unsigned bytes.
    #[doc(alias = "VOICE_STEREO_8BIT_U")]
    StereoU8 = 6,
    /// Signed 16-bit samples in little endian order.
    #[doc(alias = "VOICE_STEREO_16BIT_LE")]
    Stereo16Le = 7,
}

impl Format {
    /// Bytes from one sample to the next, for all channels.
    pub const fn frame_len(self) -> usize {
        match self {
            Format::Mono8 | Format::MonoU8 => 1,
            Format::Mono16 | Format::Mono16Le | Format::Stereo8 | Format::StereoU8 => 2,
            Format::Stereo16 | Format::Stereo16Le => 4,
        }
    }
}

/// Loudness of the two channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub left: u8,
    pub right: u8,
}

impl Volume {
    #[doc(alias = "MIN_VOLUME")]
    pub const MIN: Volume = Volume::both(0);
    #[doc(alias = "MID_VOLUME")]
    pub const MID: Volume = Volume::both(127);
    #[doc(alias = "MAX_VOLUME")]
    pub const MAX: Volume = Volume::both(255);

    /// The same loudness for both channels.
    pub const fn both(volume: u8) -> Volume {
        Volume {
            left: volume,
            right: volume,
        }
    }

    fn to_word(self) -> u32 {
        u32::from(self.left) << 16 | u32::from(self.right)
    }
}

/// Samples that the signal processor can read. Clones share the memory.
#[derive(Clone, Debug)]
pub struct Samples(Arc<DmaBuf>);

impl Samples {
    /// Copies the samples.
    pub fn copy_of(samples: &[u8]) -> Samples {
        DmaBuf::copy_of(samples).into()
    }

    /// Whether both are clones of the same samples.
    pub fn is_same(&self, other: &Samples) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn start(&self) -> u32 {
        self.0.physical()
    }

    fn end(&self) -> u32 {
        self.0.physical() + self.0.len() as u32
    }
}

impl From<DmaBuf> for Samples {
    fn from(samples: DmaBuf) -> Self {
        samples.flush();
        Samples(Arc::new(samples))
    }
}

/// Samples and how to play them.
#[derive(Clone, Debug)]
pub struct Sound {
    pub samples: Samples,
    pub format: Format,
    /// Samples per second, up to [`MAX_PITCH`]. More than 48000 cost more time on
    /// the signal processor.
    pub pitch: u32,
    /// Silence before the first sample, at most 174 seconds.
    pub delay: Duration,
    pub volume: Volume,
}

impl Sound {
    /// Sound without a delay at full volume.
    pub fn new(samples: Samples, format: Format, pitch: u32) -> Sound {
        Sound {
            samples,
            format,
            pitch,
            delay: Duration::ZERO,
            volume: Volume::MAX,
        }
    }
}

/// What a voice is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    #[doc(alias = "SND_UNUSED")]
    Unused,
    #[doc(alias = "SND_WORKING")]
    Playing,
    #[doc(alias = "SND_WAITING")]
    Paused,
}

/// Why samples were not queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// The voice plays nothing.
    #[doc(alias = "SND_INVALID")]
    Unused,
    /// Other samples wait already, or the voice repeats its samples.
    #[doc(alias = "SND_BUSY")]
    Busy,
}

impl core::fmt::Display for QueueError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            QueueError::Unused => "the voice is not in use",
            QueueError::Busy => "other samples wait already",
        })
    }
}

impl core::error::Error for QueueError {}

/// Function that brings the next samples of a voice.
#[doc(alias = "ASNDVoiceCallback")]
pub type Feeder = Box<dyn FnMut(Voice) + Send>;

/// How a voice goes on after its samples.
pub enum Mode {
    Once,
    Loop,
    Feed(Feeder),
}

#[derive(Default)]
pub struct Channel {
    is_used: bool,
    is_paused: bool,
    is_looped: bool,
    is_fed: bool,
    /// Missing while it runs.
    feeder: Option<Feeder>,
    format: Format,
    pitch: u32,
    volume: u32,
    delay: u32,
    current: Option<Samples>,
    next: Option<Samples>,
    /// Physical address of the next sample.
    position: u32,
    /// Last sample of both channels, for the program.
    last: u32,
    /// Fraction of a sample, for the program.
    counter: u32,
    blocks: u32,
    /// The program has parameters of this sound.
    is_mixing: bool,
    /// The program knows about the next samples.
    knows_next: bool,
    /// Tells sounds of the same voice apart.
    id: u32,
}

impl Channel {
    fn new(sound: Sound, mode: Mode, id: u32) -> Channel {
        let (is_looped, feeder) = match mode {
            Mode::Once => (false, None),
            Mode::Loop => (true, None),
            Mode::Feed(feeder) => (false, Some(feeder)),
        };
        let delay = sound.delay.as_micros() * u128::from(SAMPLE_RATE) / 1_000_000;
        Channel {
            is_used: true,
            is_looped,
            is_fed: feeder.is_some(),
            feeder,
            format: sound.format,
            pitch: sound.pitch.clamp(1, MAX_PITCH),
            volume: sound.volume.to_word(),
            delay: delay.min(u128::from(MAX_DELAY)) as u32,
            position: sound.samples.start(),
            current: Some(sound.samples),
            id,
            ..Channel::default()
        }
    }

    /// What is left of a voice that ended, which is how long it played.
    fn unused(&self) -> Channel {
        Channel {
            blocks: self.blocks,
            ..Channel::default()
        }
    }

    /// Parameters for the program, in 32-bit words.
    fn parameters(&self, output: u32) -> [u32; PARAMETERS_LEN / 4] {
        let next = if self.is_looped {
            &self.current
        } else {
            &self.next
        };
        let range = |samples: &Option<Samples>| {
            samples
                .as_ref()
                .map_or((0, 0), |samples| (samples.start(), samples.end()))
        };
        let (next_start, next_end) = range(next);
        let (start, end) = range(&self.current);
        let mut flags = self.format as u32;
        if self.is_used {
            flags |= (self.format.frame_len() as u32) << 16;
        }
        if self.is_looped {
            flags |= FLAG_LOOP;
        }
        if self.is_paused {
            flags |= FLAG_PAUSE;
        }
        [
            output,
            self.delay,
            flags,
            self.position,
            end,
            self.pitch,
            self.last,
            self.counter,
            self.volume,
            next_start,
            next_end,
            self.volume,
            start,
            0,
            0,
            0,
        ]
    }

    /// Goes on with what the program did.
    fn update(&mut self, parameters: &[u32; PARAMETERS_LEN / 4]) {
        self.delay = parameters[1];
        self.position = parameters[3];
        self.last = parameters[6];
        self.counter = parameters[7];
        if self.knows_next && parameters[9] == 0 {
            self.current = self.next.take();
        }
        let is_over = self.position == 0
            || self
                .current
                .as_ref()
                .is_none_or(|samples| self.position >= samples.end());
        if is_over {
            if !self.is_looped {
                self.current = self.next.take();
            }
            self.position = self.current.as_ref().map_or(0, Samples::start);
        }
        if self.current.is_none() {
            if !self.is_fed {
                *self = self.unused();
            }
        } else if self.delay == 0 && !self.is_paused {
            self.blocks = self.blocks.wrapping_add(1);
        }
    }
}

/// What the program is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// Waits for the next block, or did not start yet.
    Idle,
    Voice(usize),
    Output,
}

/// All voices and the progress of the current block.
pub struct Mixer {
    channels: [Channel; VOICES],
    turn: Turn,
    output: u32,
    /// Samples that the program may be reading.
    reading: [Option<Samples>; 2],
    last_id: u32,
}

impl Mixer {
    pub const fn new() -> Mixer {
        const UNUSED: Channel = Channel {
            is_used: false,
            is_paused: false,
            is_looped: false,
            is_fed: false,
            feeder: None,
            format: Format::Mono8,
            pitch: 0,
            volume: 0,
            delay: 0,
            current: None,
            next: None,
            position: 0,
            last: 0,
            counter: 0,
            blocks: 0,
            is_mixing: false,
            knows_next: false,
            id: 0,
        };
        Mixer {
            channels: [UNUSED; VOICES],
            turn: Turn::Idle,
            output: 0,
            reading: [None, None],
            last_id: 0,
        }
    }

    /// Whether the program waits for the next block.
    pub fn is_idle(&self) -> bool {
        self.turn == Turn::Idle
    }

    /// Starts a block. The first voice always takes part, because its mail clears
    /// the mix.
    pub fn begin(&mut self, output: u32) -> (Mail, [u8; PARAMETERS_LEN]) {
        self.output = output;
        (Mail::First, self.hand_over(0))
    }

    /// Takes the parameters back from the program and tells what comes next.
    /// Returns `None` when the block is complete.
    pub fn advance(
        &mut self,
        parameters: &[u8; PARAMETERS_LEN],
    ) -> Option<(Mail, Option<[u8; PARAMETERS_LEN]>)> {
        let Turn::Voice(at) = self.turn else {
            self.turn = Turn::Idle;
            return None;
        };
        self.reading = [None, None];
        let channel = &mut self.channels[at];
        if core::mem::take(&mut channel.is_mixing) {
            let (words, _) = parameters.as_chunks::<4>();
            let words: [u32; PARAMETERS_LEN / 4] =
                core::array::from_fn(|i| u32::from_be_bytes(words[i]));
            channel.update(&words);
        }
        Some(match self.following() {
            Some(next) => (Mail::Next, Some(self.hand_over(next))),
            None => {
                self.turn = Turn::Output;
                (Mail::Output, None)
            }
        })
    }

    fn hand_over(&mut self, at: usize) -> [u8; PARAMETERS_LEN] {
        self.turn = Turn::Voice(at);
        let channel = &mut self.channels[at];
        channel.is_mixing = true;
        channel.knows_next = channel.next.is_some();
        self.reading = [channel.current.clone(), channel.next.clone()];
        let words = channel.parameters(self.output);
        let mut parameters = [0; PARAMETERS_LEN];
        for (bytes, word) in parameters.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *bytes = word.to_be_bytes();
        }
        parameters
    }

    /// Next voice of this block.
    fn following(&self) -> Option<usize> {
        let first = match self.turn {
            Turn::Idle => 0,
            Turn::Voice(at) => at + 1,
            Turn::Output => return None,
        };
        (first..VOICES).find(|&at| self.channels[at].is_used)
    }

    /// Takes the feeder of the next voice when that voice has room for samples.
    /// Give it back with [`return_feeder`](Self::return_feeder).
    pub fn take_feeder(&mut self) -> Option<(usize, u32, Feeder)> {
        let at = match self.turn {
            Turn::Idle => 0,
            _ => self.following()?,
        };
        let channel = &mut self.channels[at];
        if channel.next.is_some() {
            return None;
        }
        Some((at, channel.id, channel.feeder.take()?))
    }

    /// Takes a feeder back after it ran. Returns it when its sound is gone.
    pub fn return_feeder(&mut self, at: usize, id: u32, feeder: Feeder) -> Option<Feeder> {
        let channel = &mut self.channels[at];
        if !channel.is_used || channel.id != id {
            return Some(feeder);
        }
        channel.feeder.replace(feeder)
    }

    /// Plays a sound and returns what the voice did before.
    pub fn play(&mut self, at: usize, sound: Sound, mode: Mode) -> Channel {
        self.last_id = self.last_id.wrapping_add(1);
        let channel = Channel::new(sound, mode, self.last_id);
        core::mem::replace(&mut self.channels[at], channel)
    }

    /// Stops a voice and returns what it did before.
    pub fn stop(&mut self, at: usize) -> Channel {
        let unused = self.channels[at].unused();
        core::mem::replace(&mut self.channels[at], unused)
    }

    pub fn queue(&mut self, at: usize, samples: Samples) -> Result<(), QueueError> {
        let channel = &mut self.channels[at];
        if !channel.is_used {
            return Err(QueueError::Unused);
        }
        if channel.next.is_some() || channel.is_looped {
            return Err(QueueError::Busy);
        }
        channel.next = Some(samples);
        Ok(())
    }

    pub fn has_room(&self, at: usize) -> bool {
        let channel = &self.channels[at];
        channel.current.is_none() || channel.next.is_none() && !channel.is_looped
    }

    pub fn uses(&self, at: usize, samples: &Samples) -> bool {
        let channel = &self.channels[at];
        [&channel.current, &channel.next]
            .into_iter()
            .flatten()
            .any(|used| used.is_same(samples))
    }

    pub fn set_paused(&mut self, at: usize, is_paused: bool) {
        self.channels[at].is_paused = is_paused;
    }

    pub fn set_volume(&mut self, at: usize, volume: Volume) {
        self.channels[at].volume = volume.to_word();
    }

    pub fn set_pitch(&mut self, at: usize, pitch: u32) {
        self.channels[at].pitch = pitch.clamp(1, MAX_PITCH);
    }

    pub fn status(&self, at: usize) -> Status {
        match &self.channels[at] {
            Channel { is_used: false, .. } => Status::Unused,
            Channel {
                is_paused: true, ..
            } => Status::Paused,
            _ => Status::Playing,
        }
    }

    /// Samples of output since the voice started.
    pub fn samples_played(&self, at: usize) -> u32 {
        self.channels[at].blocks.wrapping_mul(SAMPLES_PER_BLOCK)
    }

    /// Finds a free voice. The first one comes last.
    pub fn first_unused(&self) -> Option<usize> {
        (1..VOICES)
            .chain([0])
            .find(|&at| !self.channels[at].is_used)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Position arithmetic of the program for one voice.
    fn run(parameters: &mut [u8; PARAMETERS_LEN]) {
        let mut words: [u32; PARAMETERS_LEN / 4] = core::array::from_fn(|i| {
            u32::from_be_bytes(parameters[i * 4..i * 4 + 4].try_into().unwrap())
        });
        fn change(words: &mut [u32]) {
            (words[3], words[4]) = (words[9], words[10]);
            if words[2] & FLAG_LOOP == 0 {
                (words[9], words[10]) = (0, 0);
            }
        }
        if words[2] & FLAG_PAUSE != 0 {
            return;
        }
        if words[3] == 0 {
            change(&mut words);
        }
        if words[3] != 0 {
            let silent = words[1].min(SAMPLES_PER_BLOCK);
            words[1] -= silent;
            for _ in silent..SAMPLES_PER_BLOCK {
                words[7] += words[5];
                while words[7] >= SAMPLE_RATE && words[3] != 0 {
                    words[7] -= SAMPLE_RATE;
                    words[3] += words[2] >> 16;
                    if words[3] >= words[4] {
                        change(&mut words);
                    }
                }
            }
        }
        for (bytes, word) in parameters.chunks_mut(4).zip(words) {
            bytes.copy_from_slice(&word.to_be_bytes());
        }
    }

    /// Mixes a block and returns the voices that took part.
    fn mix(mixer: &mut Mixer) -> alloc::vec::Vec<usize> {
        let mut voices = alloc::vec![];
        let (mail, mut parameters) = mixer.begin(0x1000);
        assert_eq!(mail, Mail::First);
        loop {
            let Turn::Voice(at) = mixer.turn else {
                panic!("no voice")
            };
            voices.push(at);
            assert_eq!(parameters[..4], 0x1000_u32.to_be_bytes());
            run(&mut parameters);
            match mixer.advance(&parameters) {
                Some((Mail::Next, Some(next))) => parameters = next,
                step => {
                    assert_eq!(step, Some((Mail::Output, None)));
                    break;
                }
            }
        }
        assert!(!mixer.is_idle());
        assert_eq!(mixer.advance(&parameters), None);
        assert!(mixer.is_idle());
        voices
    }

    fn sound(frames: usize) -> Sound {
        let samples = Samples::copy_of(&alloc::vec![0; frames * 4]);
        Sound::new(samples, Format::Stereo16, SAMPLE_RATE)
    }

    #[test]
    fn parameters_have_the_layout_of_the_program() {
        let mut mixer = Mixer::new();
        let mut sound = sound(100);
        sound.volume = Volume { left: 1, right: 2 };
        sound.delay = Duration::from_millis(10);
        sound.pitch = 1_000_000;
        let (start, end) = (sound.samples.start(), sound.samples.end());
        assert_eq!(end - start, 400);
        let next = Samples::copy_of(&[0; 32]);
        mixer.play(0, sound, Mode::Once);
        mixer.queue(0, next.clone()).unwrap();
        let (_, parameters) = mixer.begin(0x1234);
        let words: alloc::vec::Vec<u32> = parameters
            .chunks(4)
            .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
            .collect();
        let expected = [
            0x1234,
            480,
            0x4_0003,
            start,
            end,
            MAX_PITCH,
            0,
            0,
            0x1_0002,
            next.start(),
            next.end(),
            0x1_0002,
            start,
        ];
        assert_eq!(words[..13], expected);
    }

    #[test]
    fn sounds_end_after_their_samples() {
        let mut mixer = Mixer::new();
        assert_eq!(mix(&mut mixer), [0]);
        assert_eq!(mixer.first_unused(), Some(1));
        mixer.play(5, sound(3000), Mode::Once);
        assert_eq!(mixer.status(5), Status::Playing);
        assert_eq!(mix(&mut mixer), [0, 5]);
        assert_eq!(mix(&mut mixer), [0, 5]);
        assert_eq!(mixer.samples_played(5), 2048);
        assert_eq!(mix(&mut mixer), [0, 5]);
        assert_eq!(mixer.status(5), Status::Unused);
        assert_eq!(mix(&mut mixer), [0]);
        assert_eq!(mixer.samples_played(5), 2048);
        mixer.stop(5);
        assert_eq!(mixer.samples_played(5), 2048);
        mixer.play(5, sound(1), Mode::Once);
        assert_eq!(mixer.samples_played(5), 0);
    }

    #[test]
    fn delays_and_pauses_do_not_count() {
        let mut mixer = Mixer::new();
        let mut sound = sound(2000);
        sound.delay = Duration::from_millis(30);
        mixer.play(1, sound, Mode::Once);
        mix(&mut mixer);
        assert_eq!(mixer.samples_played(1), 0);
        mix(&mut mixer);
        assert_eq!(mixer.samples_played(1), 1024);
        mixer.set_paused(1, true);
        assert_eq!(mixer.status(1), Status::Paused);
        mix(&mut mixer);
        assert_eq!(mixer.samples_played(1), 1024);
        mixer.set_paused(1, false);
        mix(&mut mixer);
        assert_eq!(mixer.samples_played(1), 2048);
    }

    #[test]
    fn queued_samples_follow() {
        let mut mixer = Mixer::new();
        let first = sound(1500);
        let second = Samples::copy_of(&[0; 4000]);
        assert_eq!(mixer.queue(2, second.clone()), Err(QueueError::Unused));
        mixer.play(2, first.clone(), Mode::Once);
        assert!(mixer.has_room(2));
        mixer.queue(2, second.clone()).unwrap();
        assert!(!mixer.has_room(2));
        assert_eq!(mixer.queue(2, second.clone()), Err(QueueError::Busy));
        mix(&mut mixer);
        assert!(mixer.uses(2, &first.samples) && mixer.uses(2, &second));
        mix(&mut mixer);
        assert!(!mixer.uses(2, &first.samples) && mixer.uses(2, &second));
        assert!(mixer.has_room(2));
        assert_eq!(mixer.channels[2].position, second.start() + 548 * 4);
        mix(&mut mixer);
        assert_eq!(mixer.status(2), Status::Unused);
    }

    #[test]
    fn samples_queued_during_the_mix_are_kept() {
        let mut mixer = Mixer::new();
        mixer.play(0, sound(100), Mode::Once);
        let (_, mut parameters) = mixer.begin(0);
        let late = Samples::copy_of(&[0; 8000]);
        mixer.queue(0, late.clone()).unwrap();
        mixer.set_volume(0, Volume::MID);
        run(&mut parameters);
        mixer.advance(&parameters);
        let channel = &mixer.channels[0];
        assert_eq!(channel.position, late.start());
        assert_eq!(channel.volume, 0x7f_007f);
        assert!(channel.next.is_none());
    }

    #[test]
    fn loops_repeat() {
        let mut mixer = Mixer::new();
        let sound = sound(1000);
        mixer.play(3, sound.clone(), Mode::Loop);
        assert!(!mixer.has_room(3));
        assert_eq!(mixer.queue(3, sound.samples.clone()), Err(QueueError::Busy));
        for i in 1..50 {
            mix(&mut mixer);
            assert_eq!(
                mixer.channels[3].position,
                sound.samples.start() + i * 1024 % 1000 * 4
            );
        }
    }

    #[test]
    fn changes_during_the_mix_win() {
        let mut mixer = Mixer::new();
        mixer.play(0, sound(5000), Mode::Once);
        let (_, mut parameters) = mixer.begin(0);
        let other = sound(5000);
        mixer.play(0, other.clone(), Mode::Once);
        assert!(mixer.reading[0].is_some());
        run(&mut parameters);
        mixer.advance(&parameters);
        assert_eq!(mixer.channels[0].position, other.samples.start());
        assert_eq!(mixer.samples_played(0), 0);
        mixer.advance(&parameters);
        mixer.begin(0);
        mixer.stop(0);
        mixer.advance(&parameters);
        assert_eq!(mixer.status(0), Status::Unused);
        assert!(mixer.reading[0].is_none());
    }

    #[test]
    fn feeders_run_while_there_is_room() {
        let mut mixer = Mixer::new();
        mixer.play(4, sound(1500), Mode::Feed(Box::new(|_| {})));
        assert!(mixer.take_feeder().is_none());
        let (_, mut parameters) = mixer.begin(0);
        let (at, id, feeder) = mixer.take_feeder().unwrap();
        assert_eq!(at, 4);
        assert!(mixer.take_feeder().is_none());
        assert!(mixer.return_feeder(at, id, feeder).is_none());
        run(&mut parameters);
        mixer.advance(&parameters);
        mixer.advance(&parameters);
        mixer.advance(&parameters);
        // Nothing came, but the voice waits for more.
        mix(&mut mixer);
        mix(&mut mixer);
        assert_eq!(mixer.status(4), Status::Playing);
        mixer.queue(4, Samples::copy_of(&[0; 8000])).unwrap();
        mixer.begin(0);
        assert!(mixer.take_feeder().is_none());
        mixer.play(4, sound(1500), Mode::Feed(Box::new(|_| {})));
        let (at, id, feeder) = mixer.take_feeder().unwrap();
        mixer.play(4, sound(1500), Mode::Once);
        assert!(mixer.return_feeder(at, id, feeder).is_some());
    }

    #[test]
    fn voice_zero_is_the_last_choice() {
        let mut mixer = Mixer::new();
        for at in (1..VOICES).chain([0]) {
            assert_eq!(mixer.first_unused(), Some(at));
            mixer.play(at, sound(1), Mode::Loop);
        }
        assert_eq!(mixer.first_unused(), None);
    }
}
