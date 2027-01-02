//! What the callbacks measure, for the UI.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use crate::mic_buffer::Breaks;

/// A microphone sample this loud counts as clipped.
pub const CLIPPED: f32 = 0.99;

/// How much a callback moves the reported latency: it settles within about a second.
const SMOOTH: f32 = 0.02;

/// Figures of a running `Duplex`.
#[derive(Default)]
pub struct Stats {
    /// Frames the microphone delivered since the start.
    pub input_frames: AtomicUsize,
    /// Largest input callback, in frames.
    pub input_burst: AtomicUsize,
    /// Set once a stream can't go on: the device is gone or the stream must be rebuilt.
    pub failed: AtomicBool,
    /// Microphone samples at full scale or above, since the start: the input clips before the app.
    pub input_clipped: AtomicUsize,
    /// The microphone lost samples and goes on outside Android's low latency mode: it is later now.
    pub mic_relaxed: AtomicBool,
    /// How often the microphone's reserve ran dry or was cut.
    pub mic_breaks: Breaks,
    /// How often the output ran dry since the start.
    pub output_breaks: AtomicUsize,
    /// Frames of microphone kept back, see `MicBuffer`.
    pub mic_reserve: AtomicUsize,
    /// Not every device tells: 0 ms then, or only its buffer.
    pub input_latency: Latency,
    /// From the callback to the speaker.
    pub output_latency: Latency,
}

/// A latency as the device reports it, smoothed.
#[derive(Default)]
pub struct Latency(AtomicU32);

impl Latency {
    /// 0 while nothing is reported.
    pub fn ms(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }

    /// Only from one thread, the callback's.
    pub fn report(&self, latency: Duration) {
        let (ms, before) = (latency.as_secs_f32() * 1000.0, self.ms());
        let next = if before == 0.0 { ms } else { before + SMOOTH * (ms - before) };
        self.0.store(next.to_bits(), Relaxed);
    }

    /// Nothing is reported any more: 0 at once, and the next report counts in full.
    pub fn clear(&self) {
        self.0.store(0, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latency_follows_a_change_but_not_a_single_outlier() {
        let latency = Latency::default();
        let report = |ms, times| (0..times).for_each(|_| latency.report(Duration::from_millis(ms)));
        report(180, 1);
        assert_eq!(latency.ms(), 180.0);
        report(400, 1);
        assert!(latency.ms() < 185.0);
        report(260, 300);
        assert!((latency.ms() - 260.0).abs() < 1.0);
        latency.clear();
        assert_eq!(latency.ms(), 0.0);
        report(90, 1);
        assert_eq!(latency.ms(), 90.0);
    }
}
