use super::*;

const RATE: f32 = 8_000.0;
/// 120 BPM in 4/4 at 8 kHz: 16 000 frames a bar.
const BAR: usize = 16_000;

#[derive(Default)]
struct Collect {
    events: Vec<(u64, LoopEvent)>,
    freed: usize,
    now: u64,
    exported: Option<Exported>,
    captured: Option<(u64, Box<[f32]>)>,
}

impl Sink for Collect {
    fn event(&mut self, e: LoopEvent) {
        self.events.push((self.now, e));
    }
    fn free(&mut self, _: Box<[f32]>) {
        self.freed += 1;
    }
    fn exported(&mut self, copy: Exported) {
        self.exported = Some(copy);
    }
    fn captured(&mut self, from: u64, audio: Box<[f32]>) {
        self.captured = Some((from, audio));
    }
}

#[test]
fn a_capture_copies_the_history_once_it_is_played() {
    let (mut l, mut c) = looper();
    run_in(&mut l, &mut c, 3000, 256, ramp);
    l.command(LoopCommand::Capture { from: 1000, into: vec![0.0; 2 * 4000].into() }, &mut c);
    run_in(&mut l, &mut c, 1000, 256, ramp);
    assert!(c.captured.is_none(), "not all of it is played yet");
    run_in(&mut l, &mut c, 2100, 256, ramp);
    let (from, pcm) = c.captured.take().expect("the capture");
    assert_eq!(from, 1000);
    assert!(pcm.chunks(2).enumerate().all(|(i, f)| f[0] == ramp(1000 + i as u64) && f[1] == f[0]));
}

#[test]
fn a_placed_loop_plays_on_where_it_was_played() {
    let mut l = Looper::new(RATE);
    let mut c = Collect::default();
    run_in(&mut l, &mut c, 3 * BAR, 256, |_| 0.0);
    // 2 bars at 120 BPM that began 2.5 bars ago; with a 100 BPM bar of 19 200 frames the loop is 2 such bars.
    let bar = 19_200;
    let audio: Vec<f32> = (0..2 * (2 * bar + 40)).map(|k| ramp((k / 2) as u64)).collect();
    let anchor = l.now - (5 * bar / 2) as u64;
    l.command(
        LoopCommand::Place { slot: 3, audio: audio.into(), bars: 2, tempo: Some((100.0, 4)), anchor, adjust: false },
        &mut c,
    );
    let out = run(&mut l, &mut c, 1000, |_| 0.0);
    assert!(events(&c).contains(&LoopEvent::Tempo { bpm: 100.0, beats_per_bar: 4 }), "{:?}", events(&c));
    assert!(events(&c).contains(&LoopEvent::Playing { slot: 3 }));
    let entry = (ENTRY_S * RATE) as usize;
    for (k, &v) in out.iter().enumerate().skip(entry) {
        assert_eq!(v, ramp((bar / 2 + k) as u64), "frame {k}: half a bar into its second pass");
    }
    let st = l.state().snapshot();
    assert_eq!((st.playing, st.bar, st.bars, st.slot_bars[3]), (Some(3), 0, 2, 2));
    let other = vec![0.0; 2 * 2 * bar].into();
    l.command(
        LoopCommand::Place { slot: 4, audio: other, bars: 1, tempo: Some((90.0, 4)), anchor: l.now, adjust: false },
        &mut c,
    );
    assert_eq!(c.events.last().map(|e| e.1), Some(LoopEvent::Refused { slot: Some(4), why: Refusal::Tempo }));
}

#[test]
fn a_song_plays_its_parts_in_turn_and_again_from_the_chosen_one() {
    let (mut l, mut c) = looper();
    for (slot, bars, level) in [(0, 1, 0.1), (1, 2, 0.2), (2, 1, 0.3)] {
        let audio = vec![level; 2 * (bars * BAR + 40)].into();
        l.command(LoopCommand::Load { slot, audio, bars: bars as u32 }, &mut c);
    }
    let mut parts = [(0, 0); SONG_PARTS];
    parts[..3].copy_from_slice(&[(0, 1), (1, 2), (2, 2)]);
    l.command(LoopCommand::Song { parts, len: 3, again: 1 }, &mut c);
    let out = run_in(&mut l, &mut c, 20 * BAR, 256, |_| 0.0);
    let level_in_bar = |b: usize| (out[b * BAR + BAR / 2] * 10.0).round() as i32;
    let bars: Vec<i32> = (0..20).map(level_in_bar).collect();
    // Intro once, verse 2×2 bars, chorus 2×1, then verse and chorus again without the intro.
    assert_eq!(bars, [1, 2, 2, 2, 2, 3, 3, 2, 2, 2, 2, 3, 3, 2, 2, 2, 2, 3, 3, 2]);
    assert_eq!(l.state().snapshot().song_part, Some(1));
    l.command(LoopCommand::Stop, &mut c);
    assert_eq!(l.state().snapshot().song_part, Some(1), "published on the next callback");
    run(&mut l, &mut c, 1, |_| 0.0);
    assert_eq!(l.state().snapshot().song_part, None);
}

fn looper() -> (Looper, Collect) {
    let mut l = Looper::new(RATE);
    let mut c = Collect::default();
    l.command(LoopCommand::Tempo { bpm: 120.0, beats_per_bar: 4 }, &mut c);
    (l, c)
}

fn buffer() -> Box<[f32]> {
    vec![0.0; 2 * (16 * BAR + 40)].into()
}

/// Feeds `frames` of `input(frame)` one frame at a time, so every event carries its exact frame.
fn run(l: &mut Looper, c: &mut Collect, frames: usize, input: impl Fn(u64) -> f32) -> Vec<f32> {
    run_in(l, c, frames, 1, input)
}

fn run_in(l: &mut Looper, c: &mut Collect, frames: usize, block: usize, input: impl Fn(u64) -> f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let mut done = 0;
    while done < frames {
        let n = block.min(frames - done);
        let mut left: Vec<f32> = (0..n).map(|i| input(l.now + i as u64)).collect();
        let mut right = left.clone();
        c.now = l.now;
        let mut clicks = vec![0.0; n];
        l.process(&mut left, &mut right, &mut clicks, c);
        out.extend(left.iter().zip(&clicks).map(|(l, c)| l + c));
        done += n;
    }
    c.now = l.now;
    out
}

fn ramp(f: u64) -> f32 {
    (f % 1000) as f32 / 1000.0
}

fn events(c: &Collect) -> Vec<LoopEvent> {
    c.events.iter().map(|e| e.1).collect()
}

#[test]
fn a_queued_slot_takes_over_on_the_next_bar_line() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 4, |_| 0.5);
    record_while_stopped(&mut l, &mut c, 1, 8);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, BAR + 100, |_| 0.0);
    l.command(LoopCommand::Play { slot: 1, switch: Switch::NextBar }, &mut c);
    let queued_at = l.now;
    run(&mut l, &mut c, 2 * BAR, |_| 0.0);
    let switched =
        c.events.iter().find(|e| e.1 == LoopEvent::Playing { slot: 1 } && e.0 > queued_at).map(|e| e.0).unwrap();
    let origin = l.origin.unwrap();
    assert!(switched > queued_at && (switched - origin) % BAR as u64 == 0, "{switched} {origin}");
    assert_eq!(switched - origin, 2 * BAR as u64);
}

#[test]
fn loop_end_waits_for_the_loop_and_slots_of_different_length_alternate() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 4, |_| 0.5);
    record_while_stopped(&mut l, &mut c, 1, 8);
    l.command(LoopCommand::Play { slot: 1, switch: Switch::LoopEnd }, &mut c);
    let start = l.now;
    run(&mut l, &mut c, BAR, |_| 0.0);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::LoopEnd }, &mut c);
    run(&mut l, &mut c, 9 * BAR, |_| 0.0);
    l.command(LoopCommand::Play { slot: 1, switch: Switch::LoopEnd }, &mut c);
    run(&mut l, &mut c, 5 * BAR, |_| 0.0);
    let at: Vec<u64> = c
        .events
        .iter()
        .filter(|e| matches!(e.1, LoopEvent::Playing { .. }) && e.0 >= start)
        .map(|e| e.0 - start)
        .collect();
    assert_eq!(at, [0, 8 * BAR as u64, 12 * BAR as u64]);
}

#[test]
fn stop_is_at_once_and_fades_out() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 2, 2, |_| 0.5);
    run(&mut l, &mut c, BAR / 2, |_| 0.0);
    let at = l.now;
    l.command(LoopCommand::Stop, &mut c);
    assert_eq!(c.events.last().map(|e| e.1), Some(LoopEvent::Stopped));
    let out = run(&mut l, &mut c, BAR, |_| 0.0);
    assert!(!l.state().snapshot().running);
    let seam = (SEAM_S * RATE) as usize;
    assert!(out[2 * seam..].iter().all(|&v| v == 0.0), "{at}");
}

#[test]
fn clearing_the_playing_part_stops_and_frees_it_after_the_fade() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 1, 2, |_| 0.5);
    run(&mut l, &mut c, BAR / 3, |_| 0.0);
    l.command(LoopCommand::Delete { slot: 1 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Stopped));
    let out = run(&mut l, &mut c, BAR / 4, |_| 0.0);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Cleared { slot: 1 }));
    assert_eq!(l.slots[1].len, 0);
    let seam = (SEAM_S * RATE) as usize;
    assert!(out[2 * seam..].iter().all(|&v| v == 0.0));
}

#[test]
fn every_pending_clear_completes_and_its_slot_is_closed_meanwhile() {
    let (mut l, mut c) = looper();
    for slot in [0, 1] {
        l.command(LoopCommand::Load { slot, audio: vec![0.5; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    }
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Empty }));
    l.command(LoopCommand::Export { slot: 0, whole: false, into: buffer() }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Empty }));
    l.command(LoopCommand::Play { slot: 1, switch: Switch::NextBar }, &mut c);
    l.command(LoopCommand::Delete { slot: 1 }, &mut c);
    run(&mut l, &mut c, BAR / 4, |_| 0.0);
    let ev = events(&c);
    assert!(ev.contains(&LoopEvent::Cleared { slot: 0 }) && ev.contains(&LoopEvent::Cleared { slot: 1 }), "{ev:?}");
}

#[test]
fn a_short_placement_changes_nothing() {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Load { slot: 2, audio: vec![0.5; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    l.command(LoopCommand::Play { slot: 2, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    let short = vec![0.0; 2 * BAR].into();
    l.command(LoopCommand::Place { slot: 2, audio: short, bars: 2, tempo: None, anchor: l.now, adjust: false }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(2), why: Refusal::Slot }));
    assert_eq!((l.voice.map(|v| v.slot), l.slots[2].len), (Some(2), BAR as u64));
}

#[test]
fn the_loops_keep_their_tempo_and_the_metronome_can_leave_it_until_one_plays() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 2, |_| 0.5);
    l.command(LoopCommand::Reset, &mut c);
    l.command(LoopCommand::Tempo { bpm: 90.0, beats_per_bar: 3 }, &mut c);
    assert_eq!(c.events.last().unwrap().1, LoopEvent::Tempo { bpm: 90.0, beats_per_bar: 3 });
    record(&mut l, &mut c, 0, 1, |_| 0.5);
    l.command(LoopCommand::Stop, &mut c);
    run(&mut l, &mut c, 2 * BAR, |_| 0.0);
    let tempi = |l: &Looper| (l.state().snapshot().bpm, l.state().snapshot().click_bpm);
    l.command(LoopCommand::Metronome(true), &mut c);
    l.command(LoopCommand::Tempo { bpm: 60.0, beats_per_bar: 4 }, &mut c);
    let out = run(&mut l, &mut c, 3 * RATE as usize, |_| 0.0);
    assert_eq!(tempi(&l), (90.0, 60.0));
    let at = clicks(&out);
    assert!(at.windows(2).all(|w| w[1] - w[0] == RATE as usize) && at.len() >= 2, "{at:?}");
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    assert_eq!(tempi(&l), (90.0, 90.0));
    l.command(LoopCommand::Tempo { bpm: 100.0, beats_per_bar: 4 }, &mut c);
    assert_eq!(c.events.last().unwrap().1, LoopEvent::Refused { slot: None, why: Refusal::Tempo });
}

#[test]
fn an_exported_loop_loads_back_and_plays_the_same() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 2, ramp);
    run(&mut l, &mut c, 100, |_| 0.0);
    l.command(LoopCommand::Export { slot: 0, whole: false, into: buffer() }, &mut c);
    l.command(LoopCommand::Export { slot: 0, whole: false, into: buffer() }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Busy }), "{:?}", events(&c));
    run_in(&mut l, &mut c, 4 * BAR, 256, |_| 0.0);
    let copy = c.exported.take().unwrap_or_else(|| panic!("{:?}", events(&c)));
    let (audio, frames) = (copy.audio(), copy.frames);
    let seam = (SEAM_S * RATE) as u64;
    assert_eq!((copy.slot, frames), (0, 2 * BAR as u64 + seam));
    let original = l.slots[0].buffer.as_ref().unwrap()[..2 * frames as usize].to_vec();
    assert_eq!(audio, &original[..]);

    l.command(LoopCommand::Reset, &mut c);
    l.command(LoopCommand::Load { slot: 3, audio: audio.into(), bars: 2 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Loaded { slot: 3, bars: 2 }));
    l.command(LoopCommand::Play { slot: 3, switch: Switch::NextBar }, &mut c);
    let out = run(&mut l, &mut c, 2 * BAR, |_| 0.0);
    let entry = (ENTRY_S * RATE) as usize;
    for (k, &v) in out.iter().enumerate().skip(entry) {
        assert_eq!(v, original[2 * k], "frame {k}");
    }
}

/// Puts `bars` of `input` into `slot`, seam included, and plays it.
fn record(l: &mut Looper, c: &mut Collect, slot: usize, bars: usize, input: fn(u64) -> f32) {
    let frames = bars as u64 * l.clock.samples_per_bar() + l.seam();
    let audio = (0..frames).flat_map(|f| [input(f); 2]).collect();
    l.command(LoopCommand::Load { slot, audio, bars: bars as u32 }, c);
    l.command(LoopCommand::Play { slot, switch: Switch::NextBar }, c);
}

fn record_while_stopped(l: &mut Looper, c: &mut Collect, slot: usize, bars: usize) {
    l.command(LoopCommand::Stop, c);
    run(l, c, BAR, |_| 0.0);
    record(l, c, slot, bars, |_| 0.25);
    l.command(LoopCommand::Stop, c);
    run(l, c, BAR, |_| 0.0);
}

fn place(slot: usize, bars: usize, bar: usize, level: f32, bpm: f32, anchor: u64, adjust: bool) -> LoopCommand {
    let audio = vec![level; 2 * (bars * bar + 40)].into();
    LoopCommand::Place { slot, audio, bars: bars as u32, tempo: Some((bpm, 4)), anchor, adjust }
}

/// The level a playing slot of constant samples has now, past the fade-in.
fn level(l: &mut Looper, c: &mut Collect) -> f32 {
    *run(l, c, 100, |_| 0.0).last().unwrap()
}

#[test]
fn a_part_plays_at_its_volume_and_glides_to_a_new_one() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.5, 120.0, 0, false), &mut c);
    assert_eq!(level(&mut l, &mut c), 0.5);
    l.command(LoopCommand::Volume { slot: 0, gain: 0.5 }, &mut c);
    let out = run(&mut l, &mut c, BAR / 4, |_| 0.0);
    let jump = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(jump < 0.01, "no click: {jump}");
    assert!((level(&mut l, &mut c) - 0.25).abs() < 1e-4);
    for bad in [f32::NAN, f32::INFINITY] {
        l.command(LoopCommand::Volume { slot: 0, gain: bad }, &mut c);
    }
    l.command(LoopCommand::Volume { slot: SLOTS, gain: 1.0 }, &mut c);
    assert_eq!(l.state().snapshot().slot_gain[0], 0.5);
    l.command(LoopCommand::Volume { slot: 0, gain: 9.0 }, &mut c);
    run(&mut l, &mut c, 1, |_| 0.0);
    assert_eq!(l.state().snapshot().slot_gain[0], MAX_GAIN);
}

#[test]
fn the_volume_stays_with_the_part_through_retake_delete_and_undo() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.5, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Volume { slot: 0, gain: 0.5 }, &mut c);
    let now = l.now;
    l.command(place(0, 1, BAR, 0.25, 120.0, now, false), &mut c);
    run(&mut l, &mut c, BAR / 4, |_| 0.0);
    assert_eq!(l.state().snapshot().slot_gain[0], 0.5, "a retake");
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, BAR / 4, |_| 0.0);
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    run(&mut l, &mut c, 1, |_| 0.0);
    assert_eq!(l.state().snapshot().slot_gain[0], 0.5, "undone");
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, BAR / 4, |_| 0.0);
    let now = l.now;
    l.command(place(0, 1, BAR, 0.25, 120.0, now, false), &mut c);
    assert_eq!(level(&mut l, &mut c), 0.25, "a new part");
}

#[test]
fn a_part_recorded_while_the_deleted_one_fades_is_a_new_one() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.5, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Volume { slot: 0, gain: 0.5 }, &mut c);
    run(&mut l, &mut c, 1_000, |_| 0.0);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    let now = l.now;
    l.command(place(0, 1, BAR, 0.25, 120.0, now, false), &mut c);
    assert_eq!(level(&mut l, &mut c), 0.25, "at its own volume");
    assert_eq!((l.state().snapshot().undo, c.freed), (None, 1), "the deleted part is not its past");
}

#[test]
fn another_cut_of_the_first_take_fits_beside_a_newer_part() {
    let (mut l, mut c) = looper();
    l.command(place(0, 2, BAR, 0.5, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Load { slot: 1, audio: vec![0.1; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    l.command(place(0, 1, BAR, 0.25, 120.0, 0, true), &mut c);
    assert_eq!(level(&mut l, &mut c), 0.25);
    l.command(place(0, 1, BAR, 0.75, 130.0, 0, true), &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Tempo }));
}

#[test]
fn a_fade_out_falls_evenly_and_ends_early_for_the_next_sound() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.5, 120.0, 0, false), &mut c);
    run(&mut l, &mut c, 1_000, |_| 0.0);
    l.command(LoopCommand::FadeOut { seconds: 2.0 }, &mut c);
    let out = run(&mut l, &mut c, 8_000, |_| 0.0);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Stopped));
    assert!((out[4_000] - 0.375).abs() < 0.01 && (out[7_999] - 0.25).abs() < 0.01, "{} {}", out[4_000], out[7_999]);
    // Another stop cuts it short, without a jump.
    l.command(LoopCommand::Stop, &mut c);
    let end = run(&mut l, &mut c, 200, |_| 0.0);
    assert!((end[0] - 0.25).abs() < 0.02 && end[60] == 0.0, "{} {}", end[0], end[60]);

    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 1_000, |_| 0.0);
    l.command(LoopCommand::FadeOut { seconds: 2.0 }, &mut c);
    run(&mut l, &mut c, 8_000, |_| 0.0);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    assert_eq!(level(&mut l, &mut c), 0.5, "only the new one sounds");
    l.command(LoopCommand::FadeOut { seconds: 2.0 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, 200, |_| 0.0);
    assert_eq!(l.state().snapshot().slot_bars[0], 0, "a delete does not wait for the fade");

    l.command(place(0, 1, BAR, 0.5, 120.0, 0, false), &mut c);
    run(&mut l, &mut c, 1_000, |_| 0.0);
    l.command(LoopCommand::FadeOut { seconds: 2.0 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    let audio = vec![0.25; 2 * (BAR + 40)].into();
    l.command(LoopCommand::Place { slot: 1, audio, bars: 1, tempo: None, anchor: 0, adjust: false }, &mut c);
    let out = run(&mut l, &mut c, 1_000, |_| 0.0);
    assert!((out[999] - 0.25).abs() < 0.01, "only the loaded one sounds, not {}", out[999]);
}

#[test]
fn undo_brings_a_deleted_part_back_stopped() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 1, 2, |_| 0.5);
    run(&mut l, &mut c, BAR / 3, |_| 0.0);
    assert_eq!(l.state().snapshot().undo, None);
    let freed = c.freed;
    l.command(LoopCommand::Delete { slot: 1 }, &mut c);
    run(&mut l, &mut c, BAR / 4, |_| 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.undo, st.slot_bars[1], c.freed), (Some(1), 0, freed));

    l.command(LoopCommand::Undo { slot: 1 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Restored { slot: 1, bars: 2 }));
    assert_eq!(level(&mut l, &mut c), 0.0, "it stays stopped");
    let st = l.state().snapshot();
    assert_eq!((st.undo, st.slot_bars[1], st.running), (None, 2, false));
    l.command(LoopCommand::Play { slot: 1, switch: Switch::NextBar }, &mut c);
    assert_eq!(level(&mut l, &mut c), 0.5);
    l.command(LoopCommand::Undo { slot: 1 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(1), why: Refusal::Empty }));
}

#[test]
fn undo_swaps_a_retake_with_the_loop_before_it_and_its_tempo() {
    let (mut l, mut c) = looper();
    l.command(place(0, 2, BAR, 0.25, 120.0, 0, false), &mut c);
    run(&mut l, &mut c, BAR / 2, |_| 0.0);
    // The retake at 100 BPM, then another length of it: still the first loop is what comes back.
    let now = l.now;
    l.command(place(0, 2, 19_200, 0.5, 100.0, now, false), &mut c);
    l.command(place(0, 1, 19_200, 0.75, 100.0, now, true), &mut c);
    assert_eq!(level(&mut l, &mut c), 0.75);
    for (want, bpm, bars) in [(0.25, 120.0, 2), (0.75, 100.0, 1), (0.25, 120.0, 2)] {
        l.command(LoopCommand::Undo { slot: 0 }, &mut c);
        assert_eq!(level(&mut l, &mut c), want, "it plays on");
        let st = l.state().snapshot();
        assert_eq!((st.bpm, st.slot_bars[0], st.playing, st.undo), (bpm, bars, Some(0), Some(0)));
    }
    assert_eq!(c.freed, 1, "only the first cut of the retake is let go");
}

#[test]
fn undo_after_a_trim_gives_the_range_back() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 4, |_| 0.5);
    l.command(LoopCommand::Trim { slot: 0, start: 1, end: 2 }, &mut c);
    l.command(LoopCommand::Trim { slot: 0, start: 1, end: 3 }, &mut c);
    for bars in [1, 2] {
        l.command(LoopCommand::Undo { slot: 0 }, &mut c);
        run(&mut l, &mut c, 1, |_| 0.0);
        assert_eq!((l.state().snapshot().slot_bars[0], l.slots[0].start), (bars, BAR as u64));
    }
}

/// A part from a song has no take any more, but the bars it holds can still be chosen from.
#[test]
fn a_loaded_and_a_retimed_part_can_be_trimmed() {
    let (mut l, mut c) = looper();
    let audio: Vec<f32> = (0..2 * (4 * BAR + 40)).map(|i| (i / (2 * BAR)) as f32 * 0.1).collect();
    l.command(LoopCommand::Load { slot: 0, audio: audio.into(), bars: 4 }, &mut c);
    let range = |l: &mut Looper, c: &mut Collect| {
        run(l, c, 1, |_| 0.0);
        let st = l.state().snapshot();
        (st.slot_start[0], st.slot_bars[0], st.slot_available[0])
    };
    l.command(LoopCommand::Trim { slot: 0, start: 2, end: 3 }, &mut c);
    assert_eq!(range(&mut l, &mut c), (2, 1, 4));
    assert_eq!(level(&mut l, &mut c), 0.2);
    l.command(LoopCommand::Trim { slot: 0, start: 1, end: 4 }, &mut c);
    assert_eq!(range(&mut l, &mut c), (1, 3, 4), "wider again");
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    assert_eq!(range(&mut l, &mut c), (2, 1, 4));
    l.command(LoopCommand::Stop, &mut c);
    run(&mut l, &mut c, BAR, |_| 0.0);
    let cmd = retime(&l, 150.0, std::array::from_fn(|s| (s == 0).then_some(0.5)));
    l.command(cmd, &mut c);
    assert_eq!(range(&mut l, &mut c), (0, 1, 1), "the bars cut off are gone with the old tempo");
}

#[test]
fn undo_is_not_offered_when_the_old_tempo_no_longer_fits() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.25, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    let now = l.now;
    l.command(place(1, 1, 19_200, 0.5, 100.0, now, false), &mut c);
    assert_eq!(level(&mut l, &mut c), 0.5);
    assert_eq!(l.state().snapshot().undo, None);
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Tempo }));
    l.command(LoopCommand::Delete { slot: 1 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    assert_eq!(l.state().snapshot().undo, Some(1), "one step back only");
    assert_eq!(c.freed, 1);
}

/// At the same tempo too: the part from before is at another pitch than the new one.
#[test]
fn undo_is_not_offered_when_the_old_pitch_no_longer_fits() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.25, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Semitones(3), &mut c);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    assert_eq!(l.state().snapshot().undo, Some(0));
    let now = l.now;
    l.command(place(1, 1, BAR, 0.5, 120.0, now, false), &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Tempo }));
    run(&mut l, &mut c, 1, |_| 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.semitones, st.slot_bars[0], st.undo), (0, 0, None));
}

#[test]
fn a_new_part_and_a_reset_forget_the_deleted_one() {
    let (mut l, mut c) = looper();
    l.command(place(0, 1, BAR, 0.25, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    let now = l.now;
    l.command(place(0, 1, BAR, 0.5, 120.0, now, false), &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    assert_eq!((l.state().snapshot().undo, c.freed), (None, 1));

    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run(&mut l, &mut c, 100, |_| 0.0);
    assert_eq!(l.state().snapshot().undo, Some(0));
    l.command(LoopCommand::Reset, &mut c);
    run(&mut l, &mut c, 1, |_| 0.0);
    assert_eq!((l.state().snapshot().undo, c.freed), (None, 2));
}

fn layer(l: &mut Looper, c: &mut Collect, slot: usize) {
    let bars = l.state().snapshot().slot_bars[slot];
    l.command(LoopCommand::Layer { slot, buffer: layer_buffer(RATE, 120.0, 4, bars) }, c);
}

/// A part of one bar in slot 0, silent, that has just begun to play.
fn silent_bar() -> (Looper, Collect) {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Load { slot: 0, audio: vec![0.0; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 1, |_| 0.0);
    c.events.clear();
    (l, c)
}

/// Lets the loop come round, without playing.
fn pass(l: &mut Looper, c: &mut Collect) -> Vec<f32> {
    let start = l.voice.unwrap().start;
    let rest = BAR - (l.now - start) as usize % BAR;
    run_in(l, c, rest, 64, |_| 0.0);
    run_in(l, c, BAR, 64, |_| 0.0)
}

#[test]
fn a_layer_is_heard_where_it_was_played_and_adds_up_over_the_passes() {
    for offset in [0, 1000, 20_000] {
        let (mut l, mut c) = silent_bar();
        l.set_monitor(false);
        l.set_offset_ms(offset as f32 * 1000.0 / RATE);
        let origin = l.voice.unwrap().start;
        layer(&mut l, &mut c, 0);
        assert!(l.state().snapshot().slot_layers[0] == 0, "published with the next callback");
        // A click on frame 5000 of each of two passes arrives `offset` late.
        let click =
            move |f: u64| if (f - origin) >= offset && (f - origin - offset) % BAR as u64 == 5000 { 0.25 } else { 0.0 };
        run_in(&mut l, &mut c, 2 * BAR - 1, 64, click);
        assert!(l.state().snapshot().layering && l.state().snapshot().undo.is_none());
        layer(&mut l, &mut c, 0);
        run_in(&mut l, &mut c, offset as usize + 100, 64, click);
        assert_eq!(events(&c), [LoopEvent::Layers { slot: 0, layers: 1 }], "offset {offset}");
        let out = pass(&mut l, &mut c);
        for (k, v) in out.iter().enumerate() {
            assert_eq!(*v, if k == 5000 { 0.5 } else { 0.0 }, "offset {offset}, frame {k}");
        }
        assert_eq!(c.freed, 1, "only the buffer of the second tap");
    }
}

/// Plays `level` over the loop for a whole pass.
fn play_over(l: &mut Looper, c: &mut Collect, level: f32) {
    layer(l, c, 0);
    run_in(l, c, BAR, 64, |_| level);
    layer(l, c, 0);
    run_in(l, c, 100, 64, |_| 0.0);
}

#[test]
fn layers_come_off_and_go_back_one_by_one_and_an_export_has_each() {
    let (mut l, mut c) = silent_bar();
    play_over(&mut l, &mut c, 0.5);
    play_over(&mut l, &mut c, 0.25);
    let middle = |l: &mut Looper, c: &mut Collect| pass(l, c)[BAR / 2];
    assert_eq!(middle(&mut l, &mut c), 0.75);
    let undo = LoopCommand::Undo { slot: 0 };
    l.command(undo, &mut c);
    assert_eq!(middle(&mut l, &mut c), 0.5);
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    assert_eq!(middle(&mut l, &mut c), 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.undo, st.redo, st.slot_layers[0]), (None, Some(0), 0));
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Empty }));
    l.command(LoopCommand::Redo { slot: 0 }, &mut c);
    l.command(LoopCommand::Redo { slot: 0 }, &mut c);
    assert_eq!(middle(&mut l, &mut c), 0.75);
    l.command(LoopCommand::Redo { slot: 0 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Empty }));

    l.command(LoopCommand::Export { slot: 0, whole: false, into: buffer() }, &mut c);
    let heard = pass(&mut l, &mut c);
    let copy = c.exported.take().unwrap();
    let layers: Vec<&[f32]> = copy.layers().collect();
    assert_eq!((copy.frames as usize, layers.len()), (BAR + 40, 2));
    assert_eq!((layers[0][BAR], layers[1][BAR], layers[1].len()), (0.5, 0.25, 2 * BAR));
    for k in 0..BAR {
        assert_eq!(copy.audio()[2 * k] + layers[0][2 * k] + layers[1][2 * k], heard[k], "frame {k}");
    }

    // A new layer takes the place of the one taken off.
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    let freed = c.freed;
    play_over(&mut l, &mut c, 0.125);
    assert_eq!((middle(&mut l, &mut c), l.state().snapshot().redo), (0.625, None));
    assert_eq!(c.freed, freed + 2);
}

/// A part of one bar at 0.125 with layers of 0.25 and 0.5 over it, loaded into slot 0.
fn stacked(muted: u16) -> (Looper, Collect) {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Load { slot: 0, audio: vec![0.125; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    l.command(LoopCommand::Stack { slot: 0, layers: over(&[0.25, 0.5], BAR), muted }, &mut c);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 1, |_| 0.0);
    (l, c)
}

fn over(levels: &[f32], frames: usize) -> Layers {
    std::array::from_fn(|i| levels.get(i).map(|&v| vec![v; 2 * frames].into()))
}

#[test]
fn muted_and_soloed_tracks_leave_and_return_without_a_jump() {
    let (mut l, mut c) = stacked(0b010);
    let (mute, solo) =
        (|track, on| LoopCommand::Mute { slot: 0, track, on }, |track, on| LoopCommand::Solo { slot: 0, track, on });
    let start = run_in(&mut l, &mut c, 1000, 64, |_| 0.0);
    assert_eq!(start[900], 0.625, "saved muted, it is not even heard at first");
    let steps = [
        (mute(1, false), 0.875),
        (mute(0, true), 0.75),
        (solo(0, true), 0.125),
        (solo(2, true), 0.625),
        (solo(0, false), 0.5),
        (solo(2, false), 0.75),
        (mute(0, false), 0.875),
    ];
    let mut before = start[999];
    for (i, (cmd, level)) in steps.into_iter().enumerate() {
        l.command(cmd, &mut c);
        let out = run_in(&mut l, &mut c, 2000, 64, |_| 0.0);
        for &v in &out {
            assert!((v - before).abs() < 0.02, "step {i}: from {before} to {v}");
            before = v;
        }
        assert!((before - level).abs() < 1e-3, "step {i}: {before} instead of {level}");
    }
    l.command(mute(2, true), &mut c);
    l.command(mute(3, true), &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Slot }));
    run(&mut l, &mut c, 1, |_| 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.slot_layers[0], st.slot_muted[0], st.slot_solo[0]), (2, 0b100, 0));
}

#[test]
fn a_new_layer_is_heard_at_once_and_a_loop_left_alone_is_never_muted() {
    let (mut l, mut c) = stacked(0b101);
    l.command(LoopCommand::Solo { slot: 0, track: 1, on: true }, &mut c);
    play_over(&mut l, &mut c, 0.0625);
    assert!((pass(&mut l, &mut c)[BAR / 2] - 0.3125).abs() < 1e-3, "layer 1 and the new one");
    for _ in 0..3 {
        l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    }
    assert!((pass(&mut l, &mut c)[BAR / 2] - 0.125).abs() < 1e-3);
    assert_eq!(l.state().snapshot().slot_muted[0], 0);
}

#[test]
fn layers_that_do_not_fit_their_loop_are_handed_back() {
    let (mut l, mut c) = stacked(0);
    let refused = LoopEvent::Refused { slot: Some(0), why: Refusal::Slot };
    l.command(LoopCommand::Stack { slot: 0, layers: over(&[0.1], BAR), muted: 0 }, &mut c);
    assert_eq!((events(&c).last(), c.freed), (Some(&refused), 1), "it has layers already");
    l.command(LoopCommand::Stop, &mut c);
    run_in(&mut l, &mut c, 1000, 64, |_| 0.0);
    l.command(LoopCommand::Load { slot: 1, audio: vec![0.1; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    l.command(LoopCommand::Stack { slot: 1, layers: over(&[0.1, 0.1], BAR - 1), muted: 0 }, &mut c);
    assert_eq!(c.freed, 3, "too short");
}

#[test]
fn a_layer_ends_with_its_loop_and_without_headphones() {
    let ends: [fn(&mut Looper, &mut Collect); 3] = [
        |l, c| l.command(LoopCommand::Stop, c),
        |l, _| l.set_headphones(Some(false)),
        |l, c| {
            l.command(LoopCommand::Load { slot: 1, audio: vec![0.0; 2 * (BAR + 40)].into(), bars: 1 }, c);
            l.command(LoopCommand::Play { slot: 1, switch: Switch::NextBar }, c);
        },
    ];
    for (i, end) in ends.iter().enumerate() {
        let (mut l, mut c) = silent_bar();
        layer(&mut l, &mut c, 0);
        run_in(&mut l, &mut c, 1000, 64, |_| 0.5);
        end(&mut l, &mut c);
        run_in(&mut l, &mut c, BAR + 100, 64, |_| 0.5);
        assert!(!l.state().snapshot().layering, "end {i}");
        assert!(events(&c).contains(&LoopEvent::Layers { slot: 0, layers: 1 }), "end {i}: {:?}", events(&c));
    }
}

/// What was played up to Stop arrives `offset` late: until then the layer needs its loop.
#[test]
fn a_part_is_not_recorded_over_while_its_layer_still_comes_in() {
    let (mut l, mut c) = silent_bar();
    l.set_offset_ms(300.0);
    layer(&mut l, &mut c, 0);
    run_in(&mut l, &mut c, 4000, 64, |_| 0.5);
    l.command(LoopCommand::Stop, &mut c);
    run_in(&mut l, &mut c, 128, 64, |_| 0.5);
    let now = l.now;
    l.command(place(0, 1, BAR, 0.5, 120.0, now, false), &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Busy }));
    run_in(&mut l, &mut c, 4000, 64, |_| 0.5);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Layers { slot: 0, layers: 1 }));
    l.command(place(0, 1, BAR, 0.5, 120.0, now, false), &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Playing { slot: 0 }));
}

#[test]
fn an_export_of_30_minutes_with_all_layers_takes_no_longer_with_large_callbacks() {
    for block in [48, 96, 240, 480, 512, 1024, 4096] {
        let calls = (TRACKS as u64 * 30 * 60 * 48_000).div_ceil(transfer::export_frames(block));
        let seconds = calls as f32 * block as f32 / 48_000.0;
        assert!(seconds < 60.0, "callbacks of {block} frames: {seconds} s");
    }
}

/// Copying 2 s in a callback of 2 ms made the output run dry on a phone.
#[test]
fn a_capture_is_spread_over_short_callbacks() {
    let (mut l, mut c) = (Looper::new(48_000.0), Collect::default());
    run_in(&mut l, &mut c, 10 * 48_000, 96, |i| (i % 1000) as f32 / 1000.0);
    l.command(LoopCommand::Capture { from: 0, into: vec![0.0; 2 * 9 * 48_000].into() }, &mut c);
    let calls = (9 * 48_000_usize).div_ceil(96 * COPY_SPEED as usize);
    run_in(&mut l, &mut c, (calls - 1) * 96, 96, |_| 0.0);
    assert!(c.captured.is_none(), "not before {calls} callbacks");
    run_in(&mut l, &mut c, 96, 96, |_| 0.0);
    let (from, audio) = c.captured.take().expect("complete");
    assert_eq!(from, 0);
    assert!(audio.chunks(2).enumerate().all(|(i, s)| s[0] == (i % 1000) as f32 / 1000.0));
}

#[test]
fn a_layer_is_refused_where_it_could_not_work() {
    let (mut l, mut c) = silent_bar();
    let refused = |c: &Collect, why| assert_eq!(events(c).last(), Some(&LoopEvent::Refused { slot: Some(0), why }));
    l.command(LoopCommand::Layer { slot: 0, buffer: Box::new([]) }, &mut c);
    refused(&c, Refusal::Slot);
    l.set_headphones(Some(false));
    layer(&mut l, &mut c, 0);
    refused(&c, Refusal::Speaker);
    l.set_headphones(None);
    for _ in 0..LAYERS {
        play_over(&mut l, &mut c, 0.01);
    }
    layer(&mut l, &mut c, 0);
    refused(&c, Refusal::Busy);
    l.command(LoopCommand::Stop, &mut c);
    layer(&mut l, &mut c, 0);
    refused(&c, Refusal::Empty);
}

#[test]
fn layers_go_with_their_part_come_back_with_it_and_are_let_go() {
    let (mut l, mut c) = silent_bar();
    play_over(&mut l, &mut c, 0.5);
    layer(&mut l, &mut c, 0);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Busy }));
    layer(&mut l, &mut c, 0);
    run_in(&mut l, &mut c, 100, 64, |_| 0.0);
    l.command(LoopCommand::Delete { slot: 0 }, &mut c);
    run_in(&mut l, &mut c, 1000, 64, |_| 0.0);
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    assert_eq!(pass(&mut l, &mut c)[BAR / 2], 0.5);
    assert_eq!(l.state().snapshot().slot_layers[0], 2);
    let freed = c.freed;
    l.command(LoopCommand::Reset, &mut c);
    assert_eq!(c.freed, freed + 3, "the loop and both layers");
}

#[test]
fn a_part_with_layers_is_not_cut_anew() {
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 3, |_| 0.5);
    run_in(&mut l, &mut c, BAR, 64, |_| 0.5);
    let trim = || LoopCommand::Trim { slot: 0, start: 0, end: 1 };
    layer(&mut l, &mut c, 0);
    layer(&mut l, &mut c, 0);
    run_in(&mut l, &mut c, 100, 64, |_| 0.0);
    l.command(trim(), &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: Some(0), why: Refusal::Busy }));
    l.command(LoopCommand::Undo { slot: 0 }, &mut c);
    l.command(trim(), &mut c);
    run_in(&mut l, &mut c, 64, 64, |_| 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.slot_bars[0], st.redo), (1, None), "the layer taken off was for the longer loop");
}

/// The frames at which a click begins in `out`, after at least 1000 frames of silence.
fn clicks(out: &[f32]) -> Vec<usize> {
    let loud = |i: &usize| out[*i] != 0.0 && out[i.saturating_sub(1000)..*i].iter().all(|&v| v == 0.0);
    // The first frame of a click is a sine at 0.
    (0..out.len()).filter(loud).map(|i| i - 1).collect()
}

#[test]
fn the_click_has_its_volume_and_may_do_without_the_accent() {
    let bar = |volume, accent| {
        let (mut l, mut c) = looper();
        l.set_click(volume, accent);
        l.command(LoopCommand::Metronome(true), &mut c);
        run_in(&mut l, &mut c, BAR, 256, |_| 0.0)
    };
    let (usual, loud, even) = (bar(1.0, true), bar(3.0, true), bar(1.0, false));
    assert!(usual.iter().zip(&loud).all(|(u, l)| (3.0 * u - l).abs() < 1e-6));
    let beat = BAR / 4;
    assert_ne!(usual[..beat], usual[beat..2 * beat], "the first beat stands out");
    assert_eq!(even[..beat], even[beat..2 * beat], "or none does");
    assert_eq!(clicks(&even), clicks(&usual));
}

#[test]
fn the_metronome_clicks_without_a_loop_and_follows_the_tempo() {
    let (mut l, mut c) = looper();
    let beat = BAR / 4;
    l.command(LoopCommand::Metronome(true), &mut c);
    let out = run_in(&mut l, &mut c, BAR + beat / 2, 256, |_| 0.0);
    assert_eq!(clicks(&out), [0, beat, 2 * beat, 3 * beat, BAR]);
    let st = l.state().snapshot();
    assert_eq!((st.running, st.beat, st.beat_phase), (false, 0, 0.5));

    // Half the tempo in the middle of a beat: the other half of it lasts twice as long.
    l.command(LoopCommand::Tempo { bpm: 60.0, beats_per_bar: 4 }, &mut c);
    let out = run_in(&mut l, &mut c, 4 * beat, 256, |_| 0.0);
    assert_eq!(clicks(&out), [beat, 3 * beat]);
    l.command(LoopCommand::Tempo { bpm: 60.0, beats_per_bar: 4 }, &mut c);
    let out = run_in(&mut l, &mut c, 2 * beat, 256, |_| 0.0);
    assert_eq!(clicks(&out), [beat], "the same tempo again changes nothing");

    l.command(LoopCommand::Metronome(false), &mut c);
    assert!(run_in(&mut l, &mut c, BAR, 256, |_| 0.0).iter().all(|&v| v == 0.0));
}

/// Beat 0 was heard 40 frames late, by the sound delay.
#[test]
fn the_metronome_joins_the_player_and_keeps_the_first_beat() {
    let (mut l, mut c) = looper();
    let beat = BAR / 4;
    l.set_offset_ms(40_000.0 / RATE);
    l.command(LoopCommand::Listening(true), &mut c);
    run_in(&mut l, &mut c, BAR + beat / 2, 256, |_| 0.0);
    l.command(LoopCommand::Join { bpm: 120.0, beats_per_bar: 4, heard: 140 }, &mut c);
    let out = run_in(&mut l, &mut c, BAR, 256, |_| 0.0);
    assert_eq!(clicks(&out), [beat / 2 + 100, 3 * beat / 2 + 100, 5 * beat / 2 + 100, 7 * beat / 2 + 100]);
    assert_eq!(l.state().snapshot().grid, Some(100));

    l.command(LoopCommand::Tempo { bpm: 120.0, beats_per_bar: 3 }, &mut c);
    run_in(&mut l, &mut c, 256, 256, |_| 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.grid, st.beats_per_bar), (Some(100), 3), "also during the take, and from the same beat on");

    l.set_headphones(Some(false));
    run_in(&mut l, &mut c, beat, 256, |_| 0.0);
    assert!(clicks(&run_in(&mut l, &mut c, BAR, 256, |_| 0.0)).is_empty(), "over a loudspeaker not in the take");
    l.command(LoopCommand::Listening(false), &mut c);
    assert!(!clicks(&run_in(&mut l, &mut c, BAR, 256, |_| 0.0)).is_empty(), "without a take it sounds");
}

#[test]
fn beside_a_part_the_metronome_joins_the_player_and_the_part_keeps_its_tempo() {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Load { slot: 0, audio: vec![0.0; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    let of_part = l.state().snapshot().bpm;
    run_in(&mut l, &mut c, 2 * BAR, 256, |_| 0.0);
    let join = |heard| LoopCommand::Join { bpm: 90.0, beats_per_bar: 3, heard };
    l.command(join(100), &mut c);
    let beat = BAR / 3;
    let heard = clicks(&run_in(&mut l, &mut c, 2 * BAR, 256, |_| 0.0));
    assert!(heard.len() >= 5 && heard.iter().all(|at| (at + 2 * BAR - 100) % beat < 8), "{heard:?}");
    let st = l.state().snapshot();
    assert_eq!((st.click_bpm, st.bpm, st.beats_per_bar), (90.0, of_part, 4));

    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run_in(&mut l, &mut c, 256, 256, |_| 0.0);
    assert_eq!(l.state().snapshot().click_bpm, of_part, "it goes back to the part that plays");
    l.command(join(100), &mut c);
    assert_eq!(c.events.last().unwrap().1, LoopEvent::Refused { slot: None, why: Refusal::Tempo });
    l.command(LoopCommand::Stop, &mut c);
    run_in(&mut l, &mut c, 256, 256, |_| 0.0);
    l.command(LoopCommand::Listening(true), &mut c);
    l.command(join(100), &mut c);
    assert_eq!(
        c.events.last().unwrap().1,
        LoopEvent::Refused { slot: None, why: Refusal::Tempo },
        "a take is of the part's tempo"
    );
}

/// A part of eighths over a loudspeaker, late and in a room; the player strikes the beats, 20 ms late. The part may
/// be `wide`, another one on each side, and the microphone nearer to the left. It may hear nothing at first (`deaf`).
#[test]
fn over_a_loudspeaker_only_the_player_is_judged() {
    const RATE: usize = 48_000;
    const BLOCK: usize = 192;
    let bar = 2 * RATE;
    let pick = |at: usize, seed: usize| {
        let noise = ((at * 7919 + seed * 104_729) as f32 * 12.9898).sin() * 43_758.547;
        (noise - noise.floor() - 0.5) * (-(at as f32) / 1500.0).exp()
    };
    for (headphones, ms, wide, deaf) in [
        (None, 50, false, false),
        (Some(false), 50, false, false),
        (None, 10, false, false),
        (None, 50, true, false),
        (None, 10, true, false),
        (None, 50, false, true),
        (Some(false), 10, true, true),
    ] {
        let case = format!("{headphones:?}, {ms} ms, wide: {wide}, deaf: {deaf}");
        let delay = ms * RATE / 1000;
        let eighth = |i: usize, seed: usize| 0.5 * pick(i % (bar / 8), seed + i / (bar / 8));
        let part: Vec<f32> = (0..bar).flat_map(|i| [eighth(i, 1), eighth(i, if wide { 50 } else { 1 })]).collect();
        let (mut l, mut c) = (Looper::new(RATE as f32), Collect::default());
        l.set_headphones(headphones);
        l.set_monitor(false);
        l.set_offset_ms(ms as f32);
        l.command(LoopCommand::Tempo { bpm: 120.0, beats_per_bar: 4 }, &mut c);
        l.command(LoopCommand::Load { slot: 0, audio: part.into(), bars: 1 }, &mut c);
        l.command(LoopCommand::Metronome(true), &mut c);
        l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
        let mut out = Vec::new();
        let mut strikes = |bars: usize, plays: bool, deaf: bool| {
            let before = l.state().snapshot().strikes;
            for _ in 0..bars * bar / BLOCK {
                let at = out.len();
                let heard = |i: usize, late: usize| i.checked_sub(late).map_or(0.0, |i: usize| out[i]);
                let player = |i: usize| match i.checked_sub(delay + RATE / 50) {
                    Some(i) if plays => 0.5 * pick(i % (bar / 4), 100 + i / (bar / 4)),
                    _ => 0.0,
                };
                let mic = |i| 0.4 * heard(i, delay) + 0.15 * heard(i, delay + 500) + player(i);
                let mut left: Vec<f32> = (at..at + BLOCK).map(|i| if deaf { 0.0 } else { mic(i) }).collect();
                let mut right = left.clone();
                l.process(&mut left, &mut right, &mut [0.0; BLOCK], &mut c);
                l.played(&left, &right);
                out.extend(left.iter().zip(&right).map(|(l, r)| 0.67 * l + 0.33 * r));
            }
            let now = l.state().snapshot();
            (now.strikes - before, now.strike_ms)
        };
        if deaf {
            strikes(3, false, true);
        }
        assert!(strikes(6, false, false).0 <= 1, "{case}: the part strikes nothing");
        let (count, ms) = strikes(4, true, false);
        assert!((14..=17).contains(&count), "{case}: {count} of 16");
        assert!((ms - 20.0).abs() < 3.0, "{case}: {ms} ms");
    }
}

#[test]
fn a_corrected_tempo_does_not_click_twice() {
    let (mut l, mut c) = looper();
    let beat = BAR / 4;
    run_in(&mut l, &mut c, 4 * beat - 10, 1, |_| 0.0);
    l.command(LoopCommand::Join { bpm: 120.0, beats_per_bar: 4, heard: 0 }, &mut c);
    let first = run_in(&mut l, &mut c, 20, 1, |_| 0.0);
    assert_eq!(l.state().snapshot().beat, 0);
    l.command(LoopCommand::Join { bpm: 118.0, beats_per_bar: 4, heard: 0 }, &mut c);
    let next = run_in(&mut l, &mut c, 3 * beat / 2, 1, |_| 0.0);
    assert!(first.iter().any(|v| *v != 0.0));
    assert_eq!(clicks(&next[beat / 2..]).len(), 1);
}

/// At 120 BPM a beat is 500 ms, an eighth 250: every strike belongs to the nearest one.
#[test]
fn strikes_are_judged_against_the_nearest_eighth() {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Metronome(true), &mut c);
    let cases =
        [(1000.0, 2, false, 0.0), (1530.0, 3, false, 30.0), (1720.0, 3, true, -30.0), (2960.0, 2, false, -40.0)];
    let cases = cases.map(|(ms, beat, off, by)| (ms, beat, off, by, (ms * RATE / 1000.0) as u64));
    let pick = |at: u64| if at < 40 { 0.5 * (at as f32 * 2.4).sin() * (1.0 - at as f32 / 40.0) } else { 0.0 };
    let input = |i: u64| cases.iter().filter(|c| i >= c.4).map(|c| pick(i - c.4)).sum::<f32>();
    let mut seen = Vec::new();
    for _ in 0..(4 * RATE as usize / 80) {
        run_in(&mut l, &mut c, 80, 80, input);
        let st = l.state().snapshot();
        if st.strikes as usize > seen.len() {
            seen.push((st.strike_beat, st.strike_offbeat, st.strike_ms));
        }
    }
    assert_eq!(seen.len(), cases.len(), "{seen:?}");
    for (got, want) in seen.iter().zip(&cases) {
        assert!((got.0, got.1) == (want.1, want.2) && (got.2 - want.3).abs() < 8.0, "{seen:?}, not {want:?}");
    }
}

#[test]
fn the_metronome_goes_on_in_time_after_a_loop_stops() {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Load { slot: 0, audio: vec![0.0; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    l.command(LoopCommand::Metronome(true), &mut c);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run_in(&mut l, &mut c, BAR + 1000, 256, |_| 0.0);
    l.command(LoopCommand::Stop, &mut c);
    let out = run_in(&mut l, &mut c, BAR, 256, |_| 0.0);
    let beat = BAR / 4;
    assert_eq!(clicks(&out), [beat - 1000, 2 * beat - 1000, 3 * beat - 1000, BAR - 1000]);
}

#[test]
fn over_a_loudspeaker_the_metronome_is_silent_for_a_take_but_keeps_counting() {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Metronome(true), &mut c);
    for (headphones, heard) in [(Some(true), true), (Some(false), false), (None, false)] {
        l.set_headphones(headphones);
        l.command(LoopCommand::Listening(true), &mut c);
        run_in(&mut l, &mut c, 1000, 256, |_| 0.0);
        let out = run_in(&mut l, &mut c, BAR, 256, |_| 0.0);
        assert_eq!(!clicks(&out).is_empty(), heard, "{headphones:?}");
        l.command(LoopCommand::Listening(false), &mut c);
        let out = run_in(&mut l, &mut c, BAR, 256, |_| 0.0);
        assert_eq!(clicks(&out).len(), 4, "afterwards, {headphones:?}");
        run_in(&mut l, &mut c, BAR - 1000, 256, |_| 0.0);
    }
}

#[test]
fn without_its_sound_the_metronome_keeps_its_beats_and_hears_the_strikes() {
    let (mut l, mut c) = looper();
    l.command(LoopCommand::Metronome(true), &mut c);
    l.command(LoopCommand::Click(false), &mut c);
    let beat = BAR / 4;
    let strike = |i: u64| if i % (beat as u64) < 40 { 0.4 * (i as f32 * 2.0).sin() } else { 0.0 };
    run_in(&mut l, &mut c, BAR, 256, strike);
    assert!(l.state().snapshot().strikes >= 2, "{} strikes", l.state().snapshot().strikes);
    assert_eq!(clicks(&run_in(&mut l, &mut c, BAR, 256, |_| 0.0)), [], "silent");
    l.command(LoopCommand::Click(true), &mut c);
    run_in(&mut l, &mut c, 1000, 256, |_| 0.0);
    let out = run_in(&mut l, &mut c, BAR, 256, |_| 0.0);
    assert_eq!(clicks(&out), [beat - 1000, 2 * beat - 1000, 3 * beat - 1000, BAR - 1000], "at the beats it kept");
}

/// At every tempo each click lies within a sample of its beat, a hundred beats on too: no drift.
#[test]
fn the_metronome_keeps_its_speed_for_a_hundred_beats() {
    for bpm in [40.0, 97.0, 120.0, 133.0, 240.0] {
        for block in [96, 441] {
            let (mut l, mut c) = looper();
            l.command(LoopCommand::Tempo { bpm, beats_per_bar: 4 }, &mut c);
            l.command(LoopCommand::Metronome(true), &mut c);
            let beat = 60.0 * RATE as f64 / bpm as f64;
            let out = run_in(&mut l, &mut c, (100.5 * beat) as usize, block, |_| 0.0);
            let at = clicks(&out);
            let off = at.iter().enumerate().map(|(k, &i)| (i as f64 - at[0] as f64 - k as f64 * beat).abs());
            // A bar is a whole number of samples: half a sample at most, on 25 bars.
            let worst = off.fold(0.0, f64::max);
            assert!(at.len() == 101 && worst <= 14.0, "{bpm} BPM, block {block}: {} clicks, {worst} off", at.len());
        }
    }
}

fn retime(l: &Looper, bpm: f32, levels: [Option<f32>; SLOTS]) -> LoopCommand {
    let (state, bar) = (l.state(), BarClock::new(RATE, bpm, 4).samples_per_bar() as usize);
    let bars = state.snapshot().slot_bars;
    LoopCommand::Retime {
        bpm,
        semitones: 0,
        layers: Default::default(),
        audio: std::array::from_fn(|s| levels[s].map(|v| vec![v; 2 * (bars[s] as usize * bar + 40)].into())),
        revisions: std::array::from_fn(|s| state.slot_revision[s].load(Relaxed)),
    }
}

/// Two silent parts of 2 and 1 bars at 120 BPM.
fn two_parts() -> (Looper, Collect) {
    let (mut l, mut c) = looper();
    l.command(place(0, 2, BAR, 0.0, 120.0, 0, false), &mut c);
    l.command(LoopCommand::Stop, &mut c);
    l.command(LoopCommand::Load { slot: 1, audio: vec![0.0; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    run(&mut l, &mut c, BAR, |_| 0.0);
    c.events.clear();
    (l, c)
}

const BOTH: [Option<f32>; SLOTS] = {
    let mut both = [None; SLOTS];
    (both[0], both[1]) = (Some(0.0), Some(0.0));
    both
};

#[test]
fn all_parts_take_another_tempo_and_the_click_and_the_loop_follow() {
    let (mut l, mut c) = two_parts();
    let freed = c.freed;
    let cmd = retime(&l, 150.0, BOTH);
    l.command(cmd, &mut c);
    assert_eq!(events(&c), [LoopEvent::Retimed { bpm: 150.0 }]);
    assert_eq!(c.freed, freed + 2, "the old loops go back");
    run(&mut l, &mut c, 1, |_| 0.0);
    let st = l.state().snapshot();
    assert_eq!((st.bpm, st.click_bpm, st.slot_bars[0], st.slot_bars[1]), (150.0, 150.0, 2, 1));

    l.command(LoopCommand::Metronome(true), &mut c);
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    let beat = BAR / 5; // 0.4 s of a bar of 2 s
    let out = run_in(&mut l, &mut c, 16 * beat + 100, 256, |_| 0.0);
    assert_eq!(clicks(&out), (0..=16).map(|k| k * beat).collect::<Vec<_>>());
}

#[test]
fn another_tempo_is_refused_whole_while_a_part_plays_or_when_one_changed() {
    let (mut l, mut c) = two_parts();
    let busy = LoopEvent::Refused { slot: None, why: Refusal::Busy };
    let stale = retime(&l, 150.0, BOTH);
    l.command(LoopCommand::Load { slot: 1, audio: vec![0.0; 2 * (BAR + 40)].into(), bars: 1 }, &mut c);
    let freed = c.freed;
    l.command(stale, &mut c);
    assert_eq!((events(&c).last(), c.freed), (Some(&busy), freed + 2), "a part was replaced meanwhile");

    let one_missing = std::array::from_fn(|s| BOTH[s].filter(|_| s == 0));
    let cmd = retime(&l, 150.0, one_missing);
    l.command(cmd, &mut c);
    assert_eq!(events(&c).last(), Some(&busy), "a part would be left behind");

    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    run(&mut l, &mut c, 10, |_| 0.0);
    let cmd = retime(&l, 150.0, BOTH);
    l.command(cmd, &mut c);
    assert_eq!(events(&c).last(), Some(&busy), "a part plays");
    assert_eq!(l.state().snapshot().bpm, 120.0);
}

#[test]
fn a_new_tempo_right_on_a_beat_does_not_swallow_its_click() {
    let (mut l, mut c) = looper();
    let beat = BAR / 4;
    l.command(LoopCommand::Metronome(true), &mut c);
    run_in(&mut l, &mut c, BAR + beat, 100, |_| 0.0);
    l.command(LoopCommand::Tempo { bpm: 60.0, beats_per_bar: 4 }, &mut c);
    let out = run_in(&mut l, &mut c, 4 * beat + 100, 100, |_| 0.0);
    // `clicks` wants silence before a click, so the first one is looked at by itself.
    assert!(out[..100].iter().any(|&v| v != 0.0), "the beat it changed on");
    assert_eq!(clicks(&out[1000..]), [2 * beat - 1000, 4 * beat - 1000]);
}

/// Stopped over a delayed microphone, the layer still gets what was played until then.
#[test]
fn another_tempo_is_refused_while_the_last_of_a_layer_arrives() {
    let (mut l, mut c) = silent_bar();
    l.set_offset_ms(100.0);
    layer(&mut l, &mut c, 0);
    run_in(&mut l, &mut c, BAR / 2, 64, |_| 0.1);
    l.command(LoopCommand::Stop, &mut c);
    run_in(&mut l, &mut c, 400, 64, |_| 0.1);
    assert!(l.layering.is_some() && l.fading.is_none(), "only the layer is still under way");
    let parts = std::array::from_fn(|s| BOTH[s].filter(|_| s == 0));
    let cmd = retime(&l, 150.0, parts);
    let freed = c.freed;
    l.command(cmd, &mut c);
    assert_eq!(c.freed, freed + 1);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: None, why: Refusal::Busy }));
    run_in(&mut l, &mut c, 2_000, 64, |_| 0.0);
    let without = retime(&l, 150.0, parts);
    l.command(without, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Refused { slot: None, why: Refusal::Busy }), "a layer is missing");
    let mut cmd = retime(&l, 150.0, parts);
    if let LoopCommand::Retime { layers, semitones, .. } = &mut cmd {
        (layers[0], *semitones) = (over(&[0.25], BAR * 4 / 5), 3);
    }
    l.command(cmd, &mut c);
    assert_eq!(events(&c).last(), Some(&LoopEvent::Retimed { bpm: 150.0 }));
    l.command(LoopCommand::Play { slot: 0, switch: Switch::NextBar }, &mut c);
    assert_eq!(run_in(&mut l, &mut c, 1000, 64, |_| 0.0)[900], 0.25);
    let st = l.state().snapshot();
    assert_eq!((st.slot_layers[0], st.semitones), (1, 3));
}

#[test]
fn a_loop_crossfades_from_its_seam_into_its_start() {
    // Unlike `ramp`, the seam differs from the start of the loop.
    fn ramp(f: u64) -> f32 {
        (f % 1500) as f32 / 1500.0
    }
    let (mut l, mut c) = looper();
    record(&mut l, &mut c, 0, 1, ramp);
    let out = run_in(&mut l, &mut c, 2 * BAR, 256, |_| 0.0);
    let (entry, seam) = ((ENTRY_S * RATE) as usize, (SEAM_S * RATE) as usize);
    for (k, &v) in out.iter().enumerate().skip(entry) {
        let i = k % BAR;
        if k < BAR || i >= seam {
            assert_eq!(v, ramp(i as u64), "frame {k}");
        } else {
            let x = i as f32 / seam as f32;
            assert_eq!(v, ramp(i as u64) * x + ramp((BAR + i) as u64) * (1.0 - x), "frame {k}");
        }
    }
}

#[test]
fn a_new_history_waits_for_the_take_and_then_bounds_a_capture() {
    let (mut l, mut c) = looper();
    let old = l.history.frames();
    let history = || LoopCommand::History { buffer: history_buffer(RATE, 1.0) };
    l.command(LoopCommand::Listening(true), &mut c);
    l.command(history(), &mut c);
    run(&mut l, &mut c, 10, ramp);
    assert_eq!(l.history.frames(), old, "what was played is still wanted");
    l.command(LoopCommand::Listening(false), &mut c);
    run(&mut l, &mut c, 1, ramp);
    let frames = ((1.0 + HISTORY_MARGIN_S) * RATE) as u64;
    assert_eq!(l.history.frames(), frames);

    let from = l.state().snapshot().frame;
    let played = frames + 100;
    run_in(&mut l, &mut c, played as usize, 256, |f| 1.0 + ramp(f));
    l.command(LoopCommand::Capture { from, into: vec![9.0; 2 * played as usize].into() }, &mut c);
    let (mut left, mut right, mut clicks) = ([0.0; 256], [0.0; 256], [0.0; 256]);
    l.process(&mut left, &mut right, &mut clicks, &mut c);
    let (got, pcm) = c.captured.take().expect("the capture");
    assert_eq!(got, from);
    // 256 more frames came in with the callback that copied it.
    for (k, f) in pcm.chunks(2).enumerate() {
        let want = if k < 100 + 256 { 0.0 } else { 1.0 + ramp(from + k as u64) };
        assert_eq!(f, [want; 2], "frame {k}");
    }
}
