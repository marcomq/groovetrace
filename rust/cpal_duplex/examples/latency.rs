//! What the default devices do at a buffer size: `cargo run --release --example latency -- [frames] [seconds]
//! [load]`. Plays silence; `load` is the share of each callback spent working, 0.0 to 1.0, 0 frames the platform's.

use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use cpal_duplex::{Duplex, Options};

fn main() -> cpal_duplex::Result<()> {
    let args: Vec<f32> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let arg = |k: usize, default| args.get(k).copied().unwrap_or(default);
    let (seconds, load) = (arg(1, 5.0), arg(2, 0.0));
    let mut opts = Options::default();
    if let Some(&frames) = args.first() {
        opts.buffer_frames = (frames > 0.0).then_some(frames as u32);
    }
    let make = |rate: u32| {
        move |_: Option<&[f32]>, out: &mut [f32]| {
            let busy = Duration::from_secs_f32(load * out.len() as f32 / 2.0 / rate as f32);
            let start = Instant::now();
            while start.elapsed() < busy {
                std::hint::spin_loop();
            }
            out.fill(0.0);
        }
    };
    let duplex = Duplex::start(&opts, make, |_| {})?;
    std::thread::sleep(Duration::from_secs_f32(seconds));
    let s = &duplex.stats;
    println!(
        "{} -> {}, {} Hz, buffer {:?}: {:.1} ms (in {:.1}, reserve {} frames, out {:.1}); \
         microphone gaps {} skips {}, output dropouts {}, failed {}",
        duplex.mic.as_ref().map_or("-", |m| &m.name),
        duplex.output,
        duplex.sample_rate,
        duplex.buffer_frames,
        duplex.latency_ms(),
        s.input_latency.ms(),
        s.mic_reserve.load(Relaxed),
        s.output_latency.ms(),
        s.mic_breaks.gaps.load(Relaxed),
        s.mic_breaks.skips.load(Relaxed),
        s.output_breaks.load(Relaxed),
        s.failed.load(Relaxed),
    );
    Ok(())
}
