//! The two streams. The input callback puts the microphone into a lock-free ring, the output callback takes it from
//! there (`MicBuffer`) and calls `render`. The ring holds only a few bursts, so the delay from microphone to
//! loudspeaker stays at a few milliseconds plus what the devices add.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Stream, StreamConfig};

use crate::mic_buffer::MicBuffer;
use crate::mic_watch::MicWatch;
use crate::stats::{CLIPPED, Stats};
use crate::unwrap::Unwrap;
use crate::{Error, Result, devices};

/// The most frames `render` gets at once.
pub const MAX_FRAMES: usize = 4096;

/// Android on its own queues 864 frames (18 ms) and macOS calls every 512; with 96 a Pixel 6a ran dry every 8 s.
const BUFFER_FRAMES: Option<u32> = if cfg!(any(target_os = "android", target_os = "macos")) { Some(192) } else { None };

/// The microphone's reserve to begin with: on a Pixel 6a it grew to this anyway, by a gap for every ms.
const MIC_RESERVE_S: f32 = if cfg!(target_os = "android") { 0.005 } else { 0.0 };
/// The same outside the low latency mode, where a Mi 9 SE delivers 20 ms at once: it held for 10 minutes.
const RELAXED_RESERVE_S: f32 = 0.04;

/// Where the microphone's frames go. Shared only to outlive a stream: one at a time uses it, so it is never waited for.
type Sink<const CH: usize> = Arc<Mutex<(rtrb::Producer<[f32; CH]>, Box<dyn FnMut(&[f32]) + Send>)>>;

/// How to open the devices; the default is a mono microphone at 48 kHz with the smallest buffer known to hold.
#[derive(Clone, Debug)]
pub struct Options {
    /// Used when the output can, else the output's own.
    pub sample_rate: u32,
    /// The callback size in frames; `None` lets the platform choose, as Bluetooth on Android always does.
    pub buffer_frames: Option<u32>,
    /// The preferred microphone, one of `mic_sources`, used when it is connected; `None`: output only.
    pub mic: Option<String>,
    /// Without a microphone `start` fails; else it goes on with the output alone, see `Duplex::mic`.
    pub mic_required: bool,
    /// The microphone as `render` gets it: mixed down to mono, or interleaved stereo.
    pub stereo_mic: bool,
    /// Android: the microphone is opened outside the low latency mode, for a phone where `Stats::mic_relaxed` was seen.
    pub mic_relaxed: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            buffer_frames: BUFFER_FRAMES,
            mic: Some(devices::BUILTIN.into()),
            mic_required: true,
            stereo_mic: false,
            mic_relaxed: false,
        }
    }
}

/// The microphone in use.
#[derive(Clone, Debug)]
pub struct Mic {
    /// What the device calls itself.
    pub name: String,
    /// One of `mic_sources`.
    pub source: String,
}

enum Input {
    Watched { _watch: MicWatch },
    Plain { _stream: Stream },
}

/// Plays until it is dropped.
pub struct Duplex {
    _output: Stream,
    _input: Option<Input>,
    /// Of both devices.
    pub sample_rate: u32,
    /// `None` without one; why it failed is on stderr.
    pub mic: Option<Mic>,
    /// The output goes over Bluetooth, as far as the platform tells.
    pub bluetooth: bool,
    /// What the sound comes out of, by name.
    pub output: String,
    /// The callback size asked for; `None` where the platform chooses.
    pub buffer_frames: Option<u32>,
    /// Counted on the audio threads, to read at any time.
    pub stats: Arc<Stats>,
}

fn config(sample_rate: u32, channels: u16, buffer_frames: Option<u32>) -> StreamConfig {
    StreamConfig { channels, sample_rate, buffer_size: buffer_frames.map_or(BufferSize::Default, BufferSize::Fixed) }
}

fn on_error(stats: &Arc<Stats>, side: &'static str) -> impl FnMut(cpal::Error) + Send + 'static {
    let stats = stats.clone();
    move |e| {
        if e.kind() == cpal::ErrorKind::Xrun {
            // Comes on the audio thread, which is late already: counted, not printed. `mic_breaks` has the input's.
            if side == "output" {
                stats.output_breaks.fetch_add(1, Relaxed);
            }
            return;
        }
        eprintln!("cpal_duplex: {side} stream error: {e}");
        if matches!(e.kind(), cpal::ErrorKind::StreamInvalidated | cpal::ErrorKind::DeviceNotAvailable) {
            stats.failed.store(true, Relaxed);
        }
    }
}

/// Opens the microphone; its frames go into `sink`.
fn open_mic<const CH: usize>(
    dev: &cpal::Device,
    rate: u32,
    buffer_frames: Option<u32>,
    sink: Sink<CH>,
    stats: &Arc<Stats>,
) -> Result<Stream> {
    let channels = dev.default_input_config().map(|c| c.channels()).unwrap_or(1).clamp(1, 2) as usize;
    let measured = stats.clone();
    let mut unwrap = [Unwrap::default(); 2];
    let input = dev
        .build_input_stream(
            config(rate, channels as u16, buffer_frames),
            move |data: &[f32], info: &cpal::InputCallbackInfo| {
                measured.input_frames.fetch_add(data.len() / channels, Relaxed);
                let Ok(mut sink) = sink.try_lock() else { return };
                let (ring, tap) = &mut *sink;
                measured.input_burst.fetch_max(data.len() / channels, Relaxed);
                measured.input_latency.report(info.timestamp().callback.duration_since(info.timestamp().capture));
                let clipped = data.iter().filter(|s| s.abs() >= CLIPPED).count();
                if clipped > 0 {
                    measured.input_clipped.fetch_add(clipped, Relaxed);
                }
                for frame in data.chunks_exact(channels) {
                    // Only the phone's microphone path overflows; elsewhere a large step is just a loud sound.
                    let mut fix = |k: usize| {
                        if cfg!(target_os = "android") { unwrap[k].next(frame[k], rate as f32) } else { frame[k] }
                    };
                    let left = fix(0);
                    let right = if channels == 2 { fix(1) } else { left };
                    let out =
                        if CH == 1 { [0.5 * (left + right); CH] } else { std::array::from_fn(|k| [left, right][k]) };
                    let _ = ring.push(out);
                    tap(&out);
                }
            },
            on_error(stats, "input"),
            None,
        )
        .map_err(Error::Microphone)?;
    input.play().map_err(Error::Microphone)?;
    Ok(input)
}

impl Duplex {
    /// Opens the microphone and the output. `make` gets the sample rate and returns `render`, which is called on the
    /// audio thread with the microphone (`None` without one) and as many frames of interleaved stereo to fill, at
    /// most `MAX_FRAMES`. `tap` gets every frame of the microphone on its own callback, e.g. for a second ring.
    pub fn start<R>(
        opts: &Options,
        make: impl FnOnce(u32) -> R,
        tap: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self>
    where
        R: FnMut(Option<&[f32]>, &mut [f32]) + Send + 'static,
    {
        if opts.stereo_mic { Self::open::<2, R>(opts, make, tap) } else { Self::open::<1, R>(opts, make, tap) }
    }

    fn open<const CH: usize, R>(
        opts: &Options,
        make: impl FnOnce(u32) -> R,
        tap: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self>
    where
        R: FnMut(Option<&[f32]>, &mut [f32]) + Send + 'static,
    {
        // cpal panics when opening a stream without the context.
        crate::init()?;
        let host = cpal::default_host();
        let out_dev = host.default_output_device().ok_or(Error::NoOutput)?;
        let rate = devices::output_rate(&out_dev, opts.sample_rate);
        let bluetooth = devices::bluetooth_output(&host);
        let mic = opts.mic.as_ref().and_then(|source| devices::input_device(&host, source, rate));
        let mic = mic.map(|(dev, source)| (if opts.mic_relaxed { devices::relaxed(dev) } else { dev }, source));
        let mic_config = mic.as_ref().and_then(|(dev, _)| dev.default_input_config().ok());
        // Bluetooth takes its data in large bursts, which would call a small fixed size several times back to back.
        let buffer_frames = opts
            .buffer_frames
            .filter(|_| !bluetooth)
            .and_then(|frames| devices::buffer_frames(frames, &[out_dev.default_output_config().ok(), mic_config]));
        // On Android a fixed size would also cap the buffer at two callbacks: the microphone then lost samples.
        let mic_frames = buffer_frames.filter(|_| !cfg!(target_os = "android"));

        let stats = Arc::new(Stats::default());
        stats.mic_relaxed.store(opts.mic_relaxed, Relaxed);
        let (mic_tx, mic_rx) = rtrb::RingBuffer::<[f32; CH]>::new(MAX_FRAMES * 4);
        let sink: Sink<CH> = Arc::new(Mutex::new((mic_tx, Box::new(tap))));
        let opened = match (mic, &opts.mic) {
            (Some((dev, source)), _) => open_mic(&dev, rate, mic_frames, sink.clone(), &stats).map(|stream| {
                let name = dev.description().map_or_else(|_| "?".into(), |d| d.name().to_string());
                let input = if cfg!(target_os = "android") {
                    let (dev, measured) = (devices::relaxed(dev), stats.clone());
                    let open = move || {
                        let stream = open_mic(&dev, rate, mic_frames, sink.clone(), &measured)?;
                        measured.mic_relaxed.store(true, Relaxed);
                        Ok(stream)
                    };
                    Input::Watched { _watch: MicWatch::start(stream, rate, stats.clone(), open) }
                } else {
                    Input::Plain { _stream: stream }
                };
                Some((input, Mic { name, source }))
            }),
            (None, Some(_)) => Err(Error::NoMicrophone),
            (None, None) => Ok(None),
        };
        let (input, mic) = match opened {
            Ok(opened) => opened.unzip(),
            Err(e) if opts.mic_required => return Err(e),
            Err(e) => {
                eprintln!("cpal_duplex: going on without a microphone: {e}");
                (None, None)
            }
        };

        let mut render = make(rate);
        let mut buffer = mic.is_some().then(|| MicBuffer::new(mic_rx, rate as f32, MIC_RESERVE_S));
        let mut frames = [[0.0f32; CH]; MAX_FRAMES];
        let measured = stats.clone();
        let output = out_dev
            .build_output_stream(
                config(rate, 2, buffer_frames),
                move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    measured.output_latency.report(info.timestamp().playback.duration_since(info.timestamp().callback));
                    if let Some(buffer) = &mut buffer {
                        if measured.mic_relaxed.load(Relaxed) {
                            buffer.keep((RELAXED_RESERVE_S * rate as f32) as usize);
                        }
                        buffer.begin(data.len() / 2, measured.input_burst.load(Relaxed), &measured.mic_breaks);
                        measured.mic_reserve.store(buffer.reserve(), Relaxed);
                    }
                    for out in data.chunks_mut(2 * MAX_FRAMES) {
                        let mic = buffer.as_mut().map(|buffer| {
                            let frames = &mut frames[..out.len() / 2];
                            buffer.fill(frames);
                            frames.as_flattened()
                        });
                        render(mic, out);
                    }
                },
                on_error(&stats, "output"),
                None,
            )
            .map_err(Error::Output)?;
        output.play().map_err(Error::Output)?;

        Ok(Self {
            _output: output,
            _input: input,
            sample_rate: rate,
            mic,
            bluetooth,
            output: devices::output_name(&host, &out_dev),
            buffer_frames,
            stats,
        })
    }

    /// From the microphone to the ear as far as the devices tell, in ms.
    pub fn latency_ms(&self) -> f32 {
        let s = &self.stats;
        let reserve = if self.mic.is_some() { s.mic_reserve.load(Relaxed) } else { 0 };
        s.input_latency.ms() + 1000.0 * reserve as f32 / self.sample_rate as f32 + s.output_latency.ms()
    }
}
