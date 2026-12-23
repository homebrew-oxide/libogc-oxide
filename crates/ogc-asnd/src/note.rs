// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2008 Hermes <www.entuwii.net>

//! Notes and their frequencies.

/// Note, counted in semitones from the C of octave 0.
#[doc(alias = "NOTE")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Note(pub u8);

/// Frequencies of an octave relative to its C, times 10000.
const RATIOS: [u32; 12] = [
    10000, 10594, 11224, 11891, 12598, 13346, 14140, 14980, 15871, 16814, 17813, 18872,
];

impl Note {
    #[doc(alias = "NOTE_C")]
    #[doc(alias = "NOTE_DO")]
    pub const C: Note = Note(0);
    #[doc(alias = "NOTE_Cs")]
    #[doc(alias = "NOTE_Db")]
    #[doc(alias = "NOTE_DOs")]
    #[doc(alias = "NOTE_REb")]
    pub const C_SHARP: Note = Note(1);
    #[doc(alias = "NOTE_D")]
    #[doc(alias = "NOTE_RE")]
    pub const D: Note = Note(2);
    #[doc(alias = "NOTE_Ds")]
    #[doc(alias = "NOTE_Eb")]
    #[doc(alias = "NOTE_REs")]
    #[doc(alias = "NOTE_MIb")]
    pub const D_SHARP: Note = Note(3);
    #[doc(alias = "NOTE_E")]
    #[doc(alias = "NOTE_MI")]
    pub const E: Note = Note(4);
    #[doc(alias = "NOTE_F")]
    #[doc(alias = "NOTE_FA")]
    pub const F: Note = Note(5);
    #[doc(alias = "NOTE_Fs")]
    #[doc(alias = "NOTE_Gb")]
    #[doc(alias = "NOTE_FAs")]
    #[doc(alias = "NOTE_SOLb")]
    pub const F_SHARP: Note = Note(6);
    #[doc(alias = "NOTE_G")]
    #[doc(alias = "NOTE_SOL")]
    pub const G: Note = Note(7);
    #[doc(alias = "NOTE_Gs")]
    #[doc(alias = "NOTE_Ab")]
    #[doc(alias = "NOTE_SOLs")]
    #[doc(alias = "NOTE_LAb")]
    pub const G_SHARP: Note = Note(8);
    #[doc(alias = "NOTE_A")]
    #[doc(alias = "NOTE_LA")]
    pub const A: Note = Note(9);
    #[doc(alias = "NOTE_As")]
    #[doc(alias = "NOTE_Bb")]
    #[doc(alias = "NOTE_LAs")]
    #[doc(alias = "NOTE_SIb")]
    pub const A_SHARP: Note = Note(10);
    #[doc(alias = "NOTE_B")]
    #[doc(alias = "NOTE_SI")]
    pub const B: Note = Note(11);

    /// The same note `octave` octaves higher. Stops at the highest one.
    pub const fn octave(self, octave: u8) -> Note {
        Note(self.0.saturating_add(octave.saturating_mul(12)))
    }

    /// Pitch in Hz that turns samples of `base_note`, recorded at `base_pitch`,
    /// into this note.
    #[doc(alias = "ANote2Freq")]
    #[doc(alias = "Note2Freq")]
    pub fn pitch(self, base_pitch: u32, base_note: Note) -> u32 {
        let split = |note: Note| (note.0 / 12, u64::from(RATIOS[usize::from(note.0 % 12)]));
        let ((octave, ratio), (base_octave, base_ratio)) = (split(self), split(base_note));
        let pitch = if octave >= base_octave {
            u64::from(base_pitch) << (octave - base_octave)
        } else {
            u64::from(base_pitch) >> (base_octave - octave)
        };
        u32::try_from(pitch.saturating_mul(ratio) / base_ratio).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitches_match_upstream() {
        let base = Note::A.octave(3);
        assert_eq!(base, Note(45));
        assert_eq!(base.pitch(8000, base), 8000);
        assert_eq!(Note::C.octave(4).pitch(8000, base), 9515);
        assert_eq!(Note::B.octave(2).pitch(8000, base), 4489);
        assert_eq!(Note::C.pitch(200_000, Note::G_SHARP), 126_016);
        assert_eq!(Note(255).pitch(u32::MAX, Note::C), u32::MAX);
        assert_eq!(Note::C.pitch(1000, Note(255)), 0);
    }
}
