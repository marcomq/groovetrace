use std::sync::atomic::Ordering;

use super::*;

#[test]
fn names_are_found_by_case_and_new_name() {
    let mut s = Slots::default();
    assert_eq!(s.find(" chorus "), Some(2));
    assert_eq!(s.find("nope"), None);
    s.give(1, "Verse 2");
    assert_eq!(s.find("verse 2"), Some(1));
    for (slot, name) in [(0, "  "), (SLOTS, "x")] {
        s.give(slot, name);
        assert_eq!(s.find(name), None);
    }
}

#[test]
fn play_finds_a_loop() {
    let (mut control, mut audio, _) = LoopControl::new();
    assert!(control.act(LoopAction::Play, Some("verse")).is_err());
    let state = Arc::new(LoopState::default());
    control.attach(8_000.0, state.clone());
    assert!(control.act(LoopAction::Play, None).is_err());
    state.slot_bars[1].store(4, Ordering::Relaxed);
    state.slot_bars[3].store(2, Ordering::Relaxed);
    control.act(LoopAction::Play, Some("Bridge")).unwrap();
    assert!(matches!(audio.next_command(), Some(LoopCommand::Play { slot: 3, switch: Switch::LoopEnd })));
    control.act(LoopAction::Play, None).unwrap();
    assert!(matches!(audio.next_command(), Some(LoopCommand::Play { slot: 3, .. })));
}

#[test]
fn new_parts_are_named_in_turn_and_a_taken_name_gets_a_number() {
    let (mut control, mut audio, _) = LoopControl::new();
    let mut bars = [0; SLOTS];
    for (slot, want) in [(0, "Verse"), (1, "Chorus"), (2, "Bridge"), (3, "Solo"), (4, "Verse 2")] {
        assert_eq!(control.name_new_part(slot, &bars), want);
        bars[slot] = 4;
    }
    let names = control.slots().names().clone();
    assert_eq!(names[..5], ["Verse", "Chorus", "Bridge", "Solo", "Verse 2"].map(String::from));
    assert!(names.iter().enumerate().all(|(i, n)| !names[..i].contains(n)), "{names:?}");
    assert_eq!(control.name_part(3, "Intro", &bars).unwrap(), "Intro");
    assert_eq!(control.name_part(4, "Chorus", &bars).unwrap(), "Chorus 2");
    assert_eq!(control.name_part(1, "chorus", &bars).unwrap(), "chorus");
    assert_eq!(control.name_part(2, "Ä", &bars).unwrap(), "Ä");
    assert_eq!(control.name_part(0, "ä", &bars).unwrap(), "ä 2");
    assert_eq!(control.slots().find("Ä"), Some(2));

    control.song(&[(3, 1), (0, 2), (1, 1)], true).unwrap();
    assert!(matches!(audio.next_command(), Some(LoopCommand::Song { len: 3, again: 1, .. })));
    control.song(&[(3, 1), (0, 2)], false).unwrap();
    assert!(matches!(audio.next_command(), Some(LoopCommand::Song { len: 2, again: 0, .. })));
}

#[test]
fn all_parts_have_to_reach_a_tempo() {
    let (mut control, _audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    control.attach(8_000.0, state.clone());
    assert_eq!(control.tempo_range(), (30, 300), "without parts");
    state.bpm.set(150.0);
    state.slot_bars[1].store(4, Ordering::Relaxed);
    assert_eq!(control.tempo_range(), (75, 300));
    state.slot_audio[1][0].store(7, Ordering::Relaxed);
    control.add_originals(HashMap::from([(7, Original::new(Box::default(), 100.5, 0))]));
    assert_eq!(control.tempo_range(), (51, 201), "recorded slower than it plays now");
    state.slot_bars[3].store(4, Ordering::Relaxed);
    assert_eq!(control.tempo_range(), (75, 201), "with one recorded at the tempo now");
    state.slot_layers[1].store(1, Ordering::Relaxed);
    assert_eq!(control.tempo_range(), (75, 201), "with a layer at the tempo now");
    state.slot_audio[1][0].store(8, Ordering::Relaxed);
    assert_eq!(control.tempo_range(), (75, 300), "recorded anew");
}

/// A new loop goes into `slot`.
fn placed(control: &mut LoopControl, slot: usize) {
    let place = LoopCommand::Place { slot, audio: Box::default(), bars: 4, tempo: None, anchor: 0, adjust: false };
    control.send(place).unwrap();
}

/// The looper has deleted the loop in `slot`.
fn emptied(state: &LoopState, slot: usize) {
    state.slot_bars[slot].store(0, Ordering::Relaxed);
    state.slot_revision[slot].fetch_add(1, Ordering::Relaxed);
}

#[test]
fn undo_gives_a_deleted_part_its_name_back() {
    let (mut control, _audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    control.attach(8_000.0, state.clone());
    assert!(control.undo().is_err());
    state.slot_bars[1].store(4, Ordering::Relaxed);
    for (taken, want) in [(false, "Verse"), (true, "Verse 2")] {
        control.act(LoopAction::Clear, Some("Verse")).unwrap();
        emptied(&state, 1);
        state.undo.store(1, Ordering::Relaxed);
        if taken {
            let bars = state.snapshot().slot_bars;
            assert_eq!(control.name_new_part(2, &bars), "Verse");
            state.slot_bars[2].store(4, Ordering::Relaxed);
        }
        control.undo().unwrap();
        state.slot_bars[1].store(4, Ordering::Relaxed);
        assert_eq!(control.slots().names()[1], want);
    }
}

#[test]
fn undo_does_not_give_a_new_part_the_name_of_one_deleted_before() {
    let (mut control, _audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    control.attach(8_000.0, state.clone());
    state.slot_bars[1].store(4, Ordering::Relaxed);
    control.act(LoopAction::Clear, Some("Verse")).unwrap();
    emptied(&state, 1);
    control.name_part(1, "Riff", &[0; SLOTS]).unwrap();
    placed(&mut control, 1);
    state.slot_revision[1].fetch_add(1, Ordering::Relaxed);
    state.slot_bars[1].store(4, Ordering::Relaxed);
    control.act(LoopAction::Clear, Some("Riff")).unwrap();
    emptied(&state, 1);
    state.undo.store(1, Ordering::Relaxed);
    control.undo().unwrap();
    assert_eq!(control.slots().names()[1], "Riff");
}

#[test]
fn a_delete_that_is_refused_does_not_cost_the_deleted_part_its_name() {
    let (mut control, _audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    control.attach(8_000.0, state.clone());
    for slot in [1, 2] {
        state.slot_bars[slot].store(4, Ordering::Relaxed);
    }
    control.act(LoopAction::Clear, Some("Verse")).unwrap();
    emptied(&state, 1);
    state.undo.store(1, Ordering::Relaxed);
    control.name_part(1, "Free", &[0; SLOTS]).unwrap();
    control.act(LoopAction::Clear, Some("Chorus")).unwrap();
    control.undo().unwrap();
    assert_eq!(control.slots().names()[1], "Verse");
}

#[test]
fn a_take_that_is_refused_does_not_cost_the_deleted_part_its_name() {
    let (mut control, _audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    control.attach(8_000.0, state.clone());
    state.slot_bars[1].store(4, Ordering::Relaxed);
    control.act(LoopAction::Clear, Some("Verse")).unwrap();
    emptied(&state, 1);
    state.undo.store(1, Ordering::Relaxed);
    control.name_part(1, "Riff", &[0; SLOTS]).unwrap();
    // The looper never does this one: the revision stays.
    placed(&mut control, 1);
    control.undo().unwrap();
    assert_eq!(control.slots().names()[1], "Verse");
}

#[test]
fn a_song_of_too_many_parts_is_refused_whole() {
    let (mut control, mut audio, _) = LoopControl::new();
    assert!(control.song(&[(0, 1); SONG_PARTS + 1], false).is_err());
    assert!(audio.next_command().is_none());
    control.song(&[(0, 1); SONG_PARTS], false).unwrap();
    assert!(matches!(audio.next_command(), Some(LoopCommand::Song { len: SONG_PARTS, .. })));
}

#[test]
fn a_loaded_loop_comes_back_as_an_export() {
    let (mut control, mut audio, _reports) = LoopControl::new();
    let mut looper = dsp::looper::Looper::new(8_000.0);
    control.attach(8_000.0, looper.state());
    // 120 BPM in 4/4 at 8 kHz: 16 000 frames a bar, and 40 of seam.
    let frames = 2 * 16_000 + 40;
    control.load(2, vec![0.25; 2 * frames].into(), 2).unwrap();
    let layers = [0.5, 0.75].map(|level| vec![level; 2 * 32_000].into()).to_vec();
    control.stack(2, layers, 0).unwrap();
    let (mut left, mut right) = (vec![0.0; 256], vec![0.0; 256]);
    // The looper has not loaded it yet.
    control.export(2, false).unwrap();
    for _ in 0..10 {
        while let Some(cmd) = audio.next_command() {
            looper.command(cmd, &mut audio);
        }
        looper.process(&mut left, &mut right, &mut [0.0; 256], &mut audio);
    }
    let copy = control.take_export().expect("the export");
    assert_eq!((copy.slot, copy.frames), (2, frames as u64));
    assert!(copy.audio().iter().all(|&v| v == 0.25));
    let layers: Vec<&[f32]> = copy.layers().collect();
    assert_eq!(layers, [&vec![0.5; 2 * 32_000][..], &vec![0.75; 2 * 32_000]]);
}

#[test]
fn an_export_ends_at_once_when_the_parts_are_deleted() {
    let (mut control, mut audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    state.slot_bars[0].store(1, Ordering::Relaxed);
    control.attach(8_000.0, state);
    let control = std::sync::Mutex::new(control);
    let start = std::time::Instant::now();
    std::thread::scope(|s| {
        let export = s.spawn(|| crate::Guitar::export(&control, 0, false));
        while audio.next_command().is_none() {
            assert!(start.elapsed().as_secs() < 5, "the looper is never asked");
            std::thread::yield_now();
        }
        control.lock().unwrap().send(LoopCommand::Reset).unwrap();
        assert!(export.join().unwrap().is_err());
    });
    assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
}

#[test]
fn an_export_ends_at_once_when_it_is_refused() {
    let (mut control, mut audio, _reports) = LoopControl::new();
    let mut looper = dsp::looper::Looper::new(8_000.0);
    control.attach(8_000.0, looper.state());
    let control = std::sync::Mutex::new(control);
    let start = std::time::Instant::now();
    std::thread::scope(|s| {
        let export = s.spawn(|| crate::Guitar::export(&control, 0, false));
        while !export.is_finished() && start.elapsed().as_secs() < 5 {
            if let Some(cmd) = audio.next_command() {
                looper.command(cmd, &mut audio);
            }
            std::thread::yield_now();
        }
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
        assert!(export.join().unwrap().is_err(), "the slot is empty");
    });
}

#[test]
fn an_export_ends_at_once_when_the_audio_stops() {
    let (mut control, audio, _) = LoopControl::new();
    let state = Arc::new(LoopState::default());
    state.slot_bars[0].store(1, Ordering::Relaxed);
    control.attach(8_000.0, state);
    drop(audio);
    let start = std::time::Instant::now();
    assert!(crate::Guitar::export(&std::sync::Mutex::new(control), 0, false).is_err());
    assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
}
