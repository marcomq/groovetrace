//! A looper with named parts: up to `SLOTS` loops of whole bars (verse, chorus, ...), one playing at a time,
//! switched on bar lines. Names live on the control side; here a slot is an index.
//!
//! ```text
//!   microphone ──► MicHistory (the last minutes, always written)
//!                    │ Capture: the span that was played
//!                    ▼
//!                  control side finds the loop in it (`crate::repeat`)
//!                    │ Place: the loop, cut
//!                    ▼
//!                  slot ──► voice (one playing, one fading out) ──► + output      metronome ──► + output
//! ```
//!
//! So nothing is ever "being recorded" here: a loop is cut out of the history after it was played, and `Place` plays
//! it as if it had begun where it was played. It comes with a `seam` of input past its end: the next pass crossfades
//! out of it into its start, so the loop has no click.
//!
//! `process` runs on the audio thread: it never allocates, locks or frees. Loops come in with `LoopCommand::Place`
//! and `Load` and go back through `Sink::free`; `Export` copies a loop out, a little each callback, into a buffer it
//! then hands to `Sink::exported`. `Song` plays slots one after another, each a number of times.
//!
//! `Layer` adds what is played to the loop that plays: a buffer as long as the loop, summed up pass after pass
//! and heard with it. The recording below stays as it was, so `Undo` and `Redo` take layers off and put them back,
//! and `Mute` and `Solo` choose which of them are heard.
//!
//! What a slot held before it was deleted, recorded over or trimmed stays here, one step back, for `Undo`.
//!
//! ```text
//! api        what goes in and comes out: LoopCommand, LoopEvent, Sink
//! state      LoopState, what the UI reads while it runs
//! history    MicHistory: the last minutes of the microphone
//! trim       other bars of a loop
//! layers     what is played over a loop, on top of it
//! playback   the voice that plays and the one that fades, songs, volume
//! slots      what the slots hold: clear, delete, undo
//! transfer   loops in and out: load, place, retime, export, capture
//! ```

mod api;
mod history;
mod layers;
mod playback;
mod slots;
mod state;
#[cfg(test)]
mod tests;
mod transfer;
mod trim;

use std::sync::Arc;
use std::sync::atomic::Ordering::{Relaxed, Release};

use crate::bleed::Bleed;
use crate::clock::BarClock;
use crate::params::Smoothed;
use crate::strike::Strikes;
use history::MicHistory;

pub use api::{Exported, Layers, LoopCommand, LoopEvent, Refusal, Sink, Switch};
pub use state::{LoopSnapshot, LoopState};

pub const SLOTS: usize = 16;
/// Layers on top of one loop.
pub const LAYERS: usize = 8;
/// The loop and its layers.
pub const TRACKS: usize = 1 + LAYERS;
/// 30 minutes of 2/4 at 240 BPM.
pub const MAX_BARS: u64 = 3600;
/// The longest take until `LoopCommand::History` sets another: 10 minutes of stereo are 230 MB at 48 kHz.
pub const DEFAULT_TAKE_S: f32 = 600.0;
/// The longest take that can be set.
pub const MAX_TAKE_S: f32 = 1800.0;
/// A loop that comes in instead of being recorded: the longest take, filled up to whole bars.
pub const MAX_LOADED_S: f32 = MAX_TAKE_S + 60.0;
/// Room in the history for what is played while a take is copied out.
const HISTORY_MARGIN_S: f32 = 4.0;
const SEAM_S: f32 = 0.005;
/// The first pass of a voice fades in this fast, against a click when the take starts mid-wave.
const ENTRY_S: f32 = 0.001;
const CLICK_S: f32 = 0.03;
/// Rises softly: a hard start sounds at every pitch, and `Strikes` would hear it.
const CLICK_RISE_S: f32 = 0.004;
/// The first beat of a bar, and the others.
pub(crate) const CLICK_HZ: [f32; 2] = [1600.0, 1000.0];
const CLICK_GAIN: f32 = 0.15;
/// Frames an export or a capture copies for every frame of the callback, 10 minutes in 2 s: a callback of 2 ms has
/// no time for more.
pub const COPY_SPEED: u64 = 300;
/// The room and the effects are heard so long after a part.
const ECHO_S: f32 = 0.5;
/// The loudest a part can be set to, relative to how it was recorded.
pub const MAX_GAIN: f32 = 2.0;
/// The longest `LoopCommand::FadeOut`.
pub const MAX_FADE_S: f32 = 30.0;
/// Time constant of a part's volume on its way to a new setting.
const GAIN_MS: f32 = 10.0;
/// Parts of a song.
pub const SONG_PARTS: usize = 64;

/// Room for takes of up to `take_s` seconds, for `LoopCommand::History`. Allocate it off the audio thread.
pub fn history_buffer(rate: f32, take_s: f32) -> Box<[f32]> {
    vec![0.0; 2 * ((take_s + HISTORY_MARGIN_S) * rate) as usize].into_boxed_slice()
}

/// A buffer for a layer over a loop of `bars` bars, for `LoopCommand::Layer`. Allocate it off the audio thread.
pub fn layer_buffer(rate: f32, bpm: f32, beats_per_bar: u32, bars: u32) -> Box<[f32]> {
    vec![0.0; 2 * bars as usize * BarClock::new(rate, bpm, beats_per_bar).samples_per_bar() as usize].into_boxed_slice()
}

/// Input a slot keeps past its loop, for the crossfade into its start.
pub fn seam_frames(rate: f32) -> u64 {
    (SEAM_S * rate) as u64
}

#[derive(Default)]
struct Slot {
    buffer: Option<Box<[f32]>>,
    /// Loop length in frames; 0 while empty.
    len: u64,
    /// The frame of the buffer the loop starts at, and the bars in it: `LoopCommand::Trim` chooses from them.
    start: u64,
    held_bars: u32,
    /// As long as the loop each, stereo. The first `heard` play; `Redo` can put back the ones after them.
    layers: Layers,
    heard: usize,
    /// For `LoopState::slot_audio`.
    audio: [u64; TRACKS],
    /// Bit 0 is the loop, bit 1 its first layer.
    muted: u16,
    solo: u16,
}

impl Slot {
    /// A loop of `bars` bars, `len` frames, whose seam may follow it in `audio`.
    fn holding(audio: Box<[f32]>, len: u64, bars: u32) -> Self {
        Self { buffer: Some(audio), len, held_bars: bars, ..Self::default() }
    }

    /// A bit for the loop and each layer that is there.
    fn tracks(&self) -> u16 {
        (1 << (1 + self.heard)) - 1
    }

    /// The tracks that are heard; a loop without layers always is.
    fn audible(&self) -> u16 {
        let (all, solo) = (self.tracks(), self.solo & self.tracks());
        match (self.heard, solo) {
            (0, _) => 1,
            (_, 0) => all & !self.muted,
            _ => solo,
        }
    }

    fn buffered(&self) -> u64 {
        self.buffer.as_ref().map_or(0, |b| (b.len() / 2) as u64)
    }
}

/// What `LoopCommand::Undo` brings back into `slot`, at the tempo it was recorded in.
struct Undo {
    slot: usize,
    clock: BarClock,
    semitones: i32,
    before: Before,
}

#[allow(clippy::large_enum_variant, reason = "made on the audio thread, which must not allocate")]
enum Before {
    Loop {
        held: Slot,
        /// It was deleted, not recorded over: the next loop in this slot is a new part.
        deleted: bool,
    },
    /// Only another range of the same recording.
    Range { start: u64, len: u64 },
}

/// The newest layer of `slot` while it is recorded, over the voice that began at `start`.
#[derive(Clone, Copy)]
struct Layering {
    slot: usize,
    start: u64,
    /// The first and the last frame of input that belong to it.
    from: u64,
    end: Option<u64>,
    offset: u64,
}

/// A loop on its way out, `frames` long with its seam, and after it its layers: `done` frames of all that are in `into`.
struct Export {
    slot: usize,
    /// The frame of the slot's buffer it begins at.
    from: u64,
    into: Box<[f32]>,
    frames: u64,
    done: u64,
}

/// A span of the history on its way out: `done` frames of it copied into `into`.
struct Capture {
    from: u64,
    into: Box<[f32]>,
    done: u64,
}

#[derive(Clone, Copy)]
struct SongPlay {
    parts: [(usize, u32); SONG_PARTS],
    len: usize,
    again: usize,
    /// The part that plays; none before the first.
    at: Option<usize>,
    /// When the next part takes over.
    next: u64,
}

#[derive(Clone, Copy)]
struct Voice {
    slot: usize,
    start: u64,
    /// When it is first heard: later than `start` when it took over mid-way.
    entered: u64,
}

/// A voice on its way out: its gain falls from 1 to 0 over `frames`, `left` of them to go.
#[derive(Clone, Copy)]
struct Fade {
    voice: Voice,
    left: u64,
    frames: u64,
}

impl Fade {
    fn gain(&self) -> f32 {
        self.left as f32 / self.frames as f32
    }
}

/// The volume of a slot: `set` by the player, `now` on its way there.
struct Gain {
    set: f32,
    now: Smoothed,
}

pub struct Looper {
    rate: f32,
    clock: BarClock,
    /// The metronome's own tempo, beside the parts' one, until something plays or is recorded.
    free: Option<BarClock>,
    /// Frames processed so far: the time line of everything here.
    now: u64,
    /// The frame of bar 0 while running.
    origin: Option<u64>,
    history: MicHistory,
    /// Takes the place of what `history` writes to, once nothing in there is wanted any more.
    next_history: Option<Box<[f32]>>,
    slots: [Slot; SLOTS],
    /// An emptied slot keeps its volume, so `Undo` brings it back too; a new part starts at 1.
    gains: [Gain; SLOTS],
    /// How loud each track of a slot is on its way to being heard or muted.
    levels: [[Smoothed; TRACKS]; SLOTS],
    /// How far the loops are from the pitch they were played at.
    semitones: i32,
    layering: Option<Layering>,
    voice: Option<Voice>,
    fading: Option<Fade>,
    queued: Option<(usize, u64)>,
    metronome: bool,
    click_heard: bool,
    click_volume: f32,
    accent: bool,
    /// Beat 0 of the clicks: `origin`, or while the metronome runs alone, a grid of its own.
    grid: Option<u64>,
    /// The control side waits for a take: over a loudspeaker the metronome keeps quiet for it.
    listening: bool,
    /// The metronome came by `LoopCommand::Join`.
    joined: bool,
    next_click: u64,
    click_beat: u64,
    click: (u64, f32),
    offset: u64,
    struck: Strikes,
    /// The same over a loudspeaker, while and shortly after a part plays: until this frame.
    bleed: Bleed,
    sounds_until: u64,
    /// Whether headphones are connected, if anybody can tell.
    headphones: Option<bool>,
    /// Off: the input is recorded, but only the loops and clicks come out.
    monitor: bool,
    export: Option<Export>,
    capture: Option<Capture>,
    song: Option<SongPlay>,
    /// Slots to clear once their fade-out is through.
    /// How many audios have their number.
    numbered: u64,
    clearing: [bool; SLOTS],
    undo: Option<Undo>,
    state: Arc<LoopState>,
}

impl Looper {
    /// Allocates the history, for takes of up to `DEFAULT_TAKE_S`.
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            clock: BarClock::new(rate, 120.0, 4),
            free: None,
            now: 0,
            origin: None,
            history: MicHistory::new(history_buffer(rate, DEFAULT_TAKE_S)),
            next_history: None,
            slots: Default::default(),
            gains: std::array::from_fn(|_| Gain { set: 1.0, now: Smoothed::new(rate, GAIN_MS, 1.0) }),
            levels: std::array::from_fn(|_| std::array::from_fn(|_| Smoothed::new(rate, GAIN_MS, 1.0))),
            semitones: 0,
            layering: None,
            voice: None,
            fading: None,
            queued: None,
            metronome: false,
            click_heard: true,
            click_volume: 1.0,
            accent: true,
            grid: None,
            listening: false,
            joined: false,
            next_click: 0,
            click_beat: 0,
            click: (0, 0.0),
            offset: 0,
            struck: Strikes::new(rate, CLICK_HZ),
            bleed: Bleed::new(rate, CLICK_HZ),
            sounds_until: 0,
            headphones: Some(true),
            monitor: true,
            export: None,
            capture: None,
            song: None,
            clearing: [false; SLOTS],
            numbered: 0,
            undo: None,
            state: Arc::new(LoopState::default()),
        }
    }

    pub fn state(&self) -> Arc<LoopState> {
        self.state.clone()
    }

    /// How much later than the grid the input arrives: the round trip output → ears → guitar → microphone.
    pub fn set_offset_ms(&mut self, ms: f32) {
        self.offset = (ms.max(0.0) * self.rate / 1000.0) as u64;
    }

    /// Without headphones the microphone hears the loop and the clicks.
    pub fn set_headphones(&mut self, connected: Option<bool>) {
        self.headphones = connected;
    }

    fn speaker(&self) -> bool {
        self.headphones != Some(true)
    }

    /// Whether the input comes out too, besides being recorded.
    pub fn set_monitor(&mut self, on: bool) {
        self.monitor = on;
    }

    /// How loud the metronome clicks, 1 as usual, and whether the first beat of a bar stands out.
    pub fn set_click(&mut self, volume: f32, accent: bool) {
        (self.click_volume, self.accent) = (volume, accent);
    }

    fn seam(&self) -> u64 {
        seam_frames(self.rate)
    }

    fn next_bar(&self) -> u64 {
        match self.origin {
            Some(o) => o + self.clock.next_bar_at(self.now.saturating_sub(o)),
            None => self.now,
        }
    }

    fn start_transport(&mut self) {
        self.hurry_fade();
        self.origin = Some(self.now);
        self.click_beat = 0;
        self.next_click = self.now;
    }

    pub fn command(&mut self, cmd: LoopCommand, sink: &mut impl Sink) {
        match cmd {
            LoopCommand::Tempo { bpm, beats_per_bar } => self.set_tempo(bpm, beats_per_bar, sink),
            LoopCommand::Trim { slot, start, end } => self.trim(slot, start, end, sink),
            LoopCommand::Play { slot, switch } => self.play(slot, switch, sink),
            LoopCommand::Stop => self.stop(None, sink),
            LoopCommand::FadeOut { seconds } => self.stop(Some(seconds), sink),
            LoopCommand::Volume { slot, gain } => self.set_volume(slot, gain, sink),
            LoopCommand::Delete { slot } => self.delete(slot, sink),
            LoopCommand::Undo { slot } => self.undo(slot, sink),
            LoopCommand::Layer { slot, buffer } => self.layer(slot, buffer, sink),
            LoopCommand::Redo { slot } => self.redo_layer(slot, sink),
            LoopCommand::Export { slot, whole, into } => self.export(slot, whole, into, sink),
            LoopCommand::Load { slot, audio, bars } => {
                self.load(slot, audio, bars, sink);
                self.state.loads.fetch_add(1, Release);
            }
            LoopCommand::Stack { slot, layers, muted } => {
                self.stack(slot, layers, muted, sink);
                self.state.loads.fetch_add(1, Release);
            }
            LoopCommand::Mute { slot, track, on } => self.choose_track(slot, track, on, |s| &mut s.muted, sink),
            LoopCommand::Solo { slot, track, on } => self.choose_track(slot, track, on, |s| &mut s.solo, sink),
            LoopCommand::Semitones(semitones) => self.semitones = semitones,
            LoopCommand::Metronome(on) => (self.metronome, self.joined) = (on, false),
            LoopCommand::Click(on) => self.click_heard = on,
            LoopCommand::Join { bpm, beats_per_bar, heard } => {
                self.join(bpm, beats_per_bar, heard.saturating_sub(self.offset), sink)
            }
            LoopCommand::Listening(on) => self.listening = on,
            LoopCommand::Capture { from, into } => {
                if self.capture.is_some() {
                    sink.event(LoopEvent::Refused { slot: None, why: Refusal::Busy });
                    return sink.free(into);
                }
                self.capture = Some(Capture { from, into, done: 0 });
            }
            LoopCommand::Place { slot, audio, bars, tempo, anchor, adjust } => {
                self.place(slot, audio, bars, tempo, anchor, adjust, sink)
            }
            LoopCommand::Retime { bpm, semitones, audio, layers, revisions } => {
                self.retime(bpm, semitones, audio, layers, revisions, sink)
            }
            LoopCommand::Song { parts, len, again } => self.song(parts, len, again),
            LoopCommand::History { buffer } => {
                if let Some(unused) = self.next_history.replace(buffer) {
                    sink.free(unused);
                }
            }
            LoopCommand::Reset => self.reset(sink),
        }
    }

    fn set_tempo(&mut self, bpm: f32, beats_per_bar: u32, sink: &mut impl Sink) {
        // Only another meter: the bars still begin where the player did.
        if let Some(grid) = self.grid.filter(|_| self.joined && bpm == self.click_clock().bpm) {
            return self.join(bpm, beats_per_bar, grid, sink);
        }
        if self.origin.is_some() || self.listening {
            return sink.event(LoopEvent::Refused { slot: None, why: Refusal::Tempo });
        }
        let old = self.click_clock();
        if self.slots.iter().any(|s| s.buffer.is_some()) {
            self.free = Some(BarClock::new(self.rate, bpm, self.clock.beats_per_bar));
            return self.regrid(old);
        }
        self.free = None;
        self.clock = BarClock::new(self.rate, bpm, beats_per_bar);
        self.regrid(old);
        sink.event(LoopEvent::Tempo { bpm: self.clock.bpm, beats_per_bar: self.clock.beats_per_bar });
    }

    /// The metronome runs from beat 0 at frame `grid` on, as if it always had; also during the first take. Beside
    /// parts it has this tempo for itself, in their meter.
    fn join(&mut self, bpm: f32, beats_per_bar: u32, grid: u64, sink: &mut impl Sink) {
        let parts = self.slots.iter().any(|s| s.buffer.is_some());
        if self.origin.is_some() || grid > self.now || (parts && self.listening) {
            return sink.event(LoopEvent::Refused { slot: None, why: Refusal::Tempo });
        }
        let clock = BarClock::new(self.rate, bpm, if parts { self.clock.beats_per_bar } else { beats_per_bar });
        if parts {
            self.free = Some(clock);
        } else {
            (self.free, self.clock) = (None, clock);
        }
        let since = self.now - grid;
        let p = clock.position(since);
        let mut beat = p.bar * clock.beats_per_bar as u64 + p.beat as u64;
        // One that was heard a moment ago, before the tempo was corrected, doesn't come again.
        let last = if self.metronome { self.click.0 + (clock.samples_per_beat() / 2.0) as u64 } else { 0 };
        while grid + clock.beat_at(beat) < self.now.max(last) {
            beat += 1;
        }
        (self.metronome, self.joined) = (true, true);
        (self.grid, self.click_beat, self.next_click) = (Some(grid), beat, grid + clock.beat_at(beat));
        if !parts {
            sink.event(LoopEvent::Tempo { bpm: clock.bpm, beats_per_bar: clock.beats_per_bar });
        }
    }

    fn click_clock(&self) -> BarClock {
        self.free.unwrap_or(self.clock)
    }

    /// The metronome goes back to the parts' tempo as soon as something plays or is recorded.
    fn follow_parts(&mut self) {
        if (self.origin.is_some() || self.listening)
            && let Some(old) = self.free.take()
        {
            self.regrid(old);
        }
    }

    /// Goes over to the buffer from `LoopCommand::History`, unless a take or a capture needs the old one.
    fn change_history(&mut self, sink: &mut impl Sink) {
        if !self.listening
            && self.capture.is_none()
            && let Some(next) = self.next_history.take()
        {
            sink.free(self.history.replace(next));
        }
    }

    /// Writes `left`/`right`, the microphone, to the history and adds the loop to them, in place. The metronome goes to `clicks`, as long as they
    /// are, to stay out of the effects.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], clicks: &mut [f32], sink: &mut impl Sink) {
        self.change_history(sink);
        self.follow_parts();
        let entry = ((ENTRY_S * self.rate) as u64).max(1);
        let seam = self.seam();
        for ((l, r), click) in left.iter_mut().zip(right.iter_mut()).zip(clicks.iter_mut()) {
            self.history.write(self.now, *l, *r);
            let input = (*l, *r);
            self.judge(0.5 * (*l + *r));
            if !self.monitor {
                (*l, *r) = (0.0, 0.0);
            }
            if self.origin.is_some() {
                self.start_queued(sink);
            }
            if self.song.as_ref().is_some_and(|s| s.next == self.now) {
                self.next_part(sink);
            }
            let (mut pl, mut pr) = (0.0, 0.0);
            if let Some(v) = self.voice {
                let (a, b) = self.voice_frame(v, entry, seam);
                pl += a;
                pr += b;
            }
            if let Some(f) = self.fading {
                let g = f.gain();
                let (a, b) = self.voice_frame(f.voice, entry, seam);
                pl += a * g;
                pr += b * g;
                self.fading = (f.left > 1).then_some(Fade { left: f.left - 1, ..f });
            }
            // After the voice: it plays what is there, not what comes in now.
            self.layer_frame(input.0, input.1, sink);
            *click = self.click_sample();
            *l += pl;
            *r += pr;
            self.now += 1;
        }
        for slot in 0..SLOTS {
            if self.clearing[slot] && !self.fades(slot) {
                self.clearing[slot] = false;
                self.clear(slot, sink);
            }
        }
        self.export_step(left.len(), sink);
        self.capture_step(left.len(), sink);
        self.publish();
    }

    /// The slot queued for this frame takes over.
    fn start_queued(&mut self, sink: &mut impl Sink) {
        let Some((slot, _)) = self.queued.take_if(|(_, at)| *at == self.now) else { return };
        if self.holds(slot) {
            self.switch_to(slot, self.now, sink);
        } else {
            sink.event(LoopEvent::Refused { slot: Some(slot), why: Refusal::Empty });
        }
    }

    /// After another tempo than `old`, the metronome that runs alone goes on from where it is in its beat.
    fn regrid(&mut self, old: BarClock) {
        let clock = self.click_clock();
        let Some(grid) = self.grid.filter(|_| self.origin.is_none() && old != clock) else { return };
        let p = old.position(self.now.saturating_sub(grid));
        let beat = p.beat.min(clock.beats_per_bar - 1) as u64;
        let into = clock.beat_at(beat) + (p.phase as f64 * clock.samples_per_beat()) as u64;
        let grid = self.now.saturating_sub(into);
        self.grid = Some(grid);
        // The click of a beat that begins on this very frame is still to come.
        let due = self.next_click == self.now && into == clock.beat_at(beat);
        self.click_beat = beat + u64::from(!due);
        self.next_click = (grid + clock.beat_at(self.click_beat)).max(self.now);
    }

    /// What came out after `process`, with the effects: over a loudspeaker the microphone hears it, and only the
    /// player is to be judged.
    pub fn played(&mut self, left: &[f32], right: &[f32]) {
        self.bleed.played(left, right);
    }

    /// How far a strike is off the eighth it was meant for, for whoever plays to the metronome or a loop.
    fn judge(&mut self, input: f32) {
        if self.voice.is_some() || self.fading.is_some() {
            self.sounds_until = self.now + self.offset + (ECHO_S * self.rate) as u64;
        }
        let bleeds = self.speaker() && self.now < self.sounds_until;
        let alone = self.struck.push_sure(input);
        let beside = self.bleed.heard(input, self.offset, bleeds);
        let (struck, sure) =
            if bleeds { (beside, self.bleed.sure_frames()) } else { (alone, self.struck.sure_frames()) };
        if !struck {
            return;
        }
        let late = self.offset + sure;
        let Some(at) = self.grid.and_then(|grid| self.now.checked_sub(late + grid)) else { return };
        let clock = self.click_clock();
        let p = clock.position(at);
        let eighth = (2.0 * p.phase).round();
        let beat = p.beat + u32::from(eighth == 2.0);
        self.state.strike_beat.store(beat % clock.beats_per_bar, Relaxed);
        self.state.strike_offbeat.store(eighth == 1.0, Relaxed);
        self.state.strike_ms.set((p.phase - eighth / 2.0) * 60_000.0 / clock.bpm);
        self.state.strikes.fetch_add(1, Relaxed);
    }

    /// The microphone would hear the metronome: it is only to be seen then.
    fn hushed(&self) -> bool {
        self.speaker() && self.listening
    }

    fn click_sample(&mut self) -> f32 {
        match (self.origin, self.grid) {
            (Some(origin), _) => self.grid = Some(origin),
            (None, _) if !self.metronome => self.grid = None,
            (None, Some(_)) => {}
            (None, None) => (self.grid, self.click_beat, self.next_click) = (Some(self.now), 0, self.now),
        }
        let Some(grid) = self.grid else { return 0.0 };
        if self.now == self.next_click {
            if self.metronome && self.click_heard && !self.hushed() {
                let downbeat = self.accent && self.click_beat.is_multiple_of(self.click_clock().beats_per_bar as u64);
                self.click = (self.now, CLICK_HZ[usize::from(!downbeat)]);
            }
            self.click_beat += 1;
            self.next_click = grid + self.click_clock().beat_at(self.click_beat);
        }
        let (since, freq) = self.click;
        let t = (self.now - since) as f32 / self.rate;
        if freq == 0.0 || t >= CLICK_S {
            return 0.0;
        }
        let rise = (std::f32::consts::FRAC_PI_2 * (t / CLICK_RISE_S).min(1.0)).sin().powi(2);
        CLICK_GAIN * self.click_volume * rise * (1.0 - t / CLICK_S).powi(2) * (std::f32::consts::TAU * freq * t).sin()
    }
}
