// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2002,2003, Christian Nowak <chnowak@web.de>
// SPDX-FileCopyrightText: Modified by Francisco Muñoz 'Hermes' MAY 2008

use ogc_modplay::{
    Clock, MAX_VOICES, Module, ParseError, Player, SampleRate, TooManyVoices, Trigger, TriggerError,
};

struct Random(u32);

impl Random {
    fn next(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) % limit
    }
}

/// Module with random notes and effects. All of its samples are complete.
fn random_module(seed: u32, mark: &[u8; 4], voices: usize) -> Vec<u8> {
    const PATTERNS: usize = 5;
    let mut random = Random(seed);
    let mut file = b"test song  \0garbage!".to_vec();
    let mut samples = Vec::new();
    for i in 0..31_u8 {
        let mut name = [b' '; 22];
        name[0] = b'a' + i % 26;
        file.extend(name);
        let words = 300 + random.next(3000) as u16;
        let is_empty = random.next(8) == 0;
        file.extend(if is_empty { 0 } else { words }.to_be_bytes());
        file.push(random.next(16) as u8);
        file.push(random.next(70) as u8);
        let first = random.next(words as u32 - 256) as u16;
        let repeated = if random.next(2) == 0 {
            1
        } else {
            256.max(random.next(u32::from(words - first)) as u16)
        };
        file.extend(first.to_be_bytes());
        file.extend(repeated.to_be_bytes());
        if !is_empty {
            samples.extend((0..words * 2).map(|_| random.next(256) as u8));
        }
    }
    file.extend([9, 0x7f]);
    file.extend((0..128).map(|_| random.next(PATTERNS as u32 - 1) as u8));
    // The last pattern is in use, so that the count is known.
    let at = file.len() - 120;
    file[at] = PATTERNS as u8 - 1;
    file.extend(mark);
    for _ in 0..PATTERNS * 64 * voices {
        let period = [0, 113 + random.next(1600)][random.next(2) as usize];
        let instrument = [0, 1 + random.next(31)][random.next(2) as usize];
        let effect = random.next(16);
        let mut operand = random.next(256);
        if effect == 11 && random.next(8) != 0 {
            operand |= 128;
        }
        if effect == 15 && random.next(4) != 0 {
            operand = 1 + operand % 8;
        }
        let cell = (instrument >> 4) << 28 | period << 16 | (instrument & 15) << 12;
        file.extend((cell | effect << 8 | operand).to_be_bytes());
    }
    file.extend(samples);
    file
}

fn checksum(sum: u64, value: u32) -> u64 {
    (sum ^ u64::from(value)).wrapping_mul(0x100_0000_01b3)
}

/// Settings for a random module and the checksum of upstream's output.
struct Case {
    seed: u32,
    mark: &'static [u8; 4],
    voices: usize,
    rate: SampleRate,
    clock: Clock,
    is_stereo: bool,
    effect_voices: usize,
    sum: u64,
}

/// Plays a random module with sound effects and returns a checksum of all output.
fn play(case: &Case) -> u64 {
    let module = Module::parse(random_module(case.seed, case.mark, case.voices)).unwrap();
    let mut player = Player::new(module, case.rate, case.clock);
    player.set_stereo(case.is_stereo);
    player.set_effect_voices(case.effect_voices).unwrap();
    player.set_volume(50, 60);
    let mut random = Random(77);
    let mut output = [0; 2000];
    let mut sum = 0xcbf2_9ce4_8422_2325;
    for i in 0..200 {
        if i % 10 == 0 {
            // Some of these fail, because the voice or the instrument is missing.
            let _ = player.trigger(
                random.next(6) as usize,
                Trigger {
                    instrument: Some(random.next(31) as u8),
                    period: Some(200 + random.next(400) as u16),
                    volume: Some(random.next(65) as u8),
                },
            );
        }
        let started = player.render(&mut output);
        sum = checksum(sum, started);
        for &sample in &output {
            sum = checksum(sum, sample as u16 as u32);
        }
    }
    sum
}

const CASES: [Case; 5] = [
    Case {
        seed: 1,
        mark: b"M.K.",
        voices: 4,
        rate: SampleRate::Hz48000,
        clock: Clock::Pal,
        is_stereo: true,
        effect_voices: 0,
        sum: 0x9909_4a9f_98b2_3195,
    },
    Case {
        seed: 2,
        mark: b"8CHN",
        voices: 8,
        rate: SampleRate::Hz48000,
        clock: Clock::Ntsc,
        is_stereo: false,
        effect_voices: 3,
        sum: 0x6803_ccde_9543_e79e,
    },
    Case {
        seed: 3,
        mark: b"2CHN",
        voices: 2,
        rate: SampleRate::Hz32000,
        clock: Clock::Pal,
        is_stereo: true,
        effect_voices: 5,
        sum: 0x82a3_77d5_aa48_86f7,
    },
    Case {
        seed: 4,
        mark: b"18CH",
        voices: 18,
        rate: SampleRate::Hz32000,
        clock: Clock::Ntsc,
        is_stereo: true,
        effect_voices: 2,
        sum: 0x87b8_88da_c20f_f237,
    },
    Case {
        seed: 5,
        mark: b"FLT4",
        voices: 4,
        rate: SampleRate::Hz48000,
        clock: Clock::Pal,
        is_stereo: false,
        effect_voices: 0,
        sum: 0x1edb_70c9_5afb_8a36,
    },
];

#[test]
fn output_matches_upstream() {
    for case in &CASES {
        assert_eq!(play(case), case.sum, "seed {}", case.seed);
    }
}

#[test]
fn module_has_its_parts() {
    let module = Module::parse(random_module(1, b"6CHN", 6)).unwrap();
    assert_eq!(module.name(), "test song");
    assert_eq!((module.voices(), module.patterns()), (6, 5));
    assert_eq!(module.arrangement().len(), 9);
    assert_eq!(module.instruments().len(), 31);
    assert_eq!(module.instruments()[1].name(), "b");
    let cells = (0..6).filter_map(|voice| module.cell(8, 63, voice));
    assert_eq!(cells.count(), 6);
    assert_eq!(module.cell(8, 63, 6), None);
    assert_eq!(module.cell(8, 64, 0), None);
    assert_eq!(module.cell(9, 0, 0), None);
}

#[test]
fn cells_are_decoded() {
    let mut file = vec![0; 1084 + 1024];
    file[950] = 1;
    file[1080..1084].copy_from_slice(b"M.K.");
    file[1084..1088].copy_from_slice(&[0x11, 0xac, 0x2c, 0x40]);
    let module = Module::parse(file).unwrap();
    let cell = module.cell(0, 0, 0).unwrap();
    assert_eq!((cell.period, cell.instrument), (428, 0x12));
    assert_eq!((cell.effect, cell.operand), (12, 0x40));
}

#[test]
fn files_without_a_mark_have_15_instruments() {
    let file = vec![0; 600 + 1024];
    let module = Module::parse(file.clone()).unwrap();
    assert_eq!((module.instruments().len(), module.voices()), (15, 4));
    for len in 0..file.len() {
        let short = Module::parse(file[..len].to_vec());
        assert_eq!(short.err(), Some(ParseError::TooShort));
    }
}

#[test]
fn effects_have_their_own_voices() {
    let module = Module::parse(random_module(1, b"M.K.", 4)).unwrap();
    let full = module.instruments().iter().position(|i| !i.is_empty());
    let full = Some(full.unwrap() as u8);
    let empty = module.instruments().iter().position(|i| i.is_empty());
    let empty = empty.unwrap() as u8;
    let mut player = Player::new(module, SampleRate::Hz48000, Clock::Pal);
    let start = |instrument| Trigger {
        instrument,
        period: Some(428),
        volume: Some(64),
    };
    assert_eq!(player.trigger(0, start(full)), Err(TriggerError::BadVoice));
    assert_eq!(player.set_effect_voices(29), Err(TooManyVoices));
    player.set_effect_voices(MAX_VOICES - 4).unwrap();
    assert_eq!(player.trigger(28, start(full)), Err(TriggerError::BadVoice));
    assert_eq!(
        player.trigger(usize::MAX, start(full)),
        Err(TriggerError::BadVoice)
    );
    for instrument in [empty, 31, 255] {
        assert_eq!(
            player.trigger(0, start(Some(instrument))),
            Err(TriggerError::BadInstrument)
        );
    }
    player.set_volume(0, 64);
    player.trigger(27, start(full)).unwrap();
    let mut output = [0; 500];
    player.render(&mut output);
    assert!(output.iter().any(|&sample| sample != 0));
    player.set_volume(255, 0);
    player.render(&mut output);
    assert!(output.iter().all(|&sample| sample == 0));
}

#[test]
fn the_end_is_noticed() {
    let mut file = vec![0; 600 + 1024];
    file[470] = 1;
    let mut player = Player::new(
        Module::parse(file).unwrap(),
        SampleRate::Hz32000,
        Clock::Ntsc,
    );
    player.set_stereo(false);
    // 64 lines of six ticks, which last 640 samples each.
    let mut output = vec![0; 64 * 6 * 640 - 1];
    player.render(&mut output);
    assert_eq!(player.position(), (0, 63));
    assert!(!player.take_end());
    player.render(&mut [0]);
    assert_eq!(player.position(), (0, 0));
    assert!(player.take_end());
    assert!(!player.take_end());
}

#[test]
fn damaged_modules_are_harmless() {
    let file = random_module(9, b"4CHN", 4);
    let mut random = Random(5);
    for i in 0..400 {
        let mut damaged = file.clone();
        damaged.truncate(random.next(file.len() as u32) as usize + 1500);
        for _ in 0..random.next(400) {
            let at = random.next(damaged.len() as u32) as usize;
            damaged[at] = random.next(256) as u8;
        }
        if let Some(mark) = damaged.get_mut(1080..1084) {
            mark.copy_from_slice([b"M.K.", b"32CH", b"....", b"6CHN"][i % 4]);
        }
        let Ok(module) = Module::parse(damaged) else {
            continue;
        };
        let mut player = Player::new(module, SampleRate::Hz32000, Clock::Pal);
        player.set_stereo(i % 2 == 0);
        for _ in 0..4 {
            player.render(&mut [0; 5001]);
        }
    }
}
