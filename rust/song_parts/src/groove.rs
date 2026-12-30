//! The tempo and the meter of what is being played, from its first bars: for a metronome that joins in.
//!
//! ```text
//!   take ─► flux per hop ─► tempo   the beat after which the flux is most like itself, again and again
//!                           beats   the path through the strikes at that tempo: it may drift
//!                           meter   the beats that stand out: accents, new chords, the same rhythm again
//! ```
//!
//! Players start on the one: the first strike is the first beat of a bar. Runs off the audio thread: it allocates.

use crate::features::{Features, features, first_strum, sample_of, snap_to_attack};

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
/// Tempos this close are one guess, and how many meters are given for each.
const SAME: f32 = 0.03;
const MOST_METERS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Groove {
    pub bpm: f32,
    pub beats_per_bar: u32,
    /// Sample of the take where a bar begins, at the first strike or before it, by the beats played last.
    pub start: usize,
}

/// One tempo the playing may have, with its likeliest meters.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "files", derive(serde::Serialize))]
pub struct Guess {
    pub bpm: f32,
    /// Against the best guess, which has 1. No probability.
    pub score: f32,
    /// Where a bar of the first of `meters` begins.
    pub start_s: f32,
    pub meters: Vec<Meter>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "files", derive(serde::Serialize))]
pub struct Meter {
    pub beats_per_bar: u32,
    /// Higher is likelier, to compare within one tempo; may be below 0.
    pub score: f32,
}

/// What is struck, from the first strike after the last pause.
struct Played {
    flux: Vec<f32>,
    /// The hop `flux` begins at, and those of the first and the last strike.
    cut: usize,
    from: f32,
    last: f32,
}

impl Played {
    fn new(f: &Features) -> Option<Self> {
        let strikes = strikes(f, first_strum(f)?);
        let (from, last) = (strikes.first()?.0, strikes.last()?.0);
        let cut = (from as usize).saturating_sub(5);
        Some(Self { flux: attacks(&f.flux[cut..]), cut, from, last })
    }

    /// Hops per beat and score, the best first; none before a few beats are played.
    fn tempos(&self, hops_per_min: f32, min_bpm: f32, max_bpm: f32) -> Vec<(f32, f32)> {
        let mut found = tempos(&self.flux, hops_per_min, min_bpm, max_bpm);
        if found.first().is_some_and(|best| self.last - self.from <= (BEATS - 0.5) * best.0) {
            found.clear();
        }
        found
    }

    /// The beats at a tempo of about `beat`, in hops of the take.
    fn beats(&self, beat: f32) -> Vec<f32> {
        beats(&self.flux, beat, self.from - self.cut as f32).iter().map(|b| b + self.cut as f32).collect()
    }

    /// The bar line at the first strike or the last one before it; the beats drift, so it need not be the first beat.
    fn bar_line(&self, at: f32, beat: f32, beats_per_bar: u32) -> f32 {
        let bar = beat * beats_per_bar as f32;
        at + bar * ((self.from + 0.25 * beat - at) / bar).floor().max((-at / bar).ceil())
    }
}

/// The best guess; `None` until a few beats are played.
pub fn groove(take: &[f32], rate: f32, min_bpm: f32, max_bpm: f32) -> Option<Groove> {
    let f = features(take, rate);
    let played = Played::new(&f)?;
    let beats = played.beats(played.tempos(f.hops_per_min, min_bpm, max_bpm).first()?.0);
    let (at, beat) = steady(&beats);
    let beats_per_bar = meters(&f, beat, &beats)[0].beats_per_bar;
    let start = snap_to_attack(take, sample_of(played.bar_line(at, beat, beats_per_bar)) as usize, rate);
    Some(Groove { bpm: f.hops_per_min / beat, beats_per_bar, start })
}

/// Hops per beat, as `groove` finds them.
pub fn beat(f: &Features, min_bpm: f32, max_bpm: f32) -> Option<f32> {
    let played = Played::new(f)?;
    let best = played.tempos(f.hops_per_min, min_bpm, max_bpm).first()?.0;
    Some(steady(&played.beats(best)).1)
}

/// Up to `most` tempos in hops per beat, the best first, and how likely each is against that one: over the whole take,
/// while `groove` goes by the latest beats when the player drifts.
pub fn likely_beats(f: &Features, min_bpm: f32, max_bpm: f32, most: usize) -> Vec<(f32, f32)> {
    let Some(played) = Played::new(f) else { return Vec::new() };
    let tempos = played.tempos(f.hops_per_min, min_bpm, max_bpm);
    let best = tempos.first().map_or(1.0, |t| t.1);
    tempos.iter().take(most).map(|&(beat, score)| (beat, score / best)).collect()
}

/// Up to `most` tempos it may be, the best first: that of `groove`, then often the half, the double or the dotted one.
pub fn guesses(take: &[f32], rate: f32, min_bpm: f32, max_bpm: f32, most: usize) -> Vec<Guess> {
    let f = features(take, rate);
    let Some(played) = Played::new(&f) else { return Vec::new() };
    let tempos = played.tempos(f.hops_per_min, min_bpm, max_bpm);
    let best = tempos.first().map_or(1.0, |t| t.1);
    let mut found: Vec<Guess> = Vec::new();
    for (beat, score) in tempos {
        if found.len() == most {
            break;
        }
        let beats = played.beats(beat);
        let (at, beat) = steady(&beats);
        let bpm = f.hops_per_min / beat;
        if found.iter().any(|g| (g.bpm / bpm - 1.0).abs() < SAME) {
            continue;
        }
        let mut meters = meters(&f, beat, &beats);
        meters.truncate(MOST_METERS);
        let line = played.bar_line(at, beat, meters[0].beats_per_bar);
        let start_s = snap_to_attack(take, sample_of(line) as usize, rate) as f32 / rate;
        found.push(Guess { bpm, score: score / best, start_s, meters });
    }
    found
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

/// Hops per beat and score of every tempo likelier than those beside it, the best first.
fn tempos(x: &[f32], hops_per_min: f32, min_bpm: f32, max_bpm: f32) -> Vec<(f32, f32)> {
    if !(min_bpm > 0.0 && min_bpm.is_finite() && max_bpm.is_finite()) {
        return Vec::new();
    }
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
    let all: Vec<(f32, f32)> =
        (0..=steps).map(|i| lo * (0.01 * i as f32).exp()).map(|beat| (beat, score(beat))).collect();
    let peak = |&i: &usize| {
        all[i].1 > 0.0 && (i == 0 || all[i].1 >= all[i - 1].1) && all.get(i + 1).is_none_or(|next| all[i].1 > next.1)
    };
    let mut peaks: Vec<(f32, f32)> = (0..all.len()).filter(peak).map(|i| all[i]).collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    peaks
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

/// The meters, the likeliest first: 4, unless another count explains the accents and chord changes clearly better.
fn meters(f: &Features, beat: f32, all: &[f32]) -> Vec<Meter> {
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
    let heard = METERS.iter().copied().filter(|&n| n == 4 || beats > 2 * n as usize - 1);
    let mut found: Vec<Meter> = heard.map(|n| Meter { beats_per_bar: n, score: score(n) }).collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    found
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
