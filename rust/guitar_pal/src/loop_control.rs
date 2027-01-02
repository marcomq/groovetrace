//! The looper's control side. `dsp::looper::Looper` runs in the output callback and knows slots only by index;
//! here they have names ("Verse", "Chorus", ...), buffers for it are allocated, and what it reports goes out on
//! `[loop.status]`. New parts come from `crate::record_trigger`.
//!
//! ```text
//!   Command::Loop ──► LoopControl: name → slot ──► ring ──► Looper (audio thread)
//!   Command::Take, TrimTake, ... ──► LoopControl::job ──► record_trigger ──► LoopControl::send ──► the same ring
//!   [loop.status] ◄── Reporter thread ◄── ring ◄── LoopEvent         buffers it lets go ──► dropped here
//! ```

mod ends;
mod names;
mod status;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dsp::clock::BarClock;
use dsp::looper::{
    COPY_SPEED, DEFAULT_TAKE_S, Exported, LAYERS, LoopCommand, LoopState, MAX_FADE_S, SLOTS, SONG_PARTS, Switch,
    history_buffer, layer_buffer,
};

use crate::Error;
use crate::fine_cut::FineCut;
use crate::originals::{Original, Tape};
use crate::record_trigger::{Job, alone};

pub(crate) use ends::Reporter;
pub use ends::{LoopAudio, LoopReports};
pub(crate) use names::filled_up;
use names::same;
pub use names::{DEFAULT_NAMES, PART_NAMES, Slots};
pub use status::{LoopAction, LoopStatus};

/// Commands waiting for the audio thread: opening a song sends up to three for every slot, and a few more.
const COMMANDS: usize = 4 * SLOTS;
/// Events and returned buffers: room for more than the commands can cause between two looks.
const EVENTS: usize = 512;
/// An export may take twice as long as the looper needs to copy it, and this much more.
const EXPORT_WAIT: Duration = Duration::from_secs(10);
// There is one export ring per running engine. Saving and exporting use the same ring.
static EXPORT: Mutex<()> = Mutex::new(());

/// What `Command::TrimTake` can choose from in a slot: the loop starts at bar `start` of the `available` ones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrimRange {
    pub start: u32,
    pub available: u32,
    /// The bars `Command::TakeLength` takes for the cut the app suggested; none once the take itself is gone.
    pub suggested: Option<u32>,
}

/// The slot the last take went to, as long as the whole take is kept, with its `slot_edits` then.
struct KeptTake {
    slot: usize,
    edits: u64,
    range: TrimRange,
    cut: FineCut,
}

/// The originals of the tracks just loaded into `slot`. Their numbers are known once the looper has done so many
/// `LoopState::loads`.
struct Loaded {
    slot: usize,
    loads: u64,
    /// Track 0 is the loop.
    originals: Vec<(usize, Original)>,
}

/// Where `Command::Loop` goes: names to slots, allocation, the queue to the audio thread.
pub struct LoopControl {
    slots: Slots,
    commands: rtrb::Producer<LoopCommand>,
    /// Set once the audio runs: its rate and the looper's state.
    attached: Option<(f32, Arc<LoopState>)>,
    /// Seconds a loop fades out over on `LoopAction::Stop`; 0 stops at once.
    stop_fade_s: f32,
    /// The longest take the looper's history holds, in seconds.
    take_s: f32,
    /// The slot last asked to play.
    last: Option<usize>,
    exported: rtrb::Consumer<Exported>,
    captured: rtrb::Consumer<(u64, Box<[f32]>)>,
    /// The record button's thread (`crate::record_trigger`).
    jobs: Option<std::sync::mpsc::Sender<Job>>,
    /// Counts `LoopAction::Reset`s: a take begun before one belongs to parts that are gone.
    generation: u64,
    slot_edits: [u64; SLOTS],
    /// Samples of the largest loop sent to each slot since the last reset: an export of it fits in as many, also
    /// while the looper still has edits before it to do.
    largest: [usize; SLOTS],
    /// The most layers each slot can have had since then.
    stacked: [usize; SLOTS],
    /// `LoopCommand::Place`s sent, for `LoopState::places`.
    places: u64,
    kept_take: Option<KeptTake>,
    /// `LoopCommand::Load`s and `Stack`s sent, for `LoopState::loads`.
    loads: u64,
    /// What the tracks were made from that are not as recorded, by their `LoopState::slot_audio`.
    originals: HashMap<u64, Original>,
    loaded: Vec<Loaded>,
    /// The name each slot's loop had before it was deleted or replaced, for `undo`: another part may take the
    /// name meanwhile.
    deleted: [Option<String>; SLOTS],
    /// The same for the last edit sent, and the slot's revision before it: it counts once the looper has done it.
    replacing: [Option<(Option<String>, u64)>; SLOTS],
}

impl LoopControl {
    pub fn new() -> (Self, LoopAudio, LoopReports) {
        let (commands, commands_rx) = rtrb::RingBuffer::new(COMMANDS);
        let (events_tx, events) = rtrb::RingBuffer::new(EVENTS);
        let (freed_tx, freed) = rtrb::RingBuffer::new(EVENTS);
        let (exported_tx, exported) = rtrb::RingBuffer::new(SLOTS);
        let (captured_tx, captured) = rtrb::RingBuffer::new(2);
        let loops = Self {
            slots: Slots::default(),
            commands,
            attached: None,
            stop_fade_s: 0.0,
            take_s: DEFAULT_TAKE_S,
            last: None,
            exported,
            captured,
            jobs: None,
            generation: 0,
            slot_edits: [0; SLOTS],
            largest: [0; SLOTS],
            stacked: [0; SLOTS],
            places: 0,
            kept_take: None,
            loads: 0,
            originals: HashMap::new(),
            loaded: Vec::new(),
            deleted: Default::default(),
            replacing: Default::default(),
        };
        let audio = LoopAudio {
            commands: commands_rx,
            events: events_tx,
            freed: freed_tx,
            exported: exported_tx,
            captured: captured_tx,
        };
        (loops, audio, LoopReports { events, freed })
    }

    pub fn attach(&mut self, rate: f32, state: Arc<LoopState>) {
        self.attached = Some((rate, state));
        self.forget_originals();
    }

    pub fn slots(&self) -> &Slots {
        &self.slots
    }

    pub(crate) fn attached(&self) -> Option<(f32, Arc<LoopState>)> {
        self.attached.clone()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn slot_edits(&self, slot: usize) -> u64 {
        self.slot_edits[slot]
    }

    pub(crate) fn places(&self) -> u64 {
        self.places
    }

    /// The whole last take can be trimmed as `range`, or cut anew, until `slot` is edited; `None` once it is gone.
    /// Returns what was kept before.
    pub(crate) fn keep_take(
        &mut self,
        kept: Option<(usize, TrimRange, FineCut)>,
    ) -> Option<(usize, TrimRange, FineCut)> {
        let kept = kept.map(|(slot, range, cut)| KeptTake { slot, edits: self.slot_edits[slot], range, cut });
        std::mem::replace(&mut self.kept_take, kept).map(|k| (k.slot, k.range, k.cut))
    }

    fn kept(&self, slot: usize) -> Option<&KeptTake> {
        self.kept_take.as_ref().filter(|k| k.slot == slot && self.slot_edits[slot] == k.edits)
    }

    /// The range of the last take, if `slot` still holds a cut of it.
    pub(crate) fn kept_range(&self, slot: usize) -> Option<TrimRange> {
        self.kept(slot).map(|k| k.range)
    }

    /// How `slot` is cut out of the last take, if it still holds that.
    pub(crate) fn fine_cut(&self, slot: usize) -> Option<FineCut> {
        let (kept, (_, state)) = (self.kept(slot)?, self.attached.as_ref()?);
        Some(FineCut { free: kept.cut.free && alone(&state.snapshot(), Some(slot)), ..kept.cut.clone() })
    }

    /// What the part in `slot` can be trimmed to: bars of the whole last take, or else of what the slot holds.
    pub fn trim_range(&self, slot: usize) -> TrimRange {
        self.kept_range(slot).unwrap_or_else(|| {
            let Some((_, state)) = self.attached.as_ref().filter(|_| slot < SLOTS) else { return TrimRange::default() };
            let st = state.snapshot();
            TrimRange { start: st.slot_start[slot], available: st.slot_available[slot], suggested: None }
        })
    }

    /// What the track of this number (`LoopState::slot_audio`) was made from; `None` when it is as recorded.
    pub(crate) fn original(&mut self, number: u64) -> Option<Original> {
        self.settle_loaded();
        self.originals.get(&number).cloned()
    }

    pub(crate) fn add_originals(&mut self, originals: HashMap<u64, Original>) {
        self.originals.extend(originals);
    }

    /// Drops all others.
    pub(crate) fn set_originals(&mut self, originals: HashMap<u64, Original>) {
        self.forget_originals();
        self.originals = originals;
    }

    /// For tracks of the part just loaded into `slot`.
    pub(crate) fn load_originals(&mut self, slot: usize, originals: Vec<(usize, Original)>) {
        self.loaded.push(Loaded { slot, loads: self.loads, originals });
    }

    fn settle_loaded(&mut self) {
        let Some((_, state)) = &self.attached else { return };
        let done = state.loads.load(Ordering::Acquire);
        for l in self.loaded.extract_if(.., |l| l.loads <= done) {
            let (_, numbers) = state.audio(l.slot);
            self.originals.extend(l.originals.into_iter().map(|(track, original)| (numbers[track], original)));
        }
        self.originals.remove(&0);
    }

    fn forget_originals(&mut self) {
        self.originals.clear();
        self.loaded.clear();
    }

    /// What the originals are on, each once.
    pub(crate) fn tapes(&mut self) -> Vec<Arc<Tape>> {
        self.settle_loaded();
        let mut tapes: Vec<Arc<Tape>> = self.originals.values().map(|o| o.tape().clone()).collect();
        tapes.sort_by_key(Arc::as_ptr);
        tapes.dedup_by(|a, b| Arc::ptr_eq(a, b));
        tapes
    }

    /// The slowest and fastest whole BPM that all parts can play at: from half to double what each track was
    /// recorded at.
    pub fn tempo_range(&mut self) -> (u32, u32) {
        let (mut slowest, mut fastest) = (BarClock::MIN_BPM, BarClock::MAX_BPM);
        let Some((_, state)) = self.attached() else { return (slowest as u32, fastest as u32) };
        let st = state.snapshot();
        for slot in (0..SLOTS).filter(|&s| st.slot_bars[s] > 0) {
            let (_, numbers) = state.audio(slot);
            for number in &numbers[..=st.slot_layers[slot] as usize] {
                let bpm = self.original(*number).map_or(st.bpm, |original| original.bpm);
                (slowest, fastest) = (slowest.max(bpm / 2.0), fastest.min(bpm * 2.0));
            }
        }
        // Rounded, the tempo now may lie just outside.
        let now = st.bpm.round() as u32;
        if alone(&st, None) {
            (slowest as u32, fastest as u32)
        } else {
            (now.min(slowest.ceil() as u32), now.max(fastest as u32))
        }
    }

    pub(crate) fn set_jobs(&mut self, jobs: std::sync::mpsc::Sender<Job>) {
        self.jobs = Some(jobs);
    }

    /// Hands `job` to the record button's thread.
    pub(crate) fn job(&self, job: Job) -> Result<(), String> {
        self.jobs.as_ref().ok_or("no record button")?.send(job).map_err(|_| "the record button stopped".to_string())
    }

    pub(crate) fn take_captured(&mut self) -> Option<(u64, Box<[f32]>)> {
        self.captured.pop().ok()
    }

    /// Names the new part in `slot`: Verse, Chorus, Bridge, Solo, then Verse 2, ...; `bars` as in `LoopSnapshot`.
    pub fn name_new_part(&mut self, slot: usize, bars: &[u32; SLOTS]) -> String {
        let held = |n: &str| (0..SLOTS).any(|s| s != slot && bars[s] > 0 && same(&self.slots.names[s], n));
        let name = (1..)
            .flat_map(|k| PART_NAMES[1..].iter().map(move |b| if k == 1 { b.to_string() } else { format!("{b} {k}") }))
            .find(|n| !held(n))
            .unwrap_or_default();
        self.slots.give(slot, &name);
        name
    }

    /// Names `slot` `base`, or "base 2", ... when another part has it; the name it got.
    pub fn name_part(&mut self, slot: usize, base: &str, bars: &[u32; SLOTS]) -> Result<String, String> {
        let base = base.trim();
        if slot >= SLOTS || base.is_empty() {
            return Err(format!("can't name slot {slot} {base:?}"));
        }
        let name = self.slots.numbered(slot, base, bars);
        self.slots.give(slot, &name);
        Ok(name)
    }

    /// Plays `parts` (slot, times) in turn, over and over: from the start, or `endless` without a leading intro.
    /// An error for more than `SONG_PARTS`.
    pub fn song(&mut self, parts: &[(usize, u32)], endless: bool) -> Result<(), String> {
        let len = parts.len();
        let mut song = [(0, 0); SONG_PARTS];
        song.get_mut(..len).ok_or(format!("a song holds {SONG_PARTS} parts, not {len}"))?.copy_from_slice(parts);
        let intro =
            |&(s, _): &(usize, u32)| self.slots.names.get(s).is_some_and(|n| n.to_lowercase().starts_with("intro"));
        let again = if endless { song[..len].iter().position(|p| !intro(p)).unwrap_or(0) } else { 0 };
        self.send(LoopCommand::Song { parts: song, len, again })
    }

    /// Whether `LoopAction::Stop` fades out, and over how many seconds; 0 stops at once.
    pub fn set_stop_fade(&mut self, seconds: f32) {
        self.stop_fade_s = if seconds.is_finite() { seconds.clamp(0.0, MAX_FADE_S) } else { 0.0 };
    }

    pub(crate) fn take_seconds(&self) -> f32 {
        self.take_s
    }

    /// Sets how long a take can be; what was played before is no longer there to cut from.
    pub(crate) fn set_take_seconds(&mut self, seconds: f32) -> Result<(), String> {
        if seconds == self.take_s {
            return Ok(());
        }
        let Some((rate, _)) = &self.attached else { return Err("the looper is not running".into()) };
        self.send(LoopCommand::History { buffer: history_buffer(*rate, seconds) })?;
        self.take_s = seconds;
        Ok(())
    }

    /// The volume of the part in `slot`: 1 as recorded, up to `dsp::looper::MAX_GAIN`.
    pub fn volume(&mut self, slot: usize, gain: f32) -> Result<(), String> {
        self.send(LoopCommand::Volume { slot, gain })
    }

    pub fn act(&mut self, action: LoopAction, slot: Option<&str>) -> Result<(), String> {
        let Some((_, state)) = &self.attached else { return Err("the looper is not running".into()) };
        let needs_slot = || {
            let name = slot.ok_or_else(|| format!("{action:?} needs a slot"))?;
            self.slots.find(name).ok_or_else(|| format!("no slot named {name}"))
        };
        let st = state.snapshot();
        let cmd = match action {
            LoopAction::Stop if self.stop_fade_s > 0.0 => LoopCommand::FadeOut { seconds: self.stop_fade_s },
            LoopAction::Stop => LoopCommand::Stop,
            LoopAction::Reset => LoopCommand::Reset,
            LoopAction::Clear => LoopCommand::Delete { slot: needs_slot()? },
            LoopAction::Play if slot.is_none() => {
                let full = st.slot_bars.iter().position(|&b| b > 0);
                let slot = st.playing.or(self.last).filter(|&s| st.slot_bars[s] > 0).or(full);
                LoopCommand::Play { slot: slot.ok_or("no loop recorded yet")?, switch: Switch::LoopEnd }
            }
            LoopAction::Play => LoopCommand::Play { slot: needs_slot()?, switch: Switch::LoopEnd },
        };
        if let LoopCommand::Play { slot, .. } = cmd {
            self.last = Some(slot);
        }
        self.send(cmd)
    }

    /// Takes back the last delete, retake or trim; again, and the newer loop returns. Else takes the newest layer
    /// off. A deleted part gets its name back, numbered if another part has it by now.
    pub fn undo(&mut self) -> Result<(), String> {
        let Some((_, state)) = &self.attached else { return Err("the looper is not running".into()) };
        let st = state.snapshot();
        let slot = st.undo.ok_or("nothing to undo")?;
        self.settle_name(slot);
        self.send(LoopCommand::Undo { slot })?;
        if st.slot_bars[slot] == 0
            && let Some(name) = self.deleted[slot].take()
        {
            self.name_part(slot, &name, &st.slot_bars)?;
        }
        Ok(())
    }

    /// Puts the layer back that `undo` took off.
    pub fn redo(&mut self) -> Result<(), String> {
        let Some((_, state)) = &self.attached else { return Err("the looper is not running".into()) };
        let slot = state.snapshot().redo.ok_or("nothing to redo")?;
        self.send(LoopCommand::Redo { slot })
    }

    /// Records a layer over the part that plays; again, and it is done.
    pub fn layer(&mut self) -> Result<(), String> {
        let Some((rate, state)) = &self.attached else { return Err("the looper is not running".into()) };
        let st = state.snapshot();
        let slot = st.playing.ok_or("no part plays")?;
        let bars = if st.layering { 0 } else { st.slot_bars[slot] };
        self.send(LoopCommand::Layer { slot, buffer: layer_buffer(*rate, st.bpm, st.beats_per_bar, bars) })
    }

    /// Asks the looper for a copy of `slot`; it comes back through `take_export`.
    /// Returns how long the looper copies at most.
    pub fn export(&mut self, slot: usize, whole: bool) -> Result<Duration, String> {
        let Some((rate, _)) = self.attached else { return Err("the looper is not running".into()) };
        let samples = self.largest.get(slot).map_or(0, |loop_samples| loop_samples * (1 + self.stacked[slot]));
        self.send(LoopCommand::Export { slot, whole, into: vec![0.0; samples].into() })?;
        Ok(Duration::from_secs_f32(samples as f32 / 2.0 / (COPY_SPEED as f32 * rate)))
    }

    /// Whether the audio is gone, which would answer an export.
    pub fn is_silent(&self) -> bool {
        self.exported.is_abandoned()
    }

    pub fn take_export(&mut self) -> Option<Exported> {
        self.exported.pop().ok()
    }

    /// Puts `bars` bars of stereo audio at the looper's tempo into `slot`.
    pub fn load(&mut self, slot: usize, audio: Box<[f32]>, bars: u32) -> Result<(), String> {
        self.send(LoopCommand::Load { slot, audio, bars })
    }

    /// Puts `layers` over the loop just loaded into `slot`; `muted` as in `LoopSnapshot::slot_muted`.
    pub fn stack(&mut self, slot: usize, layers: Vec<Box<[f32]>>, muted: u16) -> Result<(), String> {
        if layers.len() > LAYERS {
            return Err(format!("a part has at most {LAYERS} layers"));
        }
        let mut layers = layers.into_iter();
        self.send(LoopCommand::Stack { slot, layers: std::array::from_fn(|_| layers.next()), muted })
    }

    /// Names every slot at once; `false`, and nothing changed, for an empty name or one used twice.
    pub fn set_names(&mut self, names: [String; SLOTS]) -> bool {
        let lower: Vec<String> = names.iter().map(|n| n.trim().to_lowercase()).collect();
        let unique = lower.iter().enumerate().all(|(i, n)| !n.is_empty() && !lower[..i].contains(n));
        if unique {
            self.slots.names = names.map(|n| n.trim().to_string());
        }
        unique
    }

    pub fn tempo(&mut self, bpm: f32, beats_per_bar: u32) -> Result<(), String> {
        self.send(LoopCommand::Tempo { bpm, beats_per_bar })
    }

    pub fn metronome(&mut self, on: bool) -> Result<(), String> {
        self.send(LoopCommand::Metronome(on))
    }

    /// Whether `slot` holds a loop, and its revision.
    fn slot_now(&self, slot: usize) -> (bool, u64) {
        let Some((_, state)) = self.attached.as_ref().filter(|_| slot < SLOTS) else { return (false, 0) };
        let revision = state.slot_revision[slot].load(Ordering::Relaxed);
        (state.snapshot().slot_bars[slot] > 0, revision)
    }

    /// The name from before the last edit of `slot` is the one `undo` brings back, if the looper did that edit.
    fn settle_name(&mut self, slot: usize) {
        let revision = self.slot_now(slot).1;
        if let Some((name, _)) = self.replacing[slot].take_if(|(_, before)| *before != revision) {
            self.deleted[slot] = name;
        }
    }

    pub(crate) fn send(&mut self, cmd: LoopCommand) -> Result<(), String> {
        let reset = matches!(cmd, LoopCommand::Reset);
        let retime = matches!(cmd, LoopCommand::Retime { .. });
        let undo = matches!(cmd, LoopCommand::Undo { .. });
        let loaded = matches!(cmd, LoopCommand::Load { .. } | LoopCommand::Place { .. });
        let edit = match &cmd {
            LoopCommand::Delete { slot }
            | LoopCommand::Undo { slot }
            | LoopCommand::Redo { slot }
            | LoopCommand::Layer { slot, .. }
            | LoopCommand::Load { slot, .. }
            | LoopCommand::Place { slot, .. }
            | LoopCommand::Trim { slot, .. } => Some(*slot),
            _ => None,
        };
        let (mut largest, mut stacked) = (self.largest, self.stacked);
        match &cmd {
            LoopCommand::Load { slot, audio, .. } | LoopCommand::Place { slot, audio, .. } if *slot < SLOTS => {
                largest[*slot] = largest[*slot].max(audio.len());
            }
            LoopCommand::Layer { slot, buffer } if *slot < SLOTS && !buffer.is_empty() => {
                stacked[*slot] = LAYERS.min(stacked[*slot] + 1);
            }
            LoopCommand::Stack { slot, layers, .. } if *slot < SLOTS => {
                stacked[*slot] = stacked[*slot].max(layers.iter().flatten().count());
            }
            LoopCommand::Retime { audio, .. } => {
                for (most, audio) in largest.iter_mut().zip(audio) {
                    *most = (*most).max(audio.as_ref().map_or(0, |a| a.len()));
                }
            }
            LoopCommand::Reset => (largest, stacked) = Default::default(),
            _ => {}
        }
        let place = matches!(cmd, LoopCommand::Place { .. });
        let load = matches!(cmd, LoopCommand::Load { .. } | LoopCommand::Stack { .. });
        // Read before the audio thread gets the command: a delete or a retake empties the slot.
        let edit = edit.filter(|&slot| slot < SLOTS);
        let (held, revision) = edit.map_or((false, 0), |slot| self.slot_now(slot));
        if let Some(slot) = edit {
            self.settle_name(slot);
            // From here on the slot may hold something else than what was loaded.
            self.settle_loaded();
            self.loaded.retain(|l| l.slot != slot);
        }
        self.commands.push(cmd).map_err(|_| "the looper's queue is full".to_string())?;
        (self.largest, self.stacked) = (largest, stacked);
        self.places += u64::from(place);
        self.loads += u64::from(load);
        if reset {
            self.generation += 1;
            self.kept_take = None;
        }
        if reset {
            (self.deleted, self.replacing) = Default::default();
            self.forget_originals();
        }
        if retime {
            self.slot_edits.iter_mut().for_each(|edits| *edits += 1);
        }
        if let Some(slot) = edit {
            if !undo && (held || loaded) {
                self.replacing[slot] = Some((held.then(|| self.slots.names[slot].clone()), revision));
            }
            self.slot_edits[slot] += 1;
        }
        Ok(())
    }
}

/// A copy of the loop with its layers, or with `whole` of all bars the slot holds.
pub(crate) fn wait_for_export(loop_control: &Mutex<LoopControl>, slot: usize, whole: bool) -> crate::Result<Exported> {
    let _guard = EXPORT.lock().unwrap_or_else(|e| e.into_inner());
    let lock = || loop_control.lock().unwrap_or_else(|e| e.into_inner());
    let (generation, copying) = {
        let mut loop_control = lock();
        // The answer to one that was given up may still be there.
        while loop_control.take_export().is_some() {}
        let copying = loop_control.export(slot, whole).map_err(Error::Song)?;
        (loop_control.generation(), copying)
    };
    let start = Instant::now();
    while start.elapsed() < EXPORT_WAIT + 2 * copying {
        if let Some(copy) = lock().take_export()
            && copy.slot == slot
        {
            if copy.frames == 0 {
                return Err(Error::Song(format!("slot {} is empty or in use", slot + 1)));
            }
            return Ok(copy);
        }
        if lock().generation() != generation {
            return Err(Error::Song("the parts were deleted meanwhile".into()));
        }
        if lock().is_silent() {
            return Err(Error::Song("the audio stopped meanwhile".into()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(Error::Song(format!("the looper did not hand over slot {}", slot + 1)))
}
