//! `dsp::groove` on what the emulated guitarist plays, and on recordings.

mod common;

use std::path::Path;

use common::*;
use dsp::groove::{Groove, Settling, groove};

fn heard(take: &[f32], from_s: f32, seconds: f32) -> Option<Groove> {
    let to = ((from_s + seconds) * SR) as usize;
    groove(&take[..to.min(take.len())], SR, 80.0, 160.0)
}

#[derive(Default)]
struct Hits {
    none: usize,
    tempo: usize,
    wrong: usize,
    start: usize,
    meter: usize,
    all: usize,
}

impl Hits {
    fn add(&mut self, g: Option<Groove>, bpm: f32, meter: u32, start_s: f32) {
        self.all += 1;
        let Some(g) = g else { return self.none += 1 };
        if (g.bpm / bpm - 1.0).abs() > 0.03 {
            return self.wrong += 1;
        }
        self.tempo += 1;
        self.start += usize::from((g.start as f32 / SR - start_s).abs() < 0.06);
        self.meter += usize::from(g.beats_per_bar == meter);
    }

    fn show(&self, what: &str) {
        println!(
            "{what:34} tempo {:3}/{:3}  wrong {:2}  unclear {:2}  start {:3}  meter {:3}",
            self.tempo, self.all, self.wrong, self.none, self.start, self.meter
        );
    }
}

#[test]
fn after_a_bar_it_knows_the_tempo_and_after_three_the_meter() {
    let all: Vec<&[f32]> = vec![G, D, EM, C];
    for beats_per_bar in [3u32, 4, 5, 6] {
        for bars in [1.0f32, 2.0, 3.0] {
            let mut hits = Hits::default();
            for (i, bpm) in [84.0f32, 92.0, 104.0, 118.0, 131.0, 146.0].into_iter().enumerate() {
                for strums_per_beat in [1, 2] {
                    for progression in [all.clone(), vec![AM, AM, F, F], vec![EM]] {
                        let seed = 3 + 8 * i as u32;
                        let p = Player { bpm, beats_per_bar, strums_per_beat, progression, seed, ..Player::default() };
                        let take = p.play();
                        // A quarter of a beat into the next bar.
                        let s = (bars * beats_per_bar as f32 + 0.25) * 60.0 / bpm;
                        hits.add(heard(&take.audio, 1.0, s), bpm, beats_per_bar, 1.0);
                    }
                }
            }
            hits.show(&format!("strummed {beats_per_bar}/4, {bars} bars"));
            assert!(hits.tempo >= 32 && hits.wrong <= 3 && hits.start == hits.tempo);
            // 6/4 may as well be heard as 3/4, and 5/4 is rare: it has to be clearer.
            let enough = [28, 34, 20, 0][beats_per_bar as usize - 3];
            assert!(bars < 3.0 || hits.meter >= enough);
        }
    }
}

#[test]
fn what_was_played_before_a_pause_does_not_count() {
    let before = Player { bpm: 131.0, repeats: 1, ..Player::default() }.play().audio;
    let p = Player { bpm: 92.0, seed: 9, ..Player::default() }.play().audio;
    let pause = before.len() + 2 * SR as usize;
    let take = [before, vec![0.0; 2 * SR as usize], p].concat();
    let g = heard(&take, pause as f32 / SR + 1.0, 2.1 * 4.0 * 60.0 / 92.0).expect("a tempo");
    assert!((g.bpm - 92.0).abs() < 2.0 && g.start >= pause, "{g:?}");
}

/// The settings file may hold anything: no search without an end.
#[test]
fn a_tempo_range_without_bounds_finds_nothing() {
    let take = Player::default().play().audio;
    for (min_bpm, max_bpm) in [(0.0, 160.0), (-1.0, 160.0), (f32::NAN, 160.0), (80.0, f32::INFINITY)] {
        assert!(groove(&take, SR, min_bpm, max_bpm).is_none(), "{min_bpm} to {max_bpm}");
    }
}

/// As the app looks, every half second.
fn settled(take: &[f32]) -> Option<(f32, Groove)> {
    let mut settling = Settling::default();
    (3..=24).map(|k| 0.5 * k as f32).find_map(|s| Some((s, settling.look(heard(take, 1.0, s), 1.0 + s, SR)?)))
}

#[test]
fn it_settles_after_five_to_ten_seconds() {
    for (name, beats_per_bar, pattern) in PATTERNS {
        for bpm in [84.0f32, 118.0] {
            let progression: Vec<&[f32]> = vec![G, D, EM, C];
            let p = Player { bpm, beats_per_bar, strums_per_beat: 2, pattern, progression, ..Player::default() };
            let got = settled(&Player { repeats: 4, ..p }.play().audio);
            println!("{name}, {bpm}: {got:?}");
            let (s, g) = got.expect(name);
            assert!((5.0..=11.0).contains(&s) && (g.bpm / bpm - 1.0).abs() < 0.03, "{name}, {bpm}: {s} s, {g:?}");
            assert!(g.beats_per_bar == beats_per_bar, "{name}, {bpm}: {g:?}");
        }
    }
}

/// Loose, sparse or without any beat: the best guess counts, and the metronome joins.
#[test]
fn it_always_settles() {
    let whole: &[f32] = &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let halves: &[f32] = &[1.0, 0.0, 0.0, 0.0, 0.8, 0.0, 0.0, 0.0];
    let odd: &[f32] = &[1.0, 0.0, 0.0, 0.7, 0.5, 0.0, 0.0, 0.0];
    for (name, pattern, jitter_s, drift) in [
        ("loose", &[][..], 0.06, 0.1),
        ("no beat", &[][..], 0.25, 0.0),
        ("whole notes", whole, 0.02, 0.0),
        ("half notes", halves, 0.02, 0.0),
        ("odd", odd, 0.03, 0.0),
    ] {
        for (seed, bpm) in [(3, 72.0f32), (11, 84.0), (19, 118.0), (27, 150.0)] {
            let p = Player { bpm, strums_per_beat: 2, pattern, jitter_s, drift, seed, ..Player::default() };
            let got = settled(&p.play().audio);
            println!("{name}, {bpm}: {got:?}");
            assert!(got.is_some(), "{name}, {bpm}");
        }
    }
}

/// What guitarists strum, in eighths: the name, the meter, how hard each is struck.
const PATTERNS: [(&str, u32, &[f32]); 8] = [
    ("quarters", 4, &[1.0, 0.0, 0.8, 0.0, 0.8, 0.0, 0.8, 0.0]),
    ("down, down-up, up-down-up", 4, &[1.0, 0.0, 0.8, 0.6, 0.0, 0.6, 0.8, 0.6]),
    ("2 and 4 loud", 4, &[0.7, 0.0, 1.0, 0.0, 0.7, 0.0, 1.0, 0.0]),
    ("2 and 4 loud, eighths", 4, &[0.7, 0.4, 1.0, 0.5, 0.7, 0.4, 1.0, 0.5]),
    ("bass and strum", 4, &[1.0, 0.0, 0.6, 0.5, 0.9, 0.0, 0.6, 0.5]),
    ("3 + 3 + 2", 4, &[1.0, 0.0, 0.0, 0.8, 0.0, 0.0, 0.8, 0.0]),
    ("waltz", 3, &[1.0, 0.0, 0.6, 0.0, 0.6, 0.0]),
    ("waltz, eighths", 3, &[1.0, 0.0, 0.7, 0.5, 0.7, 0.5]),
];

#[test]
#[ignore = "prints numbers"]
fn measure_patterns() {
    let songs: [(&str, Vec<&[f32]>, u32); 4] = [
        ("a chord a bar", vec![G, D, EM, C], 1),
        ("a chord for two bars", vec![AM, AM, F, F], 1),
        ("one chord", vec![EM], 1),
        ("two chords a bar", vec![G, D, EM, C], 2),
    ];
    for bars in [2.0f32, 3.0, 4.0, 6.0] {
        println!("--- {bars} bars");
        for (name, beats_per_bar, pattern) in PATTERNS {
            let mut hits = Hits::default();
            let mut meters = Vec::new();
            for (i, bpm) in [84.0f32, 97.0, 118.0, 141.0].into_iter().enumerate() {
                for (_, progression, chords_per_bar) in songs.clone() {
                    let seed = 5 + 8 * i as u32;
                    let p = Player {
                        bpm,
                        beats_per_bar,
                        strums_per_beat: 2,
                        pattern,
                        chords_per_bar,
                        seed,
                        ..Player::default()
                    };
                    let take = Player { progression, ..p }.play();
                    let to = ((1.0 + (bars * beats_per_bar as f32 + 0.25) * 60.0 / bpm) * SR) as usize;
                    let g = groove(&take.audio[..to.min(take.audio.len())], SR, 80.0, 160.0);
                    meters.push(g.map_or("-".into(), |g| {
                        if (g.bpm / bpm - 1.0).abs() < 0.03 {
                            g.beats_per_bar.to_string()
                        } else {
                            format!("[{:.0}]", g.bpm / bpm * 100.0)
                        }
                    }));
                    hits.add(g, bpm, beats_per_bar, 1.0);
                }
            }
            hits.show(name);
            println!("      {}", meters.join(" "));
        }
    }
}

/// `GROOVE_WAVS`: lines of path, BPM, meter.
#[test]
#[ignore = "needs recordings"]
fn measure_recordings() {
    let list = std::fs::read_to_string(std::env::var("GROOVE_WAVS").unwrap()).unwrap();
    for bars in [1.0f32, 2.0, 3.0, 4.0] {
        let mut hits = Hits::default();
        for line in list.lines() {
            let mut fields = line.split('\t');
            let path = fields.next().unwrap();
            let bpm: f32 = fields.next().unwrap().parse().unwrap();
            let meter: u32 = fields.next().unwrap().parse().unwrap();
            let (rate, stereo) = song_parts::read_wav(Path::new(path)).unwrap();
            assert_eq!(rate as f32, SR);
            let mut noise = Noise::new(5);
            let quiet = (0..SR as usize).map(|_| 0.0);
            let once: Vec<f32> = stereo.chunks(2).map(|c| 0.5 * (c[0] + c[1])).collect();
            let take: Vec<f32> =
                quiet.chain(once.iter().chain(&once).copied()).map(|s| s + 0.0005 * noise.next()).collect();
            let g = heard(&take, 1.0, (bars * meter as f32 + 0.25) * 60.0 / bpm);
            hits.add(g, bpm, meter, 1.0);
        }
        hits.show(&format!("recordings, {bars} bars"));
    }
}
