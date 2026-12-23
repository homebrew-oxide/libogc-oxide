// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Memory from which the signal processor reads samples. That is main memory on
//! the Wii and audio memory on the GameCube.

use core::ops::Range;

use crate::mixer::{Mixer, RING_LEN, VOICES};

#[cfg(feature = "wii")]
mod console {
    use super::*;
    use ogc_hw::cache;
    use ogc_hw::dma::DmaBuf;

    pub struct Rings(DmaBuf);

    impl Rings {
        /// Takes the memory and returns its address too.
        pub fn new() -> Option<(Rings, u32)> {
            let memory = DmaBuf::zeroed(RING_LEN * VOICES);
            let address = memory.physical();
            Some((Rings(memory), address))
        }

        pub fn fill(&mut self, mixer: &mut Mixer, voice: usize, part: Range<usize>) {
            let ring = &mut self.0[voice * RING_LEN..][..RING_LEN];
            let part = &mut ring[part];
            let id = mixer.read(voice, part);
            cache::flush_slice(part);
            mixer.set_running(voice, id);
        }

        pub fn is_busy(&self) -> bool {
            false
        }

        pub fn free(self) {}
    }
}

#[cfg(not(feature = "wii"))]
mod console {
    use super::*;
    use crate::with_engine;
    use alloc::vec::Vec;
    use ogc::aram::{self, Priority, Transfer};
    use ogc_hw::dma::DmaBuf;

    const PIECE: usize = RING_LEN / 2;

    pub struct Rings {
        spare: Vec<DmaBuf>,
        transfers: usize,
    }

    impl Rings {
        /// Takes the memory and returns its address too.
        pub fn new() -> Option<(Rings, u32)> {
            let address = aram::alloc((RING_LEN * VOICES) as u32)?;
            let rings = Rings {
                spare: Vec::new(),
                transfers: 0,
            };
            Some((rings, address))
        }

        pub fn fill(&mut self, mixer: &mut Mixer, voice: usize, part: Range<usize>) {
            let end = part.end;
            for start in part.step_by(PIECE) {
                let mut piece = self.spare.pop().unwrap_or_else(|| DmaBuf::zeroed(PIECE));
                let id = mixer.read(voice, &mut piece);
                self.transfers += 1;
                let address = mixer.ring_address(voice) + start as u32;
                Transfer::to_aram(address, piece)
                    .priority(Priority::High)
                    .then(move |piece| {
                        with_engine(|e| {
                            e.rings.spare.push(piece);
                            e.rings.transfers -= 1;
                            if start + PIECE == end {
                                e.mixer.set_running(voice, id);
                            }
                        });
                    });
            }
        }

        /// Whether samples are on their way.
        pub fn is_busy(&self) -> bool {
            self.transfers != 0
        }

        pub fn free(self) {
            aram::free();
        }
    }
}

pub use console::Rings;
