//! The fine cut of the last take: where exactly the loop begins and ends in it, chosen by ear and eye rather than in
//! whole bars. The take is kept whole; a cut only says which frames of it play.
//!
//! ```text
//!   record_trigger ──► TakeAudio (shared, never changed) ◄── FineCut: the loop in it now
//!                                                             plan   what another start and end would become
//!                                                             seam   how the end would run into the start
//!   Command::CutTake ──► record_trigger ──► LoopCommand::Place
//! ```

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use dsp::backing::Track;
use dsp::clock::BarClock;
use dsp::looper::seam_frames;
use dsp::repeat;

use crate::record_trigger::pass_part;

/// What `FineCut::seam` plays on each side of the seam.
const SEAM_EAR_S: f32 = 1.0;

/// A take as it was played.
pub(crate) struct TakeAudio {
    /// Interleaved.
    pub stereo: Vec<f32>,
    pub rate: f32,
    id: u64,
    strikes: OnceLock<Vec<usize>>,
}

impl TakeAudio {
    pub fn new(stereo: Vec<f32>, rate: f32) -> Self {
        static TAKES: AtomicU64 = AtomicU64::new(1);
        Self { stereo, rate, id: TAKES.fetch_add(1, Ordering::Relaxed), strikes: OnceLock::new() }
    }

    /// Looks for the strikes in `mono`, the same take; a second or two for a very long one.
    pub fn find_strikes(&self, mono: &[f32]) {
        self.strikes.get_or_init(|| repeat::strikes(mono, self.rate));
    }

    fn frames(&self) -> usize {
        self.stereo.len() / 2
    }
}

/// The loop as it is cut out of the take now.
#[derive(Clone)]
pub struct FineCut {
    pub(crate) take: Arc<TakeAudio>,
    /// Frame of the take the loop starts at.
    pub start: usize,
    /// In frames; of a loop that is not `free`, whole bars.
    pub len: usize,
    pub bpm: f32,
    pub beats_per_bar: u32,
    /// The only part: its length sets the tempo. Others keep whole bars, and only move.
    pub free: bool,
}

/// What a start and an end come to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub start: usize,
    pub len: usize,
    pub bars: u32,
    pub bpm: f32,
}

impl FineCut {
    pub fn rate(&self) -> f32 {
        self.take.rate
    }

    /// Tells this take from any other of this run of the app, for `Command::CutTake`.
    pub fn take_id(&self) -> u64 {
        self.take.id
    }

    /// The length of the whole take.
    pub fn frames(&self) -> usize {
        self.take.frames()
    }

    /// Frames at which strings were struck; empty until they are found, soon after the take.
    pub fn strikes(&self) -> &[usize] {
        self.take.strikes.get().map_or(&[], Vec::as_slice)
    }

    fn bar(&self, bpm: f32) -> usize {
        BarClock::new(self.rate(), bpm, self.beats_per_bar).samples_per_bar() as usize
    }

    /// The loop from frame `start` to `end`, if it can be played: a `free` one is that long and gets the tempo that
    /// makes it whole bars, any other the bars nearest to it. Rounded to whole bars, a loop may end after the take: the
    /// rest is silent.
    pub fn plan(&self, start: usize, end: usize) -> Option<Cut> {
        let last = if self.free { self.frames().max(self.start + self.len) } else { usize::MAX };
        if start >= end || start >= self.frames() || end > last {
            return None;
        }
        let bar = self.bar(self.bpm);
        let bars = ((end - start) as f64 / bar as f64).round().max(1.0) as usize;
        if !self.free {
            return Some(Cut { start, len: bars * bar, bars: bars as u32, bpm: self.bpm });
        }
        let len = end - start;
        let beats = bars as f64 * self.beats_per_bar as f64;
        let bpm = (60.0 * self.rate() as f64 * beats / len as f64) as f32;
        (BarClock::MIN_BPM..=BarClock::MAX_BPM).contains(&bpm).then_some(Cut { start, len, bars: bars as u32, bpm })
    }

    /// The loudest sample of each of `points` equal pieces between the frames `from` and `to`.
    pub fn wave(&self, from: usize, to: usize, points: usize) -> Vec<f32> {
        let to = to.min(self.frames()).max(from);
        let at = |i: usize| from + ((to - from) as u64 * i as u64 / points.max(1) as u64) as usize;
        let loudest = |i: usize| {
            let piece = self.take.stereo.get(2 * at(i)..2 * at(i + 1).max(at(i) + 1)).unwrap_or_default();
            piece.iter().fold(0.0f32, |m, s| m.max(s.abs()))
        };
        (0..points).map(loudest).collect()
    }

    /// The end of the loop from `start` to `end` and its start after it, joined as the looper joins them.
    pub(crate) fn seam(&self, start: usize, end: usize) -> Option<Box<Track>> {
        let c = self.plan(start, end)?;
        let frames = c.bars as usize * self.bar(c.bpm);
        let seam = seam_frames(self.rate()) as usize;
        let side = ((SEAM_EAR_S * self.rate()) as usize).min(frames);
        let part = |part| pass_part(&self.take.stereo, c.start, c.len, frames, seam, part);
        let (head, mut heard) = (part(0..side), part(frames - side..frames + seam));
        let after = heard.split_off(2 * side);
        heard.extend(head.iter().enumerate().map(|(i, s)| {
            let x = (i / 2) as f32 / seam as f32;
            if x < 1.0 { s * x + after[i] * (1.0 - x) } else { *s }
        }));
        let audio = heard.iter().map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect();
        Some(Box::new(Track { audio, sections: Box::default() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 8_000.0;

    /// 10 s that count up in the left channel, with a loop of two bars at 120 BPM from second 1.
    fn cut(free: bool) -> FineCut {
        let stereo = (0..80_000).flat_map(|i| [i as f32 / 80_000.0, 0.0]).collect();
        let take = Arc::new(TakeAudio::new(stereo, RATE));
        FineCut { take, start: 8_000, len: 32_000, bpm: 120.0, beats_per_bar: 4, free }
    }

    #[test]
    fn the_only_part_takes_its_tempo_from_the_cut() {
        let c = cut(true);
        let shorter = c.plan(8_000, 39_000).unwrap();
        assert_eq!((shorter.start, shorter.len, shorter.bars), (8_000, 31_000, 2));
        assert!((shorter.bpm - 120.0 * 32.0 / 31.0).abs() < 0.01, "{shorter:?}");
        let one = c.plan(8_000, 25_000).unwrap();
        assert_eq!((one.len, one.bars), (17_000, 1));
        assert_eq!(c.plan(8_000, 10_000), None, "faster than any tempo");
        for (start, end) in [(8_000, 8_000), (9_000, 8_000), (70_000, 80_001)] {
            assert_eq!(c.plan(start, end), None);
        }
    }

    #[test]
    fn other_parts_keep_whole_bars() {
        let c = cut(false).plan(8_100, 40_900).unwrap();
        assert_eq!(c, Cut { start: 8_100, len: 32_000, bars: 2, bpm: 120.0 });
        assert_eq!(cut(false).plan(100, 900).unwrap().bars, 1);
    }

    #[test]
    fn a_loop_may_end_after_the_take() {
        let other = cut(false);
        let c = other.plan(60_000, 80_000).unwrap();
        assert_eq!((c.start, c.len), (60_000, 16_000));
        let c = other.plan(50_000, 80_000).unwrap();
        assert_eq!((c.start, c.len), (50_000, 32_000), "rounded up past the end");
        assert_eq!(other.plan(c.start, c.start + c.len), Some(c), "what it came to is a cut too");
        assert_eq!(other.plan(80_000, 96_000), None, "nothing but silence");

        let only = FineCut { start: 50_000, ..cut(true) };
        assert_eq!(only.plan(50_000, 82_000).unwrap().len, 32_000, "as it is now");
        assert_eq!(only.plan(49_000, 82_000).unwrap().len, 33_000);
        assert_eq!(only.plan(50_000, 82_001), None);
        assert!(only.seam(50_000, 82_000).is_some());
    }

    #[test]
    fn the_wave_shows_the_loudest_of_each_piece() {
        let wave = cut(true).wave(0, 80_000, 4);
        for (i, w) in wave.iter().enumerate() {
            assert!((w - 0.25 * (i + 1) as f32).abs() < 0.001, "{wave:?}");
        }
        assert_eq!(cut(true).wave(10, 12, 4).len(), 4);
        assert!(cut(true).wave(90_000, 95_000, 3).iter().all(|&w| w == 0.0));
    }

    /// The seam is heard in the middle: from the end of the loop, blended over 5 ms, into its start.
    #[test]
    fn the_seam_runs_from_the_end_into_the_start() {
        let track = cut(true).seam(8_000, 40_000).unwrap();
        let at = |i: usize| (track.audio[2 * i] as f32 / i16::MAX as f32 * 80_000.0).round() as i32;
        assert_eq!(track.audio.len(), 2 * 16_000);
        assert!((at(0) - 32_000).abs() <= 3 && (at(7_999) - 39_999).abs() <= 3, "{} {}", at(0), at(7_999));
        assert!((at(8_000) - 40_000).abs() <= 3, "goes on past the end: {}", at(8_000));
        assert!((at(8_040) - 8_040).abs() <= 3 && (at(15_999) - 15_999).abs() <= 3);
    }
}
