// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.
// SPDX-FileCopyrightText: Low Level MAD Library Implementation for the GameCube By Daniel "nForce" Bloemendal

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use ogc::sync::WaitQueue;
use ogc::thread::{Builder, JoinHandle, Priority};
use ogc_asnd::{Format, Samples, Sound, Voice, Volume};

use crate::frame::Frame;
use crate::stream::{GUARD_LEN, Stream};
use crate::synth::{Pcm, Synth};

/// Bytes to read at a time.
const INPUT_LEN: usize = 32768;

/// Bytes of samples to collect before the voice gets them.
const OUTPUT_LEN: usize = 16384;

const STACK_LEN: usize = 32768;

struct Shared {
    voice: Voice,
    /// Wakes the thread when the voice may have room.
    room: WaitQueue,
    is_stopping: AtomicBool,
    is_playing: AtomicBool,
}

impl Shared {
    fn is_stopping(&self) -> bool {
        self.is_stopping.load(Ordering::Relaxed)
    }

    /// Gives samples to the voice as soon as it has room.
    fn queue(&self, samples: &[u8], sample_rate: u32) -> Samples {
        let samples = Samples::copy_of(samples);
        self.room
            .wait_until(|| self.is_stopping() || self.voice.has_room());
        if !self.is_stopping() {
            self.voice.set_pitch(sample_rate);
            // This fails only when someone else stopped the voice.
            let _ = self.voice.queue(samples.clone());
        }
        samples
    }
}

/// Plays a stream with a voice of `ogc_asnd` while a thread decodes it.
///
/// Start `ogc_asnd` first and turn its pause off. The sound ends when this is
/// dropped.
#[doc(alias = "MP3Player_Init")]
pub struct Player {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Plays what `read` puts into its buffer. It returns the number of bytes, and 0
    /// at the end. `filter` can change each frame before it turns into sound.
    ///
    /// The sound starts at full volume. To start with another one, pause `ogc_asnd`
    /// until [`set_volume`](Self::set_volume) is done.
    #[doc(alias = "MP3Player_PlayFile")]
    pub fn play(
        voice: Voice,
        read: impl FnMut(&mut [u8]) -> usize + Send + 'static,
        filter: impl FnMut(&Stream<'_>, &mut Frame) + Send + 'static,
    ) -> Player {
        let shared = Arc::new(Shared {
            voice,
            room: WaitQueue::new(),
            is_stopping: AtomicBool::new(false),
            is_playing: AtomicBool::new(true),
        });
        // A moment of silence, so that the voice counts as used.
        let silence = Samples::copy_of(&[0; 32]);
        voice.play_fed(Sound::new(silence, Format::Stereo16, 48000), {
            let shared = shared.clone();
            move |_| shared.room.signal()
        });
        let thread = Builder::new()
            .priority(Priority::from_lwp(80))
            .stack_size(STACK_LEN)
            .spawn({
                let shared = shared.clone();
                move || {
                    run(&shared, read, filter);
                    shared.voice.stop();
                    shared.is_playing.store(false, Ordering::Relaxed);
                }
            });
        Player {
            shared,
            thread: Some(thread),
        }
    }

    /// Same as [`play`](Self::play) with a stream in memory.
    #[doc(alias = "MP3Player_PlayBuffer")]
    pub fn play_data(
        voice: Voice,
        data: impl AsRef<[u8]> + Send + 'static,
        filter: impl FnMut(&Stream<'_>, &mut Frame) + Send + 'static,
    ) -> Player {
        let mut at = 0;
        let read = move |buffer: &mut [u8]| {
            let rest = &data.as_ref()[at..];
            let len = rest.len().min(buffer.len());
            buffer[..len].copy_from_slice(&rest[..len]);
            at += len;
            len
        };
        Player::play(voice, read, filter)
    }

    /// Whether the end was not heard yet.
    #[doc(alias = "MP3Player_IsPlaying")]
    pub fn is_playing(&self) -> bool {
        self.shared.is_playing.load(Ordering::Relaxed)
    }

    #[doc(alias = "MP3Player_Volume")]
    pub fn set_volume(&self, volume: u8) {
        self.shared.voice.set_volume(Volume::both(volume));
    }

    /// Ends the sound. Dropping the player does the same.
    #[doc(alias = "MP3Player_Stop")]
    pub fn stop(self) {}
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.is_stopping.store(true, Ordering::Relaxed);
        self.shared.room.signal();
        if let Some(thread) = self.thread.take() {
            thread.join();
        }
    }
}

fn run(
    shared: &Shared,
    mut read: impl FnMut(&mut [u8]) -> usize,
    mut filter: impl FnMut(&Stream<'_>, &mut Frame),
) {
    let mut stream = Stream::new(Vec::new());
    let mut frame = Frame::new();
    let mut synth = Synth::new();
    let mut input = vec![0; INPUT_LEN];
    let mut output = Vec::with_capacity(OUTPUT_LEN + 1152 * 4);
    let mut sample_rate = 0;
    let mut last = None;
    let mut is_at_end = false;

    while !shared.is_stopping() {
        match frame.decode(&mut stream) {
            Ok(()) => {
                filter(&stream, &mut frame);
                let pcm = synth.render(&frame);
                sample_rate = pcm.sample_rate();
                interleave(pcm, &mut output);
                if output.len() >= OUTPUT_LEN {
                    last = Some(shared.queue(&output, sample_rate));
                    output.clear();
                }
            }
            Err(error) if error.is_recoverable() => {}
            Err(_) if is_at_end => break,
            Err(_) => match read(&mut input) {
                0 => {
                    is_at_end = true;
                    stream.push(&[0; GUARD_LEN]);
                }
                len => stream.push(&input[..len]),
            },
        }
    }
    if !output.is_empty() {
        last = Some(shared.queue(&output, sample_rate));
    }
    if let Some(last) = last {
        shared
            .room
            .wait_until(|| shared.is_stopping() || !shared.voice.uses(&last));
    }
}

/// Adds 16-bit stereo. Mono goes to both sides.
fn interleave(pcm: &Pcm, output: &mut Vec<u8>) {
    let left = pcm.channel(Pcm::LEFT).unwrap_or_default();
    let right = pcm.channel(Pcm::RIGHT).unwrap_or(left);
    for (left, right) in left.iter().zip(right) {
        output.extend(left.to_i16().to_be_bytes());
        output.extend(right.to_i16().to_be_bytes());
    }
}
