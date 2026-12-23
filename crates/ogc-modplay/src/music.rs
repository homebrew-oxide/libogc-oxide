// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2002,2003, Christian Nowak <chnowak@web.de>
// SPDX-FileCopyrightText: Modified by Francisco Muñoz 'Hermes' MAY 2008

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};

use ogc::hw::interrupt::IrqCell;
use ogc::sync::{Mutex, MutexGuard, WaitQueue};
use ogc::thread::{Builder, JoinHandle, Priority};
use ogc_aesnd::{Event, Format, Sound, Voice};

use crate::Player;

/// 16-bit samples that are rendered at a time.
const BUFFER_LEN: usize = 2880;

/// All voices of the mixer are in use, or it does not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoVoice;

impl core::fmt::Display for NoVoice {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the mixer has no free voice")
    }
}

impl core::error::Error for NoVoice {}

struct Shared {
    player: Mutex<Player>,
    /// Sound that plays after the current one.
    next: IrqCell<Option<Sound>>,
    room: WaitQueue,
    is_paused: AtomicBool,
    pauses_at_end: AtomicBool,
    is_stopping: AtomicBool,
}

impl Shared {
    fn render(&self) -> Sound {
        let mut samples = [0; BUFFER_LEN];
        let mut player = self.player.lock();
        if !self.is_paused.load(Ordering::Relaxed) {
            player.render(&mut samples);
            if player.take_end() && self.pauses_at_end.load(Ordering::Relaxed) {
                self.is_paused.store(true, Ordering::Relaxed);
            }
        }
        let format = if player.is_stereo() {
            Format::Stereo16
        } else {
            Format::Mono16
        };
        let samples = samples.iter().flat_map(|s| s.to_be_bytes()).collect();
        Sound {
            is_looped: true,
            ..Sound::new(samples, format, player.sample_rate() as u32 as f32)
        }
    }

    fn is_stopping(&self) -> bool {
        self.is_stopping.load(Ordering::Relaxed)
    }
}

/// Music that a voice of `ogc_aesnd` plays while a thread renders it.
///
/// Start `ogc_aesnd` first. The music ends when this is dropped.
#[doc(alias = "MODPlay")]
#[doc(alias = "_modplay")]
pub struct Music {
    shared: Arc<Shared>,
    voice: Option<Voice>,
    thread: Option<JoinHandle<()>>,
}

impl Music {
    /// Plays from where the player is.
    #[doc(alias = "MODPlay_Init")]
    #[doc(alias = "MODPlay_Start")]
    pub fn start(player: Player) -> Result<Music, NoVoice> {
        let voice = Voice::allocate().ok_or(NoVoice)?;
        let shared = Arc::new(Shared {
            player: Mutex::new(player),
            next: IrqCell::new(None),
            room: WaitQueue::new(),
            is_paused: AtomicBool::new(false),
            pauses_at_end: AtomicBool::new(false),
            is_stopping: AtomicBool::new(false),
        });
        voice.set_stream(true);
        voice.set_callback({
            let shared = shared.clone();
            move |voice, event| {
                if event != Event::Drained {
                    return;
                }
                if let Some(next) = shared.next.with(Option::take) {
                    voice.set_format(next.format);
                    voice.set_frequency(next.frequency);
                    voice.set_samples(next.samples);
                    shared.room.signal();
                }
            }
        });
        voice.play(shared.render());
        let thread = Builder::new().priority(Priority::from_lwp(80)).spawn({
            let shared = shared.clone();
            move || run(&shared)
        });
        Ok(Music {
            shared,
            voice: Some(voice),
            thread: Some(thread),
        })
    }

    /// Access to the player, for example to trigger sound effects. Changes are
    /// heard after what is rendered already, which is up to 60 ms in stereo at
    /// 48 kHz.
    pub fn player(&self) -> MutexGuard<'_, Player> {
        self.shared.player.lock()
    }

    /// Pauses or continues music and sound effects.
    #[doc(alias = "MODPlay_Pause")]
    pub fn set_paused(&self, is_paused: bool) {
        self.shared.is_paused.store(is_paused, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.shared.is_paused.load(Ordering::Relaxed)
    }

    /// Whether the music pauses when it reaches its end or jumps. Otherwise it
    /// plays over and over.
    pub fn set_pause_at_end(&self, pauses: bool) {
        self.shared.pauses_at_end.store(pauses, Ordering::Relaxed);
    }

    /// Ends the music and gives the player back.
    #[doc(alias = "MODPlay_Stop")]
    #[doc(alias = "MODPlay_Unload")]
    pub fn stop(self) -> Player {
        let shared = self.shared.clone();
        drop(self);
        let shared = Arc::into_inner(shared).expect("the thread and the voice are gone");
        shared.player.into_inner()
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        drop(self.voice.take());
        self.shared.is_stopping.store(true, Ordering::Relaxed);
        self.shared.room.signal();
        if let Some(thread) = self.thread.take() {
            thread.join();
        }
    }
}

fn run(shared: &Shared) {
    loop {
        shared
            .room
            .wait_until(|| shared.is_stopping() || shared.next.with(|next| next.is_none()));
        if shared.is_stopping() {
            return;
        }
        let sound = shared.render();
        shared.next.with(|next| *next = Some(sound));
    }
}
