//! The key of a song, from its chords: which major key and its relative minor they belong to, and which of the two
//! is at home. Both have the same notes, so that often stays open.

use crate::chord::{Chromagram, Quality, similarity};

/// Frames of 0.7 s at 12 kHz, six a second: the notes of a chord stand out of drums and passing notes.
const DECIMATE: usize = 4;
const FRAME: usize = 8192;
const HOP: usize = 2048;
/// Below this, what sounds is hardly a chord.
const CHORD: f32 = 0.7;
/// A key change must explain the chords better by this many frames, about 20 s: a long last chord is none.
const CHANGE: f32 = 120.0;
/// The same where a part of a song begins.
const PART_CHANGE: f32 = 30.0;
/// The first and the last chord count as this part of all.
const ENDS: f32 = 0.1;
/// A song whose second best key fits within this of the best may be in either.
const UNSURE: f32 = 0.03;
/// How well a chord fits a major key: major and minor triads by the semitones from the key's tonic to their root.
/// The major chord on 4 leads to the relative minor; the one on 10 is common in rock.
const MAJOR_FIT: [f32; 12] = [1.0, 0.0, 0.3, 0.0, 0.5, 1.0, 0.0, 1.0, 0.0, 0.0, 0.5, 0.0];
const MINOR_FIT: [f32; 12] = [0.0, 0.0, 1.0, 0.0, 1.0, 0.3, 0.0, 0.3, 0.0, 1.0, 0.0, 0.0];
const MAJOR: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MINOR: [&str; 12] = ["Cm", "C#m", "Dm", "D#m", "Em", "Fm", "F#m", "Gm", "G#m", "Am", "Bbm", "Bm"];

/// A major key and its relative minor.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "files", derive(serde::Serialize))]
pub struct Key {
    /// Pitch class of the major key, 0 is C.
    #[cfg_attr(feature = "files", serde(skip))]
    pub tonic: usize,
    pub major: &'static str,
    pub minor: &'static str,
    /// How well the chords fit, 0-1.
    pub score: f32,
    /// How much speaks for the minor key: 0 is major, 1 is minor, around 0.5 it is open.
    pub minor_share: f32,
}

/// A stretch of the song in one key.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "files", derive(serde::Serialize))]
pub struct KeySpan {
    pub start_s: f64,
    pub end_s: f64,
    /// The best one first.
    pub keys: Vec<Key>,
}

/// The keys of `take` one after another, each with up to `most` guesses; empty when there are no chords.
pub fn keys(take: &[f32], rate: f32, most: usize) -> Vec<KeySpan> {
    let Chords(chords) = chords(take, rate);
    let path = path(&chords, &[]);
    let seconds = |frame: usize| frame as f64 * (HOP * DECIMATE) as f64 / rate as f64;
    let mut spans = Vec::new();
    let mut from = 0;
    for same in path.chunk_by(|a, b| a == b) {
        let to = from + same.len();
        let end_s = if to == path.len() { take.len() as f64 / rate as f64 } else { seconds(to) };
        let mut keys: Vec<Key> = (0..12).filter_map(|tonic| key(&chords[from..to], tonic)).collect();
        keys.sort_by(|a, b| b.score.total_cmp(&a.score));
        keys.truncate(most);
        if !keys.is_empty() {
            spans.push(KeySpan { start_s: seconds(from), end_s, keys });
        }
        from = to;
    }
    spans
}

/// The keys of the parts of a song, `None` where another key fits about as well.
#[derive(Debug, Clone, PartialEq)]
pub struct PartKeys {
    /// The key of most of the song.
    pub main: Option<Key>,
    pub parts: Vec<Option<Key>>,
}

/// The keys of a song from its `parts` one after another: a short part keeps the key around it.
pub fn of_parts(parts: &[Chords]) -> PartKeys {
    let mut all: Vec<Option<Triad>> = Vec::new();
    let mut begins = Vec::new();
    for p in parts {
        begins.push(all.len());
        all.extend(&p.0);
    }
    let path = path(&all, &begins);
    let most = |path: &[usize]| {
        let count = |tonic: usize| path.iter().filter(|&&t| t == tonic).count();
        (0..12).max_by_key(|&tonic| count(tonic)).filter(|_| !path.is_empty())
    };
    let sure = |tonic: usize| {
        let here: Vec<Option<Triad>> =
            all.iter().zip(&path).filter(|&(_, t)| *t == tonic).map(|(chord, _)| *chord).collect();
        let best = key(&here, tonic)?;
        let others = (0..12).filter(|&t| t != tonic).filter_map(|t| key(&here, t));
        others.into_iter().all(|other| best.score - other.score >= UNSURE).then_some(best)
    };
    let mut from = 0;
    let part = |p: &Chords| {
        let here = &path[from..from + p.0.len()];
        from += p.0.len();
        most(here).and_then(sure)
    };
    PartKeys { parts: parts.iter().map(part).collect(), main: most(&path).and_then(sure) }
}

/// Root and whether it is minor.
type Triad = (usize, bool);

/// The triad of each frame, `None` where there is none.
#[derive(Debug, Clone)]
pub struct Chords(Vec<Option<Triad>>);

/// The chords of `take`, in mono.
pub fn chords(take: &[f32], rate: f32) -> Chords {
    let mut low: Vec<f32> = take.chunks(DECIMATE).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    low.resize(low.len().max(FRAME), 0.0);
    let mut chromagram = Chromagram::new(rate / DECIMATE as f32, FRAME);
    let mut bass = [0.0; 12];
    let chroma: Vec<[f32; 12]> = low
        .windows(FRAME)
        .step_by(HOP)
        .map(|frame| {
            let mut c = [0.0; 12];
            chromagram.compute(frame, &mut c, &mut bass);
            c
        })
        .collect();
    let triad = |i: usize| {
        let near = &chroma[i.saturating_sub(1)..(i + 2).min(chroma.len())];
        let c = std::array::from_fn(|pc| near.iter().map(|c| c[pc]).sum());
        let all = (0..24).map(|t| (t % 12, t >= 12));
        let fit = |(root, minor)| similarity(&c, root, if minor { Quality::Minor } else { Quality::Major });
        let (best, score) = all.map(|t| (t, fit(t))).max_by(|a, b| a.1.total_cmp(&b.1))?;
        (score >= CHORD).then_some(best)
    };
    Chords((0..chroma.len()).map(triad).collect())
}

fn fit((root, minor): Triad, tonic: usize) -> f32 {
    (if minor { MINOR_FIT } else { MAJOR_FIT })[(root + 12 - tonic) % 12]
}

/// The major key of each frame that explains the chords best with few changes (Viterbi). Parts begin at `parts`.
fn path(chords: &[Option<Triad>], parts: &[usize]) -> Vec<usize> {
    let mut score = [0.0f32; 12];
    let mut came_from = Vec::with_capacity(chords.len());
    let best = |score: &[f32; 12]| (0..12).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(0);
    for (i, chord) in chords.iter().enumerate() {
        let change = if parts.contains(&i) { PART_CHANGE } else { CHANGE };
        let top = best(&score);
        let from: [usize; 12] = std::array::from_fn(|key| if score[top] - change > score[key] { top } else { key });
        let next = |key: usize| {
            let kept = if from[key] == key { score[key] } else { score[top] - change };
            kept + chord.map_or(0.0, |c| fit(c, key))
        };
        score = std::array::from_fn(next);
        came_from.push(from);
    }
    let mut key = best(&score);
    let mut path: Vec<usize> = came_from
        .iter()
        .rev()
        .map(|from| {
            let here = key;
            key = from[here];
            here
        })
        .collect();
    path.reverse();
    path
}

/// The key pair of the major key on `tonic`, for these chords.
fn key(chords: &[Option<Triad>], tonic: usize) -> Option<Key> {
    let heard: Vec<Triad> = chords.iter().copied().flatten().collect();
    let (first, last) = (*heard.first()?, *heard.last()?);
    let count = heard.len() as f32;
    let relative = (tonic + 9) % 12;
    let is_major = |c: &Triad| *c == (tonic, false);
    // Its own chord, and the major chord that leads to it.
    let is_minor = |c: &Triad| *c == (relative, true) || *c == ((relative + 7) % 12, false);
    let share = |is: &dyn Fn(&Triad) -> bool| {
        let ends = [first, last].iter().filter(|c| is(c)).count() as f32;
        heard.iter().filter(|c| is(c)).count() as f32 / count + ENDS * ends
    };
    let (major, minor) = (share(&is_major), share(&is_minor));
    Some(Key {
        tonic,
        major: MAJOR[tonic],
        minor: MINOR[relative],
        score: heard.iter().map(|&c| fit(c, tonic)).sum::<f32>() / count,
        minor_share: if major + minor > 0.0 { minor / (major + minor) } else { 0.5 },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// Two seconds of each triad, its notes with overtones, `up` semitones higher.
    fn play(chords: &[Triad], up: usize) -> Vec<f32> {
        let note = |midi: usize, t: f32| {
            let phase = std::f32::consts::TAU * 440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0) * t;
            (1..5).map(|h| (phase * h as f32).sin() * 0.5f32.powi(h)).sum::<f32>()
        };
        let sample = |i: usize, (root, minor): Triad| {
            let low = 48 + (root + up) % 12;
            let notes = [low - 12, low, low + if minor { 3 } else { 4 }, low + 7];
            0.1 * notes.iter().map(|&n| note(n, i as f32 / RATE)).sum::<f32>()
        };
        chords.iter().flat_map(|&c| (0..2 * RATE as usize).map(move |i| sample(i, c))).collect()
    }

    const C: Triad = (0, false);
    const F: Triad = (5, false);
    const G: Triad = (7, false);
    const E: Triad = (4, false);
    const AM: Triad = (9, true);

    fn only(take: &[f32]) -> Key {
        let spans = keys(take, RATE, 1);
        assert_eq!(spans.len(), 1, "{spans:?}");
        spans[0].keys[0].clone()
    }

    #[test]
    fn four_chords_give_the_key_wherever_they_are() {
        for up in 0..12 {
            let key = only(&play(&[C, G, AM, F], up));
            assert_eq!((key.major, key.minor), (MAJOR[up], MINOR[(up + 9) % 12]), "{key:?}");
            assert!(key.score > 0.9, "{key:?}");
        }
    }

    #[test]
    fn the_chord_at_home_tells_major_from_minor() {
        let major = only(&play(&[C, F, G, C, AM, F, G, C], 0));
        let minor = only(&play(&[AM, F, C, E, AM, F, E, AM], 0));
        let open = only(&play(&[AM, F, C, G, AM, F, G, C], 0));
        assert_eq!([major.major, minor.major, open.major], ["C"; 3]);
        assert!(major.minor_share < 0.3, "{major:?}");
        assert!(minor.minor_share > 0.7, "{minor:?}");
        assert!((0.4..=0.6).contains(&open.minor_share), "{open:?}");
    }

    #[test]
    fn a_key_change_is_found_and_a_long_last_chord_is_none() {
        let first = [C, G, AM, F].repeat(5);
        let mut song = play(&first, 0);
        let mut held = song.clone();
        song.extend(play(&first, 4));
        let spans = keys(&song, RATE, 1);
        let found: Vec<_> = spans.iter().map(|s| s.keys[0].major).collect();
        assert_eq!(found, ["C", "E"], "{spans:?}");
        assert!((spans[1].start_s - 40.0).abs() < 3.0 && spans[0].end_s == spans[1].start_s, "{spans:?}");
        assert_eq!(spans[1].end_s, 80.0);

        held.extend(play(&[C; 5], 9));
        assert_eq!(only(&held).major, "C");
    }

    #[test]
    fn each_part_has_its_key_and_an_unsure_one_has_none() {
        let part = |triads: &[Triad], up| chords(&play(triads, up), RATE);
        let long = [C, G, AM, F].repeat(5);
        let tonics = |song: &PartKeys| song.parts.iter().map(|k| k.as_ref().map(|k| k.tonic)).collect::<Vec<_>>();
        // The second part alone would be in G.
        let song = of_parts(&[part(&long, 0), part(&[C, G], 7), part(&long, 0), part(&long, 4)]);
        assert_eq!(tonics(&song), [Some(0), Some(0), Some(0), Some(4)]);
        assert_eq!(song.main.map(|k| k.tonic), Some(0));

        // Two fifths apart, and C between them would fit both a little.
        let song = of_parts(&[part(&[G, C, AM, F], 7), part(&[G, C, AM, F], 5)].map(|p| Chords(p.0.repeat(4))));
        assert_eq!(tonics(&song), [Some(7), Some(5)]);

        // In C and in G alike.
        let song = of_parts(&[part(&[C, G, C, G], 0)]);
        assert_eq!((tonics(&song), song.main), (vec![None], None));

        assert_eq!(of_parts(&[]), PartKeys { main: None, parts: vec![] });
        assert_eq!(tonics(&of_parts(&[chords(&vec![0.0; 5 * RATE as usize], RATE)])), [None]);
    }

    #[test]
    fn without_chords_there_is_no_key() {
        assert_eq!(keys(&[], RATE, 3), []);
        assert_eq!(keys(&vec![0.0; 5 * RATE as usize], RATE, 3), []);
        let mut x = 1u32;
        let mut noise = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x as f32 / u32::MAX as f32 - 0.5
        };
        let noise: Vec<f32> = (0..5 * RATE as usize).map(|_| noise()).collect();
        assert_eq!(keys(&noise, RATE, 3), []);
    }
}
