//! `Guitar`: the effect as a whole. `start` deploys the control routes, opens the audio with the looper and
//! starts the listening thread, the looper's reporter and the headphones watcher; dropping it stops all of it, the
//! audio first.

mod songs;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};

use cpal_duplex::Headphones;
use dsp::Params;
use dsp::backing::BackingCommand;
use dsp::display::Display;
use dsp::looper::{LoopCommand, LoopSnapshot, SLOTS};

use crate::audio::{Audio, AudioOptions, headphones_connected};
use crate::backing_control::BackingControl;
use crate::control::{Command, Control};
use crate::export::{Export, LoopCopy, Recording};
use crate::fine_cut::FineCut;
use crate::latency_control::LatencyControl;
use crate::loop_control::{LoopAction, LoopControl, LoopStatus, Reporter, TrimRange, wait_for_export};
use crate::mic_analysis::MicAnalysis;
use crate::music::Music;
use crate::record_trigger::RecordTrigger;
use crate::song_key::SongKey;
use crate::{Error, Key, Result};

/// One second of microphone for the listening thread, which reads it every few ms, so it never fills up.
const TAP_SECONDS: usize = 1;
/// A quarter second of (microphone, output) pairs for the display; the UI reads it every frame, and drops what
/// it missed.
const DISPLAY_SECONDS: f32 = 0.25;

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
                let copy = wait_for_export(&loop_control, slot, false)?;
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

    /// The microphone lost samples and runs in a mode that is later: what `measure_latency` found before is too short.
    pub fn mic_relaxed(&self) -> bool {
        self.audio.stats.mic_relaxed.load(Ordering::Relaxed)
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
