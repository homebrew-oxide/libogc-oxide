// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Voices and the talk with the program on the signal processor.
//!
//! The program reads the samples of a voice from a ring with two halves. When it
//! left one half, the next samples go there. For every block of output it gets
//! the parameters of one voice after the other and returns them with the new
//! position. At the end it writes the mixed block to main memory.

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::ops::Range;
use core::time::Duration;

use crate::Voice;

/// Number of voices.
#[doc(alias = "MAX_VOICES")]
pub const VOICES: usize = 32;
/// Size of a block of output in bytes.
#[doc(alias = "SND_BUFFERSIZE")]
pub const BLOCK_LEN: usize = 384;
/// Samples per second of the output.
#[doc(alias = "DSP_DEFAULT_FREQ")]
pub const SAMPLE_RATE: f32 = if cfg!(feature = "wii") {
    48000.0
} else {
    54_000_000.0 / 1124.0
};

/// Size of the parameters of a voice in bytes.
pub const PARAMETERS_LEN: usize = 64;
/// Half of the ring of a voice in bytes. This is enough for a block of 16-bit
/// stereo at 144 kHz.
#[doc(alias = "DSP_STREAMBUFFER_SIZE")]
const HALF_LEN: usize = 1152;
/// Size of the ring of a voice in bytes.
pub const RING_LEN: usize = HALF_LEN * 2;

const FLAG_PAUSE: u32 = 0x0000_0008;
const FLAG_RUNNING: u32 = 0x4000_0000;

/// The program has 24 bits with a sign for the delay.
const MAX_DELAY: u32 = 0x7f_ffff;

/// Mails to the program on the signal processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Mail {
    /// Clear the mix and add a voice.
    First = 0xface_0010,
    /// Add a voice to the mix.
    Next = 0xface_0020,
    /// The next mail is the address of the parameters.
    Parameters = 0xface_0080,
    /// Write the mix to main memory.
    Output = 0xface_0100,
    /// End the program.
    End = 0xface_dead,
}

/// Layout of samples. Stereo samples start with the left one, and 16-bit samples
/// are in big endian order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Format {
    #[default]
    #[doc(alias = "VOICE_MONO8")]
    Mono8 = 0,
    #[doc(alias = "VOICE_STEREO8")]
    Stereo8 = 1,
    #[doc(alias = "VOICE_MONO16")]
    Mono16 = 2,
    #[doc(alias = "VOICE_STEREO16")]
    Stereo16 = 3,
    #[doc(alias = "VOICE_MONO8_UNSIGNED")]
    MonoU8 = 4,
    #[doc(alias = "VOICE_STEREO8_UNSIGNED")]
    StereoU8 = 5,
    #[doc(alias = "VOICE_MONO16_UNSIGNED")]
    MonoU16 = 6,
    #[doc(alias = "VOICE_STEREO16_UNSIGNED")]
    StereoU16 = 7,
}

impl Format {
    /// The program counts in bytes or in 16-bit units.
    const fn unit_shift(self) -> u32 {
        self as u32 >> 1 & 1
    }
}

/// Loudness of the two channels. 256 plays samples as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    pub left: u16,
    pub right: u16,
}

impl Volume {
    /// Plays samples as they are.
    pub const FULL: Volume = Volume::both(0x100);

    /// The same loudness for both channels.
    pub const fn both(volume: u16) -> Volume {
        Volume {
            left: volume,
            right: volume,
        }
    }

    const fn to_word(self) -> u32 {
        (self.left as u32) << 16 | self.right as u32
    }
}

/// Samples and how to play them.
#[derive(Clone, Debug)]
pub struct Sound {
    pub samples: Arc<[u8]>,
    pub format: Format,
    /// Samples per second, up to 144000.
    pub frequency: f32,
    /// Silence before the first sample, at most 174 seconds.
    pub delay: Duration,
    /// Starts again at the end.
    pub is_looped: bool,
}

/// What happened to a voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The sound is over, or this callback just stopped the voice.
    #[doc(alias = "VOICE_STATE_STOPPED")]
    Stopped,
    /// The next 2 ms of the voice are about to be mixed.
    #[doc(alias = "VOICE_STATE_RUNNING")]
    Mixing,
    /// All samples of a stream were taken. This is the time for
    /// [`Voice::set_samples`].
    #[doc(alias = "VOICE_STATE_STREAM")]
    Drained,
}

/// Function that gets the events of a voice.
pub type Callback = Box<dyn FnMut(&Voice, Event) + Send>;

/// Fixed point number of samples to go on per output sample.
fn ratio(frequency: f32) -> u32 {
    (65536.0 * (frequency / SAMPLE_RATE) + 0.5) as u32
}

fn delay_samples(delay: Duration) -> u32 {
    (delay.as_micros() * 48 / 1000).min(u128::from(MAX_DELAY)) as u32
}

#[derive(Default)]
pub struct Channel {
    is_used: bool,
    is_stopped: bool,
    is_paused: bool,
    is_looped: bool,
    is_stream: bool,
    format: Format,
    ratio: u32,
    volume: u32,
    delay: u32,
    /// The delay changed since the program got it.
    has_new_delay: bool,
    samples: Arc<[u8]>,
    /// Bytes that went to the ring.
    taken: usize,
    /// Samples were asked for the ring.
    is_filled: bool,
    /// The ring has samples.
    is_running: bool,
    /// The last half that was filled got no samples.
    is_silent: bool,
    /// Position of the program in the ring, and the one before.
    position: u32,
    earlier: u32,
    /// State of the sample decoder, for the program.
    decoder: [u16; 3],
    /// Fraction of a sample, for the program.
    counter: u16,
    /// Last sample of both channels, for the program.
    last: u32,
    /// The program has parameters of this sound.
    is_mixing: bool,
    /// Tells sounds of the same voice apart.
    id: u32,
    /// Tells who reserved the voice.
    owner: u32,
    has_callback: bool,
    /// Missing while it runs.
    callback: Option<Callback>,
}

impl Sound {
    /// Sound without a delay that plays once.
    pub fn new(samples: Arc<[u8]>, format: Format, frequency: f32) -> Sound {
        Sound {
            samples,
            format,
            frequency,
            delay: Duration::ZERO,
            is_looped: false,
        }
    }
}

impl Channel {
    fn is_drained(&self) -> bool {
        self.taken >= self.samples.len()
    }

    /// Starts over with an empty ring.
    fn clear_ring(&mut self) {
        self.is_filled = false;
        self.is_running = false;
        self.is_silent = false;
        self.position = 0;
        self.decoder = [0; 3];
        self.counter = 0;
    }

    /// Parameters for the program, in 32-bit words.
    fn parameters(&self, output: u32, ring: u32) -> [u32; PARAMETERS_LEN / 4] {
        let shift = self.format.unit_shift();
        let start = ring >> shift;
        let last = start + (RING_LEN as u32 >> shift) - 1;
        let mut flags = self.format as u32;
        if self.is_running {
            flags |= FLAG_RUNNING;
        }
        if self.is_paused {
            flags |= FLAG_PAUSE;
        }
        let pair = |high: u16, low: u16| u32::from(high) << 16 | u32::from(low);
        let [yn1, yn2, scale] = self.decoder;
        let mut words = [0; PARAMETERS_LEN / 4];
        words[..11].copy_from_slice(&[
            output,
            start,
            last,
            start.wrapping_add(self.position),
            pair(yn1, yn2),
            pair(scale, (self.ratio >> 16) as u16),
            pair(self.ratio as u16, self.counter),
            self.last,
            self.volume,
            self.delay,
            flags,
        ]);
        words
    }

    /// Goes on with what the program did.
    fn update(&mut self, parameters: &[u32; PARAMETERS_LEN / 4]) {
        let start = parameters[1];
        self.position = parameters[3].wrapping_sub(start);
        self.decoder = [
            (parameters[4] >> 16) as u16,
            parameters[4] as u16,
            (parameters[5] >> 16) as u16,
        ];
        self.counter = parameters[6] as u16;
        self.last = parameters[7];
        if !self.has_new_delay {
            self.delay = parameters[9];
        }
    }

    /// Part of the ring that needs samples.
    fn due(&mut self) -> Option<Range<usize>> {
        if !self.is_filled {
            self.is_filled = true;
            self.earlier = 0;
            return Some(0..RING_LEN);
        }
        let middle = HALF_LEN as u32 >> self.format.unit_shift();
        let earlier = core::mem::replace(&mut self.earlier, self.position);
        if self.position < earlier {
            Some(HALF_LEN..RING_LEN)
        } else if earlier < middle && self.position >= middle {
            Some(0..HALF_LEN)
        } else {
            None
        }
    }

    /// Copies the next samples. The rest of `target` becomes zero.
    fn read(&mut self, target: &mut [u8]) {
        let mut filled = 0;
        loop {
            let rest = self.samples.get(self.taken..).unwrap_or_default();
            let len = rest.len().min(target.len() - filled);
            target[filled..filled + len].copy_from_slice(&rest[..len]);
            filled += len;
            self.taken += len;
            // Streams get other samples instead.
            let is_repeated = self.is_looped && !self.is_stream && !self.samples.is_empty();
            if filled == target.len() || !is_repeated {
                break;
            }
            self.taken = 0;
        }
        target[filled..].fill(0);
        self.is_silent = filled == 0;
    }
}

/// What to do after the program returned the parameters of a voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mixed {
    pub voice: usize,
    /// The voice is a stream that needs samples.
    pub is_drained: bool,
}

/// All voices and the progress of the current block.
pub struct Mixer {
    channels: [Channel; VOICES],
    /// Addresses of the rings.
    rings: u32,
    /// Voice that the program works on.
    current: Option<usize>,
    /// First voice that did not have its turn yet.
    following: usize,
    /// The mix already has a voice.
    has_voice: bool,
    output: u32,
    last_id: u32,
}

impl Mixer {
    /// `rings` is the address of [`VOICES`] rings, one after the other.
    pub fn new(rings: u32) -> Mixer {
        Mixer {
            channels: core::array::from_fn(|_| Channel::default()),
            rings,
            current: None,
            following: 0,
            has_voice: false,
            output: 0,
            last_id: 0,
        }
    }

    pub fn ring_address(&self, voice: usize) -> u32 {
        self.rings + (voice * RING_LEN) as u32
    }

    /// Starts a block.
    pub fn begin(&mut self, output: u32) {
        self.output = output;
        self.current = None;
        self.following = 0;
        self.has_voice = false;
    }

    /// Voice that has the next turn.
    pub fn next_voice(&mut self) -> Option<usize> {
        let voice = (self.following..VOICES).find(|&at| {
            let channel = &self.channels[at];
            channel.is_used && !channel.is_stopped
        })?;
        self.following = voice + 1;
        Some(voice)
    }

    /// Parameters of a voice for the program, unless the voice stopped.
    pub fn hand_over(&mut self, voice: usize) -> Option<(Mail, [u8; PARAMETERS_LEN])> {
        let ring = self.ring_address(voice);
        let channel = &mut self.channels[voice];
        if !channel.is_used || channel.is_stopped {
            return None;
        }
        channel.is_mixing = true;
        channel.has_new_delay = false;
        let words = channel.parameters(self.output, ring);
        let mut parameters = [0; PARAMETERS_LEN];
        for (bytes, word) in parameters.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *bytes = word.to_be_bytes();
        }
        self.current = Some(voice);
        let is_first = !core::mem::replace(&mut self.has_voice, true);
        Some((if is_first { Mail::First } else { Mail::Next }, parameters))
    }

    /// Whether the mix has something to write.
    pub fn has_voice(&self) -> bool {
        self.has_voice
    }

    /// Takes the parameters back from the program. Returns `None` when the program
    /// wrote the block instead.
    pub fn take_back(&mut self, parameters: &[u8; PARAMETERS_LEN]) -> Option<Mixed> {
        let voice = self.current.take()?;
        let channel = &mut self.channels[voice];
        if core::mem::take(&mut channel.is_mixing) {
            let (words, _) = parameters.as_chunks::<4>();
            channel.update(&core::array::from_fn(|i| u32::from_be_bytes(words[i])));
        }
        Some(Mixed {
            voice,
            is_drained: channel.is_used
                && !channel.is_stopped
                && channel.is_stream
                && channel.is_drained(),
        })
    }

    /// Tells which part of the ring needs samples now. Fill it with
    /// [`read`](Self::read). The second value tells whether the voice stopped,
    /// because all its samples were played or the callback of a stream wants it.
    pub fn refill(&mut self, mixed: Mixed) -> (Option<Range<usize>>, bool) {
        let channel = &mut self.channels[mixed.voice];
        if !channel.is_used {
            return (None, false);
        }
        if channel.is_drained() && channel.is_looped {
            channel.taken = 0;
        }
        let due = channel.due();
        if due.is_some() && channel.is_silent && channel.is_drained() {
            channel.is_stopped = true;
            channel.clear_ring();
            return (None, true);
        }
        // Voices that were stopped before the callback ran do not count as drained.
        (due, channel.is_stopped && mixed.is_drained)
    }

    /// Copies the next samples of a voice for its ring. Returns a number for
    /// [`set_running`](Self::set_running).
    pub fn read(&mut self, voice: usize, target: &mut [u8]) -> u32 {
        self.channels[voice].read(target);
        self.channels[voice].id
    }

    /// The first samples arrived in the ring.
    pub fn set_running(&mut self, voice: usize, id: u32) {
        let channel = &mut self.channels[voice];
        if channel.id == id && channel.is_filled {
            channel.is_running = true;
        }
    }

    fn next_id(&mut self) -> u32 {
        self.last_id = self.last_id.wrapping_add(1);
        self.last_id
    }

    /// Reserves a voice.
    pub fn allocate(&mut self, owner: u32) -> Option<usize> {
        let voice = self.channels.iter().position(|channel| !channel.is_used)?;
        self.channels[voice] = Channel {
            is_used: true,
            is_stopped: true,
            volume: Volume::FULL.to_word(),
            ratio: 0x1_0000,
            owner,
            ..Channel::default()
        };
        Some(voice)
    }

    pub fn is_owner(&self, voice: usize, owner: u32) -> bool {
        self.channels[voice].is_used && self.channels[voice].owner == owner
    }

    /// Gives a voice back and returns what it did.
    pub fn free(&mut self, voice: usize) -> Channel {
        core::mem::take(&mut self.channels[voice])
    }

    /// Plays a sound and returns the earlier samples.
    pub fn play(&mut self, voice: usize, sound: Sound) -> Arc<[u8]> {
        let id = self.next_id();
        let channel = &mut self.channels[voice];
        channel.format = sound.format;
        channel.ratio = ratio(sound.frequency);
        channel.delay = delay_samples(sound.delay);
        channel.is_looped = sound.is_looped;
        channel.is_stopped = false;
        channel.is_mixing = false;
        channel.id = id;
        channel.clear_ring();
        self.set_samples(voice, sound.samples)
    }

    pub fn set_samples(&mut self, voice: usize, samples: Arc<[u8]>) -> Arc<[u8]> {
        let channel = &mut self.channels[voice];
        channel.taken = 0;
        core::mem::replace(&mut channel.samples, samples)
    }

    pub fn set_format(&mut self, voice: usize, format: Format) {
        let id = self.next_id();
        let channel = &mut self.channels[voice];
        let earlier = core::mem::replace(&mut channel.format, format);
        if earlier.unit_shift() != format.unit_shift() {
            // The position in the ring has another unit now.
            channel.clear_ring();
            channel.is_mixing = false;
            channel.id = id;
        }
    }

    pub fn set_frequency(&mut self, voice: usize, frequency: f32) {
        self.channels[voice].ratio = ratio(frequency);
    }

    pub fn set_volume(&mut self, voice: usize, volume: Volume) {
        self.channels[voice].volume = volume.to_word();
    }

    pub fn set_delay(&mut self, voice: usize, delay: Duration) {
        let channel = &mut self.channels[voice];
        channel.delay = delay_samples(delay);
        channel.has_new_delay = true;
    }

    pub fn set_stream(&mut self, voice: usize, is_stream: bool) {
        self.channels[voice].is_stream = is_stream;
    }

    pub fn set_looped(&mut self, voice: usize, is_looped: bool) {
        self.channels[voice].is_looped = is_looped;
    }

    pub fn set_paused(&mut self, voice: usize, is_paused: bool) {
        self.channels[voice].is_paused = is_paused;
    }

    pub fn set_stopped(&mut self, voice: usize, is_stopped: bool) {
        self.channels[voice].is_stopped = is_stopped;
    }

    pub fn is_stopped(&self, voice: usize) -> bool {
        self.channels[voice].is_stopped
    }

    /// Sets the callback and returns the earlier one.
    pub fn set_callback(&mut self, voice: usize, callback: Option<Callback>) -> Option<Callback> {
        let channel = &mut self.channels[voice];
        channel.has_callback = callback.is_some();
        core::mem::replace(&mut channel.callback, callback)
    }

    /// Takes the callback to run it, with the owner of the voice. Give it back
    /// with [`return_callback`](Self::return_callback).
    pub fn take_callback(&mut self, voice: usize) -> Option<(u32, Callback)> {
        let channel = &mut self.channels[voice];
        Some((channel.owner, channel.callback.take()?))
    }

    /// Takes a callback back after it ran. Returns it when it is not needed
    /// anymore.
    pub fn return_callback(&mut self, voice: usize, callback: Callback) -> Option<Callback> {
        let channel = &mut self.channels[voice];
        if channel.has_callback && channel.callback.is_none() {
            channel.callback = Some(callback);
            return None;
        }
        Some(callback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const RINGS: u32 = 0x1_0000;

    /// Stands in for the program and the rings.
    struct Player {
        mixer: Mixer,
        rings: Vec<u8>,
        drained: usize,
        stopped: usize,
    }

    impl Player {
        fn new() -> Player {
            Player {
                mixer: Mixer::new(RINGS),
                rings: alloc::vec![0xee; RING_LEN * VOICES],
                drained: 0,
                stopped: 0,
            }
        }

        /// Plays a voice as the program does, but returns the bytes that it reads.
        fn run(&self, parameters: &mut [u8; PARAMETERS_LEN]) -> Vec<u8> {
            let word = |i: usize| u32::from_be_bytes(parameters[i * 4..][..4].try_into().unwrap());
            let (start, last, mut at) = (word(1), word(2), word(3));
            let (mut delay, flags) = (word(9), word(10));
            let ratio = (word(5) & 0xffff) << 16 | word(6) >> 16;
            let mut counter = word(6) & 0xffff;
            let mut heard = Vec::new();
            if flags & FLAG_RUNNING != 0 && flags & FLAG_PAUSE == 0 {
                let unit = if flags & 2 != 0 { 2 } else { 1 };
                for _ in 0..BLOCK_LEN / 4 {
                    if delay != 0 {
                        delay -= 1;
                        continue;
                    }
                    counter += ratio;
                    for _ in 0..(counter >> 16) * (1 + (flags & 1)) {
                        let from = (at * unit - RINGS) as usize;
                        heard.extend(&self.rings[from..from + unit as usize]);
                        at = if at == last { start } else { at + 1 };
                    }
                    counter &= 0xffff;
                }
            }
            for (i, value) in [
                (3, at),
                (6, word(6) & 0xffff_0000 | counter),
                (9, delay),
                (10, flags | 0x0010_0000),
            ] {
                parameters[i * 4..][..4].copy_from_slice(&value.to_be_bytes());
            }
            heard
        }

        /// Mixes a block and returns the bytes of the first voice in it.
        fn mix(&mut self, more: &mut dyn FnMut(&mut Mixer, usize)) -> Vec<u8> {
            let mut all = Vec::new();
            self.mixer.begin(0x4000);
            while let Some(voice) = self.mixer.next_voice() {
                let is_first = !self.mixer.has_voice();
                let (mail, mut parameters) = self.mixer.hand_over(voice).unwrap();
                assert_eq!(mail == Mail::First, is_first);
                let heard = self.run(&mut parameters);
                if is_first {
                    all = heard;
                }
                let mixed = self.mixer.take_back(&parameters).unwrap();
                assert_eq!(mixed.voice, voice);
                if mixed.is_drained {
                    self.drained += 1;
                    more(&mut self.mixer, voice);
                }
                let (due, is_over) = self.mixer.refill(mixed);
                self.stopped += usize::from(is_over);
                if let Some(part) = due {
                    let ring = &mut self.rings[voice * RING_LEN..][..RING_LEN];
                    let id = self.mixer.read(voice, &mut ring[part]);
                    self.mixer.set_running(voice, id);
                }
            }
            assert_eq!(self.mixer.take_back(&[0; PARAMETERS_LEN]), None);
            all
        }

        fn mix_all(&mut self, blocks: usize) -> Vec<u8> {
            (0..blocks).flat_map(|_| self.mix(&mut |_, _| {})).collect()
        }
    }

    /// Bytes without a zero, so that silence is visible.
    fn samples(len: usize) -> Arc<[u8]> {
        (0..len).map(|i| (i % 251) as u8 + 1).collect()
    }

    fn sound(len: usize, format: Format) -> Sound {
        Sound::new(samples(len), format, SAMPLE_RATE)
    }

    #[test]
    fn parameters_have_the_layout_of_the_program() {
        let mut mixer = Mixer::new(RINGS);
        assert_eq!(mixer.allocate(1), Some(0));
        assert_eq!(mixer.allocate(2), Some(1));
        let mut sound = sound(5000, Format::StereoU16);
        sound.frequency = SAMPLE_RATE * 1.5;
        sound.delay = Duration::from_millis(3);
        mixer.play(1, sound);
        mixer.set_volume(1, Volume { left: 1, right: 2 });
        mixer.begin(0x1234_5678);
        assert_eq!(mixer.next_voice(), Some(1));
        let (mail, parameters) = mixer.hand_over(1).unwrap();
        assert_eq!(mail, Mail::First);
        let words: Vec<u32> = parameters
            .chunks(4)
            .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
            .collect();
        let start = (RINGS + 2304) / 2;
        let expected = [
            0x1234_5678,
            start,
            start + 1151,
            start,
            0,
            1,
            0x8000_0000,
            0,
            0x1_0002,
            144,
            7,
        ];
        assert_eq!(words[..11], expected);
        assert!(words[11..].iter().all(|&word| word == 0));
        assert_eq!(mixer.next_voice(), None);
    }

    #[test]
    fn sounds_play_to_their_end() {
        for (len, format) in [
            (100, Format::Mono8),
            (1152, Format::MonoU8),
            (2304, Format::Stereo16),
            (5000, Format::Mono16),
            (30_000, Format::StereoU16),
        ] {
            let mut player = Player::new();
            player.mixer.allocate(1).unwrap();
            let sound = sound(len, format);
            player.mixer.play(0, sound.clone());
            let heard = player.mix_all(200);
            assert_eq!(heard[..len], sound.samples[..]);
            assert!(heard[len..].iter().all(|&byte| byte == 0));
            assert!(heard.len() < len + 2 * RING_LEN);
            assert_eq!(player.stopped, 1);
            assert!(player.mixer.is_stopped(0));
        }
    }

    #[test]
    fn loops_have_no_gap() {
        let mut player = Player::new();
        player.mixer.allocate(1).unwrap();
        let mut sound = sound(1000, Format::Mono16);
        sound.is_looped = true;
        player.mixer.play(0, sound.clone());
        let heard = player.mix_all(100);
        assert!(heard.len() > 15_000);
        let expected = sound.samples.iter().cycle();
        assert!(heard.iter().eq(expected.take(heard.len())));
        assert_eq!((player.stopped, player.drained), (0, 0));
        player.mixer.set_samples(0, Arc::default());
        player.mix_all(100);
    }

    #[test]
    fn streams_ask_for_samples() {
        let mut player = Player::new();
        player.mixer.allocate(1).unwrap();
        let all = samples(HALF_LEN * 10);
        let mut parts = all.chunks(HALF_LEN * 2).map(Arc::<[u8]>::from);
        let first = Sound::new(parts.next().unwrap(), Format::Stereo16, SAMPLE_RATE);
        player.mixer.set_stream(0, true);
        player.mixer.play(0, first);
        let mut heard = Vec::new();
        for _ in 0..60 {
            heard.extend(player.mix(&mut |mixer, voice| {
                if let Some(part) = parts.next() {
                    mixer.set_samples(voice, part);
                }
            }));
        }
        assert_eq!(heard[..all.len()], all[..]);
        assert!(player.drained > 5);
        assert_eq!(player.stopped, 1);
    }

    #[test]
    fn callbacks_of_streams_can_stop_them() {
        let mut player = Player::new();
        player.mixer.allocate(1).unwrap();
        player.mixer.set_stream(0, true);
        player.mixer.play(0, sound(100, Format::Mono8));
        for _ in 0..5 {
            player.mix(&mut |mixer, voice| mixer.set_stopped(voice, true));
        }
        assert_eq!((player.drained, player.stopped), (1, 1));
        // The program stops this one itself.
        player.mixer.play(0, sound(100, Format::Mono8));
        player.mixer.begin(0);
        player.mixer.next_voice();
        let (_, parameters) = player.mixer.hand_over(0).unwrap();
        player.mixer.set_stopped(0, true);
        let mixed = player.mixer.take_back(&parameters).unwrap();
        assert_eq!(player.mixer.refill(mixed), (Some(0..RING_LEN), false));
    }

    #[test]
    fn delays_pauses_and_stops_hold_a_voice() {
        let mut player = Player::new();
        player.mixer.allocate(1).unwrap();
        let mut sound = sound(9000, Format::Stereo16);
        sound.delay = Duration::from_millis(4);
        player.mixer.play(0, sound.clone());
        // One block to fill the ring and two for the delay.
        assert!(player.mix_all(3).is_empty());
        let mut heard = player.mix_all(2);
        assert_eq!(heard.len(), 2 * BLOCK_LEN);
        player.mixer.set_paused(0, true);
        assert!(player.mix_all(3).is_empty());
        player.mixer.set_paused(0, false);
        player.mixer.set_stopped(0, true);
        assert!(player.mix_all(3).is_empty());
        player.mixer.set_stopped(0, false);
        heard.extend(player.mix_all(3));
        assert_eq!(heard[..], sound.samples[..5 * BLOCK_LEN]);
    }

    #[test]
    fn changes_during_the_mix_win() {
        let mut player = Player::new();
        player.mixer.allocate(1).unwrap();
        player.mixer.play(0, sound(9000, Format::Stereo16));
        player.mix_all(3);
        let mixer = &mut player.mixer;
        mixer.begin(0);
        mixer.next_voice();
        let (_, parameters) = mixer.hand_over(0).unwrap();
        let id = mixer.channels[0].id;
        mixer.set_delay(0, Duration::from_millis(1));
        mixer.play(0, sound(100, Format::Mono8));
        let mixed = mixer.take_back(&parameters).unwrap();
        assert!(!mixed.is_drained);
        assert_eq!(mixer.channels[0].position, 0);
        assert_eq!(mixer.refill(mixed), (Some(0..RING_LEN), false));
        // Samples of the earlier sound arrive late.
        mixer.set_running(0, id);
        assert!(!mixer.channels[0].is_running);
        mixer.free(0);
        assert_eq!(mixer.refill(mixed), (None, false));
        assert!(mixer.hand_over(0).is_none());
        assert!(!mixer.is_owner(0, 1));
    }

    #[test]
    fn callbacks_are_replaced_while_they_run() {
        let mut mixer = Mixer::new(RINGS);
        mixer.allocate(7).unwrap();
        let callback = || Some(Box::new(|_: &Voice, _| {}) as Callback);
        mixer.set_callback(0, callback());
        let (owner, running) = mixer.take_callback(0).unwrap();
        assert_eq!(owner, 7);
        assert!(mixer.take_callback(0).is_none());
        assert!(mixer.return_callback(0, running).is_none());
        let (_, running) = mixer.take_callback(0).unwrap();
        mixer.set_callback(0, callback());
        assert!(mixer.return_callback(0, running).is_some());
        let (_, running) = mixer.take_callback(0).unwrap();
        mixer.set_callback(0, None);
        assert!(mixer.return_callback(0, running).is_some());
    }

    #[test]
    fn all_voices_can_be_used() {
        let mut mixer = Mixer::new(RINGS);
        for voice in 0..VOICES {
            assert_eq!(mixer.allocate(voice as u32), Some(voice));
        }
        assert_eq!(mixer.allocate(0), None);
        mixer.free(5);
        assert_eq!(mixer.allocate(0), Some(5));
    }

    #[test]
    fn odd_frequencies_are_harmless() {
        assert_eq!(ratio(SAMPLE_RATE), 0x1_0000);
        assert_eq!(ratio(f32::NAN), 0);
        assert_eq!(ratio(-1.0), 0);
        assert_eq!(ratio(f32::INFINITY), u32::MAX);
    }
}
