//! Another tempo at the same pitch (WSOLA): a loop is cut into short grains, which go on from each other as long as
//! they are near their place in the new tempo, and else jump to the spot near it that fits on best.
//!
//! ```text
//! loop   ├──1──┤▒├──2──┤▒├──3──┤ + seam        ▒ left out (faster) or played twice (slower)
//! out    ├──1──┼──2──┼──3──┤ + seam            each joint a crossfade of `JOIN_S`
//! ```

pub mod section;

use std::f64::consts::PI;

/// Interleaved stereo from one sample rate to another, by linear interpolation.
pub fn linear(stereo: &[f32], from: u32, to: u32) -> Vec<f32> {
    let frames = stereo.len() / 2;
    let out = (frames as u64 * to as u64 / from.max(1) as u64) as usize;
    let step = from as f64 / to.max(1) as f64;
    let at = |f: usize, ch: usize| stereo.get(2 * f.min(frames.saturating_sub(1)) + ch).copied().unwrap_or(0.0);
    let mut v = Vec::with_capacity(2 * out);
    for i in 0..out {
        let x = i as f64 * step;
        let (f, t) = (x as usize, (x.fract()) as f32);
        for ch in 0..2 {
            v.push(at(f, ch) * (1.0 - t) + at(f + 1, ch) * t);
        }
    }
    v
}

const GRAIN_S: f64 = 0.05;
/// Longer than a cycle of the low E, so that the joint is found by the lowest string too.
const JOIN_S: f64 = 0.015;
/// A grain may lie this far from its place: half a cycle of the low E at least.
const OFF_S: f64 = 0.007;
/// The search looks at every so many frames first.
const COARSE: usize = 4;

/// `loop_frames` of interleaved stereo as `frames`, at the pitch it has. What follows the loop in `stereo`, its seam,
/// follows it in the result too, `seam` frames of it.
pub fn stretch(stereo: &[f32], loop_frames: usize, frames: usize, seam: usize, rate: f32) -> Vec<f32> {
    let there = stereo.len() / 2;
    let n = |s: f64| ((s * rate as f64) as usize).max(1);
    let (join, off) = (n(JOIN_S), n(OFF_S));
    let fine = stereo.as_chunks::<2>().0;
    let mean = |c: &[[f32; 2]]| [0, 1].map(|ch| c.iter().map(|f| f[ch]).sum::<f32>() / COARSE as f32);
    let fit = Fit { coarse: fine.chunks(COARSE).map(mean).collect(), fine, join };
    let grains = (frames as f64 / n(GRAIN_S) as f64).round().max(1.0) as usize;
    let begin = |k: usize| k * frames / grains;
    let ratio = loop_frames as f64 / frames.max(1) as f64;

    let mut out = vec![0.0; 2 * (frames + seam)];
    // Where the loop's frame 0 would lie for the grain that plays, as (frame of the loop) - (frame of `out`).
    let mut shift = 0isize;
    for k in 0..grains {
        let (from, to) = (begin(k), if k + 1 == grains { frames + seam } else { begin(k + 1) });
        let old = shift;
        if k > 0 {
            let going_on = from as isize + shift;
            shift = if k + 1 == grains {
                // The last one runs into the seam as the loop does.
                loop_frames as isize - frames as isize
            } else {
                let half = (to - from) as f64 / 2.0;
                let place = ((from as f64 + half) * ratio - half).max(0.0) as isize;
                let last = there.saturating_sub(join) as isize;
                let near = |at: isize| at.clamp(0, last) as usize;
                if (going_on - place).unsigned_abs() <= off {
                    going_on - from as isize
                } else {
                    let (lo, hi) = (near(place - off as isize), near(place + off as isize));
                    fit.best(near(going_on), lo, hi) as isize - from as isize
                }
            };
        }
        let at = |i: usize, shift: isize, ch: usize| {
            let f = usize::try_from(i as isize + shift).unwrap_or(0);
            stereo.get(2 * f + ch).copied().unwrap_or(0.0)
        };
        for i in from..to {
            let x = if old == shift { 1.0 } else { ((i - from) as f32 / join as f32).min(1.0) };
            for ch in 0..2 {
                out[2 * i + ch] = at(i, shift, ch) * x + if x < 1.0 { at(i, old, ch) * (1.0 - x) } else { 0.0 };
            }
        }
    }
    out
}

/// Zero crossings of the resampling filter on either side, and the places between two frames it is known for.
const CROSSINGS: f64 = 16.0;
const PHASES: usize = 2048;

/// As `stretch`, but `semitones` higher: stretched to more frames than wanted, and those played faster.
pub fn replay(stereo: &[f32], loop_frames: usize, frames: usize, seam: usize, semitones: i32, rate: f32) -> Vec<f32> {
    if semitones == 0 {
        return stretch(stereo, loop_frames, frames, seam, rate);
    }
    let speed = 2f64.powf(semitones as f64 / 12.0);
    let long = ((frames as f64 * speed).round() as usize).max(1);
    // The seam for the filter to read, and what a joint near the end still takes from the grain before it.
    let after = (seam as f64 * speed + CROSSINGS * speed.max(1.0) + (JOIN_S + OFF_S) * rate as f64) as usize + 2;
    let round = go_on(stereo, loop_frames, seam, after);
    resample(&stretch(&round, loop_frames, long, after, rate), long, frames, frames + seam)
}

/// The loop, its seam as it fades into the next pass, and as much of that pass as makes `after` frames.
fn go_on(stereo: &[f32], loop_frames: usize, seam: usize, after: usize) -> Vec<f32> {
    let mut v = stereo[..stereo.len().min(2 * loop_frames)].to_vec();
    v.resize(2 * loop_frames, 0.0);
    for i in 0..2 * after {
        let next = v[i % (2 * loop_frames)];
        let x = ((i / 2) as f32 / seam.max(1) as f32).min(1.0);
        let old = stereo.get(2 * loop_frames + i).copied().unwrap_or(next);
        v.push(if x < 1.0 { old * (1.0 - x) + next * x } else { next });
    }
    v
}

/// The first `out` frames of `stereo` when its first `from` frames are played in the time of `to`, by windowed sinc;
/// before its start lies the end of those `from`.
fn resample(stereo: &[f32], from: usize, to: usize, out: usize) -> Vec<f32> {
    let step = from as f64 / to.max(1) as f64;
    let cutoff = step.recip().min(1.0);
    let half = (CROSSINGS / cutoff).ceil() as usize;
    let taps = 2 * half;
    let table: Vec<f32> = (0..PHASES)
        .flat_map(|p| {
            let row = (0..taps).map(|t| {
                let x = t as f64 + 1.0 - half as f64 - p as f64 / PHASES as f64;
                let window = 0.5 + 0.5 * (PI * x / half as f64).clamp(-PI, PI).cos();
                let angle = PI * x * cutoff;
                window * cutoff * if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle }
            });
            let row: Vec<f64> = row.collect();
            let sum: f64 = row.iter().sum();
            row.into_iter().map(move |v| (v / sum) as f32)
        })
        .collect();
    let v = stereo.as_chunks::<2>().0;
    let frame = |at: isize| {
        let at = if at < 0 { at + from as isize } else { at };
        usize::try_from(at).ok().and_then(|at| v.get(at)).copied().unwrap_or([0.0; 2])
    };
    let mut result = Vec::with_capacity(2 * out);
    for i in 0..out {
        let place = (i as f64 * step * PHASES as f64).round() as usize;
        let (at, phase) = (place / PHASES, place % PHASES);
        let first = at as isize + 1 - half as isize;
        let filter = &table[phase * taps..(phase + 1) * taps];
        let (mut a, mut b) = (0.0, 0.0);
        let mut add = |g: f32, f: [f32; 2]| (a, b) = (a + g * f[0], b + g * f[1]);
        match usize::try_from(first).ok().and_then(|first| v.get(first..first + taps)) {
            Some(near) => filter.iter().zip(near).for_each(|(&g, &f)| add(g, f)),
            None => filter.iter().enumerate().for_each(|(t, &g)| add(g, frame(first + t as isize))),
        }
        result.extend([a, b]);
    }
    result
}

/// Both channels are compared: their sum is silent where they are opposite.
struct Fit<'a> {
    fine: &'a [[f32; 2]],
    /// `fine`, averaged over every `COARSE` frames.
    coarse: Vec<[f32; 2]>,
    join: usize,
}

impl Fit<'_> {
    /// The frame of `lo..=hi` from which the audio is most like that from `going_on` on.
    fn best(&self, going_on: usize, lo: usize, hi: usize) -> usize {
        let c = COARSE;
        let rough = c * most_alike(&self.coarse, going_on / c, lo / c, hi / c, self.join / c);
        let rough = (rough + going_on % c).clamp(lo, hi);
        most_alike(self.fine, going_on, rough.saturating_sub(c).max(lo), (rough + c).min(hi), self.join)
    }
}

fn most_alike(v: &[[f32; 2]], like: usize, lo: usize, hi: usize, n: usize) -> usize {
    let part = |at: usize| &v[at.min(v.len())..(at + n).min(v.len())];
    let wanted = part(like);
    let score = |at: usize| {
        let (dot, power) = wanted
            .iter()
            .zip(part(at))
            .fold((0.0, 1e-9), |(d, p), (a, b)| (d + a[0] * b[0] + a[1] * b[1], p + b[0] * b[0] + b[1] * b[1]));
        dot / power.sqrt()
    };
    let mut best = (f32::MIN, lo);
    for at in lo..=hi {
        let s = score(at);
        if s > best.0 {
            best = (s, at);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    const RATE: f32 = 48_000.0;
    const SEAM: usize = 240;

    fn stereo(frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        (0..frames).flat_map(|i| [f(i), -f(i)]).collect()
    }

    fn left(v: &[f32]) -> Vec<f32> {
        v.iter().step_by(2).copied().collect()
    }

    #[test]
    fn the_same_tempo_changes_nothing() {
        let x = stereo(48_000 + SEAM, |i| (i as f32 * 0.37).sin() * 0.3);
        assert_eq!(stretch(&x, 48_000, 48_000, SEAM, RATE), x);
    }

    /// A pure tone is predicted from its last two samples; what is left over is a click.
    #[test]
    fn a_tone_keeps_its_pitch_and_has_no_clicks() {
        for hz in [82.4, 110.0, 329.6] {
            let w = TAU * hz / RATE;
            // Whole cycles, as a loop that fits.
            let cycles = (2.0 * hz).round();
            let frames = (cycles * RATE / hz) as usize;
            let x = stereo(frames + SEAM, |i| 0.5 * (w * i as f32).sin());
            for tempo in [0.7, 0.93, 1.07, 1.25, 1.6] {
                let want = (frames as f32 / tempo) as usize;
                let v = stretch(&x, frames, want, SEAM, RATE);
                assert_eq!(v.len(), 2 * (want + SEAM));
                let v = left(&v);
                let jump = v.windows(3).map(|s| (s[2] - 2.0 * w.cos() * s[1] + s[0]).abs()).fold(0.0, f32::max);
                assert!(jump < 0.004, "{hz} Hz at {tempo}: {jump}");
                let crossings = v[..want].windows(2).filter(|s| s[0] < 0.0 && s[1] >= 0.0).count() as f32;
                let heard = crossings * RATE / want as f32;
                assert!((heard / hz - 1.0).abs() < 0.02, "{hz} Hz at {tempo}: {heard}");
            }
        }
    }

    #[test]
    fn a_tone_moves_by_semitones_and_goes_round_without_clicks() {
        for (hz, semitones) in [(110.0f32, 2), (110.0, -5), (196.0, 5), (196.0, 12), (220.0, -12), (329.6, 7)] {
            let cycles = (2.0 * hz).round();
            let frames = (cycles * RATE / hz) as usize;
            let w = TAU * cycles / frames as f32;
            let x = stereo(frames + SEAM, |i| 0.5 * (w * i as f32).sin());
            for tempo in [0.6, 1.0, 1.7] {
                let want = (frames as f32 / tempo) as usize;
                let v = left(&replay(&x, frames, want, SEAM, semitones, RATE));
                assert_eq!(v.len(), want + SEAM);
                let moved = hz * 2f32.powf(semitones as f32 / 12.0);
                let what = format!("{hz} Hz by {semitones} at {tempo}");
                let crossings = v[..want].windows(2).filter(|s| s[0] < 0.0 && s[1] >= 0.0).count() as f32;
                let heard = crossings * RATE / want as f32;
                assert!((heard / moved - 1.0).abs() < 0.02, "{what}: {heard} instead of {moved}");
                let joint = (0..SEAM).map(|i| {
                    let x = i as f32 / SEAM as f32;
                    v[i] * x + v[want + i] * (1.0 - x)
                });
                let round: Vec<f32> =
                    v[..want].iter().copied().chain(joint).chain(v[SEAM..2000].iter().copied()).collect();
                let step = 0.5 * TAU * moved / RATE;
                let jump = round.windows(2).skip(100).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
                assert!(jump < 1.6 * step + 0.002, "{what}: a step of {jump}, the tone's are {step}");
                assert!(v[100..].iter().all(|s| s.abs() < 0.6), "{what}");
            }
        }
    }

    #[test]
    fn beats_land_on_the_beats_of_the_new_tempo() {
        let beat = 28_800; // 100 BPM
        let pluck = |i: usize| {
            let t = (i % beat) as f32 / RATE;
            0.6 * (-12.0 * t).exp() * (TAU * 196.0 * t).sin()
        };
        let x = stereo(8 * beat + SEAM, pluck);
        for bpm in [80.0, 110.0, 130.0] {
            let new = (60.0 * RATE / bpm) as usize;
            let v = left(&stretch(&x, 8 * beat, 8 * new, SEAM, RATE));
            for k in 1..8 {
                let near = k * new - new / 4..k * new + new / 4;
                let loud = |i: usize| v[i..i + 480].iter().map(|s| s * s).sum::<f32>();
                let rise = near
                    .step_by(48)
                    .max_by(|&a, &b| (loud(a) / (loud(a - 480) + 0.1)).total_cmp(&(loud(b) / (loud(b - 480) + 0.1))));
                let ms = (rise.unwrap() as f32 - (k * new) as f32) * 1000.0 / RATE;
                assert!(ms.abs() < 20.0, "beat {k} at {bpm} BPM: {ms} ms");
            }
        }
    }

    #[test]
    fn it_ends_as_the_loop_does() {
        let x = stereo(48_000 + SEAM, |i| i as f32);
        let v = stretch(&x, 48_000, 40_000, SEAM, RATE);
        assert_eq!(v[0], 0.0);
        assert_eq!(v[2 * 40_000..], x[2 * 48_000..], "the seam");
    }
}
