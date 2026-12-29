//! `song_parts song.mp3`: the parts of a song on the command line, as a table, as JSON, or as locators in Live.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use song_parts::groove::{Guess, guesses};
use song_parts::key::{Key, KeySpan, keys};
use song_parts::{Part, Parts, ableton};

const RATE: u32 = 48_000;
/// Wide enough for the half and the double of a usual tempo.
const BPM: (f32, f32) = (50.0, 200.0);
const GUESSES: usize = 5;
const KEYS: usize = 3;

/// Finds the parts of a song: verse, chorus, bridge, ... The names are guesses; the same name is the same part.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Args {
    /// The song, a .wav or .mp3 file
    song: PathBuf,
    /// Beats in a bar
    #[arg(long, value_name = "N", default_value_t = 4, value_parser = clap::value_parser!(u32).range(2..=12))]
    meter: u32,
    /// Only the tempo and the meter, as several guesses with scores; a few bars are enough
    #[arg(long, conflicts_with_all = ["meter", "set"])]
    beat: bool,
    /// Only the key: a major key and its relative minor, as several guesses with scores, anew where the key changes
    #[arg(long, conflicts_with_all = ["beat", "meter", "set"])]
    key: bool,
    /// JSON instead of a table
    #[arg(long)]
    json: bool,
    /// Copies this Ableton Live Set and gives the copy a locator for every part
    #[arg(long = "als", value_name = "SET")]
    set: Option<PathBuf>,
    /// The copy; without it "<SET> parts.als" beside the set, where Live finds the recordings
    #[arg(long, value_name = "FILE", requires = "set")]
    out: Option<PathBuf>,
    /// Where the song begins in the set's arrangement
    #[arg(long = "at", value_name = "SECONDS", default_value_t = 0.0, value_parser = seconds, requires = "set")]
    at_s: f64,
}

fn seconds(text: &str) -> Result<f64, String> {
    let at = text.parse().ok().filter(|s: &f64| s.is_finite() && *s >= 0.0);
    at.ok_or("not a number of seconds from 0".into())
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("song_parts: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    let stereo = song_parts::decode(&args.song, RATE).map_err(|e| format!("{}: {e}", args.song.display()))?;
    let mono = || -> Vec<f32> { stereo.as_chunks::<2>().0.iter().map(|[l, r]| 0.5 * (l + r)).collect() };
    if args.key {
        let found = keys(&mono(), RATE as f32, KEYS);
        if found.is_empty() {
            return Err("no chords were found".into());
        }
        if args.json {
            println!("{}", serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?);
        } else {
            print!("{}", found.iter().map(key_row).collect::<String>());
        }
        return Ok(());
    }
    if args.beat {
        let found = guesses(&mono(), RATE as f32, BPM.0, BPM.1, GUESSES);
        if found.is_empty() {
            return Err("no beat was found".into());
        }
        if args.json {
            println!("{}", serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?);
        } else {
            print!("{}", found.iter().map(guess).collect::<String>());
        }
        return Ok(());
    }
    let found = song_parts::find(&stereo, RATE, args.meter).ok_or("no steady beat was found in this song")?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?);
    } else {
        print!("{}", table(&found));
    }
    if let Some(set) = args.set {
        let copy = || {
            let mut name = set.file_stem().unwrap_or_default().to_owned();
            name.push(" parts.als");
            set.with_file_name(name)
        };
        let out = args.out.unwrap_or_else(copy);
        ableton::add_locators(&set, &out, &args.song, &found.parts, args.at_s).map_err(|e| e.to_string())?;
        eprintln!("Written: {}", out.display());
    }
    Ok(())
}

fn guess(g: &Guess) -> String {
    let meters: Vec<String> = g.meters.iter().map(|m| format!("{} ({:.2})", m.beats_per_bar, m.score)).collect();
    let meters = meters.join(", ");
    format!("{:6.1} BPM ({:.2})  a bar begins at {:.2} s  beats in a bar: {meters}\n", g.bpm, g.score, g.start_s)
}

fn clock(s: f64) -> String {
    let tenths = (s * 10.0).round() as u32;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

fn key_row(span: &KeySpan) -> String {
    let guess = |k: &Key| {
        let home = match k.minor_share {
            ..0.4 => format!("rather {}", k.major),
            0.6.. => format!("rather {}", k.minor),
            _ => "either".into(),
        };
        format!("{} / {}, {home} ({:.2})", k.major, k.minor, k.score)
    };
    let keys: Vec<String> = span.keys.iter().map(guess).collect();
    format!("{:>7} - {:>6}  {}\n", clock(span.start_s), clock(span.end_s), keys.join("   or "))
}

fn table(found: &Parts) -> String {
    let row = |(i, p): (usize, &Part)| {
        let again = if found.parts[..i].iter().any(|o| o.name == p.name) { "  (again)" } else { "" };
        format!("{:>7} - {:>6}  {:>3} bars  {}{again}\n", clock(p.start_s), clock(p.end_s), p.bars, p.name)
    };
    let rows: String = found.parts.iter().enumerate().map(row).collect();
    format!("{:.1} BPM, {} beats in a bar\n{rows}", found.bpm, found.beats_per_bar)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Args, clap::Error> {
        Args::try_parse_from(["song_parts"].iter().chain(args))
    }

    #[test]
    fn options_and_the_song_come_in_any_order() {
        let args = parsed(&["--als", "a.als", "--meter", "3", "My Song.mp3", "--at", "1.5"]).unwrap();
        assert_eq!((args.song, args.set), ("My Song.mp3".into(), Some("a.als".into())));
        assert_eq!((args.meter, args.at_s, args.json), (3, 1.5, false));
        for wrong in [
            &[][..],
            &["--meter", "1", "a"],
            &["a", "b"],
            &["a", "--nope"],
            &["a", "--at", "2"],
            &["a", "--als"],
            &["a", "--beat", "--meter", "3"],
            &["a", "--key", "--beat"],
            &["a", "--als", "s", "--at", "inf"],
        ] {
            assert!(parsed(wrong).is_err(), "{wrong:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_name_need_not_be_utf8() {
        let name: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(b"Gr\xfcn.mp3".to_vec());
        let args = Args::try_parse_from(["song_parts".into(), name.clone()]).unwrap();
        assert_eq!(args.song, PathBuf::from(name));
    }
}
