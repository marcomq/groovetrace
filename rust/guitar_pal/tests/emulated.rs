//! End to end on the emulated device: a `Player` strums into `[audio.in]`, the test taps like the UI, and
//! what the looper did and what came out is measured. Run with `--nocapture` to see the report.

mod common;

use common::*;
use dsp::looper::SLOTS;
use guitar_pal::loop_control::{LoopAction, LoopStatus};
use guitar_pal::song::{SavedLayer, SavedLoop, Song};
use guitar_pal::{BackingCommand, Command, Export, Import, Params, TakeSettings};

/// Samples at or above this count as clipped.
const CLIP: f32 = 0.99;

fn report(name: &str, take: &Take, run: &Run) {
    let left = run.left();
    let clipped = left.iter().filter(|s| s.abs() >= CLIP).count();
    println!("== {name}");
    println!("   input  peak {:.3} rms {:.4}", peak(&take.audio), rms(&take.audio));
    println!("   output peak {:.3} rms {:.4} clipped {clipped}", peak(&left), rms(&left));
    for (t, e) in &run.events {
        println!("   {t:7.2} s  {e:?}");
    }
}

#[test]
#[ignore = "slow"]
fn baseline_four_bars_four_times() {
    let player = Player::default();
    let played = player.play();
    let first = played.downbeats[0] as f32 / SR;
    let last = *played.downbeats.last().unwrap() as f32 / SR;
    let session = Session::start(Params::default(), 4.0);
    let taps = [take(first - 0.1), take(last)];
    let run = session.run(&played.audio, &taps, 12.0);
    report("baseline: 4 bars x4 at 90 BPM", &played, &run);
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Took { .. })));
}

/// The quietest 50 ms of `v`, as rms: the noise floor.
fn floor(v: &[f32]) -> f32 {
    v.chunks((0.05 * SR) as usize).map(rms).fold(f32::MAX, f32::min)
}

#[test]
#[ignore = "measurement, run with --ignored --nocapture"]
fn measure_levels_through_the_loop() {
    for level in [0.12, 0.4, 0.9] {
        let player = Player { level, repeats: 1, ..Player::default() };
        let played = player.play();
        let first = played.downbeats[0] as f32 / SR;
        let last = *played.downbeats.last().unwrap() as f32 / SR;
        let session = Session::start(Params::default(), 4.0);
        let taps = [take(first - 0.1), take(last)];
        let run = session.run(&played.audio, &taps, 12.0);
        let left = run.left();
        let live = &left[played.downbeats[0]..*played.downbeats.last().unwrap()];
        let only_loop = &left[left.len() - (8.0 * SR) as usize..];
        let clipped = left.iter().filter(|s| s.abs() >= CLIP).count();
        println!(
            "level {level:.2}: in peak {:.3} floor {:.5} | live out peak {:.3} | loop alone peak {:.3} rms {:.4} floor {:.5} | clipped {clipped}",
            peak(&played.audio),
            floor(&played.audio),
            peak(live),
            peak(only_loop),
            rms(only_loop),
            floor(only_loop)
        );
        for (t, e) in &run.events {
            println!("   {t:7.2} s  {e:?}");
        }
        drop(session);
    }
}

#[test]
#[ignore = "measurement, run with --ignored --nocapture"]
fn measure_noise_of_a_silent_loop() {
    let mut noise = Noise::new(5);
    let input: Vec<f32> = (0..(10.0 * SR) as usize).map(|_| 0.001 * noise.next()).collect();
    for (name, params) in [
        ("default", Params::default()),
        ("dry", {
            let p = Params::default();
            p.set("reverb_mix", 0.0);
            p.set("echo_mix", 0.0);
            p
        }),
    ] {
        let session = Session::start(params, 4.0);
        let taps = [take(0.5), take(8.0)];
        let run = session.run(&input, &taps, 8.0);
        let left = run.left();
        let tail = &left[left.len() - (6.0 * SR) as usize..];
        println!(
            "{name}: input noise rms {:.5}, live out rms {:.5}, loop alone rms {:.5}",
            rms(&input),
            rms(&left[(1.0 * SR) as usize..(2.0 * SR) as usize]),
            rms(tail)
        );
        drop(session);
    }
}

/// How much later than it should the loop plays after the input ended, in s, per second of it: the output there
/// against the live output of the pass it holds (the pass before `end`), `period` samples before.
fn lag_after(left: &[f32], from: usize, end: usize, period: f32) -> Vec<f32> {
    let env: Vec<f32> = left.chunks(48).map(|c| c.iter().map(|s| s.abs()).sum::<f32>()).collect();
    let (ms, period) = (|samples: usize| samples / 48, period / 48.0);
    let mut out = Vec::new();
    let mut t = ms(from);
    while t + 1000 < env.len() {
        let m = ((t as f32 - ms(end) as f32) / period).ceil().max(1.0);
        let src = (t as f32 - m * period).round() as isize;
        let corr = |k: isize| -> f32 { (0..1000).map(|i| env[t + i] * env[(src + k + i as isize) as usize]).sum() };
        let best = (-100..=100).max_by(|&a, &b| corr(a).total_cmp(&corr(b))).unwrap();
        out.push(-best as f32 / 1000.0);
        t += 1000;
    }
    out
}

#[test]
fn the_record_button_finds_four_bars_and_plays_on_in_time() {
    let player = Player::default();
    let played = player.play();
    let first = played.downbeats[0] as f32 / SR;
    let last = *played.downbeats.last().unwrap() as f32 / SR;
    let params = Params::default();
    params.set("monitor", 1.0);
    let session = Session::start(params, 8.0);
    // Sloppy taps: well before the first strum and a bit after the last downbeat.
    let run = session.run(&played.audio, &[take(first - 0.8), take(last + 0.2)], 10.0);
    report("record button: 4 bars x4 at 90 BPM", &played, &run);
    let took = run.events.iter().find_map(|(_, e)| match e {
        LoopStatus::Took { slot, bars, bpm, passes, .. } => Some((*slot, *bars, *bpm, *passes)),
        _ => None,
    });
    let (slot, bars, bpm, passes) = took.expect("a loop");
    assert_eq!((slot, bars), (0, 4));
    assert!((bpm - 90.0).abs() < 0.5, "{bpm}");
    assert!(passes >= 3, "{passes}");
    assert_eq!(session.guitar.slot_names()[0], "Verse");
    let left = run.left();
    let end = ((last + 0.2) * SR) as usize;
    let lag = lag_after(&left, played.audio.len(), end, 4.0 * player.bar_s() * SR);
    println!("   the loop after the input, late by: {lag:.3?} s");
    assert!(lag.len() >= 5 && lag.iter().all(|m| m.abs() < 0.01), "{lag:?}");
}

/// The effects stage runs after the looper: a loop taken with the output turned down plays loud once it is up.
#[test]
#[ignore = "slow"]
fn loops_are_recorded_clean_and_the_effects_apply_afterwards() {
    let player = Player::default();
    let played = player.play();
    let first = played.downbeats[0] as f32 / SR;
    let last = *played.downbeats.last().unwrap() as f32 / SR;
    let params = Params::default();
    params.set("output_gain_db", -40.0);
    let session = Session::start(params, 4.0);
    let run = session.run(&played.audio, &[take(first - 0.1), take(last + 0.1)], 2.0);
    assert!(took(&run).is_some(), "{:?}", run.events);
    session.guitar.params().set("output_gain_db", 0.0);
    let after = session.run(&[], &[], 6.0).left();
    let (input, out) = (rms(&played.audio), rms(&after[(SR as usize)..]));
    println!("   input rms {input:.4}, the loop afterwards {out:.4}");
    assert!(out > 0.5 * input, "{out} vs {input}");
}

fn took(run: &Run) -> Option<(usize, u32, f32, Vec<u32>)> {
    run.events.iter().find_map(|(_, e)| match e {
        LoopStatus::Took { slot, bars, bpm, choices, .. } => Some((*slot, *bars, *bpm, choices.clone())),
        _ => None,
    })
}

/// With the metronome the first part is whole bars of its tempo, though the player drifts a little from it.
#[test]
#[ignore = "slow"]
fn the_metronome_sets_the_tempo_of_the_first_part() {
    let player = Player { bpm: 91.0, repeats: 3, ..Player::default() };
    let played = player.play();
    let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
    let session = Session::start(Params::default(), 4.0);
    let tempo = Tap { at_s: 0.05, command: Command::Tempo { bpm: 90.0, beats_per_bar: 4 } };
    let on = Tap { at_s: 0.1, command: Command::Metronome { on: true } };
    let run = session.run(&played.audio, &[tempo, on, take(first - 0.4), take(last + 0.1)], 3.0);
    report("with the metronome", &played, &run);
    let left = run.left();
    let listening = &left[((first + 0.2) * SR) as usize..(last * SR) as usize];
    assert!(peak(&left[..((first - 0.4) * SR) as usize]) > 0.1, "it clicks before the take");
    assert!(peak(listening) < 1e-3, "and is silent while it listens: {}", peak(listening));
    let (slot, bars, bpm, _) = took(&run).expect("the part");
    assert_eq!((slot, bars, bpm), (0, 4, 90.0));
}

/// Nobody set a tempo: the metronome finds it, joins on the player's beat, and the part is whole bars of it.
#[test]
fn the_metronome_joins_in_and_the_part_has_its_tempo() {
    let played = Player { bpm: 96.0, repeats: 3, ..Player::default() }.play();
    let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
    let session = Session::start(Params::default(), 4.0);
    let auto = Tap { at_s: 0.05, command: Command::AutoMetronome { on: true } };
    let run = session.run(&played.audio, &[auto, take(first - 0.4), take(last + 0.1)], 3.0);
    let grooves: Vec<(f32, f32, u32, bool)> = run
        .events
        .iter()
        .filter_map(|(at, e)| match e {
            LoopStatus::Groove { bpm, beats_per_bar, done } => Some((*at, *bpm, *beats_per_bar, *done)),
            _ => None,
        })
        .collect();
    println!("{grooves:?}, played from {first}");
    let &(at, bpm, meter, done) = grooves.last().unwrap();
    assert!((5.0..10.6).contains(&(at - first)), "it takes its time to correct itself: {at}");
    assert!((bpm - 96.0).abs() < 1.0 && meter == 4 && done, "{bpm} {meter} {done}");
    assert!(peak(&run.left()[..(last * SR) as usize]) < 1e-3, "over the loudspeaker it is only to be seen");
    let (_, bars, got, _) = took(&run).expect("the part");
    assert_eq!((bars, got), (4, bpm));
}

/// Played a little late or early to the metronome, and heard late by the microphone: the part goes on with the
/// clicks, which stay where they were.
#[test]
#[ignore = "slow"]
fn the_metronome_keeps_its_place_after_a_take() {
    let player = Player { bpm: 90.0, repeats: 3, jitter_s: 0.004, lead_in_s: 0.0, ..Player::default() };
    let played = player.play();
    let pass = played.pass as usize;
    let beat = (60.0 / 90.0 * SR) as u64;
    for (late_ms, delay_ms) in [(25, 0), (-25, 0), (15, 200)] {
        let params = Params::default();
        params.set("reverb_mix", 0.0);
        params.set("echo_mix", 0.0);
        params.set("latency_ms", delay_ms as f32);
        let session = Session::start(params, 4.0);
        let tempo = Tap { at_s: 0.05, command: Command::Tempo { bpm: 90.0, beats_per_bar: 4 } };
        let on = Tap { at_s: 0.1, command: Command::Metronome { on: true } };
        session.run(&[], &[tempo, on], 1.0);
        let st = session.guitar.loop_state();
        let grid = st.grid.expect("the metronome's beat 0");
        // The first strum is meant for the second bar line from now.
        let lead = (grid + 8 * beat - st.frame) as i64 + (late_ms + delay_ms) * 48;
        let input = [vec![0.0; lead as usize], played.audio.clone()].concat();
        let last = lead as usize + *played.downbeats.last().unwrap();
        let off = Tap { at_s: last as f32 / SR + 1.5, command: Command::Metronome { on: false } };
        let taps = [take(lead as f32 / SR - 0.5), take(last as f32 / SR + 0.1), off];
        let run = session.run(&input, &taps, 6.0);
        let (_, bars, bpm, _) = took(&run).expect("the part");
        assert_eq!((bars, bpm), (4, 90.0));
        let now = session.guitar.loop_state().grid.expect("the loop's bar 0");
        assert_eq!((now - grid) % beat, 0, "late {late_ms}, delay {delay_ms}: the clicks moved");

        let left = run.left();
        let from = last + 3 * SR as usize;
        let played_at = from + (delay_ms * 48) as usize - pass;
        let alike = |k: i64| -> f32 {
            let source = &input[(played_at as i64 + k) as usize..];
            left[from..from + 2 * SR as usize].iter().zip(source).map(|(a, b)| a * b).sum()
        };
        let best = (-2400..=2400).max_by(|&a, &b| alike(a).total_cmp(&alike(b))).unwrap();
        assert!(best.abs() < 480, "late {late_ms}, delay {delay_ms}: the part is off by {best} frames");
    }
}

/// Neither the reverb nor the volume changes the click: between two of them it is silent.
#[test]
fn the_metronome_stays_out_of_the_effects() {
    let params = Params::default();
    params.set("reverb_mix", 1.0);
    params.set("output_gain_db", -40.0);
    let session = Session::start(params, 4.0);
    let on = Tap { at_s: 0.1, command: Command::Metronome { on: true } };
    let left = session.run(&[], &[on], 3.0).left();
    let first = left.iter().position(|v| v.abs() > 0.01).expect("a click");
    let after = |s: f32| first + (s * SR) as usize;
    assert!(peak(&left[first..after(0.03)]) > 0.1);
    assert!(peak(&left[after(0.05)..after(0.45)]) < 1e-3, "{}", peak(&left[after(0.05)..after(0.45)]));
}

#[test]
#[ignore = "slow"]
fn a_second_part_keeps_the_tempo_and_a_song_plays_both() {
    let verse = Player { repeats: 3, ..Player::default() };
    let session = Session::start(Params::default(), 4.0);
    let played = verse.play();
    let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
    let run = session.run(&played.audio, &[take(first - 0.5), take(last + 0.1)], 3.0);
    let (_, _, bpm, _) = took(&run).expect("the verse");

    // The chorus, a little faster, played once and a half: no repetition, so whole bars of the verse's tempo.
    let chorus = Player { bpm: 91.0, progression: vec![AM, F, C, G], repeats: 1, seed: 11, ..Player::default() };
    let played = chorus.play();
    let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
    let run = session.run(&played.audio, &[take(first - 0.3), take(last + 0.1)], 3.0);
    report("second part", &played, &run);
    let live = &run.left()[((first + 2.0) * SR) as usize..(last * SR) as usize];
    assert!(peak(live) < 1e-3, "over the loudspeaker the guitar itself stays quiet: {}", peak(live));
    let (slot, bars, chorus_bpm, choices) = took(&run).expect("the chorus");
    assert_eq!((slot, bars, chorus_bpm), (1, 4, bpm));
    assert_eq!(choices, [4]);
    assert_eq!(session.guitar.slot_names()[..2], ["Verse".to_string(), "Chorus".to_string()]);

    let song = Command::Song { parts: vec![(0, 1), (1, 2)], endless: false };
    let run = session.run(&vec![0.0; (0.2 * SR) as usize], &[Tap { at_s: 0.1, command: song }], 40.0);
    let playing: Vec<(f32, usize)> = run
        .events
        .iter()
        .filter_map(|(t, e)| match e {
            LoopStatus::Playing { slot } => Some((*t, *slot)),
            _ => None,
        })
        .collect();
    println!("   song: {playing:.2?}");
    let pass = 4.0 * 60.0 / bpm * 4.0;
    let slots: Vec<usize> = playing.iter().map(|p| p.1).collect();
    assert_eq!(slots[..3], [0, 1, 0], "{playing:?}");
    for (w, times) in playing.windows(2).zip([1.0, 2.0]) {
        assert!((w[1].0 - w[0].0 - times * pass).abs() < 0.05, "{playing:?}");
    }
}

#[test]
#[ignore = "slow"]
fn a_retake_replaces_the_part_and_keeps_its_name() {
    let session = Session::start(Params::default(), 4.0);
    let verse = Player { repeats: 3, ..Player::default() }.play();
    let (first, last) = (verse.downbeats[0] as f32 / SR, *verse.downbeats.last().unwrap() as f32 / SR);
    session.run(&verse.audio, &[take(first - 0.5), take(last + 0.1)], 3.0);

    // Alone in the looper, the new take sets the tempo anew.
    let again = Player { bpm: 120.0, progression: vec![AM, F, C, G], repeats: 3, seed: 5, ..Player::default() }.play();
    let (first, last) = (again.downbeats[0] as f32 / SR, *again.downbeats.last().unwrap() as f32 / SR);
    let retake = Tap { at_s: first - 0.5, command: Command::Retake { slot: 0 } };
    let run = session.run(&again.audio, &[retake, take(last + 0.1)], 3.0);
    report("retake", &again, &run);
    let (slot, bars, bpm, _) = took(&run).expect("the retake");
    assert_eq!((slot, bars), (0, 4));
    assert!((bpm - 120.0).abs() < 0.5, "{bpm}");
    assert_eq!(session.guitar.slot_names()[0], "Verse");
    assert_eq!(session.guitar.loop_state().slot_bars.iter().filter(|&&b| b > 0).count(), 1);
}

/// After a retake and after a delete: the loop, its tempo and its name come back and sound as before.
#[test]
#[ignore = "slow"]
fn undo_brings_the_part_from_before_a_retake_and_a_delete_back() {
    let session = Session::start(Params::default(), 4.0);
    let silence = |s: f32| vec![0.0; (s * SR) as usize];
    let undo = || Tap { at_s: 0.1, command: Command::Undo };
    let verse = Player { repeats: 3, ..Player::default() }.play();
    let (first, last) = (verse.downbeats[0] as f32 / SR, *verse.downbeats.last().unwrap() as f32 / SR);
    let run = session.run(&verse.audio, &[take(first - 0.5), take(last + 0.1)], 3.0);
    let (_, _, verse_bpm, _) = took(&run).expect("the verse");
    let loop_level = |run: &Run| rms(&run.left()[run.left().len() - (2.0 * SR) as usize..]);
    let original = loop_level(&run);
    assert_eq!(session.guitar.loop_state().undo, None);

    let again = Player { bpm: 120.0, progression: vec![AM, F, C, G], repeats: 3, seed: 5, ..Player::default() }.play();
    let (first, last) = (again.downbeats[0] as f32 / SR, *again.downbeats.last().unwrap() as f32 / SR);
    let retake = Tap { at_s: first - 0.5, command: Command::Retake { slot: 0 } };
    let run = session.run(&again.audio, &[retake, take(last + 0.1)], 3.0);
    let (_, _, bpm, _) = took(&run).expect("the retake");
    assert!((bpm - 120.0).abs() < 0.5, "{bpm}");

    let run = session.run(&silence(1.0), &[undo()], 4.0);
    let st = session.guitar.loop_state();
    assert!(run.events.iter().any(|(_, e)| *e == LoopStatus::Restored { slot: 0, bars: 4 }), "{:?}", run.events);
    assert_eq!((st.bpm, st.playing, st.slot_bars[0]), (verse_bpm, Some(0), 4));
    let restored = loop_level(&run);
    println!("   the verse's loop {original:.4}, after undo {restored:.4}");
    assert!(restored > 0.5 * original, "the verse plays on: {restored} vs {original}");

    session.run(&silence(1.0), &[tap(0.1, LoopAction::Clear, Some("Verse"))], 1.0);
    let st = session.guitar.loop_state();
    assert_eq!((st.slot_bars[0], st.running, st.undo), (0, false, Some(0)));
    session.run(&silence(1.0), &[undo()], 1.0);
    let st = session.guitar.loop_state();
    assert_eq!((st.bpm, st.playing, st.slot_bars[0], st.undo), (verse_bpm, None, 4, None));
    assert_eq!(session.guitar.slot_names()[0], "Verse");
}

#[test]
#[ignore = "slow"]
fn a_part_and_the_song_are_exported_while_the_part_plays() {
    let session = Session::start(Params::default(), 4.0);
    let verse = Player { repeats: 3, ..Player::default() }.play();
    let (first, last) = (verse.downbeats[0] as f32 / SR, *verse.downbeats.last().unwrap() as f32 / SR);
    let run = session.run(&verse.audio, &[take(first - 0.5), take(last + 0.1)], 1.0);
    let (slot, bars, bpm, _) = took(&run).expect("the verse");
    let dir = std::env::temp_dir().join(format!("guitar_pal_export_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let export = |what: Export, name: &str| {
        let path = dir.join(name);
        let done = session.guitar.export_wav(what, path.clone());
        // The device only runs while there is input: the loop is copied out in its callbacks.
        session.run(&vec![0.0; SR as usize], &[], 1.0);
        done.recv_timeout(std::time::Duration::from_secs(20)).unwrap().unwrap();
        guitar_pal::song::read_wav(&path).unwrap()
    };
    let (rate, part) = export(Export::Part(slot), "part.wav");
    let bar_s = 4.0 * 60.0 / bpm;
    let seconds = |v: &[f32]| v.len() as f32 / 2.0 / SR;
    assert_eq!(rate, SR as u32);
    assert!((seconds(&part) - bars as f32 * bar_s).abs() < 0.001, "{} s", seconds(&part));
    let (_, song) = export(Export::Song(vec![(slot, 2)]), "song.wav");
    let tail = seconds(&song) - 2.0 * bars as f32 * bar_s;
    println!("   part {:.2} s rms {:.4}, song rms {:.4}, tail {tail:.2} s", seconds(&part), rms(&part), rms(&song));
    assert!((0.1..10.0).contains(&tail), "the reverb rings out: {tail} s");
    assert!(rms(&part) > 0.01 && rms(&song) > 0.01);
    assert_eq!(session.guitar.loop_state().playing, Some(slot), "it plays on");
    let done = session.guitar.export_wav(Export::Part(7), dir.join("empty.wav"));
    assert!(done.recv_timeout(std::time::Duration::from_secs(5)).unwrap().is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_imported_song_becomes_parts_that_play() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_parts_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.wav");
    let song = Player { repeats: 3, level: 0.3, jitter_s: 0.0, ..Player::default() }.play();
    let stereo: Vec<f32> = song.audio.iter().flat_map(|&s| [s, s]).collect();
    guitar_pal::song::write_wav(&path, SR as u32, &stereo).unwrap();
    let mut import = Import::open(&path, SR as u32, 4).unwrap();
    let line = |bar: usize| song.downbeats[bar] as f64 / SR as f64;
    let section = |name: &str, from: usize, to: usize| {
        let (name, bars) = (name.to_string(), (to - from) as u32);
        guitar_pal::import::Part { name, group: from, start_s: line(from), end_s: line(to), bars }
    };
    import.sheet.sections = vec![section("Verse", 0, 4), section("Bridge", 4, 6), section("Verse", 6, 10)];
    assert_eq!(import.write_parts(&dir, "Mine").unwrap(), [(0, 1), (1, 1), (0, 1)]);

    session.guitar.load_song(&dir, "Mine").unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let silence = vec![0.0; 2 * SR as usize];
    session.run(&silence, &[], 0.0);
    assert_eq!(session.guitar.loop_state().slot_bars[..3], [4, 2, 0]);
    assert_eq!(session.guitar.slot_names()[..2], ["Verse", "Bridge"]);
    for (slot, name) in ["Verse", "Bridge"].into_iter().enumerate() {
        session.guitar.looper(LoopAction::Stop, None).unwrap();
        session.run(&silence, &[], 0.0);
        session.guitar.looper(LoopAction::Play, Some(name)).unwrap();
        let heard = rms(&session.run(&silence, &[], 0.0).left());
        assert_eq!(session.guitar.loop_state().playing, Some(slot));
        assert!(heard > 0.01, "{name} sounds: {heard}");
    }
}

/// Sections may be found at the wrong place: the fine cut reaches the song around a part, after a restart and at
/// another tempo too, and for one part after the other.
#[test]
fn an_imported_part_is_cut_anew_out_of_the_song_around_it() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_around_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.wav");
    let bar = 2 * SR as usize;
    // Every frame of the song tells its place.
    let mark = |i: usize| 0.1 + 0.8 * i as f32 / (12 * bar) as f32;
    let ramp: Vec<f32> = (0..12 * bar).flat_map(|i| [mark(i); 2]).collect();
    guitar_pal::song::write_wav(&path, SR as u32, &ramp).unwrap();
    let mut import = Import::open(&path, SR as u32, 4).unwrap();
    import.sheet.bpm = 120.0;
    let section = |name: &str, from: usize, bars: u32| guitar_pal::import::Part {
        name: name.into(),
        group: from,
        start_s: 2.0 * from as f64,
        end_s: 2.0 * (from + bars as usize) as f64,
        bars,
    };
    import.sheet.sections = vec![section("Verse", 3, 2), section("Bridge", 5, 1)];
    import.write_parts(&dir, "Mine").unwrap();

    let send = |command, after_s| session.run(&[], &[Tap { at_s: 0.05, command }], after_s);
    let load = |name: &str| {
        session.guitar.load_song(&dir, name).unwrap();
        session.run(&[], &[], 0.5);
    };
    let cut = |slot: usize, by: [i64; 2]| {
        send(Command::OpenCut { slot }, 1.0);
        let now = session.guitar.fine_cut(slot).expect("it can be cut");
        let at = |frame: usize, by: i64| (frame as i64 + by) as usize;
        let (start, end) = (at(now.start, by[0]), at(now.start + now.len, by[1]));
        send(Command::CutTake { slot, start, end, take: Some(now.take_id()) }, 1.0);
        (now.start, now.frames())
    };
    // Which frame of the song the part in `slot` starts at and what it holds in its last bar, as it is saved.
    let saved = |name: &str, slot: usize| {
        send(Command::Loop { action: LoopAction::Stop, slot: None }, 0.5);
        std::thread::scope(|s| {
            s.spawn(|| feed_silence(2.0));
            session.guitar.save_song(&dir, name).unwrap();
        });
        let song = guitar_pal::song::read(&dir.join(name)).unwrap();
        let l = song.loops.into_iter().find(|l| l.slot == slot).unwrap();
        let (_, v) = guitar_pal::song::read_wav(&dir.join(name).join(&l.file)).unwrap();
        let place = |s: f32| ((s - 0.1) / 0.8 * 12.0 * 100.0).round() / 100.0;
        let bars = l.bars as usize;
        (place(v[0]), place(v[2 * (bars * bar - 1)]), l.bars)
    };
    let b = bar as i64;
    load("Mine");
    let (start, frames) = cut(0, [-2 * b - b / 2, 3 * b - b / 2]);
    assert_eq!(start, 3 * bar, "all that is before the part");
    assert!(frames >= 12 * bar, "and all after it: {frames}");
    assert_eq!(saved("Longer", 0), (0.5, 7.5, 7), "from bar 0.5 to 7.5");
    cut(1, [-b, 2 * b]);
    assert_eq!(saved("Longer", 1), (4.0, 8.0, 4));
    // The first one again, after a restart.
    load("Longer");
    assert_eq!(session.guitar.loop_state().slot_bars[..2], [7, 4]);
    let (start, _) = cut(0, [2 * b, 4 * b]);
    assert_eq!(start, bar / 2);
    assert_eq!(saved("Longer", 0), (2.5, 11.5, 9), "over the song it was loaded from");
    let files = std::fs::read_dir(dir.join("Longer")).unwrap().count();
    assert_eq!(files, 4, "two parts, song.json and the song once");

    // At another tempo it is cut at the same bars.
    let slow = send(Command::Retime { bpm: 96.0, semitones: 0 }, 4.0);
    assert!(slow.events.iter().any(|(_, e)| *e == LoopStatus::Retimed { bpm: 96.0 }), "{:?}", slow.events);
    let slow_bar = b * 5 / 4;
    let (start, _) = cut(1, [-slow_bar, 0]);
    assert_eq!(start as i64, 4 * slow_bar);
    send(Command::Loop { action: LoopAction::Stop, slot: None }, 0.5);
    send(Command::Retime { bpm: 120.0, semitones: 0 }, 4.0);
    assert_eq!(saved("Back", 1), (3.0, 8.0, 5));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The commands of a whole song wait for the audio at once, and songs from when there were 8 slots still open.
#[test]
fn a_full_song_and_one_of_eight_names_open() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_full_song_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let part = |slot: usize| SavedLoop {
        slot,
        bars: 1,
        file: format!("{slot}.wav"),
        gain: 1.0,
        muted: false,
        layers: vec![SavedLayer { file: format!("{slot} layer.wav"), muted: false }],
        originals: Vec::new(),
    };
    let mut song = Song {
        bpm: 240.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: (0..SLOTS).map(part).collect(),
        semitones: 0,
    };
    let (audio, layer) = (vec![0.1; 2 * (SR as usize + 240)], vec![0.1; 2 * SR as usize]);
    let pcm = vec![vec![&audio[..], &layer[..]]; SLOTS];
    guitar_pal::song::write(&dir.join("Full"), &song, &pcm).unwrap();
    session.guitar.load_song(&dir, "Full").unwrap();
    session.run(&[], &[], 0.5);
    let st = session.guitar.loop_state();
    assert_eq!((st.slot_bars, st.slot_layers), ([1; SLOTS], [1; SLOTS]));

    song.names = ["Intro", "Loop 9", "Chorus", "Bridge", "Solo", "Outro", "Loop 7", "Riff"].map(String::from).to_vec();
    song.loops.truncate(8);
    guitar_pal::song::write(&dir.join("Old"), &song, &pcm[..8]).unwrap();
    session.guitar.load_song(&dir, "Old").unwrap();
    session.run(&[], &[], 0.5);
    assert_eq!(session.guitar.slot_names()[..8], song.names[..]);
    assert_eq!(session.guitar.loop_state().slot_bars.iter().sum::<u32>(), 8);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_key_is_that_of_the_part_playing() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_key_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bars = 16;
    let samples = 2 * bars as usize * 2 * SR as usize;
    // The second part a whole tone lower, by playing it slower.
    let part = |step: f32| {
        let player = Player { bpm: 120.0, lead_in_s: 0.0, repeats: 5, ..Player::default() };
        let audio = player.play().audio;
        (0..samples).map(|i| audio[((i / 2) as f32 * step) as usize]).collect::<Vec<f32>>()
    };
    let (first, second) = (part(1.0), part(2f32.powf(-2.0 / 12.0)));
    let saved = |slot: usize| SavedLoop {
        slot,
        bars,
        file: format!("{slot}.wav"),
        gain: 1.0,
        muted: false,
        layers: Vec::new(),
        originals: Vec::new(),
    };
    let song = Song {
        bpm: 120.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: vec![saved(0), saved(1)],
        semitones: 0,
    };
    guitar_pal::song::write(&dir.join("Two"), &song, &[vec![&first], vec![&second]]).unwrap();
    assert_eq!(session.guitar.key(), None);
    session.guitar.load_song(&dir, "Two").unwrap();
    session.run(&[], &[], 3.0);
    let key_of = |name: &str| {
        let play = Command::Loop { action: LoopAction::Play, slot: Some(name.into()) };
        let stop = Command::Loop { action: LoopAction::Stop, slot: None };
        session.run(&[], &[Tap { at_s: 0.05, command: stop }], 0.5);
        session.run(&[], &[Tap { at_s: 0.05, command: play }], 0.5);
        session.guitar.key().map(|k| k.major)
    };
    let names = session.guitar.slot_names();
    assert_eq!([key_of(&names[0]), key_of(&names[1])], [Some("G"), Some("F")]);

    let reset = Command::Loop { action: LoopAction::Reset, slot: None };
    session.run(&[], &[Tap { at_s: 0.05, command: reset }], 1.0);
    assert_eq!(session.guitar.key(), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_song_with_too_many_layers_changes_nothing() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_many_layers_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let layer = |i| SavedLayer { file: format!("layer {i}.wav"), muted: false };
    let mut song = Song {
        bpm: 240.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: vec![SavedLoop {
            slot: 0,
            bars: 1,
            file: "loop.wav".into(),
            gain: 1.0,
            muted: false,
            layers: Vec::new(),
            originals: Vec::new(),
        }],
        semitones: 0,
    };
    let audio = vec![0.1; 2 * SR as usize];
    guitar_pal::song::write(&dir.join("Good"), &song, &[vec![&audio[..]]]).unwrap();
    session.guitar.load_song(&dir, "Good").unwrap();
    session.run(&[], &[], 0.5);
    song.loops[0].layers = (0..16).map(layer).collect();
    song.names[0] = "Other".into();
    guitar_pal::song::write(&dir.join("Many"), &song, &[vec![&audio[..]; 17]]).unwrap();
    assert!(session.guitar.load_song(&dir, "Many").is_err());
    session.run(&[], &[], 0.5);
    assert_eq!(session.guitar.loop_state().slot_bars[0], 1);
    assert_ne!(session.guitar.slot_names()[0], "Other");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A part may be a whole minute and more, without a repetition in it.
#[test]
#[ignore = "slow"]
fn a_part_longer_than_a_minute_is_recorded_whole() {
    // No bar line but the last where the chords so far come again.
    let progression =
        vec![G, D, EM, C, AM, F, C, G, AM, AM, D, G, F, F, C, EM, D, C, G, G, EM, AM, F, D, C, D, D, EM, F, G, AM, C];
    let player = Player { bpm: 100.0, progression, repeats: 1, ..Player::default() };
    let played = player.play();
    let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
    let session = Session::start(Params::default(), 6.0);
    let run = session.run(&played.audio, &[take(first - 0.5), take(last + 0.1)], 12.0);
    report("record button: 32 bars at 100 BPM", &played, &run);
    let (_, bars, bpm, _) = took(&run).expect("a loop");
    assert_eq!(bars, 32);
    assert!((bpm - 100.0).abs() < 0.5, "{bpm}");
    assert_eq!(session.guitar.loop_state().slot_bars[0], 32);
    assert!(rms(&run.left()[played.audio.len() + (4.0 * SR) as usize..]) > 0.005, "it plays");
}

/// `bars` chords in an order that does not repeat.
fn wandering(bars: usize) -> Vec<&'static [f32]> {
    let chords = [G, D, EM, C, AM, F];
    let mut x = 7u32;
    (0..bars)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            chords[(x >> 16) as usize % chords.len()]
        })
        .collect()
}

/// Longest recording: 10 minutes unless set, and of a longer take only its end.
#[test]
#[ignore = "slow"]
fn a_take_is_as_long_as_the_settings_allow() {
    for (minutes, played_bars, want) in [(None, 100, 100..=100), (Some(1.0), 40, 20..=25)] {
        let player = Player { bpm: 100.0, progression: wandering(played_bars), repeats: 1, ..Player::default() };
        let played = player.play();
        let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
        let session = Session::start(Params::default(), 12.0);
        if let Some(take_minutes) = minutes {
            let settings = TakeSettings { take_minutes, ..TakeSettings::default() };
            session.guitar.send(&Command::TakeSettings { settings }).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        let run = session.run(&played.audio, &[take(first - 0.5), take(last + 0.1)], 60.0);
        report(&format!("{played_bars} bars at 100 BPM, longest recording {minutes:?}"), &played, &run);
        let (_, bars, bpm, _) = took(&run).expect("a loop");
        assert!(want.contains(&bars), "{bars} bars");
        assert!((bpm - 100.0).abs() < 0.5, "{bpm}");
    }
}

/// A whole song as one loop: it loads, plays, exports and comes back when it is saved.
#[test]
#[ignore = "slow"]
fn an_imported_song_becomes_one_loop_that_is_saved_again() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_whole_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.wav");
    let song = Player { repeats: 9, level: 0.3, jitter_s: 0.0, ..Player::default() }.play();
    let stereo: Vec<f32> = song.audio.iter().flat_map(|&s| [s, s]).collect();
    guitar_pal::song::write_wav(&path, SR as u32, &stereo).unwrap();
    let import = Import::open(&path, SR as u32, 4).unwrap();
    assert_eq!(import.write_whole(&dir, "Mine").unwrap(), [(0, 1)]);
    let written = guitar_pal::song::read(&dir.join("Mine")).unwrap();
    println!("   {:.1} BPM, {:?}", written.bpm, written.loops);
    assert!(written.loops[0].bars > 32, "{}", written.loops[0].bars);

    let silence = vec![0.0; SR as usize];
    for name in ["Mine", "Again"] {
        session.guitar.load_song(&dir, name).unwrap();
        session.run(&silence, &[], 0.0);
        assert_eq!(session.guitar.loop_state().slot_bars[..2], [written.loops[0].bars, 0]);
        session.guitar.looper(LoopAction::Play, None).unwrap();
        let heard = rms(&session.run(&vec![0.0; 4 * SR as usize], &[], 0.0).left());
        assert!(heard > 0.01, "{name} sounds: {heard}");
        if name == "Mine" {
            // The loop is copied out in the callbacks of the device, which only runs while there is input.
            std::thread::scope(|s| {
                s.spawn(|| feed_silence(2.0));
                session.guitar.save_song(&dir, "Again").unwrap();
            });
        }
    }
    let wav = |name: &str| guitar_pal::song::read_wav(&dir.join(name).join(&written.loops[0].file)).unwrap();
    assert!(wav("Mine") == wav("Again"), "saved as it was imported");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A song with layers: they stay apart when it is loaded, played at another tempo and pitch, and saved again.
#[test]
#[ignore = "slow"]
fn layers_stay_apart_through_songs_tempo_and_pitch() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_layers_song_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bar = 2 * SR as usize;
    let level = |v: f32, frames: usize| vec![v; 2 * frames];
    let layer = |i, muted| SavedLayer { file: guitar_pal::song::layer_file_name(1, "Verse", i), muted };
    let song = Song {
        bpm: 120.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: vec![SavedLoop {
            slot: 1,
            bars: 1,
            file: "2 Verse.wav".into(),
            gain: 1.0,
            muted: false,
            layers: vec![layer(0, true), layer(1, false)],
            originals: Vec::new(),
        }],
        semitones: 0,
    };
    let (verse, low, high) = (level(0.1, bar + 240), level(0.2, bar), level(0.05, bar));
    guitar_pal::song::write(&dir.join("Mine"), &song, &[vec![&verse, &low, &high]]).unwrap();
    session.guitar.load_song(&dir, "Mine").unwrap();
    session.run(&[], &[], 0.5);
    let st = session.guitar.loop_state();
    assert_eq!((st.slot_bars[1], st.slot_layers[1], st.slot_muted[1]), (1, 2, 0b10));

    let retime =
        |bpm, semitones| session.run(&[], &[Tap { at_s: 0.05, command: Command::Retime { bpm, semitones } }], 3.0);
    let run = retime(100.0, 3);
    assert!(run.events.iter().any(|(_, e)| *e == LoopStatus::Retimed { bpm: 100.0 }), "{:?}", run.events);
    let run = retime(100.0, 13);
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Refused { .. })), "{:?}", run.events);
    std::thread::scope(|s| {
        s.spawn(|| feed_silence(2.0));
        session.guitar.save_song(&dir, "Again").unwrap();
    });
    let again = guitar_pal::song::read(&dir.join("Again")).unwrap();
    let originals = again.loops[0].originals.clone();
    let recorded: Vec<_> = originals.iter().map(|o| (o.track, o.bpm, o.semitones)).collect();
    assert_eq!(recorded, [0, 1, 2].map(|track| (track, 120.0, 0)));
    let loops = [SavedLoop { originals, ..song.loops[0].clone() }];
    assert_eq!((again.bpm, again.semitones, &again.loops[..]), (100.0, 3, &loops[..]));
    for (file, want) in [("2 Verse.wav", 0.1), ("2 Verse layer 1.wav", 0.2), ("2 Verse layer 2.wav", 0.05)] {
        let (_, v) = guitar_pal::song::read_wav(&dir.join("Again").join(file)).unwrap();
        assert!(v.len() >= 2 * (2.4 * SR) as usize && v.iter().all(|s| (s - want).abs() < 1e-3), "{file}");
    }
    // Only another mute: the loops are the same as in the song saved before.
    let mute = |track, on| Tap { at_s: 0.05, command: Command::Mute { slot: 1, track, on } };
    session.run(&[], &[mute(1, false), mute(0, true)], 0.5);
    std::thread::scope(|s| {
        s.spawn(|| feed_silence(2.0));
        session.guitar.save_song(&dir, "Again").unwrap();
    });
    session.run(&[], &[mute(1, true), mute(0, false)], 0.5);
    session.guitar.load_song(&dir, "Again").unwrap();
    session.run(&[], &[], 0.5);
    assert_eq!(session.guitar.loop_state().slot_muted[1], 0b1);
    session.run(&[], &[mute(1, true), mute(0, false)], 0.5);

    let run = session.run(&[], &[Tap { at_s: 0.05, command: Command::OpenCut { slot: 1 } }], 1.0);
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Refused { .. })), "{:?}", run.events);
    assert!(session.guitar.fine_cut(1).is_none(), "a part with layers can't be cut");
    assert_eq!(session.guitar.loop_state().slot_layers[1], 2);

    retime(120.0, 0);
    let st = session.guitar.loop_state();
    assert_eq!((st.bpm, st.semitones, st.slot_layers[1], st.slot_muted[1]), (120.0, 0, 2, 0b10));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// More than fits in the memory for originals (`ORIGINALS_S`): back at the recorded tempo each track is still exactly
/// what it was, and the range of tempos stays that of the recording.
#[test]
#[ignore = "slow"]
fn long_layered_parts_come_back_from_another_tempo() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_long_song_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let frames = 64 * SR as usize;
    let noise = |seed, frames: usize| {
        let mut noise = Noise::new(seed);
        (0..2 * frames).map(|_| 0.2 * noise.next()).collect::<Vec<f32>>()
    };
    let layer = |i| SavedLayer { file: guitar_pal::song::layer_file_name(1, "Verse", i), muted: false };
    let song = Song {
        bpm: 120.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: vec![SavedLoop {
            slot: 1,
            bars: 32,
            file: "2 Verse.wav".into(),
            gain: 1.0,
            muted: false,
            layers: vec![layer(0), layer(1)],
            originals: Vec::new(),
        }],
        semitones: 0,
    };
    let (verse, low, high) = (noise(1, frames + 240), noise(2, frames), noise(3, frames));
    guitar_pal::song::write(&dir.join("Mine"), &song, &[vec![&verse, &low, &high]]).unwrap();
    session.guitar.load_song(&dir, "Mine").unwrap();
    session.run(&[], &[], 0.5);
    assert_eq!(session.guitar.tempo_range(), (60, 240));

    let retime = |bpm: f32| {
        let mut run = session.run(&[], &[Tap { at_s: 0.05, command: Command::Retime { bpm, semitones: 0 } }], 1.0);
        for _ in 0..60 {
            if run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Retimed { .. } | LoopStatus::Refused { .. })) {
                break;
            }
            run = session.run(&[], &[], 1.0);
        }
        assert!(run.events.iter().any(|(_, e)| *e == LoopStatus::Retimed { bpm }), "{bpm}: {:?}", run.events);
        session.run(&[], &[], 0.5);
        assert_eq!(session.guitar.tempo_range(), (60, 240), "at {bpm} BPM");
    };
    let save = |name: &str| {
        std::thread::scope(|s| {
            s.spawn(|| feed_silence(3.0));
            session.guitar.save_song(&dir, name).unwrap();
        });
    };
    [180.0, 90.0].into_iter().for_each(retime);
    // Closed and opened twice at another tempo, the recording is still there.
    for name in ["Slow", "Slower"] {
        save(name);
        session.guitar.load_song(&dir, name).unwrap();
        session.run(&[], &[], 0.5);
        assert_eq!(session.guitar.tempo_range(), (60, 240), "{name}");
    }
    retime(120.0);
    save("Again");
    assert_eq!(guitar_pal::song::read(&dir.join("Again")).unwrap().loops[0].originals, []);
    for file in ["2 Verse.wav", "2 Verse layer 1.wav", "2 Verse layer 2.wav"] {
        let wav = |song: &str| guitar_pal::song::read_wav(&dir.join(song).join(file)).unwrap().1;
        assert!(wav("Mine") == wav("Again"), "{file} is not what was recorded");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Trimmed, undone, cut, layered and saved at another tempo: back at the recorded one, it is the recording again.
#[test]
#[ignore = "slow"]
fn the_recording_survives_trims_cuts_undo_and_layers() {
    let params = Params::default();
    params.set("monitor", 0.0);
    let session = Session::start(params, 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_originals_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bar = 2 * SR as usize;
    let mut noise = Noise::new(7);
    let recording: Vec<f32> = (0..2 * (4 * bar + 240)).map(|_| 0.2 * noise.next()).collect();
    let song = Song {
        bpm: 120.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: vec![SavedLoop {
            slot: 0,
            bars: 4,
            file: "1 Intro.wav".into(),
            gain: 1.0,
            muted: false,
            layers: Vec::new(),
            originals: Vec::new(),
        }],
        semitones: 0,
    };
    guitar_pal::song::write(&dir.join("Mine"), &song, &[vec![&recording]]).unwrap();
    let send = |command, after_s| session.run(&[], &[Tap { at_s: 0.05, command }], after_s);
    let retime = |bpm| {
        // A trim or a cut lets the part play, and the tempo only changes while nothing does.
        send(Command::Loop { action: LoopAction::Stop, slot: None }, 0.5);
        let run = send(Command::Retime { bpm, semitones: 0 }, 4.0);
        assert!(run.events.iter().any(|(_, e)| *e == LoopStatus::Retimed { bpm }), "{bpm}: {:?}", run.events);
    };
    let bars = || session.guitar.loop_state().slot_bars[0];
    let trim = |start, end| {
        send(Command::TrimTake { slot: 0, start, end }, 1.0);
        assert_eq!(bars(), end - start);
    };
    // Saved, `file` is what was recorded from bar `from` on.
    let saved = |name: &str| {
        std::thread::scope(|s| {
            s.spawn(|| feed_silence(2.0));
            session.guitar.save_song(&dir, name).unwrap();
        });
        guitar_pal::song::read(&dir.join(name)).unwrap().loops.remove(0)
    };
    let check = |name: &str, file: &str, from: usize, bars: usize| {
        let (_, v) = guitar_pal::song::read_wav(&dir.join(name).join(file)).unwrap();
        let want = &recording[2 * from * bar..][..2 * bars * bar];
        assert!(v.len() >= want.len() && v[..want.len()] == *want, "{name}/{file} is not bar {from} on");
    };

    let load = |name: &str| {
        session.guitar.load_song(&dir, name).unwrap();
        session.run(&[], &[], 0.5);
    };
    load("Mine");
    retime(96.0);
    trim(1, 3);
    send(Command::Undo, 1.0);
    assert_eq!(bars(), 4);
    trim(1, 3);
    let l = saved("Trimmed");
    assert_eq!(l.originals.iter().map(|o| (o.track, o.bpm)).collect::<Vec<_>>(), [(0, 120.0)]);
    check("Trimmed", &l.originals[0].file, 1, 2);
    retime(120.0);
    let l = saved("Back");
    assert_eq!(l.originals, []);
    check("Back", &l.file, 1, 2);

    // The same by a fine cut, opened again at the other tempo.
    load("Mine");
    retime(96.0);
    send(Command::OpenCut { slot: 0 }, 1.0);
    let cut = session.guitar.fine_cut(0).expect("it can be cut");
    let (start, end) = (cut.start + cut.len / 4, cut.start + 3 * cut.len / 4);
    send(Command::CutTake { slot: 0, start, end, take: Some(cut.take_id()) }, 1.0);
    assert_eq!(bars(), 2);
    let l = saved("Cut");
    assert_eq!(l.originals.len(), 1);
    check("Cut", &l.originals[0].file, 1, 2);
    load("Cut");

    // A layer at 96 BPM leaves the recording of the loop, and has its own once the tempo changes again.
    send(Command::Headphones { connected: Some(true) }, 0.2);
    send(Command::Loop { action: LoopAction::Play, slot: None }, 0.5);
    let played: Vec<f32> = (0..(12.0 * SR) as usize).map(|_| 0.1 * noise.next()).collect();
    let press = |at_s| Tap { at_s, command: Command::Layer };
    session.run(&played, &[press(0.1), press(11.0)], 8.0);
    let layers = || session.guitar.loop_state().slot_layers[0];
    assert_eq!((layers(), session.guitar.loop_state().layering), (1, false));
    let first = saved("Layered");
    assert_eq!(first.originals.iter().map(|o| (o.track, o.bpm)).collect::<Vec<_>>(), [(0, 120.0)]);
    send(Command::Undo, 1.0);
    assert_eq!(layers(), 0);
    send(Command::Redo, 1.0);
    assert_eq!(layers(), 1);
    retime(120.0);
    let l = saved("Both");
    assert_eq!(l.originals.iter().map(|o| (o.track, o.bpm)).collect::<Vec<_>>(), [(1, 96.0)]);
    check("Both", &l.file, 1, 2);
    let wav = |name: &str, file: &str| guitar_pal::song::read_wav(&dir.join(name).join(file)).unwrap().1;
    let layer = wav("Layered", &first.layers[0].file);
    assert!(rms(&layer) > 0.01, "{}", rms(&layer));
    assert!(wav("Both", &l.originals[0].file)[..layer.len()] == layer, "the layer as it was played");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "slow"]
fn an_imported_song_plays_beside_a_loop() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_backing_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("song.wav");
    let song = Player { repeats: 3, level: 0.3, ..Player::default() }.play();
    let stereo: Vec<f32> = song.audio.iter().flat_map(|&s| [s, s]).collect();
    guitar_pal::song::write_wav(&path, SR as u32, &stereo).unwrap();
    let import = Import::open(&path, SR as u32, 4).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let first = &import.sheet.sections[0];
    println!("   {:.1} BPM, {:?}", import.sheet.bpm, import.sheet.sections);
    assert!((import.sheet.bpm - 90.0).abs() < 1.0);
    assert!((first.start_s - song.downbeats[0] as f64 / SR as f64).abs() < 0.04);

    let silence = |s: f32| vec![0.0; (s * SR) as usize];
    let play = |command| {
        session.guitar.backing(command).unwrap();
        session.run(&silence(1.0), &[], 0.0).left()
    };
    let before = rms(&play(BackingCommand::Load(Some(import.track()))));
    let heard = play(BackingCommand::Play(Some(0)));
    let start = (first.start_s * SR as f64).round() as usize;
    let off = (2000..40_000).map(|i| (heard[i] - song.audio[start + i]).abs()).fold(0.0, f32::max);
    assert!(before < 0.001 && off < 0.002, "the song as it is, no effects: {off}, before {before}");
    let quiet = play(BackingCommand::Volume(0.0));
    assert!(rms(&quiet[4800..]) < 0.001, "{}", rms(&quiet[4800..]));
    play(BackingCommand::Stop);
    assert!(rms(&play(BackingCommand::Volume(1.0))) < 0.001, "stopped, not only turned down");

    let (begin, end) = (song.downbeats[0] as f32 / SR, *song.downbeats.last().unwrap() as f32 / SR);
    let run = session.run(&song.audio, &[take(begin - 0.5), take(end + 0.1)], 1.0);
    let (slot, ..) = took(&run).expect("a loop");
    play(BackingCommand::Volume(1.0));
    let both = play(BackingCommand::Play(Some(0)));
    let without: Vec<f32> = (4800..40_000).map(|i| both[i] - song.audio[start + i]).collect();
    println!("   loop and song {:.4}, without the song {:.4}", rms(&both[4800..40_000]), rms(&without));
    assert!(rms(&without) > 0.01, "the loop sounds under the song");
    let alone = play(BackingCommand::Stop);
    assert!(rms(&alone[4800..]) > 0.01, "and goes on without it");
    assert_eq!(session.guitar.loop_state().playing, Some(slot));
    play(BackingCommand::Load(None));
}

#[test]
fn the_flower_sees_the_playing_while_the_speaker_leaves_it_out() {
    let mut session = Session::start(Params::default(), 1.0);
    let run = session.run(&sine(220.0, 0.2, 0.3), &[], 0.0);
    let (mut spectrum, mut wave) = ([0.0; 64], [0.0; 128]);
    let (mic, out) = session.guitar.analyze(&mut spectrum, &mut wave);
    println!("mic rms {mic:.4}, display out rms {out:.4}, played out rms {:.4}", rms(&run.left()));
    assert!(mic > 0.05, "the microphone reaches the display: {mic}");
    assert!(spectrum.iter().any(|&s| s > 0.5), "and its spectrum: {spectrum:?}");
    assert!(out < 0.2 * mic, "the output stays as it was, without the guitar: {out}");
}

/// The switch decides whether the guitar is heard, and over a known loudspeaker it never is.
#[test]
fn the_guitar_is_heard_only_with_the_switch_on_and_never_over_the_speaker() {
    let tone = sine(440.0, 0.5, 0.3);
    let mut wrong = Vec::new();
    for (connected, monitor, heard) in [
        (Some(true), 0.0, false),
        (Some(true), 1.0, true),
        (Some(false), 0.0, false),
        (Some(false), 1.0, false),
        (None, 0.0, false),
        (None, 1.0, true),
    ] {
        let params = Params::default();
        params.set("monitor", monitor);
        let session = Session::start(params, 4.0);
        let plugged = Tap { at_s: 0.1, command: Command::Headphones { connected } };
        session.run(&vec![0.0; (0.2 * SR) as usize], &[plugged], 0.0);
        let level = rms(&session.run(&tone, &[], 0.0).left()[(0.2 * SR) as usize..]);
        println!("headphones {connected:?}, switch {monitor}: {level:.4}");
        if (level > 0.02) != heard || (!heard && level > 1e-3) {
            wrong.push((connected, monitor, level));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The last take is cut anew, to the frame: alone it sets the tempo, beside another part it moves by whole bars.
#[test]
fn the_last_take_is_cut_finely() {
    let player = Player { repeats: 3, ..Player::default() };
    let played = player.play();
    let (first, last) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
    let session = Session::start(Params::default(), 8.0);
    let cut = |run: &Run| {
        run.events.iter().rev().find_map(|(_, e)| match e {
            LoopStatus::Took { slot, bars, bpm, .. } => Some((*slot, *bars, *bpm)),
            _ => None,
        })
    };
    let anew = |slot, start, end| [Tap { at_s: 0.1, command: Command::CutTake { slot, start, end, take: None } }];
    session.run(&played.audio, &[take(first - 0.5), take(last + 0.1)], 1.0);
    let now = session.guitar.fine_cut(0).expect("the take is kept");
    assert!(now.free && now.frames() > now.start + now.len, "{} {} {}", now.frames(), now.start, now.len);

    // Every strum is found, within 15 ms of where it was played; the take begins at the first tap.
    let begin = ((first - 0.5) * SR) as isize;
    let missed: Vec<_> = played.downbeats[..12]
        .iter()
        .filter(|&&at| !now.strikes().iter().any(|&s| (s as isize + begin - at as isize).abs() < (0.03 * SR) as isize))
        .collect();
    println!("   {} strikes, start {} len {}, missed {missed:?}", now.strikes().len(), now.start, now.len);
    assert!(missed.is_empty(), "{missed:?} in {:?}", now.strikes());

    // Two of the four bars, 5 ms later: a little slower.
    let (start, end) = (now.start + 240, now.start + now.len / 2 + 480);
    let plan = now.plan(start, end).unwrap();
    let run = session.run(&[], &anew(0, start, end), 7.0);
    assert_eq!(cut(&run), Some((0, 2, plan.bpm)), "{:?}", run.events);
    let st = session.guitar.loop_state();
    assert_eq!((st.slot_bars[0], st.playing, st.bpm), (2, Some(0), plan.bpm));
    let after = session.guitar.fine_cut(0).expect("it can be cut again");
    assert_eq!(after.start, start);
    assert!((after.len as isize - plan.len as isize).abs() <= 4, "{} {}", after.len, plan.len);

    // Refused while the part is copied out: the cut stays as it is, and can be changed again afterwards.
    let path = std::env::temp_dir().join(format!("guitar_pal_cut_{}.wav", std::process::id()));
    let done = session.guitar.export_wav(Export::Part(0), path.clone());
    std::thread::sleep(std::time::Duration::from_millis(100));
    session.guitar.send(&Command::CutTake { slot: 0, start: start + 480, end: end + 480, take: None }).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let run = session.run(&[], &[], 1.0);
    done.recv_timeout(std::time::Duration::from_secs(5)).unwrap().unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Refused { .. })), "{:?}", run.events);
    assert_eq!(cut(&run), None, "{:?}", run.events);
    let kept = session.guitar.fine_cut(0).expect("the take is still kept");
    assert_eq!((kept.start, kept.len, kept.bpm), (after.start, after.len, after.bpm));

    // There is a cut at any time, also while the looper has yet to answer: it does so only in `run`.
    for (start, end) in [(start + 480, end + 480), (start, end)] {
        session.guitar.send(&Command::CutTake { slot: 0, start, end, take: Some(now.take_id()) }).unwrap();
        let since = std::time::Instant::now();
        while since.elapsed().as_millis() < 100 {
            assert!(session.guitar.fine_cut(0).is_some());
        }
        let run = session.run(&[], &[], 0.5);
        assert!(cut(&run).is_some(), "{:?}", run.events);
        assert_eq!(session.guitar.fine_cut(0).map(|c| c.start), Some(start));
    }

    // Chosen in another take: refused, and nothing changes.
    let other = Command::CutTake { slot: 0, start: start + 480, end: end + 480, take: Some(now.take_id() + 1) };
    let run = session.run(&[], &[Tap { at_s: 0.1, command: other }], 0.5);
    let why = run.events.iter().find_map(|(_, e)| match e {
        LoopStatus::Refused { why, .. } => Some(why.as_str()),
        _ => None,
    });
    assert_eq!((why, cut(&run)), (Some("take"), None), "{:?}", run.events);
    assert_eq!(session.guitar.fine_cut(0).map(|c| c.start), Some(start));

    // Whole bars can still be chosen, from the bar line the cut has set.
    let bar = after.len / 2;
    let first_bar = session.guitar.trim_range(0).start;
    let trim = Command::TrimTake { slot: 0, start: first_bar + 1, end: first_bar + 2 };
    let run = session.run(&[], &[Tap { at_s: 0.1, command: trim }], 1.0);
    assert_eq!(cut(&run).map(|c| c.1), Some(1), "{:?}", run.events);
    let moved = session.guitar.fine_cut(0).unwrap();
    assert!((moved.start as isize - (start + bar) as isize).abs() <= 4, "{} {start} {bar}", moved.start);

    let fade = |seconds| [Tap { at_s: 0.1, command: Command::StopFade { seconds } }];
    session.run(&[], &fade(8.0), 0.5);
    assert!(session.guitar.loop_state().playing.is_some());
    let heard = session.guitar.play_seam(0, moved.start, moved.start + moved.len).unwrap();
    let seam = session.run(&[], &[], 3.0);
    let st_now = session.guitar.loop_state();
    assert!(heard && st_now.playing.is_none() && !st_now.fading, "the loop stops for it at once");
    session.run(&[], &fade(0.0), 0.5);
    assert!(rms(&seam.left()) > 0.005, "{}", rms(&seam.left()));

    // A second part has the tempo of the first one.
    let bpm = st.bpm;
    let second = Player { seed: 9, bpm, repeats: 2, ..Player::default() }.play();
    let (a, b) = (second.downbeats[0] as f32 / SR, *second.downbeats.last().unwrap() as f32 / SR);
    session.run(&second.audio, &[take(a - 0.3), take(b + 0.1)], 1.0);
    let now = session.guitar.fine_cut(1).expect("the second take");
    assert_ne!(now.take_id(), after.take_id());
    assert!(!now.free && session.guitar.fine_cut(0).is_none());
    let bar = now.len / now.plan(now.start, now.start + now.len).unwrap().bars as usize;
    let run = session.run(&[], &anew(1, now.start + 480, now.start + 480 + bar + 900), 1.0);
    let (slot, bars, tempo) = cut(&run).expect("cut");
    assert_eq!((slot, bars), (1, 1), "{:?}", run.events);
    assert!((tempo - session.guitar.loop_state().bpm).abs() < 0.01);
    let run = session.run(&[], &anew(1, 480, 480), 1.0);
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Refused { .. })), "{:?}", run.events);
}

/// The parts are copied out one after another: one that changes meanwhile must not be saved with the old tempo or bars.
#[test]
#[ignore = "slow"]
fn a_song_is_not_saved_while_a_part_changes() {
    let session = Session::start(Params::default(), 3.0);
    let dir = std::env::temp_dir().join(format!("guitar_pal_changing_song_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let part = |slot: usize| SavedLoop {
        slot,
        bars: 2,
        file: format!("{slot}.wav"),
        gain: 1.0,
        muted: false,
        layers: Vec::new(),
        originals: Vec::new(),
    };
    let song = Song {
        bpm: 120.0,
        beats_per_bar: 4,
        rate: SR as u32,
        names: session.guitar.slot_names().to_vec(),
        loops: vec![part(0), part(1)],
        semitones: 0,
    };
    let audio = vec![0.1; 2 * (4 * SR as usize + 240)];
    guitar_pal::song::write(&dir.join("Mine"), &song, &[vec![&audio], vec![&audio]]).unwrap();
    session.guitar.load_song(&dir, "Mine").unwrap();
    session.run(&[], &[], 0.5);
    // Without input the looper stands still: it trims only once the song is being saved.
    session.guitar.send(&Command::TrimTake { slot: 1, start: 0, end: 1 }).unwrap();
    let saved = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            feed_silence(2.0);
        });
        session.guitar.save_song(&dir, "Mine")
    });
    assert_eq!(session.guitar.loop_state().slot_bars[1], 1, "trimmed");
    assert!(saved.is_err());
    assert_eq!(guitar_pal::song::read(&dir.join("Mine")).unwrap(), song, "the song from before stays");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A part whose take is gone is cut out of what it still holds, trimmed bars included.
#[test]
fn an_older_part_is_cut_finely() {
    let session = Session::start(Params::default(), 8.0);
    let mut bpm = 90.0;
    for (seed, repeats) in [(3, 3), (9, 2)] {
        let played = Player { seed, bpm, repeats, ..Player::default() }.play();
        let (a, b) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
        session.run(&played.audio, &[take(a - 0.5), take(b + 0.1)], 1.0);
        bpm = session.guitar.loop_state().bpm;
    }
    let trim = Command::TrimTake { slot: 0, start: 1, end: 3 };
    session.run(&[], &[Tap { at_s: 0.1, command: trim }], 4.0);
    assert!(session.guitar.fine_cut(0).is_none());

    session.run(&[], &[Tap { at_s: 0.1, command: Command::OpenCut { slot: 0 } }], 2.0);
    let now = session.guitar.fine_cut(0).expect("what the part holds");
    let bar = now.len / 2;
    assert_eq!((now.start, now.free), (bar, false), "bars 2 and 3");
    assert!(now.frames() >= 4 * bar && now.strikes().len() >= 12, "{} {:?}", now.frames(), now.strikes());

    // The lengths offered for the take before are gone with it.
    let run = session.run(&[], &[Tap { at_s: 0.1, command: Command::TakeLength { bars: 4 } }], 0.5);
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Refused { why, .. } if why == "length")));

    // Earlier than the trim allows, and longer.
    let (start, end) = (480, 480 + 3 * bar);
    let command = Command::CutTake { slot: 0, start, end, take: Some(now.take_id()) };
    let run = session.run(&[], &[Tap { at_s: 0.1, command }], 3.0);
    let st = session.guitar.loop_state();
    assert_eq!((st.slot_bars[0], st.playing, st.bpm, st.undo), (3, Some(0), bpm, Some(0)), "{:?}", run.events);
    let begun = run.events.iter().find(|(_, e)| matches!(e, LoopStatus::Took { .. })).expect("cut").0;
    let wave = now.wave(start, start + SR as usize, 20);
    let from = (begun * SR) as usize;
    let heard: Vec<f32> = run.left()[from..from + SR as usize].chunks(SR as usize / 20).map(peak).collect();
    println!("   take {wave:.3?}\n   out  {heard:.3?}");
    assert_eq!(session.guitar.fine_cut(0).map(|c| (c.start, c.len)), Some((start, 3 * bar)));

    session.run(&[], &[Tap { at_s: 0.1, command: Command::Undo }], 1.0);
    assert_eq!(session.guitar.loop_state().slot_bars[0], 2, "undone");
    let run = session.run(&[], &[Tap { at_s: 0.1, command: Command::OpenCut { slot: 5 } }], 1.0);
    assert!(run.events.iter().any(|(_, e)| matches!(e, LoopStatus::Refused { .. })), "{:?}", run.events);
}

/// The microphone hears the loop from the loudspeaker a little longer than it plays: that is not in the next take.
/// Over headphones nothing is cut off.
#[test]
#[ignore = "slow"]
fn a_take_begins_after_the_loop_before_it() {
    const HEARD_S: f32 = 0.1;
    let mut wrong = Vec::new();
    for speaker in [true, false] {
        let session = Session::start(Params::default(), 8.0);
        let played = Player { repeats: 3, ..Player::default() }.play();
        let (a, b) = (played.downbeats[0] as f32 / SR, *played.downbeats.last().unwrap() as f32 / SR);
        let plugged = Tap { at_s: 0.0, command: Command::Headphones { connected: Some(!speaker) } };
        session.run(&played.audio, &[plugged, take(a - 0.5), take(b + 0.1)], 1.0);
        assert!(session.guitar.loop_state().playing.is_some());

        let bpm = session.guitar.loop_state().bpm;
        let mut next = Player { seed: 9, bpm, repeats: 2, ..Player::default() }.play();
        let (first, last) = (next.downbeats[0] as f32 / SR, *next.downbeats.last().unwrap() as f32 / SR);
        let tapped = first - 0.6;
        let echo = &played.audio[played.downbeats[0]..];
        for (s, e) in next.audio[..((tapped + HEARD_S) * SR) as usize].iter_mut().zip(echo) {
            *s += e;
        }
        session.run(&next.audio, &[take(tapped), take(last + 0.1)], 1.0);
        let cut = session.guitar.fine_cut(1).expect("the second take");
        let head = cut.wave(0, (HEARD_S * SR) as usize, 1)[0];
        println!("   speaker {speaker}: the take begins with {head:.4}");
        if (head > 0.01) == speaker {
            wrong.push((speaker, head));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// How far each sample is from what the two before it say of a tone of `hz`: next to nothing, but for clicks.
fn clicks_in(v: &[f32], hz: f32) -> f32 {
    let c = 2.0 * (std::f32::consts::TAU * hz / SR).cos();
    v.windows(3).map(|s| (s[2] - c * s[1] + s[0]).abs()).fold(0.0, f32::max)
}

/// A tone is played live from the first sample on, recorded, looped, layered over by the guitar, changed to another
/// part, stopped, and made faster: at no moment does the sound jump.
#[test]
#[ignore = "slow"]
fn a_steady_tone_never_clicks() {
    const HZ: f32 = 220.0;
    const CLICK: f32 = 0.004;
    // It begins and ends softly: a hard edge would be a click of its own.
    let tone = |s: f32| {
        let (n, soft) = ((s * SR) as usize, 0.05 * SR);
        let phase = |i: usize| std::f64::consts::TAU * HZ as f64 * i as f64 / SR as f64;
        let level = |i: usize| 0.3 * (i.min(n - i) as f32 / soft).min(1.0);
        (0..n).map(|i| level(i) * phase(i).sin() as f32).collect::<Vec<_>>()
    };
    let mut clicked = tone(1.0);
    let clean = clicks_in(&clicked, HZ);
    clicked[20_000..].iter_mut().for_each(|v| *v *= 0.95);
    let found = clicks_in(&clicked, HZ);
    assert!(clean < CLICK / 10.0 && found > CLICK, "the measure: {clean} without, {found} with a click");

    let params = Params::default();
    for (knob, value) in [("monitor", 1.0), ("effects", 0.0), ("output_gain_db", -6.0)] {
        params.set(knob, value);
    }
    let session = Session::start(params, 4.0);
    let play = |at_s: f32, slot| tap(at_s, LoopAction::Play, Some(slot));
    let headphones = Tap { at_s: 0.0, command: Command::Headphones { connected: Some(true) } };
    let tempo = Tap { at_s: 0.0, command: Command::Tempo { bpm: 120.0, beats_per_bar: 4 } };
    let mut wrong = Vec::new();
    let mut check = |what: &str, left: &[f32], loud: bool| {
        let worst = clicks_in(left, HZ);
        println!("{what}: {worst:.5}, rms {:.3}", rms(left));
        if worst >= CLICK || (loud && rms(left) < 0.02) {
            wrong.push(format!("{what}: a jump of {worst}, rms {}", rms(left)));
        }
    };
    check("start", &session.run(&tone(3.0), &[headphones, tempo], 1.0).left(), true);
    for part in ["Verse", "Chorus"] {
        let run = session.run(&tone(9.0), &[take(0.1), take(6.0)], 5.0);
        check(part, &run.left(), true);
        check("stop", &session.run(&[], &[tap(0.5, LoopAction::Stop, None)], 2.0).left(), false);
    }
    let st = session.guitar.loop_state();
    assert!(st.slot_bars[0] > 0 && st.slot_bars[1] > 0, "{st:?}");
    check("parts", &session.run(&[], &[play(0.1, "Verse"), play(3.0, "Chorus")], 12.0).left(), true);
    check("stop", &session.run(&[], &[tap(0.5, LoopAction::Stop, None)], 2.0).left(), false);
    for bpm in [140.0, 90.0] {
        let run = session.run(&[], &[Tap { at_s: 0.1, command: Command::Retime { bpm, semitones: 0 } }], 3.0);
        assert!(run.events.iter().any(|(_, e)| *e == LoopStatus::Retimed { bpm }), "{:?}", run.events);
        check("another tempo", &session.run(&[], &[play(0.1, "Verse"), play(3.0, "Chorus")], 12.0).left(), true);
        check("stop", &session.run(&[], &[tap(0.5, LoopAction::Stop, None)], 2.0).left(), false);
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The parts play faster, the click with them, and back at the recorded tempo they are what was recorded.
#[test]
#[ignore = "slow"]
fn recorded_parts_play_at_another_tempo_and_go_back() {
    let session = Session::start(Params::default(), 4.0);
    let verse = Player { repeats: 3, ..Player::default() }.play();
    let (first, last) = (verse.downbeats[0] as f32 / SR, *verse.downbeats.last().unwrap() as f32 / SR);
    let run = session.run(&verse.audio, &[take(first - 0.5), take(last + 0.1)], 1.0);
    let (slot, bars, recorded, _) = took(&run).expect("the verse");
    let retime = |bpm: f32| {
        let run = session.run(&[], &[Tap { at_s: 0.05, command: Command::Retime { bpm, semitones: 0 } }], 3.0);
        run.events.into_iter().map(|(_, e)| e).collect::<Vec<_>>()
    };
    let refused = retime(120.0);
    assert!(refused.iter().any(|e| matches!(e, LoopStatus::Refused { .. })), "while it plays: {refused:?}");
    session.run(&[], &[tap(0.05, LoopAction::Stop, None)], 2.0);

    let dir = std::env::temp_dir().join(format!("guitar_pal_retime_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let export = |name: &str| {
        let path = dir.join(name);
        let done = session.guitar.export_wav(Export::Part(slot), path.clone());
        session.run(&vec![0.0; SR as usize], &[], 1.0);
        done.recv_timeout(std::time::Duration::from_secs(20)).unwrap().unwrap();
        guitar_pal::song::read_wav(&path).unwrap().1
    };
    let original = export("original.wav");
    let refused = retime(2.5 * recorded);
    assert!(refused.iter().any(|e| matches!(e, LoopStatus::Refused { why, .. } if why == "range")), "{refused:?}");

    let events = retime(120.0);
    assert!(events.contains(&LoopStatus::Retimed { bpm: 120.0 }), "{events:?}");
    let st = session.guitar.loop_state();
    assert_eq!((st.bpm, st.click_bpm, st.slot_bars[slot]), (120.0, 120.0, bars));
    let faster = export("faster.wav");
    assert_eq!(faster.len(), 2 * (bars as f32 * 2.0 * SR) as usize);
    assert!((rms(&faster) / rms(&original) - 1.0).abs() < 0.15, "{} was {}", rms(&faster), rms(&original));

    let events = retime(recorded.round());
    assert!(events.contains(&LoopStatus::Retimed { bpm: recorded }), "{events:?}");
    let back = export("back.wav");
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(back.len(), original.len());
    let off = back.iter().zip(&original).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < 1e-3, "not what was recorded: {off}");
}
