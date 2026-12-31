//! How well length, tempo and key are found in GuitarSet: 180 accompaniments by six guitarists, as recorded and as
//! a phone would hear them. Fails when it is worse than it was. `./build.sh guitarset` loads the takes and runs it.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use dsp::repeat::{Search, analyse};
use song_parts::key;

type Error = Box<dyn std::error::Error + Send + Sync>;

const TEMPO: std::ops::RangeInclusive<f32> = 80.0..=160.0;
/// Found so far, studio and phone: a change that finds fewer has to say why.
const LEAST: [(&str, [usize; 2]); 3] = [("12 bars", [33, 31]), ("16 bars", [99, 98]), ("key", [126, 118])];

struct Take {
    name: String,
    bpm: f32,
    beats_per_bar: u32,
    bars: u32,
    start_s: f32,
    end_s: f32,
    /// Pitch class of the major key, or of the relative one.
    major: usize,
}

impl Take {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        let mut next = || fields.next();
        Some(Self {
            name: next()?.into(),
            bpm: next()?.parse().ok()?,
            beats_per_bar: next()?.parse().ok()?,
            bars: next()?.parse().ok()?,
            start_s: next()?.parse().ok()?,
            end_s: next()?.parse().ok()?,
            major: major_of(next()?)?,
        })
    }
}

/// Of a key as "Eb:major" or "C:minor".
fn major_of(key: &str) -> Option<usize> {
    let (tonic, mode) = key.split_once(':')?;
    let natural = [9, 11, 0, 2, 4, 5, 7][tonic.bytes().next()?.checked_sub(b'A')? as usize % 7];
    let sharp = match &tonic[1..] {
        "b" => 11,
        "#" => 1,
        _ => 0,
    };
    Some((natural + sharp + if mode.starts_with("min") { 3 } else { 0 }) % 12)
}

fn noise(mut seed: u32) -> impl FnMut() -> f32 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// `x` in a room, through a small microphone that distorts, with noise.
fn by_phone(x: &[f32], rate: f32, seed: u32) -> Vec<f32> {
    let mut noise = noise(seed);
    let echoes: Vec<(usize, f32)> = (0..60)
        .map(|k| {
            let late = 0.004 + 0.005 * k as f32 + 0.004 * (noise() + 1.0);
            let sign = if noise() > 0.0 { 1.0 } else { -1.0 };
            ((late * rate) as usize, 0.35 * (-late / 0.12).exp() * sign)
        })
        .collect();
    let peak = x.iter().fold(1e-9f32, |m, v| m.max(v.abs()));
    let pole = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
    let (low, high) = (pole(200.0), pole(5000.0));
    let mut state = [0.0f32; 3];
    let hear = |i: usize| {
        let room: f32 = echoes.iter().filter(|e| i >= e.0).map(|&(late, gain)| gain * x[i - late]).sum();
        let mut y = (x[i] + room) / peak;
        for rumble in &mut state[..2] {
            *rumble += low * (y - *rumble);
            y -= *rumble;
        }
        state[2] += high * (y - state[2]);
        0.3 * (2.0 * state[2]).tanh() + 0.004 * noise()
    };
    (0..x.len()).map(hear).collect()
}

/// Whether the length, played a bit more than twice, and the key are found.
fn judge(take: &Take, sound: &[f32], rate: f32) -> (bool, bool) {
    let frame = |s: f32| ((s * rate) as usize).min(sound.len());
    let once = &sound[frame(take.start_s)..frame(take.end_s)];
    let after = (0.75 * rate) as usize;
    let mut played = vec![0.0; (0.5 * rate) as usize];
    played.extend(once.iter().cycle().take((once.len() as f32 * 2.1) as usize + after));
    // Two passes that are the same to the last bit never happen.
    played.iter_mut().enumerate().for_each(|(i, x)| *x += ((i * 7919) % 997) as f32 * 1e-6);
    let search =
        Search { beats_per_bar: take.beats_per_bar, min_bpm: *TEMPO.start(), max_bpm: *TEMPO.end(), repeats: true };
    let found = analyse(&played, rate, played.len() - after, &search);
    let length = found.is_some_and(|found| {
        let best = found.best();
        best.bars == take.bars && (best.len as f32 / once.len() as f32 - 1.0).abs() < 0.03
    });
    let key = key::of_parts(&[key::chords(sound, rate)]).main;
    (length, key.is_some_and(|k| k.tonic == take.major))
}

fn run(folder: &Path) -> Result<bool, Error> {
    let truth = std::fs::read_to_string(folder.join("truth.tsv"))?;
    let takes: Vec<Take> = truth.lines().map(Take::parse).collect::<Option<_>>().ok_or("truth.tsv is damaged")?;
    // What was looked for → found and all, studio and phone.
    let results = Mutex::new(BTreeMap::<String, ([usize; 2], usize)>::new());
    let next = AtomicUsize::new(0);
    let work = || -> Result<(), Error> {
        loop {
            let at = next.fetch_add(1, Relaxed);
            let Some(take) = takes.get(at) else { return Ok(()) };
            let (rate, stereo) = song_parts::read_wav(&folder.join("wav").join(format!("{}.wav", take.name)))?;
            let studio: Vec<f32> = stereo.as_chunks::<2>().0.iter().map(|[l, r]| 0.5 * (l + r)).collect();
            let phone = by_phone(&studio, rate as f32, at as u32 * 9 + 1);
            let judged = [&studio, &phone].map(|sound| judge(take, sound, rate as f32));
            let mut results = results.lock().unwrap_or_else(|e| e.into_inner());
            let mut count = |what: String, found: [bool; 2]| {
                let entry = results.entry(what).or_default();
                entry.0 = std::array::from_fn(|i| entry.0[i] + usize::from(found[i]));
                entry.1 += 1;
            };
            let beyond = if TEMPO.contains(&take.bpm) { "" } else { ", beyond the tempos of the settings" };
            count(format!("{} bars{beyond}", take.bars), judged.map(|j| j.0));
            count("key".into(), judged.map(|j| j.1));
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().try_for_each(|w| w.join().unwrap_or_else(|_| Err("a take can't be analysed".into())))
    })?;
    let results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    println!("{:50} studio  phone  of", "found");
    for (what, ([studio, phone], all)) in &results {
        println!("{what:50} {studio:6} {phone:6} {all:3}");
    }
    let mut good = true;
    for (what, least) in LEAST {
        let found = results.get(what).map_or([0; 2], |r| r.0);
        if found.iter().zip(least).any(|(&found, least)| found < least) {
            eprintln!("{what}: {found:?} are fewer than the {least:?} so far");
            good = false;
        }
    }
    Ok(good)
}

fn main() -> ExitCode {
    let Some(folder) = std::env::args_os().nth(1) else {
        eprintln!("usage: guitarset FOLDER, made by prepare.py");
        return ExitCode::FAILURE;
    };
    match run(Path::new(&folder)) {
        Ok(true) => println!("GuitarSet: ok"),
        Ok(false) => return ExitCode::FAILURE,
        Err(e) => {
            eprintln!("guitarset: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
