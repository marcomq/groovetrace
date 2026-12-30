//! What the looper is doing, for the threads that watch it.

use std::sync::atomic::Ordering::{Acquire, Relaxed};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64};

use super::{Looper, SLOTS, TRACKS};
use crate::params::Param;

/// What the UI shows, written by `Looper::process` once per callback. Slots are -1 for none.
pub struct LoopState {
    /// Changes whenever the audio in a slot is replaced or cleared.
    pub slot_revision: [AtomicU64; SLOTS],
    /// A number for each audio in a slot, its loop and then its layers, and for no other audio ever: undone and put
    /// back, it is the same one. 0 for none; behind the `slot_layers` heard, others may still stand.
    pub slot_audio: [[AtomicU64; TRACKS]; SLOTS],
    /// `LoopCommand::Place`s done with so far, and which of them, counted from 1, was refused last.
    pub places: AtomicU64,
    pub place_refused: AtomicU64,
    /// `LoopCommand::Load`s and `Stack`s done with so far.
    pub loads: AtomicU64,
    pub running: AtomicBool,
    pub playing: AtomicI32,
    /// A loop is still heard on its way out.
    pub fading: AtomicBool,
    pub queued: AtomicI32,
    /// Bar within the playing loop.
    pub bar: AtomicU32,
    /// Length of the playing loop.
    pub bars: AtomicU32,
    /// Also of the metronome while it runs without a loop.
    pub beat: AtomicU32,
    pub beat_phase: Param,
    pub bpm: Param,
    /// The metronome's tempo: `bpm`, unless it has one of its own beside the parts.
    pub click_bpm: Param,
    pub beats_per_bar: AtomicU32,
    pub metronome: AtomicBool,
    /// The frame of beat 0 of the metronome or of what plays, -1 without either.
    pub grid: AtomicI64,
    /// How many frames after it was played the microphone's sound arrives, from `Looper::set_offset_ms`.
    pub offset: AtomicU64,
    /// Bars of the loop in each slot, 0 = empty.
    pub slot_bars: [AtomicU32; SLOTS],
    /// The bars `LoopCommand::Trim` can choose from, and the one of them the loop starts at.
    pub slot_available: [AtomicU32; SLOTS],
    pub slot_start: [AtomicU32; SLOTS],
    /// Volume of each part, from `LoopCommand::Volume`.
    pub slot_gain: [Param; SLOTS],
    /// Frames processed so far, for `LoopCommand::Capture` and `Place`.
    pub frame: AtomicU64,
    /// The part of the song that plays, -1 without a song.
    pub song_part: AtomicI32,
    /// The slot `LoopCommand::Undo` can change back now.
    pub undo: AtomicI32,
    /// The slot `LoopCommand::Redo` can put a layer back on now.
    pub redo: AtomicI32,
    /// The microphone hears what plays: no headphones are known.
    pub speaker: AtomicBool,
    /// A layer is being recorded over the loop that plays.
    pub layering: AtomicBool,
    /// Layers heard on each part.
    pub slot_layers: [AtomicU32; SLOTS],
    /// Which tracks of each part are muted, and which are soloed: bit 0 is the loop, bit 1 its first layer.
    pub slot_muted: [AtomicU32; SLOTS],
    pub slot_solo: [AtomicU32; SLOTS],
    /// How far the parts are from the pitch they were played at.
    pub semitones: AtomicI32,
    /// Strikes to the metronome or a loop so far. The last one is `strike_ms` after (before: below 0) its beat, or the eighth that
    /// follows that beat, whichever is nearest.
    pub strikes: AtomicU32,
    pub strike_beat: AtomicU32,
    pub strike_offbeat: AtomicBool,
    pub strike_ms: Param,
}

/// A plain copy of `LoopState`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopSnapshot {
    pub running: bool,
    pub playing: Option<usize>,
    pub fading: bool,
    pub queued: Option<usize>,
    pub bar: u32,
    pub bars: u32,
    pub beat: u32,
    pub beat_phase: f32,
    pub bpm: f32,
    pub click_bpm: f32,
    pub beats_per_bar: u32,
    pub metronome: bool,
    pub grid: Option<u64>,
    pub offset: u64,
    pub slot_bars: [u32; SLOTS],
    pub slot_available: [u32; SLOTS],
    pub slot_start: [u32; SLOTS],
    pub slot_gain: [f32; SLOTS],
    pub frame: u64,
    pub song_part: Option<usize>,
    pub undo: Option<usize>,
    pub redo: Option<usize>,
    pub speaker: bool,
    pub layering: bool,
    pub slot_layers: [u32; SLOTS],
    pub slot_muted: [u32; SLOTS],
    pub slot_solo: [u32; SLOTS],
    pub semitones: i32,
    pub strikes: u32,
    pub strike_beat: u32,
    pub strike_offbeat: bool,
    pub strike_ms: f32,
}

impl Default for LoopState {
    fn default() -> Self {
        Self {
            running: AtomicBool::new(false),
            slot_revision: std::array::from_fn(|_| AtomicU64::new(0)),
            slot_audio: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU64::new(0))),
            places: AtomicU64::new(0),
            place_refused: AtomicU64::new(0),
            loads: AtomicU64::new(0),
            playing: AtomicI32::new(-1),
            fading: AtomicBool::new(false),
            queued: AtomicI32::new(-1),
            bar: AtomicU32::new(0),
            bars: AtomicU32::new(0),
            beat: AtomicU32::new(0),
            beat_phase: Param::new(0.0),
            bpm: Param::new(120.0),
            click_bpm: Param::new(120.0),
            beats_per_bar: AtomicU32::new(4),
            metronome: AtomicBool::new(false),
            grid: AtomicI64::new(-1),
            offset: AtomicU64::new(0),
            slot_bars: std::array::from_fn(|_| AtomicU32::new(0)),
            slot_available: std::array::from_fn(|_| AtomicU32::new(0)),
            slot_start: std::array::from_fn(|_| AtomicU32::new(0)),
            slot_gain: std::array::from_fn(|_| Param::new(1.0)),
            frame: AtomicU64::new(0),
            song_part: AtomicI32::new(-1),
            undo: AtomicI32::new(-1),
            redo: AtomicI32::new(-1),
            speaker: AtomicBool::new(true),
            layering: AtomicBool::new(false),
            slot_layers: std::array::from_fn(|_| AtomicU32::new(0)),
            slot_muted: std::array::from_fn(|_| AtomicU32::new(0)),
            slot_solo: std::array::from_fn(|_| AtomicU32::new(0)),
            semitones: AtomicI32::new(0),
            strikes: AtomicU32::new(0),
            strike_beat: AtomicU32::new(0),
            strike_offbeat: AtomicBool::new(false),
            strike_ms: Param::new(0.0),
        }
    }
}

impl LoopState {
    /// `slot_audio` with a `slot_revision` they are at least as new as.
    pub fn audio(&self, slot: usize) -> (u64, [u64; TRACKS]) {
        let revision = self.slot_revision[slot].load(Acquire);
        (revision, std::array::from_fn(|i| self.slot_audio[slot][i].load(Relaxed)))
    }

    pub fn snapshot(&self) -> LoopSnapshot {
        let slot = |a: &AtomicI32| usize::try_from(a.load(Relaxed)).ok();
        LoopSnapshot {
            running: self.running.load(Relaxed),
            playing: slot(&self.playing),
            fading: self.fading.load(Relaxed),
            queued: slot(&self.queued),
            bar: self.bar.load(Relaxed),
            bars: self.bars.load(Relaxed),
            beat: self.beat.load(Relaxed),
            beat_phase: self.beat_phase.get(),
            bpm: self.bpm.get(),
            click_bpm: self.click_bpm.get(),
            beats_per_bar: self.beats_per_bar.load(Relaxed),
            metronome: self.metronome.load(Relaxed),
            grid: u64::try_from(self.grid.load(Relaxed)).ok(),
            offset: self.offset.load(Relaxed),
            slot_bars: std::array::from_fn(|i| self.slot_bars[i].load(Relaxed)),
            slot_available: std::array::from_fn(|i| self.slot_available[i].load(Relaxed)),
            slot_start: std::array::from_fn(|i| self.slot_start[i].load(Relaxed)),
            slot_gain: std::array::from_fn(|i| self.slot_gain[i].get()),
            frame: self.frame.load(Relaxed),
            song_part: slot(&self.song_part),
            undo: slot(&self.undo),
            redo: slot(&self.redo),
            speaker: self.speaker.load(Relaxed),
            layering: self.layering.load(Relaxed),
            slot_layers: std::array::from_fn(|i| self.slot_layers[i].load(Relaxed)),
            slot_muted: std::array::from_fn(|i| self.slot_muted[i].load(Relaxed)),
            slot_solo: std::array::from_fn(|i| self.slot_solo[i].load(Relaxed)),
            semitones: self.semitones.load(Relaxed),
            strikes: self.strikes.load(Relaxed),
            strike_beat: self.strike_beat.load(Relaxed),
            strike_offbeat: self.strike_offbeat.load(Relaxed),
            strike_ms: self.strike_ms.get(),
        }
    }
}

impl Looper {
    pub(super) fn publish(&self) {
        let st = &self.state;
        let slot = |s: Option<usize>| s.map_or(-1, |s| s as i32);
        let bar = self.clock.samples_per_bar();
        st.running.store(self.origin.is_some(), Relaxed);
        st.playing.store(slot(self.voice.map(|v| v.slot)), Relaxed);
        st.fading.store(self.fading.is_some(), Relaxed);
        st.queued.store(slot(self.queued.map(|q| q.0)), Relaxed);
        let (bar_in, bars) = match self.voice {
            Some(v) if self.slots[v.slot].len > 0 => {
                let len = self.slots[v.slot].len;
                (((self.now - v.start) % len) / bar, len / bar)
            }
            _ => (0, 0),
        };
        st.bar.store(bar_in as u32, Relaxed);
        st.bars.store(bars as u32, Relaxed);
        let p = self.origin.or(self.grid).map(|o| self.click_clock().position(self.now.saturating_sub(o)));
        st.beat.store(p.map_or(0, |p| p.beat), Relaxed);
        st.beat_phase.set(p.map_or(0.0, |p| p.phase));
        st.bpm.set(self.clock.bpm);
        st.click_bpm.set(self.click_clock().bpm);
        st.beats_per_bar.store(self.clock.beats_per_bar, Relaxed);
        st.metronome.store(self.metronome, Relaxed);
        st.grid.store(self.origin.or(self.grid).map_or(-1, |g| g as i64), Relaxed);
        st.offset.store(self.offset, Relaxed);
        st.frame.store(self.now, Relaxed);
        st.semitones.store(self.semitones, Relaxed);
        st.song_part.store(slot(self.song.as_ref().and_then(|s| s.at)), Relaxed);
        st.undo.store(slot(self.undoable().or(self.top_layer())), Relaxed);
        st.redo.store(slot(self.undone_layer()), Relaxed);
        st.speaker.store(self.speaker(), Relaxed);
        st.layering.store(self.layering.is_some(), Relaxed);
        for (i, s) in self.slots.iter().enumerate() {
            st.slot_bars[i].store((s.len / bar) as u32, Relaxed);
            st.slot_available[i].store(s.held_bars, Relaxed);
            st.slot_start[i].store((s.start / bar) as u32, Relaxed);
            st.slot_gain[i].set(self.gains[i].set);
            st.slot_layers[i].store(s.heard as u32, Relaxed);
            let shown = if s.heard > 0 { s.tracks() } else { 0 };
            st.slot_muted[i].store((s.muted & shown).into(), Relaxed);
            st.slot_solo[i].store((s.solo & shown).into(), Relaxed);
        }
    }
}
