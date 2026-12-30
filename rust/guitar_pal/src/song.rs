//! Songs on disk: a folder per song with `song.json` and one WAV file per loop, readable without the app.
//!
//! ```text
//!   songs/My Song/song.json     tempo, meter, sample rate, the slot names, which slot holds which file
//!   songs/My Song/2 Verse.wav   32-bit float stereo: the loop and the few ms of its seam
//!   songs/My Song/2 Verse layer 1.wav   what was played over it, exactly as long as the loop
//!   songs/My Song/2 Verse recorded.wav   the same loop as it was recorded, once it plays at another tempo or pitch
//!   songs/My Song/song 3f….wav  16-bit stereo: the imported song its parts were cut from
//! ```

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dsp::looper::seam_frames;
pub use dsp::stretch::linear as resample;
use hound::{SampleFormat, WavSpec, WavWriter};
use serde::{Deserialize, Serialize};

use crate::originals::{Original, Tape};
use crate::{Error, Result};

const FILE: &str = "song.json";
/// A song being written; it replaces the old one only once complete.
const PART: &str = ".saving";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub bpm: f32,
    pub beats_per_bar: u32,
    /// Of the WAV files; on a device with another rate they are resampled when loaded.
    pub rate: u32,
    pub names: Vec<String>,
    pub loops: Vec<SavedLoop>,
    /// How far the loops were moved from the pitch they were played at.
    #[serde(default)]
    pub semitones: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLoop {
    pub slot: usize,
    pub bars: u32,
    pub file: String,
    /// The part's volume, 1 as recorded; songs saved before 2026-12-21 have none.
    #[serde(default = "as_recorded")]
    pub gain: f32,
    /// The loop itself, without its layers.
    #[serde(default)]
    pub muted: bool,
    /// The oldest first; songs saved before 2026-12-28 have them mixed into the loop.
    #[serde(default)]
    pub layers: Vec<SavedLayer>,
    /// What the tracks were made from that are not as recorded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub originals: Vec<SavedOriginal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedOriginal {
    /// 0 is the loop, 1 its first layer.
    pub track: usize,
    pub file: String,
    pub bpm: f32,
    pub semitones: i32,
    /// In an imported song, which the file has whole: the frame the track begins at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedLayer {
    pub file: String,
    #[serde(default)]
    pub muted: bool,
}

impl SavedLoop {
    /// Which tracks are muted, as in `LoopSnapshot::slot_muted`.
    pub(crate) fn muted_tracks(&self) -> u16 {
        let tracks = std::iter::once(self.muted).chain(self.layers.iter().map(|l| l.muted));
        tracks.enumerate().fold(0, |bits, (track, muted)| bits | u16::from(muted) << track)
    }
}

pub(crate) fn as_recorded() -> f32 {
    1.0
}

/// The songs saved in `dir`, sorted by name.
pub fn list(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().join(FILE).is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.ends_with(PART))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// The folder of the song `name` in `dir`; refused for a name that is no plain folder name.
pub fn folder(dir: &Path, name: &str) -> Result<PathBuf> {
    let name = name.trim();
    let plain = !name.is_empty() && !name.starts_with('.') && !name.ends_with(PART) && !name.contains(['/', '\\', ':']);
    if plain { Ok(dir.join(name)) } else { Err(err(format!("{name:?} can't be a song name"))) }
}

/// Deletes the song `name` from `dir`, with its loops. The name is taken as `list` gives it, spaces around it too.
pub fn delete(dir: &Path, name: &str) -> Result<()> {
    folder(dir, name)?;
    let folder = dir.join(name);
    if !folder.join(FILE).is_file() {
        return Err(err(format!("there is no song {name:?}")));
    }
    fs::remove_dir_all(folder).map_err(io)
}

/// A file name for the loop in `slot` called `name`: "2 Verse.wav".
pub fn file_name(slot: usize, name: &str) -> String {
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect();
    format!("{} {}.wav", slot + 1, name.trim())
}

/// The same for a layer over it, `i` from 0: "2 Verse layer 1.wav".
pub fn layer_file_name(slot: usize, name: &str, i: usize) -> String {
    format!("{} layer {}.wav", file_name(slot, name).trim_end_matches(".wav"), i + 1)
}

/// The same for what the loop or layer in `file` was made from: "2 Verse recorded.wav".
pub fn original_file_name(file: &str) -> String {
    format!("{} recorded.wav", file.trim_end_matches(".wav"))
}

pub fn read(folder: &Path) -> Result<Song> {
    let text = fs::read_to_string(folder.join(FILE)).map_err(|e| err(format!("{}: {e}", folder.display())))?;
    serde_json::from_str(&text).map_err(|e| err(format!("{}: {e}", folder.display())))
}

/// Writes `song` with its loops, `audio[i]` the stereo of `song.loops[i]` and then of its layers, replacing
/// the song in `folder`.
pub fn write(folder: &Path, song: &Song, audio: &[Vec<&[f32]>]) -> Result<()> {
    write_all(folder, song, audio, &[], &[])
}

/// As `write`, with the first so many frames of `originals` in their files, and the imported songs `tapes`.
pub(crate) fn write_all(
    folder: &Path,
    song: &Song,
    audio: &[Vec<&[f32]>],
    originals: &[(String, Original, usize)],
    tapes: &[(String, Arc<Tape>)],
) -> Result<()> {
    let part = PathBuf::from(format!("{}{PART}", folder.display()));
    let _ = fs::remove_dir_all(&part);
    fs::create_dir_all(&part).map_err(io)?;
    for (l, tracks) in song.loops.iter().zip(audio) {
        let files = std::iter::once(&l.file).chain(l.layers.iter().map(|l| &l.file));
        files.zip(tracks).try_for_each(|(file, pcm)| write_wav(&part.join(file), song.rate, pcm))?;
    }
    for (file, original, frames) in originals {
        let pcm = original.read(*frames, seam_frames(song.rate as f32) as usize).map_err(io)?;
        write_wav(&part.join(file), song.rate, &pcm)?;
    }
    // One that is there already is as large as all the loops: it only moves.
    let (there, new): (Vec<_>, Vec<_>) = tapes.iter().partition(|(file, _)| folder.join(file).is_file());
    new.iter().try_for_each(|(_, tape)| tape.write_song(&part, song.rate))?;
    fs::write(part.join(FILE), serde_json::to_string_pretty(song).map_err(|e| err(e.to_string()))?).map_err(io)?;
    let replaced = there
        .iter()
        .try_for_each(|(file, _)| {
            let (from, to) = (folder.join(file), part.join(file));
            // Android allows no links.
            fs::hard_link(&from, &to).or_else(|_| fs::rename(&from, &to))
        })
        .and_then(|()| if folder.exists() { fs::remove_dir_all(folder) } else { Ok(()) })
        .and_then(|()| fs::rename(&part, folder));
    if replaced.is_err() {
        for (file, _) in there.iter().filter(|(file, _)| !folder.join(file).exists()) {
            let _ = fs::rename(part.join(file), folder.join(file));
        }
    }
    replaced.map_err(io)
}

pub fn write_wav(path: &Path, rate: u32, stereo: &[f32]) -> Result<()> {
    let spec = WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 32, sample_format: SampleFormat::Float };
    let mut w = WavWriter::create(path, spec).map_err(wav)?;
    for &s in stereo {
        w.write_sample(s).map_err(wav)?;
    }
    w.finalize().map_err(wav)
}

/// The sample rate and the interleaved stereo of a WAV file; mono comes back on both channels.
pub fn read_wav(path: &Path) -> Result<(u32, Vec<f32>)> {
    Ok(song_parts::read_wav(path)?)
}

pub(crate) fn err(message: impl Into<String>) -> Error {
    Error::Song(message.into())
}

pub(crate) fn io(e: std::io::Error) -> Error {
    err(e.to_string())
}

pub(crate) fn wav(e: hound::Error) -> Error {
    err(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_folder_names() {
        let dir = Path::new("/songs");
        assert_eq!(folder(dir, " My Song ").unwrap(), dir.join("My Song"));
        for bad in ["", "  ", "../up", "a/b", ".hidden", "x.saving"] {
            assert!(folder(dir, bad).is_err(), "{bad:?}");
        }
        assert_eq!(file_name(1, "Verse 2/ok?"), "2 Verse 2ok.wav");
    }

    #[test]
    fn resampling_keeps_the_length_in_time() {
        let stereo: Vec<f32> = (0..2 * 441).map(|i| (i / 2) as f32).collect();
        let out = resample(&stereo, 44_100, 48_000);
        assert_eq!(out.len(), 2 * 480);
        assert_eq!((out[0], out[1]), (0.0, 0.0));
        assert!((out[2 * 240] - 220.5).abs() < 0.01, "{}", out[2 * 240]);
        assert_eq!(resample(&stereo, 48_000, 48_000), stereo);
    }

    #[test]
    fn a_song_from_before_volumes_plays_as_recorded() {
        let old: SavedLoop = serde_json::from_str(r#"{"slot":1,"bars":2,"file":"2 Verse.wav"}"#).unwrap();
        assert_eq!((old.gain, old.muted_tracks(), old.layers.len()), (1.0, 0, 0));
    }

    #[test]
    fn only_the_song_itself_is_deleted() {
        let dir = std::env::temp_dir().join(format!("guitar_pal_delete_{}", std::process::id()));
        for name in ["Old", "Mine"] {
            fs::create_dir_all(dir.join(name)).unwrap();
            fs::write(dir.join(name).join(FILE), "{}").unwrap();
        }
        fs::create_dir_all(dir.join("No song")).unwrap();
        // Not saved by the app, but listed: the spaces are part of the name.
        fs::create_dir_all(dir.join(" Mine ")).unwrap();
        fs::write(dir.join(" Mine ").join(FILE), "{}").unwrap();
        assert_eq!(list(&dir), [" Mine ", "Mine", "Old"]);
        delete(&dir, " Mine ").unwrap();
        assert_eq!(list(&dir), ["Mine", "Old"]);
        delete(&dir, "Old").unwrap();
        assert_eq!(list(&dir), ["Mine"]);
        for bad in ["Old", "No song", "", "../Mine"] {
            assert!(delete(&dir, bad).is_err(), "{bad:?}");
        }
        assert!(dir.join("No song").is_dir());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_save_leaves_the_imported_song_where_it_was() {
        let folder = std::env::temp_dir().join(format!("guitar_pal_failed_{}", std::process::id()));
        fs::create_dir_all(folder.join("sub")).unwrap();
        let song = Song { bpm: 120.0, beats_per_bar: 4, rate: 8_000, names: vec![], loops: vec![], semitones: 0 };
        // The second one can't be moved: there is no folder "sub" to take it.
        let tapes = ["song 1.wav", "sub/song 2.wav"].map(|name| {
            fs::write(folder.join(name), name).unwrap();
            (name.to_string(), Arc::new(Tape::song(Arc::from([0i16; 4]))))
        });
        assert!(write_all(&folder, &song, &[], &[], &tapes).is_err());
        for (name, _) in &tapes {
            assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), *name);
        }
        write_all(&folder, &song, &[], &[], &tapes[..1]).unwrap();
        assert_eq!(fs::read_to_string(folder.join("song 1.wav")).unwrap(), "song 1.wav");
        assert_eq!(read(&folder).unwrap(), song);
        fs::remove_dir_all(&folder).unwrap();
        let _ = fs::remove_dir_all(format!("{}{PART}", folder.display()));
    }

    #[test]
    fn a_song_is_written_and_read_back() {
        let dir = std::env::temp_dir().join(format!("guitar_pal_songs_{}", std::process::id()));
        let song = Song {
            bpm: 97.5,
            beats_per_bar: 3,
            rate: 8_000,
            names: crate::loop_control::DEFAULT_NAMES.map(String::from).to_vec(),
            loops: vec![SavedLoop {
                slot: 1,
                bars: 2,
                file: file_name(1, "Verse"),
                gain: 0.5,
                muted: false,
                layers: vec![SavedLayer { file: layer_file_name(1, "Verse", 0), muted: true }],
                originals: Vec::new(),
            }],
            semitones: -3,
        };
        let pcm: Vec<f32> = (0..200).map(|i| i as f32 / 200.0).collect();
        let at = folder(&dir, "Test").unwrap();
        let over = [0.25; 100];
        write(&at, &song, &[vec![&pcm, &over]]).unwrap();
        write(&at, &song, &[vec![&pcm, &over]]).unwrap();
        assert_eq!(list(&dir), ["Test"]);
        assert_eq!(read(&at).unwrap(), song);
        assert_eq!(read_wav(&at.join("2 Verse.wav")).unwrap(), (8_000, pcm));
        assert_eq!(read_wav(&at.join("2 Verse layer 1.wav")).unwrap(), (8_000, over.to_vec()));
        assert_eq!(song.loops[0].muted_tracks(), 0b10);
        fs::remove_dir_all(&dir).unwrap();
    }
}
