//! Makes a part longer or shorter at the same pitch (WSOLA): overlapping pieces of the audio are laid closer or
//! further apart, each taken from where it best continues the one before.

/// By how much `fit` may change the speed: further away attacks land beside their place, and `replay` does better.
pub const MOST: f64 = 0.08;

/// How much of the source after the cut to keep for overlap and the loop seam.
pub fn tail(seam: usize) -> usize {
    2 * seam + REACH
}

/// Up to 2% change in playback speed, use tape speed. Compare integer frame counts so both
/// directions include their exact boundary, even when the ratio is not exactly representable.
fn tape_speed(from: usize, to: usize) -> bool {
    from.abs_diff(to) <= to / 50
}

/// Fit an imported section to its bars. Unlike a loop replay the source continues past the cut.
pub fn fit(stereo: &[f32], from: usize, to: usize, seam: usize) -> Vec<f32> {
    if !tape_speed(from, to) {
        return stretch(stereo, from, to, to + seam);
    }
    let samples = 2 * (to + seam);
    let mut out = if from == to {
        stereo[..samples.min(stereo.len())].to_vec()
    } else {
        super::linear(stereo, from as u32, to as u32)
    };
    out.resize(samples, 0.0);
    out
}

/// Frames of a piece, half of which overlaps the next: about 85 ms.
const PIECE: usize = 4096;
const HOP: usize = PIECE / 2;
/// How far from its place a piece may be taken: a period of the low E string.
const REACH: usize = 600;
/// Pieces are compared at every 4th frame and place.
const STEP: usize = 4;

/// `length` frames of `stereo`, of which `from` frames are played in the time of `to`.
fn stretch(stereo: &[f32], from: usize, to: usize, length: usize) -> Vec<f32> {
    let frames = stereo.len() / 2;
    let mut out = vec![0.0; 2 * length];
    let mut at = 0;
    for start in (0..length).step_by(HOP) {
        if start > 0 {
            at = best_place(stereo, at + HOP, (start as f64 * from as f64 / to as f64) as usize);
        }
        for i in 0..PIECE.min(length - start).min(frames.saturating_sub(at)) {
            let fade = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / PIECE as f32).cos();
            // Nothing overlaps the beginning of the first piece.
            let gain = if start == 0 && i < HOP { 1.0 } else { fade };
            for side in 0..2 {
                out[2 * (start + i) + side] += gain * stereo[2 * (at + i) + side];
            }
        }
    }
    out
}

/// The place within `REACH` of `near` where the audio is most like it is at `next`. Both channels are compared:
/// their sum is silent where they are opposite.
fn best_place(stereo: &[f32], next: usize, near: usize) -> usize {
    let piece = |at: usize| stereo.as_chunks::<2>().0.get(at..).unwrap_or_default().iter().take(HOP).step_by(STEP);
    let alike = |at: usize| {
        let dot: f32 = piece(next).zip(piece(at)).map(|(a, b)| a[0] * b[0] + a[1] * b[1]).sum();
        dot / piece(at).map(|[l, r]| l * l + r * r).sum::<f32>().sqrt().max(1e-6)
    };
    let places = (near.saturating_sub(REACH)..=near + REACH).step_by(STEP);
    let (mut best, mut most) = (near, alike(near));
    for (at, a) in places.map(|at| (at, alike(at))) {
        if a > most {
            (best, most) = (at, a);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    #[test]
    fn tape_speed_includes_exactly_two_percent() {
        for from in [980, 1000, 1020] {
            assert!(tape_speed(from, 1000));
        }
        for from in [979, 1021] {
            assert!(!tape_speed(from, 1000));
        }
    }

    #[test]
    fn unchanged_sections_keep_the_following_audio_and_pad_only_a_missing_tail() {
        let stereo = [0.1, -0.1, 0.2, -0.2, 0.3, -0.3];
        assert_eq!(fit(&stereo, 1, 1, 1), stereo[..4]);
        assert_eq!(fit(&stereo, 2, 2, 2), [0.1, -0.1, 0.2, -0.2, 0.3, -0.3, 0.0, 0.0]);
    }

    #[test]
    fn a_part_gets_longer_or_shorter_at_the_same_pitch_and_level() {
        let tone = |i: usize| 0.5 * (TAU * 110.0 * i as f32 / 48_000.0).sin();
        let stereo: Vec<f32> = (0..110_000).flat_map(|i| [tone(i), 0.5 * tone(i)]).collect();
        for to in [93_000, 100_000, 107_000] {
            let out = fit(&stereo, 100_000, to, 0);
            let left: Vec<f32> = out.iter().copied().step_by(2).collect();
            let periods = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
            let hertz = periods * 48_000.0 / to as f32;
            assert!((hertz - 110.0).abs() < 0.7, "{hertz} Hz at {to}");
            let mut peaks = left.as_chunks::<2000>().0.iter().map(|c| c.iter().copied().fold(0.0, f32::max));
            assert!(peaks.all(|p| (p - 0.5).abs() < 0.03), "the level changes at {to}");
            assert!(out.as_chunks::<2>().0.iter().all(|[l, r]| (0.5 * l - r).abs() < 1e-4));
        }
    }

    #[test]
    fn opposite_channels_keep_their_level() {
        let tone = |i: usize| 0.5 * (TAU * 110.0 * i as f32 / 48_000.0).sin();
        let stereo: Vec<f32> = (0..110_000).flat_map(|i| [tone(i), -tone(i)]).collect();
        let out = fit(&stereo, 100_000, 105_000, 0);
        let left: Vec<f32> = out.iter().copied().step_by(2).collect();
        // Little more than a period, to see the level between the middles of the pieces too.
        let mut peaks = left.as_chunks::<500>().0.iter().map(|c| c.iter().copied().fold(0.0, f32::max));
        assert!(peaks.all(|p| (p - 0.5).abs() < 0.03), "the level changes");
    }
}
