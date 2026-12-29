//! What the analysis looks at: per hop of a take its onsets, chords and loudness, and how alike two spans are.

use crate::chord::Chromagram;
use crate::rhythm::Onsets;

/// Strums softer than this, relative to the loudest flux, are not the first one (noise, touching a string).
const FIRST_STRUM: f32 = 0.15;
/// The start of the window around an attack that shows the noise before it.
const NOISE_S: f32 = 0.0025;
/// The quietest tenth of the take is the noise floor; a strum is this many times louder.
const OVER_NOISE: f32 = 0.5;
pub const DECIMATE: usize = 4;
pub const HOP: usize = 128;
const FLUX_FRAME: usize = 512;
const CHROMA_FRAME: usize = 2048;

/// The take's attacks at 12 kHz: the absolute value with a fast rise and a slow fall.
pub fn envelope(take: &[f32]) -> Vec<f32> {
    let mut e = 0.0f32;
    take.chunks(DECIMATE)
        .map(|c| {
            let x = c.iter().map(|s| s.abs()).fold(0.0, f32::max);
            e = if x > e { x } else { e * 0.995 };
            e
        })
        .collect()
}

pub struct Features {
    pub flux: Vec<f32>,
    pub chroma: Vec<[f32; 12]>,
    pub energy: Vec<f32>,
    /// Smoothed absolute value at 12 kHz, for the fine alignment.
    pub envelope: Vec<f32>,
    /// Samples of the take per hop.
    pub hop: f32,
    /// Hops per minute.
    pub hops_per_min: f32,
}

pub fn features(take: &[f32], rate: f32) -> Features {
    // Half a frame of silence either side, so the first and last strums sit in the middle of a frame.
    let pad = vec![0.0f32; CHROMA_FRAME / 2];
    let low: Vec<f32> = pad
        .iter()
        .copied()
        .chain(take.chunks(DECIMATE).map(|c| c.iter().sum::<f32>() / c.len() as f32))
        .chain(pad.iter().copied())
        .collect();
    let mut onsets = Onsets::new(FLUX_FRAME);
    let mut chromagram = Chromagram::new(rate / DECIMATE as f32, CHROMA_FRAME);
    let hops = low.len().saturating_sub(CHROMA_FRAME) / HOP;
    let mut flux = Vec::with_capacity(hops);
    let mut chroma = Vec::with_capacity(hops);
    let mut energy = Vec::with_capacity(hops);
    let mut bass = [0.0; 12];
    for h in 0..hops {
        let at = h * HOP;
        // The flux frame is centred in the chroma frame, so both describe the same moment.
        let mid = at + (CHROMA_FRAME - FLUX_FRAME) / 2;
        let (f, _) = onsets.push(&low[mid..mid + FLUX_FRAME]);
        flux.push(f);
        let mut c = [0.0; 12];
        chromagram.compute(&low[at..at + CHROMA_FRAME], &mut c, &mut bass);
        let norm = c.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 {
            c.iter_mut().for_each(|x| *x /= norm);
        }
        chroma.push(c);
        energy.push((low[mid..mid + FLUX_FRAME].iter().map(|s| s * s).sum::<f32>() / FLUX_FRAME as f32).sqrt());
    }
    Features {
        flux,
        chroma,
        energy,
        envelope: envelope(take),
        hop: (HOP * DECIMATE) as f32,
        hops_per_min: 60.0 * rate / (HOP * DECIMATE) as f32,
    }
}

/// Sample of the take at the centre of hop `h`.
pub fn sample_of(h: f32) -> f32 {
    h * (HOP * DECIMATE) as f32
}

/// Normalized correlation of `x` with itself `lag` later, over `[from, to)`.
pub fn autocorr(x: &[f32], lag: usize, from: usize, to: usize) -> f32 {
    let to = to.min(x.len().saturating_sub(lag));
    if to <= from {
        return 0.0;
    }
    let (mut xy, mut xx, mut yy) = (0.0f32, 0.0f32, 0.0f32);
    for t in from..to {
        let (a, b) = (x[t], x[t + lag]);
        xy += a * b;
        xx += a * a;
        yy += b * b;
    }
    if xx <= 0.0 || yy <= 0.0 { 0.0 } else { xy / (xx * yy).sqrt() }
}

/// How well what was played `lag` hops apart matches: chroma (which chords) and flux (which rhythm), 0-1.
pub fn match_at(f: &Features, lag: usize, from: usize, to: usize) -> f32 {
    let rhythm = autocorr(&f.flux, lag, from, to).max(0.0);
    0.5 * chords_at(f, lag, from, to) + 0.5 * rhythm
}

/// How well the chords `lag` hops apart match, weighted by how loud both are, 0-1.
pub fn chords_at(f: &Features, lag: usize, from: usize, to: usize) -> f32 {
    let to = to.min(f.chroma.len().saturating_sub(lag));
    if to <= from {
        return 0.0;
    }
    let (mut sim, mut weight) = (0.0f32, 0.0f32);
    for t in from..to {
        let w = f.energy[t].min(f.energy[t + lag]);
        let c: f32 = f.chroma[t].iter().zip(&f.chroma[t + lag]).map(|(a, b)| a * b).sum();
        sim += w * c;
        weight += w;
    }
    if weight > 0.0 { sim / weight } else { 0.0 }
}

/// The first hop with a strum: its flux is a good part of the loudest, and it stands out of the noise floor.
pub fn first_strum(f: &Features) -> Option<usize> {
    let loudest = f.flux.iter().copied().fold(0.0, f32::max);
    if loudest <= 0.0 {
        return None;
    }
    let mut sorted = f.energy.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 2] * OVER_NOISE;
    // The energy frame covers a strum fully a few hops after its flux.
    (0..f.flux.len()).find(|&h| {
        f.flux[h] >= loudest * FIRST_STRUM && f.energy[h..(h + 6).min(f.energy.len())].iter().any(|&e| e >= floor)
    })
}

/// Moves `at` back to where the strum's attack begins: the last quiet sample within 30 ms before the peak.
pub fn snap_to_attack(take: &[f32], at: usize, rate: f32) -> usize {
    let w = (0.03 * rate) as usize;
    let from = at.saturating_sub(w);
    let to = (at + w).min(take.len());
    if to <= from {
        return at;
    }
    let loudest = |x: &[f32]| x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let peak = loudest(&take[from..to]);
    // Only a window that starts before the strum shows the noise; a take may begin with it.
    let noise = if at >= w { loudest(&take[from..(from + (NOISE_S * rate) as usize).min(to)]) } else { 0.0 };
    let quiet = (peak * 0.1).max(noise * 2.0);
    // The first sample of the window that rises above a tenth of the strum's peak, and above the noise before it.
    take[from..to].iter().position(|s| s.abs() >= quiet).map_or(at, |i| from + i)
}
