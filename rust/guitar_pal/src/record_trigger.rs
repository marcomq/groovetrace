//! The record button. The first tap starts listening, the second ends it, whenever it comes: the loop is then
//! found in what was played (`dsp::repeat`), cut and put into the next free slot, playing on where the player
//! is. The first loop sets the tempo; later ones are whole bars of it.
//!
//! ```text
//!   Command::Take ──► LoopControl::job ──► Worker::tap    1st: remembers the frame it is now
//!                                                         2nd: finish
//!   finish    LoopCommand::Capture ──► copies the frames between the taps out of the looper's MicHistory
//!             repeat::analyse, choices, Analysis::cut ──► which frames of them are the loop
//!             place: LoopCommand::Place ──► Looper plays on, phase-aligned
//!   [loop.status] ◄── Listening, Hearing (live, every 2 s), Cutting, Took, Missed
//! ```
//!
//! `Command::AutoMetronome` looks at the same history, before or during the first take: once `dsp::groove` knows the
//! tempo, the metronome joins in where the player is.
//!
//! Nothing starts or stops recording: the looper always writes the microphone to its history, and a take is cut out
//! of it afterwards. The last one is kept (`Kept`), to be cut otherwise: another length, other bars, or finely.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dsp::clock::BarClock;
use dsp::groove::{Settling, groove};
use dsp::looper::{DEFAULT_TAKE_S, Layers, LoopCommand, LoopSnapshot, MAX_BARS, MAX_TAKE_S, SLOTS, seam_frames};
use dsp::repeat::{self, Analysis, Choice, POST_ROLL_S, Search};
use dsp::stretch::replay;
use mq_bridge::Publisher;
use serde::{Deserialize, Serialize};

use crate::engine::Guitar;
use crate::fine_cut::{Cut, FineCut, TakeAudio};
use crate::loop_control::{LoopControl, LoopStatus, TrimRange};
use crate::originals::Original;

/// A length within this many bars of a whole bar count is that bar count.
const SNAP_BARS: f32 = 0.15;
const HEARING_EVERY: Duration = Duration::from_secs(2);
/// Live detection begins once this much is played: two passes of the shortest loop.
const HEARING_FROM_S: f32 = 3.0;
/// How often the player is looked at until the metronome has joined, and how much of the playing.
const FOLLOW_EVERY: Duration = Duration::from_millis(500);
const FOLLOW_FROM_S: f32 = 1.5;
const FOLLOW_S: f32 = 12.0;
/// How long a capture may take to come back, and more per second of it: the history is copied 300 times as fast as it plays.
const CAPTURE_WAIT: Duration = Duration::from_secs(3);
const CAPTURE_WAIT_PER_S: f32 = 0.05;
/// While listening, only this much is looked at: it is copied and analysed again every `HEARING_EVERY`.
const HEARING_S: f32 = 58.0;
/// A take begins no sooner than this after a click or a loop over the loudspeaker, so that it is not in the take.
const HEARD_S: f32 = 0.15;
/// With the metronome, repeats are looked for this close to its tempo.
const CLICK_RANGE: f32 = 1.06;
/// A loop that starts this close to a click, in beats, was meant for it: the metronome then keeps its place.
const ON_THE_CLICK: f64 = 0.15;
/// `Job::Retime` keeps originals of up to this much together in memory, 70 MB at 48 kHz, and the others on disk.
const ORIGINALS_S: f32 = 180.0;
/// An octave either way.
const MAX_SEMITONES: i32 = 12;
/// The looper takes the new loops in with its next callback.
const RETIME_WAIT: Duration = Duration::from_secs(1);
const PLACE_WAIT: Duration = Duration::from_secs(1);
const JOIN_WAIT: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(5);

/// What the record button does; the UI keeps these (settings.cfg) and sends them on start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TakeSettings {
    /// The first loop is rounded to whole bars (1, 2, 4, ...) of a tempo in the range; off: exactly as played.
    pub quantize: bool,
    /// Look for repetitions in the take and keep one pass.
    pub repeats: bool,
    pub beats_per_bar: u32,
    pub min_bpm: f32,
    pub max_bpm: f32,
    /// The longest take, 1 to 30: of a longer one, only the end is kept. A minute costs 23 MB at 48 kHz.
    pub take_minutes: f32,
}

impl TakeSettings {
    fn take_seconds(&self) -> f32 {
        if self.take_minutes.is_finite() { (self.take_minutes * 60.0).clamp(60.0, MAX_TAKE_S) } else { DEFAULT_TAKE_S }
    }
}

impl Default for TakeSettings {
    fn default() -> Self {
        Self {
            quantize: true,
            repeats: true,
            beats_per_bar: 4,
            min_bpm: 80.0,
            max_bpm: 160.0,
            take_minutes: DEFAULT_TAKE_S / 60.0,
        }
    }
}

pub(crate) enum Job {
    /// The record button.
    Tap,
    /// Records the part in this slot again: the new take replaces it and keeps its name.
    Retake(usize),
    /// The other length of the last take: one of its `choices` in bars.
    Choose(u32),
    Trim {
        slot: usize,
        start: u32,
        end: u32,
    },
    /// Keeps what this slot holds as if it were the last take, unless that is there.
    OpenCut(usize),
    /// The last take from one of its frames to another, see `FineCut::plan`.
    Cut {
        slot: usize,
        start: usize,
        end: usize,
        take: Option<u64>,
    },
    Settings(TakeSettings),
    /// `Command::AutoMetronome`.
    Follow(bool),
    /// All parts at this tempo and so far from the pitch they were played at.
    Retime {
        bpm: f32,
        semitones: i32,
    },
    /// A song brought originals along: `fit_originals`.
    Loaded,
}

/// The last take, kept for `Job::Choose`, `Trim` and `Cut`.
struct Kept {
    slot: usize,
    take: Arc<TakeAudio>,
    /// The frame it was played from; `None` for what a slot held: cut anew, that starts at once.
    from: Option<u64>,
    end: usize,
    analysis: Analysis,
    /// The bars of the take, as it is cut now.
    grid: Grid,
    first: bool,
    choices: Vec<Choice>,
    /// The meter `choices` are whole bars of.
    beats_per_bar: u32,
    /// `LoopControl::generation` when the take began.
    generation: u64,
    edits: u64,
    /// The metronome it was played to.
    clicks: Option<Clicks>,
    /// What the take was made from, and the tempo it has itself.
    original: Option<(Original, f32)>,
}

/// The metronome during a take.
#[derive(Clone, Copy)]
struct Clicks {
    clock: BarClock,
    /// The frame of its beat 0.
    grid: u64,
    /// How many frames later the microphone hears what is played to it.
    offset: u64,
}

impl Clicks {
    fn of(rate: f32, st: &LoopSnapshot) -> Option<Self> {
        let grid = st.grid.filter(|_| st.metronome)?;
        Some(Self { clock: BarClock::new(rate, st.bpm, st.beats_per_bar), grid, offset: st.offset })
    }

    /// The frame of the click that was meant by what the microphone heard at frame `at`, and how many frames after
    /// it (before: below 0) that was; `None` if it is not `ON_THE_CLICK`.
    fn meant(&self, at: u64) -> Option<(u64, i64)> {
        let played = at.checked_sub(self.offset + self.grid)?;
        let p = self.clock.position(played);
        let beat = p.bar * self.clock.beats_per_bar as u64 + p.beat as u64 + u64::from(p.phase >= 0.5);
        let click = self.clock.beat_at(beat);
        let late = played as i64 - click as i64;
        let near = late.unsigned_abs() as f64 <= ON_THE_CLICK * self.clock.samples_per_beat();
        near.then_some((self.grid + click, late))
    }
}

/// Bar lines over a take, in its frames.
#[derive(Clone, Copy)]
struct Grid {
    origin: usize,
    end: usize,
    bpm: f32,
}

/// Between the two taps: listening since the frame `from`; for `into` a slot, or else the first free one.
#[derive(Clone, Copy)]
struct Listening {
    from: u64,
    heard_at: Instant,
    into: Option<usize>,
    generation: u64,
}

/// Looking for the player's tempo in what was played since the frame `from`.
#[derive(Clone, Copy)]
struct Following {
    from: u64,
    looked_at: Instant,
    settling: Settling,
}

pub(crate) struct RecordTrigger {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RecordTrigger {
    pub fn start(loops: Arc<Mutex<LoopControl>>, status: Publisher, temp_dir: PathBuf) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        lock(&loops).set_jobs(tx);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let worker = Worker {
            loops,
            status,
            settings: TakeSettings::default(),
            listening: None,
            following: None,
            kept: None,
            temp_dir,
        };
        let thread =
            std::thread::Builder::new().name("guitar-take".into()).spawn(move || worker.run(rx, &stopped)).ok();
        Self { stop, thread }
    }
}

impl Drop for RecordTrigger {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn lock(loops: &Mutex<LoopControl>) -> std::sync::MutexGuard<'_, LoopControl> {
    loops.lock().unwrap_or_else(|e| e.into_inner())
}

struct Worker {
    loops: Arc<Mutex<LoopControl>>,
    status: Publisher,
    settings: TakeSettings,
    listening: Option<Listening>,
    following: Option<Following>,
    kept: Option<Kept>,
    temp_dir: PathBuf,
}

impl Worker {
    fn run(mut self, jobs: Receiver<Job>, stop: &AtomicBool) {
        while !stop.load(Ordering::Relaxed) {
            match jobs.recv_timeout(Duration::from_millis(50)) {
                Ok(Job::Tap) => self.tap(None),
                Ok(Job::Retake(slot)) if self.listening.is_none() && slot < SLOTS => self.tap(Some(slot)),
                Ok(Job::Retake(_)) => {}
                Ok(Job::Choose(bars)) => self.choose(bars),
                Ok(Job::Trim { slot, start, end }) => self.trim(slot, start, end),
                Ok(Job::OpenCut(slot)) => {
                    if let Err(why) = self.open_cut(slot) {
                        self.refuse(slot, why);
                    }
                }
                Ok(Job::Cut { slot, start, end, take }) => self.cut(slot, start, end, take),
                Ok(Job::Settings(s)) => self.settings = s,
                Ok(Job::Follow(on)) => {
                    self.following = self.state().filter(|_| on).map(|(rate, st)| Following {
                        from: self.listening.map_or(0, |l| l.from).max(st.frame + (sound_left_s(&st) * rate) as u64),
                        looked_at: Instant::now(),
                        settling: Settling::default(),
                    })
                }
                Ok(Job::Retime { bpm, semitones }) => {
                    if let Err(why) = self.retime(bpm, semitones) {
                        self.say(LoopStatus::Refused { slot: None, why: why.into() });
                    }
                    self.fit_originals();
                }
                Ok(Job::Loaded) => self.fit_originals(),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.fit_history();
            self.hear();
            self.follow();
        }
    }

    /// Brings the looper's history to the length in the settings, but not under a take that is being listened to.
    fn fit_history(&self) {
        if self.listening.is_none() {
            let _ = lock(&self.loops).set_take_seconds(self.settings.take_seconds());
        }
    }

    fn say(&self, s: LoopStatus) {
        if let Err(e) = self.status.blocking_send(s.to_message()) {
            eprintln!("guitar_pal: take status: {e}");
        }
    }

    fn state(&self) -> Option<(f32, LoopSnapshot)> {
        lock(&self.loops).attached().map(|(rate, state)| (rate, state.snapshot()))
    }

    fn tap(&mut self, into: Option<usize>) {
        let Some((rate, st)) = self.state() else { return };
        match self.listening.take() {
            None => {
                // Also when nothing plays: a loop may still be fading out, and the microphone would hear it.
                let _ = lock(&self.loops).send(LoopCommand::Stop);
                self.forget_take();
                let _ = lock(&self.loops).send(LoopCommand::Listening(true));
                let generation = lock(&self.loops).generation();
                let from = st.frame + (sound_left_s(&st) * rate) as u64;
                self.listening = Some(Listening { from, heard_at: Instant::now(), into, generation });
                if let Some(f) = self.following.as_mut() {
                    (f.from, f.settling) = (from, Settling::default());
                }
                self.say(LoopStatus::Listening);
            }
            Some(Listening { from, into, generation, .. }) => {
                self.finish(rate, from, st.frame, into, generation);
                let _ = lock(&self.loops).send(LoopCommand::Listening(false));
            }
        }
    }

    fn forget_take(&mut self) {
        self.kept = None;
        lock(&self.loops).keep_take(None);
    }

    /// While listening: what the take holds so far, every few seconds.
    fn hear(&mut self) {
        let Some(Listening { from, heard_at, into, generation }) = self.listening else { return };
        let Some((rate, st)) = self.state() else { return };
        if heard_at.elapsed() < HEARING_EVERY || (st.frame.saturating_sub(from) as f32) < HEARING_FROM_S * rate {
            return;
        }
        self.listening = Some(Listening { from, heard_at: Instant::now(), into, generation });
        let search = self.search(&st, alone(&st, into));
        let from = from.max(st.frame.saturating_sub((HEARING_S * rate) as u64));
        let Some(stereo) = self.capture(rate, from, st.frame) else { return };
        let mono = mono(&stereo);
        if let Some(a) = repeat::analyse(&mono, rate, mono.len(), &search) {
            let c = a.best();
            self.say(LoopStatus::Hearing { bars: c.bars, passes: a.passes, bpm: c.bpm });
        }
    }

    /// Guesses the tempo and the meter while the first bars are played; the metronome joins once they hold.
    fn follow(&mut self) {
        let Some(f) = self.following.filter(|f| f.looked_at.elapsed() >= FOLLOW_EVERY) else { return };
        let Some((rate, st)) = self.state() else { return };
        if st.playing.is_some() || !alone(&st, None) {
            return self.following = None;
        }
        let mut f = Following { looked_at: Instant::now(), ..f };
        self.following = Some(f);
        let played = st.frame.saturating_sub(f.from) as f32 / rate;
        if played < FOLLOW_FROM_S {
            return;
        }
        let Some(stereo) = self.capture(rate, f.from, st.frame) else { return };
        let s = &self.settings;
        let found = groove(&mono(&stereo), rate, s.min_bpm, s.max_bpm);
        let settled = f.settling.look(found, played, rate);
        if let Some(g) = settled {
            let heard = f.from + g.start as u64;
            let join = LoopCommand::Join { bpm: g.bpm, beats_per_bar: g.beats_per_bar, heard };
            if lock(&self.loops).send(join).is_err() {
                return;
            }
            if !self.joined(BarClock::new(rate, g.bpm, g.beats_per_bar).bpm) {
                return self.following = None;
            }
        } else if found.is_none() && played > FOLLOW_S {
            f.from = st.frame - (FOLLOW_S / 2.0 * rate) as u64;
            f.settling = Settling::default();
        }
        if let Some(g) = settled.or(found) {
            self.say(LoopStatus::Groove { bpm: g.bpm, beats_per_bar: g.beats_per_bar, done: settled.is_some() });
        }
        self.following = settled.is_none().then_some(f);
    }

    /// Whether the metronome runs at `bpm` now: the looper refuses `LoopCommand::Join` once there is a part.
    fn joined(&self, bpm: f32) -> bool {
        let start = Instant::now();
        while start.elapsed() < JOIN_WAIT {
            let Some((_, st)) = self.state() else { return false };
            if st.playing.is_some() || !alone(&st, None) {
                return false;
            }
            if st.metronome && st.bpm == bpm {
                return true;
            }
            std::thread::sleep(POLL);
        }
        false
    }

    /// The first loop is in the meter of the settings, later ones in that of the parts there are. With the
    /// metronome, the first one is in its meter and near its tempo.
    fn search(&self, st: &LoopSnapshot, first: bool) -> Search {
        let s = &self.settings;
        let clicked = first && self.to_the_click(st);
        let beats_per_bar = if first && !clicked { s.beats_per_bar } else { st.beats_per_bar };
        let (min_bpm, max_bpm) =
            if clicked { (st.bpm / CLICK_RANGE, st.bpm * CLICK_RANGE) } else { (s.min_bpm, s.max_bpm) };
        Search { beats_per_bar, min_bpm, max_bpm, repeats: s.repeats }
    }

    /// Whether the first loop is whole bars of the metronome.
    fn to_the_click(&self, st: &LoopSnapshot) -> bool {
        st.metronome && self.settings.quantize
    }

    /// The microphone's history from frame `from` to `to`, stereo, once `to` is played.
    fn capture(&self, rate: f32, from: u64, to: u64) -> Option<Vec<f32>> {
        let frames = to.saturating_sub(from) as usize;
        if frames == 0 {
            return None;
        }
        lock(&self.loops).send(LoopCommand::Capture { from, into: vec![0.0; 2 * frames].into() }).ok()?;
        let unplayed = to.saturating_sub(self.state()?.1.frame) as f32;
        let wait = CAPTURE_WAIT + Duration::from_secs_f32((unplayed + frames as f32 * CAPTURE_WAIT_PER_S) / rate);
        let start = Instant::now();
        while start.elapsed() < wait {
            // A capture that timed out earlier may come back first: only this one counts.
            if let Some((got, pcm)) = lock(&self.loops).take_captured()
                && got == from
                && pcm.len() == 2 * frames
            {
                return Some(pcm.into_vec());
            }
            std::thread::sleep(POLL);
        }
        None
    }

    fn finish(&mut self, rate: f32, from: u64, end: u64, into: Option<usize>, generation: u64) {
        self.say(LoopStatus::Cutting);
        let to = end + (POST_ROLL_S * rate) as u64;
        let longest = lock(&self.loops).take_seconds();
        let from = from.max(to.saturating_sub((longest * rate) as u64));
        let Some(stereo) = self.capture(rate, from, to) else {
            return self.say(LoopStatus::Missed { why: "busy".into() });
        };
        let Some((_, st)) = self.state() else { return };
        if lock(&self.loops).generation() != generation {
            return self.say(LoopStatus::Missed { why: "reset".into() });
        }
        let first = alone(&st, into);
        let search = self.search(&st, first);
        let bpb = search.beats_per_bar;
        let mono = mono(&stereo);
        let end = end.saturating_sub(from) as usize;
        let Some(analysis) = repeat::analyse(&mono, rate, end, &search) else {
            return self.say(LoopStatus::Missed { why: "silence".into() });
        };
        let Some(slot) = into.or_else(|| free_slot(&st)) else {
            return self.say(LoopStatus::Missed { why: "full".into() });
        };
        let choices = self.choices(rate, &analysis, end, first, bpb, &st);
        if into.is_none() {
            lock(&self.loops).name_new_part(slot, &st.slot_bars);
        }
        let edits = lock(&self.loops).slot_edits(slot);
        let take = Arc::new(TakeAudio::new(stereo, rate));
        let grid = Grid { origin: analysis.start, end, bpm: choices[0].bpm };
        self.kept = Some(Kept {
            slot,
            take: take.clone(),
            from: Some(from),
            end,
            analysis,
            grid,
            first,
            choices,
            beats_per_bar: bpb,
            generation,
            edits,
            clicks: Clicks::of(rate, &st),
            original: None,
        });
        self.place_choice(rate, 0, false);
        // Beside this thread: the next tap must not wait for it.
        std::thread::spawn(move || take.find_strikes(&mono));
    }

    /// What the take may become: for the first loop the analysis decides the tempo, later ones are whole bars, and
    /// so is the first with the metronome, unless its repeats show that nobody played to it.
    fn choices(&self, rate: f32, a: &Analysis, end: usize, first: bool, bpb: u32, st: &LoopSnapshot) -> Vec<Choice> {
        if first && !self.settings.quantize {
            let len = if a.passes > 1 { a.best().len } else { end.saturating_sub(a.start) }.max(1);
            // As one bar a long take would fall below the slowest tempo the clock keeps: then as several.
            let one_bar = 60.0 * rate * bpb as f32 / len as f32;
            let bars = (BarClock::MIN_BPM / one_bar).ceil().max(1.0);
            return vec![Choice { len, bars: bars as u32, bpm: one_bar * bars }];
        }
        let bar = BarClock::new(rate, st.bpm, st.beats_per_bar).samples_per_bar() as f32;
        let x = if a.passes > 1 { a.best().len } else { a.end.saturating_sub(a.start) } as f32 / bar;
        let near = x.round().max(1.0);
        if first && (!self.to_the_click(st) || (a.passes > 1 && (x - near).abs() > SNAP_BARS)) {
            return a.choices.clone();
        }
        let bars = if a.passes > 1 || (x - near).abs() <= SNAP_BARS {
            vec![near]
        } else {
            let (pad, cut) = (x.ceil(), x.floor().max(1.0));
            if x - cut <= pad - x { vec![cut, pad] } else { vec![pad, cut] }
        };
        bars.into_iter().map(|n| Choice { len: (n * bar) as usize, bars: n as u32, bpm: st.bpm }).collect()
    }

    fn choose(&mut self, bars: u32) {
        let Some((rate, _)) = self.state() else { return };
        let Some(i) = self.kept.as_ref().and_then(|k| k.choices.iter().position(|c| c.bars == bars)) else {
            return self.say(LoopStatus::Refused { slot: None, why: "length".into() });
        };
        self.place_choice(rate, i, true);
    }

    fn place_choice(&mut self, rate: f32, i: usize, adjust: bool) {
        let Some(k) = &self.kept else { return };
        let c = k.choices[i];
        let (start, len) = k.analysis.cut(&mono(&k.take.stereo), rate, &c, k.end);
        let grid = Grid { origin: k.analysis.start, end: k.end, bpm: c.bpm };
        self.place(rate, c, grid, start, len, adjust);
    }

    fn trim(&mut self, slot: usize, start: u32, end: u32) {
        if self.listening.is_some() {
            return;
        }
        let Some((rate, _)) = self.state() else { return };
        let whole_take = lock(&self.loops).kept_range(slot).is_some();
        let Some(k) = self.kept.as_ref().filter(|k| k.slot == slot && whole_take) else {
            let _ = lock(&self.loops).send(LoopCommand::Trim { slot, start, end });
            return;
        };
        let Grid { origin, end: played, bpm } = k.grid;
        let bar = BarClock::new(rate, bpm, k.beats_per_bar).samples_per_bar() as usize;
        let available = played.saturating_sub(origin).div_ceil(bar).min(MAX_BARS as usize);
        if start >= end || end as usize > available {
            return;
        }
        let bars = end - start;
        let len = bars as usize * bar;
        let start = origin + start as usize * bar;
        self.place(rate, Choice { len, bars, bpm }, k.grid, start, len.min(played.saturating_sub(start)), true);
    }

    fn open_cut(&mut self, slot: usize) -> Result<(), &'static str> {
        if self.listening.is_some() || slot >= SLOTS {
            return Err("cut");
        }
        let (generation, edits) = {
            let loops = lock(&self.loops);
            if loops.fine_cut(slot).is_some() {
                return Ok(());
            }
            (loops.generation(), loops.slot_edits(slot))
        };
        let copy = Guitar::export(&self.loops, slot, true).map_err(|_| "cut")?;
        let (rate, st) = self.state().ok_or("cut")?;
        let (bpm, beats_per_bar) = (st.bpm, st.beats_per_bar);
        let bar = BarClock::new(rate, bpm, beats_per_bar).samples_per_bar() as usize;
        let (start, len) = (st.slot_start[slot] as usize * bar, st.slot_bars[slot] as usize * bar);
        let end = st.slot_available[slot] as usize * bar;
        let first = alone(&st, Some(slot));
        let take = Arc::new(TakeAudio::new(copy.audio().to_vec(), rate));
        let range = TrimRange { start: st.slot_start[slot], available: st.slot_available[slot], suggested: None };
        let cut = FineCut { take: take.clone(), start, len, bpm, beats_per_bar, free: first };
        let mut loops = lock(&self.loops);
        if loops.generation() != generation || loops.slot_edits(slot) != edits {
            return Err("cut");
        }
        loops.keep_take(Some((slot, range, cut)));
        let original = loops.original(copy.numbers[0]);
        drop(loops);
        self.kept = Some(Kept {
            slot,
            take: take.clone(),
            from: None,
            end,
            analysis: Analysis { start: 0, end, choices: Vec::new(), passes: 1 },
            grid: Grid { origin: 0, end, bpm },
            first,
            choices: Vec::new(),
            beats_per_bar,
            generation,
            edits,
            clicks: None,
            original: original.map(|o| (o, bpm)),
        });
        std::thread::spawn(move || take.find_strikes(&mono(&take.stereo)));
        Ok(())
    }

    /// Cuts the last take from frame `start` to `end`, as far as the other parts allow; not if it is another `take`.
    fn cut(&mut self, slot: usize, start: usize, end: usize, take: Option<u64>) {
        if self.listening.is_some() {
            return;
        }
        let now = lock(&self.loops).fine_cut(slot);
        if take.is_some() && take != now.as_ref().map(FineCut::take_id) {
            return self.refuse(slot, "take");
        }
        let cut = now.and_then(|now| now.plan(start, end));
        let (Some((rate, _)), Some(k), Some(cut)) = (self.state(), &self.kept, cut) else {
            return self.refuse(slot, "slot");
        };
        let Cut { start, len, bars, bpm } = cut;
        // The bar lines go through the new start, so that whole bars can still be chosen around it.
        let bar = BarClock::new(rate, bpm, k.beats_per_bar).samples_per_bar() as usize;
        let before = start.saturating_sub(k.analysis.start) / bar;
        let grid = Grid { origin: start - before * bar, end: k.end.max(start + len), bpm };
        self.place(rate, Choice { len, bars, bpm }, grid, start, len, true);
    }

    fn retime(&mut self, bpm: f32, semitones: i32) -> Result<(), &'static str> {
        let (rate, state) = lock(&self.loops).attached().ok_or("busy")?;
        let audio = std::array::from_fn::<_, SLOTS, _>(|s| state.audio(s));
        let revisions = audio.map(|a| a.0);
        let st = state.snapshot();
        if self.listening.is_some() || st.running || st.fading {
            return Err("busy");
        }
        if !(-MAX_SEMITONES..=MAX_SEMITONES).contains(&semitones) {
            return Err("range");
        }
        // The UI knows whole numbers: the one of the tempo now or of a recorded one is that tempo.
        let bar = |bpm| BarClock::new(rate, bpm, st.beats_per_bar).samples_per_bar() as usize;
        let mut originals: [Vec<Option<Original>>; SLOTS] = {
            let mut loops = lock(&self.loops);
            let mut original = |s: usize, track: usize| {
                let o = loops.original(audio[s].1[track])?;
                // Only the loop can be trimmed: layers are as long as what is left of it.
                let trimmed = if track == 0 { st.slot_start[s] as usize * bar(o.bpm) } else { 0 };
                Some(o.cut(trimmed, usize::MAX, o.bpm))
            };
            let tracks = |s: usize| if st.slot_bars[s] > 0 { 1 + st.slot_layers[s] as usize } else { 0 };
            std::array::from_fn(|s| (0..tracks(s)).map(|track| original(s, track)).collect())
        };
        let recorded = originals.iter().flatten().flatten().map(|o| o.bpm);
        let known = std::iter::once(st.bpm).chain(recorded).find(|known| known.round() == bpm);
        let bpm = known.unwrap_or(bpm);
        let clock = BarClock::new(rate, bpm, st.beats_per_bar);
        if alone(&st, None) || (clock.bpm, semitones) == (st.bpm, st.semitones) {
            return Ok(());
        }
        self.say(LoopStatus::Retiming);
        let seam = seam_frames(rate) as usize;
        let mut audio: [Option<Box<[f32]>>; SLOTS] = Default::default();
        let mut layers: [Layers; SLOTS] = Default::default();
        for slot in (0..SLOTS).filter(|&s| st.slot_bars[s] > 0) {
            if originals[slot].iter().any(Option::is_none) {
                let copy = Guitar::export(&self.loops, slot, false).map_err(|_| "busy")?;
                let round = |layer: &[f32]| [layer, &layer[..2 * seam]].concat().into_boxed_slice();
                let tracks = std::iter::once(copy.audio().into()).chain(copy.layers().map(round));
                for (original, track) in originals[slot].iter_mut().zip(tracks) {
                    original.get_or_insert_with(|| Original::new(track, st.bpm, st.semitones));
                }
            }
            let bars = st.slot_bars[slot] as usize;
            for (i, o) in originals[slot].iter().flatten().enumerate() {
                if !(0.5..=2.0).contains(&(clock.bpm / o.bpm)) {
                    return Err("range");
                }
                let (recorded, frames) = (bars * bar(o.bpm), bars * bar(clock.bpm));
                let track = o.read(recorded, seam).map_err(|e| {
                    eprintln!("guitar_pal: the original of slot {slot}: {e}");
                    "original"
                })?;
                let mut track = replay(&track, recorded, frames, seam, semitones - o.semitones, rate);
                if i == 0 {
                    audio[slot] = Some(track.into());
                } else {
                    track.truncate(2 * frames);
                    layers[slot][i - 1] = Some(track.into());
                }
            }
        }
        let retime = LoopCommand::Retime { bpm: clock.bpm, semitones, audio, layers, revisions };
        lock(&self.loops).send(retime).map_err(|_| "busy")?;
        self.forget_take();
        let start = Instant::now();
        let (mut made, mut all) = (HashMap::new(), true);
        for (slot, originals) in originals.into_iter().enumerate().filter(|(_, o)| !o.is_empty()) {
            let revision = revisions[slot] + 1;
            let now = || (state.snapshot().bpm, state.snapshot().semitones);
            let done =
                || state.slot_revision[slot].load(Ordering::Relaxed) == revision && now() == (clock.bpm, semitones);
            while !done() && start.elapsed() < RETIME_WAIT {
                std::thread::sleep(POLL);
            }
            // Refused, or edited again already: then this is not what the slot was made from.
            all &= done();
            if done() {
                made.extend(state.audio(slot).1.into_iter().zip(originals.into_iter().flatten()));
            }
        }
        let mut loops = lock(&self.loops);
        if all {
            loops.set_originals(made)
        } else {
            loops.add_originals(made)
        }
        Ok(())
    }

    /// Puts the originals on disk that are too much together. One that can't go there stays in memory.
    fn fit_originals(&self) {
        let mut left = self.state().map_or(0, |(rate, _)| (ORIGINALS_S * rate) as usize);
        let tapes = lock(&self.loops).tapes();
        for tape in tapes {
            let used = tape.in_memory() / 2;
            if used <= left {
                left -= used;
            } else if let Err(e) = tape.move_to_disk(&self.temp_dir) {
                eprintln!("guitar_pal: an original stays in memory: {e}");
            }
        }
    }

    /// Plays the selected range, in the bars of `grid`, while keeping the original audio for further adjustments;
    /// `adjust` for those. Only what the looper has done counts: one it refuses leaves the cut from before.
    fn place(&mut self, rate: f32, c: Choice, grid: Grid, start: usize, len: usize, adjust: bool) {
        let Some(k) = &self.kept else { return };
        let bpm = c.bpm;
        let bar = BarClock::new(rate, bpm, k.beats_per_bar).samples_per_bar() as usize;
        let frames = c.bars as usize * bar;
        let start_bar = ((start.saturating_sub(grid.origin) + bar / 2) / bar) as u32;
        let available = grid.end.saturating_sub(grid.origin).div_ceil(bar).min(MAX_BARS as usize) as u32;
        let seam = seam_frames(rate) as usize;
        let mut audio = pass(&k.take.stereo, start, len, frames, seam);
        let mut anchor = k.from.map_or(u64::MAX, |from| from + start as u64);
        // At another tempo the loop can't stay with the clicks.
        let clicks = k.clicks.filter(|c| c.clock.samples_per_bar() == bar as u64);
        if let Some((click, late)) = clicks.and_then(|c| c.meant(anchor)) {
            start_earlier(&mut audio, frames, seam, late);
            anchor = click;
        }
        // The recording is cut at the same places.
        let original = k.original.as_ref().and_then(|(o, at)| {
            let bar = |bpm| BarClock::new(rate, bpm, k.beats_per_bar).samples_per_bar() as f64;
            let there = |frame: usize| (frame as f64 * bar(o.bpm) / bar(*at)).round() as usize;
            let len = if len + seam < frames { there(len) } else { usize::MAX };
            let bpm = o.bpm * (bpm / at);
            (BarClock::MIN_BPM..=BarClock::MAX_BPM).contains(&bpm).then(|| o.cut(there(start), len, bpm))
        });
        let place = LoopCommand::Place {
            slot: k.slot,
            audio: audio.into(),
            bars: c.bars,
            tempo: k.first.then_some((bpm, k.beats_per_bar)),
            anchor,
            adjust,
        };
        let (slot, generation) = (k.slot, k.generation);
        let mut loops = lock(&self.loops);
        if loops.generation() != generation || loops.slot_edits(slot) != k.edits {
            drop(loops);
            return self.miss("reset");
        }
        if loops.send(place).is_err() {
            drop(loops);
            return if adjust { self.refuse(slot, "busy") } else { self.miss("busy") };
        }
        let (number, edits) = (loops.places(), loops.slot_edits(slot));
        // Kept before the looper answers: whoever sees the new loop also finds its cut.
        let range = TrimRange { start: start_bar, available, suggested: k.choices.first().map(|c| c.bars) };
        let (take, beats_per_bar) = (k.take.clone(), k.beats_per_bar);
        let before = loops.keep_take(Some((
            slot,
            range,
            FineCut { take, start, len: frames, bpm, beats_per_bar, free: k.first },
        )));
        drop(loops);
        let Some(placed) = self.placed(number) else { return self.miss("busy") };
        if !placed && !adjust {
            return self.miss("busy");
        }

        let mut loops = lock(&self.loops);
        let edited = loops.generation() != generation || loops.slot_edits(slot) != edits;
        let Some(k) = self.kept.as_mut().filter(|_| !edited) else {
            drop(loops);
            return self.miss("reset");
        };
        k.edits = edits;
        if !placed {
            loops.keep_take(before);
            return;
        }
        k.grid = grid;
        if let (Some(original), Some((_, state))) = (original, loops.attached()) {
            loops.add_originals(HashMap::from([(state.audio(slot).1[0], original)]));
        }
        drop(loops);
        let (passes, choices) = (k.analysis.passes, k.choices.iter().map(|c| c.bars).collect());
        self.say(LoopStatus::Took { slot, bars: c.bars, bpm, passes, choices, start: start_bar, available });
    }

    /// Whether the looper has done the `LoopCommand::Place` of this number, or refused it; `None` without an answer.
    fn placed(&self, number: u64) -> Option<bool> {
        let (_, state) = lock(&self.loops).attached()?;
        let start = Instant::now();
        while state.places.load(Ordering::Acquire) < number {
            if start.elapsed() > PLACE_WAIT {
                return None;
            }
            std::thread::sleep(POLL);
        }
        Some(state.place_refused.load(Ordering::Relaxed) != number)
    }

    /// Nothing came of the take, or nobody knows what its slot holds now.
    fn miss(&mut self, why: &str) {
        self.forget_take();
        self.say(LoopStatus::Missed { why: why.into() });
    }

    fn refuse(&self, slot: usize, why: &str) {
        self.say(LoopStatus::Refused { slot: Some(slot), why: why.into() });
    }
}

/// The audio of one pass of `frames` from `start` on, plus the `seam` that runs on into the next pass. A cut `len`
/// clearly shorter than the pass fades out and leaves a moment of silence, so the next attack is not in it twice.
pub(crate) fn pass(stereo: &[f32], start: usize, len: usize, frames: usize, seam: usize) -> Vec<f32> {
    pass_part(stereo, start, len, frames, seam, 0..frames + seam)
}

/// Only the frames `part` of a `pass`.
pub(crate) fn pass_part(
    stereo: &[f32],
    start: usize,
    len: usize,
    frames: usize,
    seam: usize,
    part: Range<usize>,
) -> Vec<f32> {
    let mut audio = vec![0.0; 2 * part.len()];
    let there = (stereo.len() / 2).saturating_sub(start);
    if len + seam >= frames && there >= frames + seam {
        copy_frames(&mut audio, stereo, start + part.start);
        return audio;
    }
    let body = len.min(frames).min(there);
    let held = body.saturating_sub(part.start).min(part.len());
    copy_frames(&mut audio[..2 * held], stereo, start + part.start);
    let fade = body.saturating_sub(seam).max(part.start);
    for i in fade..part.start + held {
        let gain = (body - 1 - i) as f32 / seam as f32;
        let at = 2 * (i - part.start);
        audio[at..at + 2].iter_mut().for_each(|s| *s *= gain);
    }
    audio
}

/// Lets a `pass` start `by` frames earlier (below 0: later) in its round: what is cut off at one end goes on at the
/// other, so no attack is lost.
fn start_earlier(audio: &mut Vec<f32>, frames: usize, seam: usize, by: i64) {
    let (head, after) = audio.split_at_mut(2 * frames);
    for (i, (h, a)) in head.iter_mut().zip(after).enumerate() {
        let x = (i / 2) as f32 / seam as f32;
        *h = *h * x + *a * (1.0 - x);
    }
    audio.truncate(2 * frames);
    audio.rotate_right(2 * by.rem_euclid(frames as i64) as usize);
    audio.extend_from_within(..2 * seam);
}

/// Fills `into` with `stereo` from frame `from` on; past its end `into` stays as it is.
fn copy_frames(into: &mut [f32], stereo: &[f32], from: usize) {
    let rest = stereo.get(2 * from..).unwrap_or_default();
    let n = rest.len().min(into.len());
    into[..n].copy_from_slice(&rest[..n]);
}

fn mono(stereo: &[f32]) -> Vec<f32> {
    stereo.as_chunks::<2>().0.iter().map(|[l, r]| 0.5 * (l + r)).collect()
}

/// How long the microphone may still hear the loop that stops now, or the metronome's last click.
fn sound_left_s(st: &LoopSnapshot) -> f32 {
    if st.speaker && (st.playing.is_some() || st.fading) {
        return HEARD_S;
    }
    let since = st.beat_phase * 60.0 / st.bpm;
    if st.metronome { (HEARD_S - since).max(0.0) } else { 0.0 }
}

/// Whether no slot but `into` holds a loop: then the take sets the tempo.
pub(crate) fn alone(st: &LoopSnapshot, into: Option<usize>) -> bool {
    st.slot_bars.iter().enumerate().all(|(i, &b)| b == 0 || Some(i) == into)
}

fn free_slot(st: &LoopSnapshot) -> Option<usize> {
    (0..SLOTS).find(|&s| st.slot_bars[s] == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the ear gets at the joint: the pass, then the seam faded into the start of the next one.
    fn steps(audio: &[f32], frames: usize, seam: usize) -> f32 {
        let at = |i: usize| audio[2 * i];
        let next = (0..seam).map(|i| {
            let x = i as f32 / seam as f32;
            at(i) * x + at(frames + i) * (1.0 - x)
        });
        let heard: Vec<f32> = (0..frames).map(at).chain(next).collect();
        heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn the_joint_has_no_step_when_the_cut_is_shorter_than_the_bars() {
        let (frames, seam) = (4800, 240);
        let level = vec![0.5; 2 * 10_000];
        for (start, len) in [(0, frames), (0, frames - 4), (0, frames - 1000), (6000, 4000), (5100, frames)] {
            let audio = pass(&level, start, len, frames, seam);
            assert_eq!(audio.len(), 2 * (frames + seam));
            assert!(steps(&audio, frames, seam) < 0.01, "start {start}, len {len}");
            for part in [0..100, 700..3000, 3700..5040, 4900..5040] {
                let piece = pass_part(&level, start, len, frames, seam, part.clone());
                assert_eq!(piece, audio[2 * part.start..2 * part.end], "start {start}, len {len}, {part:?}");
            }
        }
    }

    #[test]
    fn a_loop_that_starts_earlier_or_later_is_the_same_round() {
        let (frames, seam) = (4800, 240);
        let stereo: Vec<f32> = (0..2 * 10_000).map(|i| ((i / 2 % frames) as f32 * 0.01).sin()).collect();
        let whole = pass(&stereo, 1000, frames, frames, seam);
        for by in [1200, -1200, 0] {
            let mut audio = whole.clone();
            start_earlier(&mut audio, frames, seam, by);
            let want = pass(&stereo, (1000 - by + frames as i64) as usize % frames, frames, frames, seam);
            assert_eq!(audio.len(), want.len());
            assert!(audio.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-5), "by {by}");
        }
    }

    #[test]
    fn only_what_is_near_a_click_was_meant_for_it() {
        let clicks = Clicks { clock: BarClock::new(48_000.0, 100.0, 4), grid: 5000, offset: 1000 };
        let bar = 115_200;
        assert_eq!(clicks.meant(6000 + bar + 1200), Some((5000 + bar, 1200)));
        assert_eq!(clicks.meant(6000 + bar - 1200), Some((5000 + bar, -1200)));
        assert_eq!(clicks.meant(6000 + bar + 28_800), Some((5000 + bar + 28_800, 0)));
        assert_eq!(clicks.meant(6000 + bar + 10_000), None);
        assert_eq!(clicks.meant(5500), None);
    }

    /// A loop may end after the last captured frame: its seam then starts past the end.
    #[test]
    fn copying_past_the_end_of_the_take_leaves_silence() {
        let stereo = [1.0, 2.0, 3.0, 4.0];
        for (from, want) in [(1, [3.0, 4.0, 0.0, 0.0]), (2, [0.0; 4]), (3, [0.0; 4])] {
            let mut into = [0.0; 4];
            copy_frames(&mut into, &stereo, from);
            assert_eq!(into, want, "from {from}");
        }
    }
}
