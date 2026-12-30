//! Strikes of the player while a loudspeaker plays into the microphone. What comes out is known: an adaptive filter
//! (NLMS) learns how the microphone hears it, and only what is left without it can be a strike.
//! Made for the audio thread; runs at half the rate, where the picks still are.

use crate::filter::{Biquad, OnePole};
use crate::strike::{PICK_HZ, Strikes};

const STEP: usize = 2;
const HIGH_HZ: f32 = 10_000.0;
/// The room the filter knows, and how much of it lies before the measured delay, which is a few ms off.
const ROOM_S: f32 = 0.05;
const LEAD_S: f32 = 0.008;
/// What came out is kept so long: the largest delay.
const KEPT_S: f32 = 1.5;
const LEARN: f32 = 0.1;
/// How much slower while the player is louder than the loudspeaker: that tells nothing about the room.
const DOUBT: f32 = 3.0;
/// So much of the power taken away has to be left for a strike: the filter is not perfect.
const LEFT: f32 = 0.3;
/// Below this mean power there is nothing to learn from.
const SILENT: f32 = 1e-8;
/// It has to hear so much of the loudspeaker before it can tell.
const LEARNED_S: f32 = 1.0;

/// The noise of the picks at half the rate.
struct Band {
    low: Biquad,
    pick: OnePole,
    phase: usize,
}

impl Band {
    fn new(rate: f32) -> Self {
        let mut pick = OnePole::new();
        pick.set_cutoff(rate, PICK_HZ);
        Self { low: Biquad::lowpass(rate, HIGH_HZ, std::f32::consts::FRAC_1_SQRT_2), pick, phase: 0 }
    }

    fn push(&mut self, x: f32) -> Option<f32> {
        let y = self.low.process(self.pick.highpass(x));
        self.phase = (self.phase + 1) % STEP;
        (self.phase == 0).then_some(y)
    }
}

pub struct Bleed {
    rate: f32,
    out: Band,
    mic: Band,
    /// What came out, a ring; `written` in all.
    played: Box<[f32]>,
    written: u64,
    heard: u64,
    /// The newest `taps` of `played` as the filter needs them, the latest first.
    span: Box<[f32]>,
    room: Box<[f32]>,
    learned: u32,
    strikes: Strikes,
    /// The power left and the power taken away lately.
    powers: [f32; 2],
    fade: f32,
    /// The usual power of `span`, and whether it missed something.
    usual: f32,
    stale: bool,
}

impl Bleed {
    /// `clicks`: the metronome's tones, which are no strikes.
    pub fn new(rate: f32, clicks: [f32; 2]) -> Self {
        let low = rate / STEP as f32;
        let taps = (ROOM_S * low) as usize;
        Self {
            rate: low,
            out: Band::new(rate),
            mic: Band::new(rate),
            played: vec![0.0; (KEPT_S * low) as usize].into(),
            written: 0,
            heard: 0,
            span: vec![0.0; taps].into(),
            room: vec![0.0; taps].into(),
            learned: 0,
            strikes: Strikes::new(low, clicks),
            powers: [0.0; 2],
            usual: 0.0,
            stale: true,
            fade: 1.0 - (-1.0 / (0.01 * low)).exp(),
        }
    }

    /// What comes out, after everything else; the same frames as `heard` got, in blocks of any size.
    pub fn played(&mut self, left: &[f32], right: &[f32]) {
        for (l, r) in left.iter().zip(right) {
            if let Some(y) = self.out.push(0.5 * (l + r)) {
                self.played[(self.written % self.played.len() as u64) as usize] = y;
                self.written += 1;
            }
        }
    }

    /// The next frame of the microphone, which hears what was played `delay` frames before. Whether the player
    /// struck `sure_frames` ago; that is only looked for while something `sounds`.
    pub fn heard(&mut self, mic: f32, delay: u64, sounds: bool) -> bool {
        let Some(mic) = self.mic.push(mic) else { return false };
        let lead = (LEAD_S * self.rate) as u64;
        let at = (self.heard + lead).checked_sub(delay / STEP as u64);
        self.heard += 1;
        if !sounds {
            self.stale = true;
            return false;
        }
        if std::mem::take(&mut self.stale) {
            for back in 1..self.span.len() {
                self.span[back] = self.played_at(at.and_then(|at| at.checked_sub(back as u64)));
            }
        } else {
            self.span.copy_within(..self.span.len() - 1, 1);
        }
        self.span[0] = self.played_at(at);
        let power = dot(&self.span, &self.span);
        self.usual += (power - self.usual) / self.rate;
        let theirs = dot(&self.room, &self.span);
        let left = mic - theirs;
        let knows = self.learned > (LEARNED_S * self.rate) as u32;
        let plays = power > SILENT * self.span.len() as f32;
        if plays {
            let [others, known] = self.powers;
            let sure = if knows { known / (known + DOUBT * others + f32::MIN_POSITIVE) } else { 1.0 };
            let by = LEARN * sure * left / (power + self.usual);
            self.room.iter_mut().zip(&self.span).for_each(|(w, x)| *w += by * x);
            self.learned = self.learned.saturating_add(1);
        }
        for (p, now) in self.powers.iter_mut().zip([left, theirs]) {
            *p += self.fade * (now * now - *p);
        }
        self.strikes.push_sure_pick(left) && (knows || !plays) && self.powers[0] > LEFT * self.powers[1]
    }

    /// Nothing where nothing was played yet, or too long ago.
    fn played_at(&self, at: Option<u64>) -> f32 {
        let kept = self.played.len() as u64;
        at.filter(|&at| at < self.written && at + kept > self.written)
            .map_or(0.0, |at| self.played[(at % kept) as usize])
    }

    pub fn sure_frames(&self) -> u64 {
        self.strikes.sure_frames() * STEP as u64
    }
}

/// Eight sums side by side, which the compiler turns into vector instructions.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    let sums = a.iter().zip(b).fold([0.0f32; 8], |s, (a, b)| std::array::from_fn(|i| s[i] + a[i] * b[i]));
    rest + sums.iter().sum::<f32>()
}
