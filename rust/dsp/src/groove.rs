//! The tempo and the meter of what is being played, from its first bars: for a metronome that joins in.
//!
//! ```text
//!   take ─► flux per hop ─► tempo   the beat after which the flux is most like itself, again and again
//!                           beats   the path through the strikes at that tempo: it may drift
//!                           meter   the beats that stand out: accents, new chords, the same rhythm again
//! ```
//!
//! Players start on the one: the first strike is the first beat of a bar. Runs off the audio thread: it allocates.

use song_parts::features::{Features, features, sample_of};

use crate::repeat::{first_strum, snap_to_attack};

pub const METERS: [u32; 6] = [2, 3, 4, 5, 6, 7];
/// Flux below this, relative to the loudest, is no strike.
const STRIKE: f32 = 0.12;
/// A peak this much weaker than one within so many hops is no strike either.
const FLUTTER: f32 = 0.4;
const NEAR: f32 = 60.0;
/// After a pause this long, and this many times the usual one between strikes, the player begins anew.
const PAUSE_S: f32 = 2.5;
const PAUSE: f32 = 1.5;
/// Beats, eighths and bars after which the flux is compared with itself, and what each counts.
const AGAIN: [(f32, f32); 7] = [(1.0, 1.0), (2.0, 1.0), (3.0, 0.7), (4.0, 1.0), (0.5, 0.5), (6.0, 0.4), (8.0, 0.6)];
/// How far off it may come again, relative to its distance.
const LOOSE: f32 = 0.02;
/// The tempo expected, and how many octaves around it.
const USUAL_BPM: f32 = 115.0;
const OCTAVES: f32 = 0.7;
/// What a beat of another length than the tempo's costs.
const TIGHT: f32 = 100.0;
/// Beats the tempo is taken from when the playing drifts, and how far one may then lie from a steady one, in beats.
const LATEST: usize = 9;
const STEADY: f32 = 0.06;
/// Beats that have to be heard before there is a guess.
const BEATS: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Groove {
    pub bpm: f32,
    pub beats_per_bar: u32,
    /// Sample of the take where a bar begins, at the first strike or before it, by the beats played last.
    pub start: usize,
}

/// The best guess; `None` until a few beats are played.
pub fn groove(take: &[f32], rate: f32, min_bpm: f32, max_bpm: f32) -> Option<Groove> {
    let f = features(take, rate);
    let first = first_strum(&f)?;
    let strikes = strikes(&f, first);
    let (from, last) = (strikes.first()?.0, strikes.last()?.0);
    let cut = (from as usize).saturating_sub(5);
    let flux = attacks(&f.flux[cut..]);
    let beat = tempo(&flux, f.hops_per_min, min_bpm, max_bpm).filter(|beat| last - from > (BEATS - 0.5) * beat)?;
    let beats: Vec<f32> = beats(&flux, beat, from - cut as f32).iter().map(|b| b + cut as f32).collect();
    let (at, beat) = steady(&beats);
    let beats_per_bar = meter(&f, beat, &beats);
    let bar = beat * beats_per_bar as f32;
    // The bar line at the first strike or the last one before it; the beats drift, so it need not be the first beat.
    let at = at + bar * ((from + 0.25 * beat - at) / bar).floor().max((-at / bar).ceil());
    let start = snap_to_attack(take, sample_of(at) as usize, rate);
    Some(Groove { bpm: f.hops_per_min / beat, beats_per_bar, start })
}

/// Looks at the first seconds again and again, until what they say holds, or for `SETTLED_S.1` at most.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settling {
    guess: Option<Groove>,
    /// Second since which the guess is the same.
    since: f32,
}

impl Settling {
    /// What a look at the first `seconds` of a take found; the groove to go by, once it is time.
    pub fn look(&mut self, found: Option<Groove>, seconds: f32, rate: f32) -> Option<Groove> {
        let g = found?;
        let same = |o: Groove| o.beats_per_bar == g.beats_per_bar && (o.bpm / g.bpm - 1.0).abs() < 0.03;
        if !self.guess.is_some_and(same) {
            self.since = seconds;
        }
        self.guess = Some(g);
        let played = seconds - g.start as f32 / rate;
        let bars = played * g.bpm / (60.0 * g.beats_per_bar as f32);
        let holds = played >= SETTLED_S.0 && seconds - self.since >= HELD_S && bars >= SETTLED_BARS;
        (holds || played >= SETTLED_S.1).then_some(g)
    }
}

/// Seconds played before a guess counts, and those after which it does in any case.
const SETTLED_S: (f32, f32) = (5.0, 9.0);
const SETTLED_BARS: f32 = 3.1;
const HELD_S: f32 = 2.0;

/// The peaks of the flux: when, in hops, and how strong.
fn strikes(f: &Features, first: usize) -> Vec<(f32, f32)> {
    let x = &f.flux;
    let floor = STRIKE * x.iter().copied().fold(0.0, f32::max);
    let mut found: Vec<(f32, f32)> = Vec::new();
    for h in first.max(1)..x.len().saturating_sub(1) {
        if x[h] < floor || x[h] < x[h - 1] || x[h] <= x[h + 1] {
            continue;
        }
        let bend = x[h - 1] - 2.0 * x[h] + x[h + 1];
        let at = h as f32 + if bend < 0.0 { 0.5 * (x[h - 1] - x[h + 1]) / bend } else { 0.0 };
        // The strings of one strum follow each other: they are one strike.
        match found.last_mut() {
            Some(last) if at - last.0 < 7.0 => {
                let sum = last.1 + x[h];
                *last = ((last.0 * last.1 + at * x[h]) / sum, last.1.max(x[h]));
            }
            _ => found.push((at, x[h])),
        }
    }
    // What rings on after a strike flutters.
    let all = found.clone();
    found.retain(|s| all.iter().all(|o| (o.0 - s.0).abs() > NEAR || s.1 > FLUTTER * o.1));
    let gaps: Vec<f32> = found.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let mut sorted = gaps.clone();
    sorted.sort_by(f32::total_cmp);
    let pause = (PAUSE_S / 60.0 * f.hops_per_min).max(PAUSE * sorted.get(gaps.len() / 2).copied().unwrap_or(0.0));
    let begin = gaps.iter().rposition(|&gap| gap > pause);
    found.drain(..begin.map_or(0, |i| i + 1));
    found
}

/// The flux as single bumps, one per strike, of about the same size throughout.
fn attacks(flux: &[f32]) -> Vec<f32> {
    let n = flux.len();
    let around = |x: &[f32], h: usize, reach: usize, weight: &dyn Fn(f32) -> f32| {
        let (mut sum, mut all) = (0.0, 0.0);
        for (k, x) in x.iter().enumerate().take(h + reach + 1).skip(h.saturating_sub(reach)) {
            let w = weight(k as f32 - h as f32);
            sum += w * x;
            all += w;
        }
        sum / all
    };
    let root: Vec<f32> = flux.iter().map(|x| x.max(0.0).sqrt()).collect();
    let smooth: Vec<f32> = (0..n).map(|h| around(&root, h, 6, &|d| (-0.125 * d * d).exp())).collect();
    let bumps: Vec<f32> = (0..n).map(|h| (smooth[h] - around(&smooth, h, 37, &|_| 1.0)).max(0.0)).collect();
    let mean = bumps.iter().sum::<f32>() / n as f32;
    let spread = (bumps.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n as f32).sqrt().max(1e-9);
    bumps.iter().map(|x| x / spread).collect()
}

/// Hops per beat.
fn tempo(x: &[f32], hops_per_min: f32, min_bpm: f32, max_bpm: f32) -> Option<f32> {
    let n = x.len();
    let reach = 0.7 * n as f32;
    let furthest = (reach * (1.0 + 2.0 * LOOSE)) as usize + 3;
    let own = x.iter().map(|x| x * x).sum::<f32>() / (1.15 * n as f32);
    // What few hops overlap says little.
    let alike: Vec<f32> = (0..furthest.min(n))
        .map(|lag| {
            x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f32>() / ((n - lag) as f32 + 0.15 * n as f32) / own
        })
        .collect();
    let again = |lag: f32| {
        let wide = (LOOSE * lag).max(1.0);
        let near = (lag - 2.0 * wide).round().max(0.0) as usize..=(lag + 2.0 * wide).round() as usize;
        let off = |l: usize| (-0.5 * ((l as f32 - lag) / wide).powi(2)).exp();
        near.filter_map(|l| Some(alike.get(l)? * off(l))).fold(0.0, f32::max)
    };
    let score = |beat: f32| {
        let octaves = (hops_per_min / beat / USUAL_BPM).log2() / OCTAVES;
        let sum: f32 = AGAIN.iter().filter(|(k, _)| k * beat < reach).map(|(k, w)| w * again(k * beat)).sum();
        sum * (-0.5 * octaves * octaves).exp()
    };
    let (lo, hi) = (hops_per_min / max_bpm, hops_per_min / min_bpm);
    let steps = ((hi / lo).ln() / 0.01) as usize;
    let beats = (0..=steps).map(|i| lo * (0.01 * i as f32).exp()).map(|beat| (score(beat), beat));
    beats.filter(|b| b.0 > 0.0).max_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
}

/// The hops of the beats, from the one at the first strike `first` on: the path that meets the strongest strikes with
/// steps close to `beat` (Ellis 2007).
fn beats(x: &[f32], beat: f32, first: f32) -> Vec<f32> {
    let n = x.len();
    let steps = (0.75 * beat) as usize..=(1.33 * beat) as usize;
    let costs: Vec<f32> = steps.clone().map(|s| TIGHT * (s as f32 / beat).ln().powi(2)).collect();
    let mut sum = x.to_vec();
    let mut before: Vec<Option<usize>> = vec![None; n];
    for h in 0..n {
        let ways = steps.clone().zip(&costs).filter(|(s, _)| *s <= h).map(|(s, cost)| (sum[h - s] - cost, h - s));
        if let Some((best, from)) = ways.max_by(|a, b| a.0.total_cmp(&b.0)).filter(|w| w.0 > 0.0) {
            sum[h] += best;
            before[h] = Some(from);
        }
    }
    let last = (n.saturating_sub(beat as usize)..n).max_by(|&a, &b| sum[a].total_cmp(&sum[b])).unwrap_or(0);
    let mut path: Vec<f32> = std::iter::successors(Some(last), |&h| before[h]).map(|h| h as f32).collect();
    let begin = path[path.len() - 1];
    path.extend((1..=((begin - first) / beat).round().max(0.0) as usize).map(|k| begin - k as f32 * beat));
    path.reverse();
    path
}

/// The steady beat through the beats played, or if they drift, through the latest: `(hop of beat 0, hops per beat)`.
fn steady(beats: &[f32]) -> (f32, f32) {
    let line = |skip: usize| {
        let n = (beats.len() - skip) as f32;
        let (mx, my) = (skip as f32 + 0.5 * (n - 1.0), beats[skip..].iter().sum::<f32>() / n);
        let (mut sxx, mut sxy) = (0.0, 0.0);
        for (k, y) in beats.iter().enumerate().skip(skip) {
            sxx += (k as f32 - mx).powi(2);
            sxy += (k as f32 - mx) * (y - my);
        }
        let beat = sxy / sxx.max(1e-6);
        (my - beat * mx, beat)
    };
    let (at, beat) = line(0);
    let off = beats.iter().enumerate().map(|(k, y)| (y - at - k as f32 * beat).powi(2)).sum::<f32>();
    if (off / beats.len() as f32).sqrt() < STEADY * beat {
        (at, beat)
    } else {
        line(beats.len().saturating_sub(LATEST))
    }
}

/// Beats per bar: 4, unless another count explains the accents and chord changes clearly better.
fn meter(f: &Features, beat: f32, all: &[f32]) -> u32 {
    let hops = f.flux.len();
    let at = |k: usize| all[k].max(0.0);
    let beats = all.iter().take_while(|&b| b + 0.6 * beat < hops as f32).count();
    let accent = |k: usize| {
        let (a, b) = ((at(k) - 4.0).max(0.0) as usize, (at(k) + 6.0) as usize);
        f.flux[a..b.min(hops)].iter().copied().fold(0.0, f32::max)
    };
    let sound = |k: usize| {
        let mut c = [0.0f32; 12];
        let (a, b) = ((at(k) + 0.3 * beat) as usize, (at(k) + 0.95 * beat) as usize);
        for h in &f.chroma[a.min(hops)..b.min(hops)] {
            c.iter_mut().zip(h).for_each(|(c, x)| *c += x);
        }
        let norm = c.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        c.map(|x| x / norm)
    };
    let accents: Vec<f32> = (0..beats).map(accent).collect();
    let sounds: Vec<[f32; 12]> = (0..beats).map(sound).collect();
    let alike = |a: &[f32; 12], b: &[f32; 12]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let changes: Vec<f32> = (1..beats).map(|k| 1.0 - alike(&sounds[k - 1], &sounds[k])).collect();
    let score = |n: u32| {
        let n = n as usize;
        let ones = |k: usize| k.is_multiple_of(n);
        let accent = stands_out(accents.iter().enumerate().map(|(k, &a)| (ones(k), a)));
        let change = stands_out(changes.iter().enumerate().map(|(i, &c)| (ones(i + 1), c)));
        // One more bar heard, one more reason to believe it.
        let heard = (beats.saturating_sub(1) / n) as f32;
        let sure = heard / (heard + 1.0);
        sure * (accent + change) + KNOWN[n - 2]
    };
    // Another meter needs its second bar.
    let best = METERS.iter().copied().filter(|&n| n == 4 || beats > 2 * n as usize - 1);
    best.max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(4)
}

/// How likely each of `METERS` is before anything is heard: every 4/4 looks like 2/4, and much like 6/4.
const KNOWN: [f32; 6] = [-0.4, 0.0, 0.7, -0.1, -0.3, -0.4];

/// How much the values marked are above the others: their correlation, -1 to 1.
fn stands_out(values: impl Iterator<Item = (bool, f32)> + Clone) -> f32 {
    let (mut n, mut sx, mut sy, mut sxx, mut sxy, mut syy) = (0.0f32, 0.0, 0.0, 0.0, 0.0, 0.0f32);
    for (on, y) in values {
        let x = f32::from(u8::from(on));
        n += 1.0;
        sx += x;
        sy += y;
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
    }
    let spread = (n * sxx - sx * sx) * (n * syy - sy * sy);
    if spread > 1e-9 { (n * sxy - sx * sy) / spread.sqrt() } else { 0.0 }
}
