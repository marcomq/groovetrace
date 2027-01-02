//! The sound: `cpal_duplex` opens microphone and output and calls `Process` for every block. For tests without
//! devices, `memory` is an emulated one on mq-bridge memory topics.

pub mod memory;
mod process;

use std::path::PathBuf;
use std::sync::Arc;

use cpal_duplex::{Duplex, Options};
use dsp::Params;
use dsp::looper::LoopState;

pub use cpal_duplex::{ANDROID_MICS, Stats, headphones_connected, mic_sources};
pub use memory::{IN, OUT};

use crate::backing_control::BackingAudio;
use crate::latency_control::LatencyAudio;
use crate::loop_control::LoopAudio;
use crate::{Error, Result};
use memory::Emulated;
use process::Process;

#[derive(Clone, Debug)]
pub struct AudioOptions {
    pub sample_rate: u32,
    /// The output's callback size in frames, see `cpal_duplex::Options`.
    pub buffer_frames: Option<u32>,
    /// The preferred microphone, one of `mic_sources`, used when it is connected.
    pub mic_source: String,
    /// See `cpal_duplex::Options`.
    pub mic_relaxed: bool,
    /// No devices: the microphone comes from the memory topic `audio::IN`, the output goes to `audio::OUT`.
    pub emulated: bool,
    /// Where long recordings are put away while the app runs.
    pub temp_dir: PathBuf,
}

impl Default for AudioOptions {
    fn default() -> Self {
        let Options { sample_rate, buffer_frames, .. } = Options::default();
        Self {
            sample_rate,
            buffer_frames,
            mic_source: cpal_duplex::BUILTIN.into(),
            mic_relaxed: false,
            emulated: false,
            temp_dir: std::env::temp_dir(),
        }
    }
}

enum Backend {
    Device(#[allow(dead_code)] Duplex),
    Emulated(#[allow(dead_code)] Emulated),
}

pub struct Audio {
    _backend: Backend,
    pub sample_rate: u32,
    pub mic_name: String,
    pub mic_source: String,
    pub bluetooth: bool,
    /// What the sound comes out of, by name.
    pub output: String,
    /// The callback size asked for; `None` where the platform chooses.
    pub buffer_frames: Option<u32>,
    pub stats: Arc<Stats>,
    /// What the looper shows.
    pub loop_state: Arc<LoopState>,
}

impl Audio {
    /// Opens microphone and output and starts the effect, with the looper between the clean stage and the effects
    /// and a finished song on top of everything. `listen` gets a copy of the microphone, for the listening
    /// thread, `display` a mono copy of the output; when one is full, samples are dropped there, never in the sound.
    pub fn start(
        opts: AudioOptions,
        params: Arc<Params>,
        mut listen: rtrb::Producer<f32>,
        display: rtrb::Producer<f32>,
        looper: LoopAudio,
        backing: BackingAudio,
        latency: LatencyAudio,
    ) -> Result<Self> {
        if opts.emulated {
            let stats = Arc::new(Stats::default());
            let process = Process::new(opts.sample_rate, params, display, looper, backing, latency);
            let loop_state = process.loop_state();
            let emulated = Emulated::start(process, listen, stats.clone());
            return Ok(Self {
                _backend: Backend::Emulated(emulated),
                sample_rate: opts.sample_rate,
                mic_name: "emulated".into(),
                mic_source: opts.mic_source,
                bluetooth: false,
                output: "emulated".into(),
                buffer_frames: None,
                stats,
                loop_state,
            });
        }
        let device_opts = Options {
            sample_rate: opts.sample_rate,
            buffer_frames: opts.buffer_frames,
            mic_relaxed: opts.mic_relaxed,
            mic: Some(opts.mic_source),
            ..Options::default()
        };
        let mut loop_state = Arc::default();
        let make = |rate| {
            let mut process = Process::new(rate, params, display, looper, backing, latency);
            loop_state = process.loop_state();
            move |mic: Option<&[f32]>, out: &mut [f32]| {
                process.run(mic.unwrap_or_default());
                for (i, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    *frame = [process.left[i], process.right[i]];
                }
            }
        };
        let tap = move |frame: &[f32]| {
            let _ = listen.push(frame[0]);
        };
        let duplex = Duplex::start(&device_opts, make, tap).map_err(|e| Error::Audio(e.to_string()))?;
        let mic = duplex.mic.clone().ok_or_else(|| Error::Audio("no microphone".into()))?;
        Ok(Self {
            sample_rate: duplex.sample_rate,
            mic_name: mic.name,
            mic_source: mic.source,
            bluetooth: duplex.bluetooth,
            output: duplex.output.clone(),
            buffer_frames: duplex.buffer_frames,
            stats: duplex.stats.clone(),
            loop_state,
            _backend: Backend::Device(duplex),
        })
    }
}
