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
/// The two chords at home, on 0 and minor on 9, count most. The major chord on 4 leads to the relative minor, the one
/// on 2 is common there; the one on 10 is common in rock.
const MAJOR_FIT: [f32; 12] = [1.0, 0.0, 0.5, 0.0, 0.5, 0.85, 0.0, 0.85, 0.0, 0.0, 0.5, 0.0];
const MINOR_FIT: [f32; 12] = [0.0, 0.0, 0.85, 0.0, 0.85, 0.3, 0.0, 0.3, 0.0, 1.0, 0.0, 0.0];
/// Songs and loops mostly begin at home, and some end there: what the first and the last chord add to that key's fit.
const FIRST: f32 = 0.08;
const LAST: f32 = 0.03;
/// The same for a whole song, in frames, up to this many: a key change must still be found.
const HOME_FRAMES: usize = 200;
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
        let ends = ends(&chords[from..to]);
        keys.sort_by(|a, b| (b.score + ends[b.tonic]).total_cmp(&(a.score + ends[a.tonic])));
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
        let ends = ends(&here);
        // In a long part the path all but forgets where it begins and ends: here that counts again.
        let mut keys: Vec<Key> = (0..12).filter_map(|t| key(&here, t)).collect();
        let fit = |k: &Key| k.score + ends[k.tonic];
        keys.sort_by(|a, b| fit(b).total_cmp(&fit(a)));
        let least = fit(keys.first()?) - UNSURE;
        keys[1..].iter().all(|other| fit(other) <= least).then(|| keys.swap_remove(0))
    };
    let mut from = 0;
    let part = |p: &Chords| {
        let here = &path[from..from + p.0.len()];
        from += p.0.len();
        most(here).and_then(sure)
    };
    PartKeys { parts: parts.iter().map(part).collect(), main: most(&path).and_then(sure) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Third {
    Major,
    Minor,
    /// A power chord: its overtones sound like a major third, which nobody played.
    Open,
}
use Third::{Major, Minor, Open};

/// Its root and its third.
type Triad = (usize, Third);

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
        let all = (0..24).map(|t| (t % 12, if t < 12 { Major } else { Minor }));
        let fit = |(root, third)| similarity(&c, root, if third == Minor { Quality::Minor } else { Quality::Major });
        let ((root, third), score) = all.map(|t| (t, fit(t))).max_by(|a, b| a.1.total_cmp(&b.1))?;
        let third = if similarity(&c, root, Quality::Power) >= score { Open } else { third };
        (score >= CHORD).then_some((root, third))
    };
    Chords((0..chroma.len()).map(triad).collect())
}

fn fit((root, third): Triad, tonic: usize) -> f32 {
    let step = (root + 12 - tonic) % 12;
    match third {
        Major => MAJOR_FIT[step],
        Minor => MINOR_FIT[step],
        Open => MAJOR_FIT[step].max(MINOR_FIT[step]),
    }
}

/// Whether the major key on `tonic` or its relative minor is at home in this chord.
fn is_home((root, third): Triad, tonic: usize) -> bool {
    root == tonic && third != Minor || root == (tonic + 9) % 12 && third != Major
}

/// What the first and the last chord add to each major key.
fn ends(chords: &[Option<Triad>]) -> [f32; 12] {
    let mut heard = chords.iter().copied().flatten();
    let first = heard.next();
    let last = heard.next_back().or(first);
    let add = |chord: Option<Triad>, tonic, much| if chord.is_some_and(|c| is_home(c, tonic)) { much } else { 0.0 };
    std::array::from_fn(|tonic| add(first, tonic, FIRST) + add(last, tonic, LAST))
}

/// The major key of each frame that explains the chords best with few changes (Viterbi). Parts begin at `parts`.
fn path(chords: &[Option<Triad>], parts: &[usize]) -> Vec<usize> {
    let mut score = ends(chords).map(|at_home| at_home * chords.len().min(HOME_FRAMES) as f32);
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
    let is_major = |c: &Triad| c.0 == tonic && c.1 != Minor;
    // Its own chord, and the major chord that leads to it.
    let is_minor = |c: &Triad| c.0 == relative && c.1 != Major || *c == ((relative + 7) % 12, Major);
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
        let sample = |i: usize, (root, third): Triad| {
            let low = 48 + (root + up) % 12;
            let middle = match third {
                Major => 4,
                Minor => 3,
                Open => 12,
            };
            let notes = [low - 12, low, low + middle, low + 7];
            0.1 * notes.iter().map(|&n| note(n, i as f32 / RATE)).sum::<f32>()
        };
        chords.iter().flat_map(|&c| (0..2 * RATE as usize).map(move |i| sample(i, c))).collect()
    }

    const C: Triad = (0, Major);
    const F: Triad = (5, Major);
    const G: Triad = (7, Major);
    const E: Triad = (4, Major);
    const AM: Triad = (9, Minor);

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
    fn power_chords_and_the_chord_it_begins_with_tell_the_key() {
        let open = |roots: [usize; 4]| roots.map(|root| (root, Open)).repeat(2);
        let (d, em, a, bb) = ((2, Major), (4, Minor), (9, Major), (10, Major));
        for (name, song, major) in [
            ("E5 G5 A5 D5", open([4, 7, 9, 2]), "G"),
            ("E5 C5 G5 D5", open([4, 0, 7, 2]), "G"),
            ("A5 F5 G5 A5", open([9, 5, 7, 9]), "C"),
            ("Em G D A", [em, G, d, a].repeat(2), "G"),
            ("D G Em C", [d, G, em, C].repeat(2), "G"),
            ("G F C G", [G, F, C, G].repeat(2), "G"),
            ("C Bb F C", [C, bb, F, C].repeat(2), "C"),
            ("D G A D", [d, G, a, d].repeat(2), "D"),
        ] {
            let song = of_parts(&[chords(&play(&song, 0), RATE)]);
            assert_eq!(song.main.map(|k| k.major), Some(major), "{name}");
        }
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
        let song = of_parts(&[part(&[AM, (2, Major), AM, (2, Major)], 0)]);
        assert_eq!((tonics(&song), song.main), (vec![None], None));

        assert_eq!(of_parts(&[]), PartKeys { main: None, parts: vec![] });
        assert_eq!(tonics(&of_parts(&[chords(&vec![0.0; 5 * RATE as usize], RATE)])), [None]);
    }

    #[test]
    fn a_loop_keeps_its_key_however_often_it_is_played() {
        let once = chords(&play(&[C, (10, Major), F, C], 0), RATE);
        for times in [1, 2, 8, 16, 32] {
            let song = of_parts(&[Chords(once.0.repeat(times))]);
            assert_eq!(song.main.map(|k| k.major), Some("C"), "{times} times");
        }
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
