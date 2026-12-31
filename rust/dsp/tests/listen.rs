mod common;

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use common::{CHORDS, guitar, strum, third};
use dsp::listen::{Analyzer, Event, RATE};

#[global_allocator]
static ALLOC: AllocDisabler = AllocDisabler;

fn listen(signal: &[f32]) -> Vec<Event> {
    let mut analyzer = Analyzer::new();
    let mut events = Vec::new();
    for chunk in signal.chunks(1024) {
        analyzer.push(chunk, |e| events.push(e));
    }
    events
}

fn hz(midi: u8) -> f32 {
    440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0)
}

#[test]
fn a_melody_becomes_its_notes() {
    let midis = [40, 45, 50, 55, 59, 64, 67, 52];
    let freqs: Vec<[f32; 1]> = midis.iter().map(|&m| [hz(m)]).collect();
    let notes: Vec<&[f32]> = freqs.iter().map(|f| &f[..]).collect();
    let events = listen(&third(&strum(&notes, 0.4, 0.25)));
    let notes: Vec<u8> =
        events.iter().filter_map(|e| if let Event::Note { midi, .. } = e { Some(*midi) } else { None }).collect();
    assert_eq!(notes, midis, "{:?}", events.iter().filter(|e| !matches!(e, Event::Frame(_))).collect::<Vec<_>>());
    assert!(!events.iter().any(|e| matches!(e, Event::Chord { chord: Some(_), .. })), "a single note is no chord");
    for e in &events {
        if let Event::Note { cents, .. } = e {
            assert!(cents.abs() < 25.0, "{e:?}");
        }
    }
}

/// Guitar, ukulele and bass down to the low B, also through a phone's microphone, which hardly hears the deep.
#[test]
fn every_open_string_has_its_pitch() {
    for phone in [false, true] {
        for midi in [23, 28, 33, 38, 43, 40, 45, 50, 55, 59, 64, 67, 60, 69] {
            let f = hz(midi);
            let level = |h: f32| if phone { (h * f / 150.0).powi(2).min(1.0) } else { 1.0 };
            let tone: Vec<f32> = (0..RATE as usize * 2)
                .map(|i| {
                    let t = i as f32 / RATE;
                    (1..=8)
                        .map(|h| h as f32)
                        .map(|h| 0.2 * level(h) / h * (std::f32::consts::TAU * h * f * t).sin())
                        .sum()
                })
                .collect();
            let heard: Vec<(f32, f32)> = listen(&tone)
                .iter()
                .filter_map(|e| if let Event::Frame(f) = e { Some((f.freq.unwrap_or(1.0), f.clarity)) } else { None })
                .skip(8)
                .collect();
            assert_eq!(heard.len(), 23, "{midi}: 2 s, a frame every 64 ms, without the first 8");
            let right = heard.iter().filter(|(g, clarity)| *clarity > 0.9 && (1200.0 * (g / f).log2()).abs() < 5.0);
            assert_eq!(right.count(), heard.len(), "{midi}, {f} Hz, phone: {phone}: {heard:?}");
        }
    }
}

#[test]
fn strummed_chords_are_named() {
    let events = listen(&third(&strum(&CHORDS, 1.5, 0.25)));
    let mut names: Vec<String> = events
        .iter()
        .filter_map(|e| if let Event::Chord { chord: Some(c), .. } = e { Some(c.name()) } else { None })
        .collect();
    names.dedup();
    assert_eq!(names, ["E", "A", "D", "G"]);
}

#[test]
fn minor_seventh_and_power_chords_are_named() {
    let am: &[f32] = &[110.0, 164.8, 220.0, 261.6, 329.6];
    let em: &[f32] = &[82.4, 123.5, 164.8, 196.0, 246.9, 329.6];
    let g7: &[f32] = &[98.0, 123.5, 146.8, 196.0, 246.9, 349.2];
    let e5: &[f32] = &[82.4, 123.5, 164.8];
    let events = listen(&third(&strum(&[am, em, g7, e5], 1.5, 0.25)));
    let mut names: Vec<String> = events
        .iter()
        .filter_map(|e| if let Event::Chord { chord: Some(c), .. } = e { Some(c.name()) } else { None })
        .collect();
    names.dedup();
    assert_eq!(names, ["Am", "Em", "G7", "E5"]);
}

fn beats(every_s: f32, count: usize) -> Vec<(f32, f32)> {
    let (low, high) = ([hz(45)], [hz(52)]);
    let notes: Vec<&[f32]> = (0..count).map(|i| if i % 4 == 0 { &low[..] } else { &high[..] }).collect();
    listen(&third(&strum(&notes, every_s, 0.25)))
        .into_iter()
        .filter_map(|e| if let Event::Beat { at, bpm } = e { Some((at, bpm)) } else { None })
        .collect()
}

#[test]
fn the_beat_is_found() {
    for (every_s, bpm) in [(0.5, 120.0), (60.0 / 90.0, 90.0), (0.4, 150.0)] {
        let found = beats(every_s, 24);
        let late: Vec<_> = found.iter().filter(|(at, _)| *at > 6.0).collect();
        assert!(late.len() >= 4, "{bpm} BPM: {found:?}");
        for (at, b) in &late {
            assert!((b - bpm).abs() < 3.0, "{bpm} BPM: {at}: {b}");
            // On the plucks, within 50 ms.
            let off = (at / every_s).fract().min(1.0 - (at / every_s).fract()) * every_s;
            assert!(off < 0.05, "{bpm} BPM: beat at {at} is {off} s off");
        }
    }
}

#[test]
fn the_beat_ends_when_playing_stops() {
    let note: &[f32] = &[hz(45)];
    let mut audio = third(&strum(&[note; 16], 0.5, 0.25));
    audio.resize(audio.len() + RATE as usize * 6, 0.0);
    let events = listen(&audio);
    let last = events.iter().rev().find(|e| matches!(e, Event::Beat { .. } | Event::BeatOff { .. }));
    assert!(matches!(last, Some(Event::BeatOff { at }) if *at > 8.0), "{last:?}");
    let Some(Event::Frame(f)) = events.last() else { panic!() };
    assert_eq!(f.bpm, None);
}

#[test]
fn silence_is_quiet() {
    let events = listen(&vec![0.0; RATE as usize * 3]);
    assert!(events.iter().all(|e| matches!(e, Event::Frame(_))), "{events:?}");
}

#[test]
fn push_does_not_allocate() {
    let signal = third(&guitar(&CHORDS, 0.5, 8.0, 0.25));
    let mut analyzer = Analyzer::new();
    let mut count = 0;
    for chunk in signal.chunks(1024) {
        assert_no_alloc(|| analyzer.push(chunk, |_| count += 1));
    }
    assert!(count > 0);
}
