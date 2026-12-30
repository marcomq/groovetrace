//! `Guitar`: the effect as a whole. `start` deploys the control routes, opens the audio with the looper and
//! starts the listening thread, the looper's reporter and the headphones watcher; dropping it stops all of it, the
//! audio first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use cpal_duplex::Headphones;
use dsp::Params;
use dsp::backing::BackingCommand;
use dsp::clock::BarClock;
use dsp::display::Display;
use dsp::looper::{Exported, LAYERS, LoopCommand, LoopSnapshot, SLOTS};

use crate::audio::{Audio, AudioOptions, headphones_connected};
use crate::backing_control::BackingControl;
use crate::control::{Command, Control};
use crate::export::{Export, LoopCopy, Recording};
use crate::fine_cut::FineCut;
use crate::latency_control::LatencyControl;
use crate::loop_control::{LoopAction, LoopControl, LoopStatus, Reporter, TrimRange, filled_up};
use crate::mic_analysis::MicAnalysis;
use crate::music::Music;
use crate::originals::{Original, Tape};
use crate::record_trigger::{Job, RecordTrigger};
use crate::song::{self, SavedLayer, SavedLoop, SavedOriginal, Song};
use crate::song_key::{SongKey, heard};
use crate::{Error, Key, Result};

/// One second of microphone for the listening thread, which reads it every few ms, so it never fills up.
const TAP_SECONDS: usize = 1;
/// A quarter second of (microphone, output) pairs for the display; the UI reads it every frame, and drops what
/// it missed.
const DISPLAY_SECONDS: f32 = 0.25;
/// An export may take twice as long as the looper needs to copy it, and this much more.
const EXPORT_WAIT: Duration = Duration::from_secs(10);
// There is one export ring per running engine. Saving and exporting use the same ring.
static EXPORT: Mutex<()> = Mutex::new(());

/// What the audio side found when it started.
#[derive(Clone, Debug)]
pub struct Info {
    pub sample_rate: u32,
    pub mic_name: String,
    /// The microphone in use, one of `audio::mic_sources`.
    pub mic_source: String,
    /// Bluetooth output: far too late to play along.
    pub bluetooth: bool,
    /// What the sound comes out of, by name.
    pub output: String,
    /// The callback size asked for, see `AudioOptions`.
    pub buffer_frames: Option<u32>,
}

pub struct Guitar {
    // Dropped in this order: the sound stops first, the routes last.
    audio: Audio,
    _headphones: Option<Headphones>,
    _mic_analysis: MicAnalysis,
    _record_trigger: RecordTrigger,
    _reporter: Reporter,
    control: Control,
    loop_control: Arc<Mutex<LoopControl>>,
    song_key: SongKey,
    backing: Mutex<BackingControl>,
    latency: Arc<Mutex<LatencyControl>>,
    params: Arc<Params>,
    display_rx: rtrb::Consumer<f32>,
    mic_display: Display,
    out_display: Display,
    mic_buf: Vec<f32>,
    out_buf: Vec<f32>,
}

impl Guitar {
    /// Starts with the knobs of `params`, e.g. those of a `Guitar` stopped before; `None` for the defaults.
    /// Only one `Guitar` may run at a time: stop the old one first (they share the routes' names).
    pub fn start(opts: AudioOptions, params: Option<Arc<Params>>) -> Result<Self> {
        let params = params.unwrap_or_default();
        let (loop_control, loop_audio, loop_reports) = LoopControl::new();
        let loop_control = Arc::new(Mutex::new(loop_control));
        let control = Control::deploy_with_looper(params.clone(), Some(loop_control.clone()))?;
        let (listen_tap, listening) = rtrb::RingBuffer::new(opts.sample_rate as usize * TAP_SECONDS);
        let (display_tx, display_rx) = rtrb::RingBuffer::new(2 * (opts.sample_rate as f32 * DISPLAY_SECONDS) as usize);
        let (backing, backing_audio) = BackingControl::new();
        let (latency, latency_audio) = LatencyControl::new();
        if !opts.emulated {
            // Known before the first sound: the microphone must not reach the loudspeaker even for a moment.
            params.set_headphones(headphones_connected());
        }
        let (emulated, temp_dir) = (opts.emulated, opts.temp_dir.clone());
        let audio =
            Audio::start(opts, params.clone(), listen_tap, display_tx, loop_audio, backing_audio, latency_audio)?;
        loop_control
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .attach(audio.sample_rate as f32, audio.loop_state.clone());
        let reporter = Reporter::start(loop_reports, control.loop_publisher());
        let record_trigger = RecordTrigger::start(loop_control.clone(), control.loop_publisher(), temp_dir);
        let headphones = if emulated {
            None
        } else {
            let commands = control.command_publisher();
            Headphones::watch(move |connected| {
                let sent = commands.blocking_send(Command::Headphones { connected }.to_message());
                if let Err(e) = &sent {
                    eprintln!("guitar_pal: headphones: {e}");
                }
                sent.is_ok()
            })
            .inspect_err(|e| eprintln!("guitar_pal: headphones watcher: {e}"))
            .ok()
        };
        let mic_analysis = MicAnalysis::start(audio.sample_rate, listening);
        let rate = audio.sample_rate as f32;
        Ok(Self {
            audio,
            _headphones: headphones,
            _mic_analysis: mic_analysis,
            _record_trigger: record_trigger,
            _reporter: reporter,
            control,
            loop_control,
            song_key: SongKey::start(rate),
            backing: Mutex::new(backing),
            latency: Arc::new(Mutex::new(latency)),
            params,
            display_rx,
            mic_display: Display::new(rate),
            out_display: Display::new(rate),
            mic_buf: Vec::new(),
            out_buf: Vec::new(),
        })
    }

    pub fn params(&self) -> Arc<Params> {
        self.params.clone()
    }

    /// Sets a knob from `dsp::params::KNOBS`, through `[fx.control]`.
    pub fn set(&self, knob: &str, value: f32) -> Result<()> {
        self.control.send(&Command::Set { knob: knob.into(), value })
    }

    pub fn get(&self, knob: &str) -> Option<f32> {
        self.params.get(knob)
    }

    /// Notes, chords and beats heard since the last call, from `[music.events]`.
    pub fn music(&self) -> Vec<Music> {
        self.control.drain_music()
    }

    /// Tells the looper what to do with a slot, by name, through `[fx.control]`.
    pub fn looper(&self, action: LoopAction, slot: Option<&str>) -> Result<()> {
        self.control.send(&Command::Loop { action, slot: slot.map(String::from) })
    }

    /// Any other command, e.g. `Command::Take`, through `[fx.control]`.
    pub fn send(&self, command: &Command) -> Result<()> {
        self.control.send(command)
    }

    /// Where the looper is now, for every UI frame.
    pub fn loop_state(&self) -> LoopSnapshot {
        self.audio.loop_state.snapshot()
    }

    /// The key of the part playing, else of the song, some time after it was saved or loaded; `None` when it is unsure.
    pub fn key(&self) -> Option<Key> {
        self.song_key.now(&self.loop_state())
    }

    /// What the looper did since the last call, from `[loop.status]`.
    pub fn loop_events(&self) -> Vec<LoopStatus> {
        self.control.drain_loop()
    }

    pub fn slot_names(&self) -> [String; SLOTS] {
        self.loop_control().slots().names().clone()
    }

    /// What the part in `slot` can be trimmed to with `Command::TrimTake`.
    pub fn trim_range(&self, slot: usize) -> TrimRange {
        self.loop_control().trim_range(slot)
    }

    /// The slowest and fastest whole BPM that `Command::Retime` can bring all parts to.
    pub fn tempo_range(&self) -> (u32, u32) {
        self.loop_control().tempo_range()
    }

    /// How the part in `slot` is cut out of the last take, for `Command::CutTake`; `None` once that is gone, until
    /// `Command::OpenCut`.
    pub fn fine_cut(&self, slot: usize) -> Option<FineCut> {
        self.loop_control().fine_cut(slot)
    }

    /// Stops the loops and plays how the last take, cut from frame `start` to `end`, would run from its end into its
    /// start. `false` when it can't be cut there. A song handed to `backing` before is gone.
    pub fn play_seam(&self, slot: usize, start: usize, end: usize) -> Result<bool> {
        let Some(track) = self.fine_cut(slot).and_then(|now| now.seam(start, end)) else { return Ok(false) };
        // Not `LoopAction::Stop`: that may fade out for seconds, over the seam.
        self.loop_control().send(LoopCommand::Stop).map_err(Error::Audio)?;
        self.backing(BackingCommand::Load(Some(track)))?;
        self.backing(BackingCommand::Play(None))?;
        Ok(true)
    }

    pub fn name_part(&self, slot: usize, name: &str) -> Result<String> {
        let bars = self.loop_state().slot_bars;
        if bars.get(slot).is_none_or(|&bars| bars == 0) {
            return Err(Error::Song("Choose a recorded part".into()));
        }
        self.loop_control().name_part(slot, name, &bars).map_err(Error::Song)
    }

    /// The songs saved in `dir`.
    pub fn songs(&self, dir: &Path) -> Vec<String> {
        song::list(dir)
    }

    /// Saves the loops, their names and the tempo as the song `name` in `dir`, over one of that name.
    pub fn save_song(&self, dir: &Path, name: &str) -> Result<()> {
        let folder = song::folder(dir, name)?;
        let state = &self.audio.loop_state;
        let revisions: [u64; SLOTS] = std::array::from_fn(|s| state.slot_revision[s].load(Ordering::Relaxed));
        let st = state.snapshot();
        if st.layering {
            return Err(Error::Song("stop the recording first".into()));
        }
        let full: Vec<usize> = (0..SLOTS).filter(|&s| st.slot_bars[s] > 0).collect();
        if full.is_empty() {
            return Err(Error::Song("nothing recorded yet".into()));
        }
        let names = self.slot_names();
        let bar = |bpm| BarClock::new(self.audio.sample_rate as f32, bpm, st.beats_per_bar).samples_per_bar();
        let (mut audio, mut loops, mut originals) = (Vec::new(), Vec::new(), Vec::new());
        let mut tapes: Vec<(String, Arc<Tape>)> = Vec::new();
        for slot in full {
            let copy = Self::export(&self.loop_control, slot, false)?;
            let now = state.snapshot();
            let same_grid = (now.bpm, now.beats_per_bar, now.semitones) == (st.bpm, st.beats_per_bar, st.semitones);
            if copy.revision != revisions[slot] || now.slot_bars[slot] != st.slot_bars[slot] || !same_grid {
                return Err(Error::Song("a part changed meanwhile, please save again".into()));
            }
            let muted = |track: usize| st.slot_muted[slot] >> track & 1 == 1;
            let layer = |i| SavedLayer { file: song::layer_file_name(slot, &names[slot], i), muted: muted(1 + i) };
            let file = song::file_name(slot, &names[slot]);
            let layers: Vec<SavedLayer> = (0..copy.layers().count()).map(layer).collect();
            let mut saved = Vec::new();
            for (track, file) in std::iter::once(&file).chain(layers.iter().map(|l| &l.file)).enumerate() {
                let original = self.loop_control().original(copy.numbers[track]);
                let needed = |o: &Original| o.in_song().is_some() || (o.bpm, o.semitones) != (st.bpm, st.semitones);
                let Some(o) = original.filter(needed) else { continue };
                let trimmed = if track == 0 { copy.from / bar(st.bpm) * bar(o.bpm) } else { 0 };
                if let Some((start, file)) = o.in_song() {
                    let start = Some(start + trimmed as usize);
                    saved.push(SavedOriginal { track, file: file.into(), bpm: o.bpm, semitones: o.semitones, start });
                    if tapes.iter().all(|(name, _)| name != file) {
                        tapes.push((file.into(), o.tape().clone()));
                    }
                    continue;
                }
                let (file, (bpm, semitones)) = (song::original_file_name(file), (o.bpm, o.semitones));
                let frames = st.slot_bars[slot] as u64 * bar(bpm);
                originals.push((file.clone(), o.cut(trimmed as usize, usize::MAX, bpm), frames as usize));
                saved.push(SavedOriginal { track, file, bpm, semitones, start: None });
            }
            loops.push(SavedLoop {
                slot,
                bars: st.slot_bars[slot],
                file,
                gain: st.slot_gain[slot],
                muted: muted(0),
                layers,
                originals: saved,
            });
            audio.push(copy);
        }
        let song = Song {
            bpm: st.bpm,
            beats_per_bar: st.beats_per_bar,
            rate: self.audio.sample_rate,
            names: names.to_vec(),
            loops,
            semitones: st.semitones,
        };
        let pcm: Vec<Vec<&[f32]>> =
            audio.iter().map(|copy| std::iter::once(copy.audio()).chain(copy.layers()).collect()).collect();
        let part = |(l, tracks): (&SavedLoop, &Vec<&[f32]>)| {
            let samples = 2 * (l.bars as u64 * bar(st.bpm)) as usize;
            (l.slot, heard(tracks.iter().copied(), st.slot_muted[l.slot], samples))
        };
        self.song_key.listen(song.loops.iter().zip(&pcm).map(part).collect());
        song::write_all(&folder, &song, &pcm, &originals, &tapes)
    }

    /// The slots the song `name` in `dir` has loops for.
    pub fn song_slots(&self, dir: &Path, name: &str) -> Vec<usize> {
        let song = song::folder(dir, name).and_then(|folder| song::read(&folder));
        song.map(|s| s.loops.iter().map(|l| l.slot).collect()).unwrap_or_default()
    }

    /// Deletes the song `name` from `dir`; the loops in the looper stay.
    pub fn delete_song(&self, dir: &Path, name: &str) -> Result<()> {
        song::delete(dir, name)
    }

    /// Replaces the loops, names and tempo with the song `name` from `dir`; the looper stops.
    pub fn load_song(&self, dir: &Path, name: &str) -> Result<()> {
        let folder = song::folder(dir, name)?;
        let song = song::read(&folder)?;
        let rate = self.audio.sample_rate;
        let bar = BarClock::new(rate as f32, song.bpm, song.beats_per_bar).samples_per_bar() as usize;
        if song.names.len() > SLOTS {
            return Err(Error::Song(format!("{name}: has more than {SLOTS} parts")));
        }
        if song.loops.iter().any(|l| l.layers.len() > LAYERS) {
            return Err(Error::Song(format!("{name}: a part has at most {LAYERS} layers")));
        }
        // Songs saved before 2026-12-28 have 8 names.
        let names = filled_up(song.names.clone());
        let (mut loops, mut parts) = (Vec::new(), Vec::new());
        let read = |file: &str| {
            let (from, pcm) = song::read_wav(&folder.join(file))?;
            Ok::<_, Error>(if from == rate { pcm } else { song::resample(&pcm, from, rate) })
        };
        let mut tapes: HashMap<&str, Arc<Tape>> = HashMap::new();
        for l in &song.loops {
            let samples = 2 * l.bars as usize * bar;
            let mut pcm = read(&l.file)?;
            pcm.resize(pcm.len().max(samples), 0.0);
            let layer = |saved: &SavedLayer| {
                let mut pcm = read(&saved.file)?;
                pcm.resize(samples, 0.0);
                Ok(pcm.into_boxed_slice())
            };
            let layers = l.layers.iter().map(layer).collect::<Result<Vec<_>>>()?;
            let tracks = std::iter::once(&pcm[..]).chain(layers.iter().map(|l| &**l));
            parts.push((l.slot, heard(tracks, l.muted_tracks().into(), samples)));
            let mut originals = Vec::new();
            for o in l.originals.iter().filter(|o| o.track <= layers.len()) {
                if let Some(start) = o.start {
                    if !tapes.contains_key(&*o.file) {
                        match Tape::open_song(&folder.join(&o.file), rate) {
                            Ok(tape) => drop(tapes.insert(&o.file, Arc::new(tape))),
                            Err(e) => eprintln!("guitar_pal: {name}: the imported song is lost: {e}"),
                        }
                    }
                    if let Some(tape) = tapes.get(&*o.file) {
                        let start = (start as u64 * rate as u64 / song.rate.max(1) as u64) as usize;
                        originals.push((o.track, Original::of_song(tape.clone(), start, o.bpm, o.semitones)));
                    }
                    continue;
                }
                let bar = BarClock::new(rate as f32, o.bpm, song.beats_per_bar).samples_per_bar() as usize;
                match read(&o.file) {
                    Ok(mut pcm) if (0.5..=2.0).contains(&(song.bpm / o.bpm)) => {
                        pcm.resize(pcm.len().max(2 * l.bars as usize * bar), 0.0);
                        originals.push((o.track, Original::new(pcm.into(), o.bpm, o.semitones)));
                    }
                    // The part plays without it too.
                    Ok(_) => eprintln!("guitar_pal: {name}: {}: not at {} BPM", o.file, o.bpm),
                    Err(e) => eprintln!("guitar_pal: {name}: a recording is lost: {e}"),
                }
            }
            loops.push((l, pcm.into_boxed_slice(), layers, originals));
        }
        let mut loop_control = self.loop_control();
        if !loop_control.set_names(names) {
            return Err(Error::Song(format!("{name}: the slot names must differ")));
        }
        loop_control.act(LoopAction::Reset, None).map_err(Error::Song)?;
        loop_control.tempo(song.bpm, song.beats_per_bar).map_err(Error::Song)?;
        loop_control.send(LoopCommand::Semitones(song.semitones)).map_err(Error::Song)?;
        for (l, audio, layers, originals) in loops {
            loop_control.load(l.slot, audio, l.bars).map_err(Error::Song)?;
            if !layers.is_empty() {
                loop_control.stack(l.slot, layers, l.muted_tracks()).map_err(Error::Song)?;
            }
            loop_control.load_originals(l.slot, originals);
            loop_control.volume(l.slot, l.gain).map_err(Error::Song)?;
        }
        let _ = loop_control.job(Job::Loaded);
        self.song_key.listen(parts);
        Ok(())
    }

    /// Writes a part or the song to `path` as WAV, or the layers of a part into that folder, on a thread of its own: the result comes when it is done.
    pub fn export_wav(&self, what: Export, path: PathBuf) -> mpsc::Receiver<Result<()>> {
        let (done, result) = mpsc::channel();
        let (loop_control, params, rate) = (self.loop_control.clone(), self.params(), self.audio.sample_rate);
        let state = self.audio.loop_state.clone();
        let revisions: [u64; SLOTS] = std::array::from_fn(|s| state.slot_revision[s].load(Ordering::Relaxed));
        let st = state.snapshot();
        std::thread::spawn(move || {
            let copy = |slot: usize| {
                let bars = st.slot_bars.get(slot).copied().unwrap_or(0);
                if bars == 0 {
                    return Err(Error::Song(format!("slot {} is empty", slot + 1)));
                }
                let copy = Self::export(&loop_control, slot, false)?;
                let now = state.snapshot();
                let same_grid = (now.bpm, now.beats_per_bar) == (st.bpm, st.beats_per_bar);
                if copy.revision != revisions[slot] || now.slot_bars[slot] != bars || !same_grid {
                    return Err(Error::Song("a part changed meanwhile, please export again".into()));
                }
                Ok(LoopCopy {
                    slot,
                    audio: copy.audio().into(),
                    layers: copy.layers().map(Into::into).collect(),
                    muted: now.slot_muted[slot] as u16,
                    bars,
                    gain: now.slot_gain[slot],
                })
            };
            let loops: Result<Vec<LoopCopy>> = what.slots().into_iter().map(copy).collect();
            let written = loops.and_then(|loops| {
                Recording { rate, bpm: st.bpm, beats_per_bar: st.beats_per_bar, loops }.write(&what, &params, &path)
            });
            let _ = done.send(written);
        });
        result
    }

    /// Plays a finished song beside the loops, see `dsp::backing`.
    pub fn backing(&self, command: BackingCommand) -> Result<()> {
        self.backing.lock().unwrap_or_else(|e| e.into_inner()).send(command)
    }

    /// Plays test tones instead of everything else and finds out how many ms later the microphone hears them, `None`
    /// when it does not hear them clearly. The knob `latency_ms` stays as it is.
    pub fn measure_latency(&self) -> mpsc::Receiver<Result<Option<f32>>> {
        let (done, result) = mpsc::channel();
        let (latency, rate) = (self.latency.clone(), self.audio.sample_rate as f32);
        std::thread::spawn(move || {
            let measured = latency.lock().unwrap_or_else(|e| e.into_inner()).measure(rate);
            let _ = done.send(measured);
        });
        result
    }

    /// A copy of the loop with its layers, or with `whole` of all bars the slot holds.
    pub(crate) fn export(loop_control: &Mutex<LoopControl>, slot: usize, whole: bool) -> Result<Exported> {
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

    fn loop_control(&self) -> MutexGuard<'_, LoopControl> {
        self.loop_control.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Microphone samples that arrived clipped since the start: the phone's input is too hot.
    pub fn input_clipped(&self) -> usize {
        self.audio.stats.input_clipped.load(Ordering::Relaxed)
    }

    /// How often the microphone was interrupted since the start: it ran dry, and too much had piled up.
    pub fn mic_breaks(&self) -> (usize, usize) {
        let b = &self.audio.stats.mic_breaks;
        (b.gaps.load(Ordering::Relaxed), b.skips.load(Ordering::Relaxed))
    }

    /// How often the output ran dry since the start.
    pub fn output_breaks(&self) -> usize {
        self.audio.stats.output_breaks.load(Ordering::Relaxed)
    }

    /// How late the devices say the output is, in ms, followed while they run; 0 while they say nothing. It leaves
    /// out what they don't know of, but it moves when Bluetooth does.
    pub fn output_latency_ms(&self) -> f32 {
        self.audio.stats.output_latency.ms()
    }

    pub fn info(&self) -> Info {
        let a = &self.audio;
        Info {
            sample_rate: a.sample_rate,
            mic_name: a.mic_name.clone(),
            mic_source: a.mic_source.clone(),
            bluetooth: a.bluetooth,
            output: a.output.clone(),
            buffer_frames: a.buffer_frames,
        }
    }

    /// What the microphone sounds like now, for the UI (see `dsp::display::Display::analyze`), even while the
    /// speaker leaves it out; returns its RMS and that of the output.
    pub fn analyze(&mut self, spectrum: &mut [f32], wave: &mut [f32]) -> (f32, f32) {
        if let Ok(chunk) = self.display_rx.read_chunk(self.display_rx.slots() & !1) {
            self.mic_buf.clear();
            self.out_buf.clear();
            let mut pairs = chunk.into_iter();
            while let (Some(m), Some(o)) = (pairs.next(), pairs.next()) {
                self.mic_buf.push(m);
                self.out_buf.push(o);
            }
            self.mic_display.push(&self.mic_buf);
            self.out_display.push(&self.out_buf);
        }
        (self.mic_display.analyze(spectrum, wave), self.out_display.rms())
    }

    /// A stream failed (device gone, routing changed): stop and start again.
    pub fn failed(&self) -> bool {
        self.audio.stats.failed.load(Ordering::Relaxed)
    }
}
