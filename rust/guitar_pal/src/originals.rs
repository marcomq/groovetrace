//! The tracks of the parts as they were recorded, in memory, or on disk when they are too much together. Whatever is
//! made of a track at another tempo or pitch is made from there: stretched only once, it sounds best.
//!
//! ```text
//!   LoopState::slot_audio  the number of each track ──► LoopControl: Original, for those not as recorded
//!                                                         ├─ tape    shared by all cuts of it
//!                                                         └─ start, len, bpm, semitones
//! ```
//!
//! The parts of an imported song share one tape, the whole song: a fine cut reaches beyond its part there.
//!
//! `record_trigger` makes them (`Job::Retime`) and cuts them along with their part, `Guitar::save_song` saves them.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

use crate::record_trigger::pass;
use crate::song;

/// A loop or a layer as it was recorded, at the tempo and the pitch it had then.
#[derive(Clone)]
pub(crate) struct Original {
    tape: Arc<Tape>,
    /// The frame of the tape it begins at, and how many are heard before it is silent.
    start: usize,
    len: usize,
    pub bpm: f32,
    pub semitones: i32,
}

impl Original {
    /// Of interleaved stereo with its seam.
    pub fn new(audio: Box<[f32]>, bpm: f32, semitones: i32) -> Self {
        let tape = Arc::new(Tape { samples: Mutex::new(Samples::Memory(audio)), song: None });
        Self { tape, start: 0, len: usize::MAX, bpm, semitones }
    }

    /// The part of an imported song that begins at its frame `start`.
    pub fn of_song(tape: Arc<Tape>, start: usize, bpm: f32, semitones: i32) -> Self {
        Self { tape, start, len: usize::MAX, bpm, semitones }
    }

    /// The frame of the imported song it begins at, and the song's file; `None` for any other recording.
    pub fn in_song(&self) -> Option<(usize, &str)> {
        self.tape.name().map(|file| (self.start, file))
    }

    /// The same recording from `frames` before its beginning on, as far as there is anything.
    pub fn earlier(&self, frames: usize) -> Self {
        Self { start: self.start.saturating_sub(frames), len: usize::MAX, ..self.clone() }
    }

    pub fn tape(&self) -> &Arc<Tape> {
        &self.tape
    }

    /// The same recording from frame `start` on, `len` of it, as whole bars at `bpm`.
    pub fn cut(&self, start: usize, len: usize, bpm: f32) -> Self {
        let len = len.min(self.len.saturating_sub(start));
        Self { tape: self.tape.clone(), start: self.start + start, len, bpm, semitones: self.semitones }
    }

    /// Its first `frames` and the `seam` after them, as far as that was recorded.
    pub fn read(&self, frames: usize, seam: usize) -> io::Result<Vec<f32>> {
        let audio = self.tape.read(self.start, frames + seam)?;
        if self.len < frames || audio.len() / 2 < frames {
            return Ok(pass(&audio, 0, self.len.min(frames), frames, seam));
        }
        Ok(audio)
    }
}

/// Interleaved stereo that never changes.
pub(crate) struct Tape {
    samples: Mutex<Samples>,
    /// The file name of an imported song, the same for the same audio.
    song: Option<String>,
}

enum Samples {
    Memory(Box<[f32]>),
    /// So many. The system deletes the file once it is closed.
    Disk(File, usize),
    /// An imported song, 16 bit; its file may be deleted meanwhile.
    Wav(File),
    Pcm(Arc<[i16]>),
}

impl Tape {
    fn samples(&self) -> MutexGuard<'_, Samples> {
        self.samples.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An imported song in memory.
    pub fn song(audio: Arc<[i16]>) -> Self {
        let hash =
            audio.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &s| (h ^ s as u16 as u64).wrapping_mul(0x100_0000_01b3));
        Self { samples: Mutex::new(Samples::Pcm(audio)), song: Some(format!("song {hash:016x}.wav")) }
    }

    /// The imported song in the WAV file at `path`, for audio at `rate`.
    pub fn open_song(path: &Path, rate: u32) -> crate::Result<Self> {
        let song = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let file = File::open(path).map_err(song::io)?;
        let spec = WavReader::new(BufReader::new(&file)).map_err(song::wav)?.spec();
        let as_written = (spec.sample_rate, spec.channels, spec.bits_per_sample) == (rate, 2, 16);
        // Windows can't move a folder with an open file in it.
        if as_written && !cfg!(windows) {
            return Ok(Self { samples: Mutex::new(Samples::Wav(file)), song });
        }
        let (from, audio) = song::read_wav(path)?;
        let audio = if from == rate { audio } else { song::resample(&audio, from, rate) };
        // At another rate it is another file.
        let tape = Self::song(audio.iter().map(|s| (s * 32_768.0).round() as i16).collect());
        Ok(if from == rate { Self { song, ..tape } } else { tape })
    }

    /// Writes an imported song into `folder`, under its name.
    pub fn write_song(&self, folder: &Path, rate: u32) -> crate::Result<()> {
        let Some(name) = &self.song else { return Ok(()) };
        let path = folder.join(name);
        match &*self.samples() {
            Samples::Wav(file) => {
                let mut file = file;
                file.seek(SeekFrom::Start(0)).map_err(song::io)?;
                io::copy(&mut file, &mut File::create(path).map_err(song::io)?).map(|_| ()).map_err(song::io)
            }
            Samples::Pcm(audio) => {
                let spec =
                    WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: SampleFormat::Int };
                let mut w = WavWriter::create(path, spec).map_err(song::wav)?;
                audio.iter().try_for_each(|&s| w.write_sample(s)).map_err(song::wav)?;
                w.finalize().map_err(song::wav)
            }
            Samples::Memory(_) | Samples::Disk(..) => Ok(()),
        }
    }

    /// The file name of an imported song.
    pub fn name(&self) -> Option<&str> {
        self.song.as_deref()
    }

    pub fn frames(&self) -> usize {
        match &*self.samples() {
            Samples::Memory(audio) => audio.len() / 2,
            Samples::Disk(_, samples) => samples / 2,
            Samples::Wav(file) => {
                let mut start = file;
                let _ = start.seek(SeekFrom::Start(0));
                WavReader::new(BufReader::new(file)).map_or(0, |w| w.duration() as usize)
            }
            Samples::Pcm(audio) => audio.len() / 2,
        }
    }

    /// The samples held in memory.
    pub fn in_memory(&self) -> usize {
        match &*self.samples() {
            Samples::Memory(audio) => audio.len(),
            _ => 0,
        }
    }

    /// Up to `frames` frames from frame `from` on.
    fn read(&self, from: usize, frames: usize) -> io::Result<Vec<f32>> {
        let span = |samples: usize| (2 * from).min(samples)..(2 * (from + frames)).min(samples);
        match &*self.samples() {
            Samples::Memory(audio) => Ok(audio[span(audio.len())].to_vec()),
            Samples::Pcm(audio) => Ok(audio[span(audio.len())].iter().map(|&s| s as f32 / 32_768.0).collect()),
            Samples::Disk(file, samples) => {
                let mut file = BufReader::new(file);
                let span = span(*samples);
                file.seek(SeekFrom::Start(4 * span.start as u64))?;
                let mut bytes = [0; 4];
                span.map(|_| file.read_exact(&mut bytes).map(|()| f32::from_le_bytes(bytes))).collect()
            }
            Samples::Wav(file) => {
                let mut start = file;
                start.seek(SeekFrom::Start(0))?;
                let mut wav = WavReader::new(BufReader::new(file)).map_err(io::Error::other)?;
                let span = span(wav.len() as usize);
                wav.seek(span.start as u32 / 2)?;
                let samples = wav.samples::<i16>().take(span.len());
                samples.map(|s| s.map(|s| s as f32 / 32_768.0).map_err(io::Error::other)).collect()
            }
        }
    }

    /// Moves it to a file in `dir`; after an error it is still in memory.
    pub fn move_to_disk(&self, dir: &Path) -> io::Result<()> {
        let mut samples = self.samples();
        let Samples::Memory(audio) = &*samples else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        let mut file = BufWriter::new(tempfile::tempfile_in(dir)?);
        for sample in audio {
            file.write_all(&sample.to_le_bytes())?;
        }
        *samples = Samples::Disk(file.into_inner().map_err(|e| e.into_error())?, audio.len());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frame `i` is `i` on both channels.
    fn count(frames: std::ops::Range<usize>) -> Vec<f32> {
        frames.flat_map(|i| [i as f32; 2]).collect()
    }

    #[test]
    fn a_track_comes_back_from_disk_as_it_was() {
        let o = Original::new(count(0..5000).into(), 100.0, 0);
        let not_a_folder = std::env::current_exe().unwrap();
        assert!(o.tape().move_to_disk(&not_a_folder).is_err());
        assert_eq!(o.tape().in_memory(), 10_000, "still there after an error");
        o.tape().move_to_disk(&std::env::temp_dir()).unwrap();
        assert_eq!(o.tape().in_memory(), 0);
        for _ in 0..2 {
            assert_eq!(o.read(4900, 100).unwrap(), count(0..5000));
        }
    }

    #[test]
    fn a_cut_of_a_cut_is_still_read_from_the_recording() {
        let o = Original::new(count(0..5000).into(), 100.0, 3);
        let cut = o.cut(1000, usize::MAX, 90.0).cut(500, usize::MAX, 80.0);
        assert_eq!((cut.bpm, cut.semitones), (80.0, 3));
        assert_eq!(cut.read(1000, 100).unwrap(), count(1500..2600));
        assert_eq!(cut.read(3450, 100).unwrap(), count(1500..5000), "the seam as far as there is one");
        let short = o.cut(1000, 600, 100.0).read(1000, 100).unwrap();
        assert_eq!((short.len(), &short[..1000]), (2200, &count(1000..1500)[..]));
        assert!(short[1200..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn an_imported_song_is_read_in_place_and_survives_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let audio: Arc<[i16]> = (0..5000).flat_map(|i| [i, -i]).collect();
        let made = Tape::song(audio.clone());
        let name = made.name().unwrap().to_string();
        assert_eq!(name, Tape::song(audio).name().unwrap(), "the same song has the same name");
        made.write_song(dir.path(), 48_000).unwrap();
        let path = dir.path().join(&name);
        let tape = Arc::new(Tape::open_song(&path, 48_000).unwrap());
        std::fs::remove_file(&path).unwrap();
        assert_eq!((tape.frames(), tape.in_memory(), tape.name()), (5000, 0, Some(&*name)));
        let part = Original::of_song(tape.clone(), 1000, 100.0, 0);
        assert_eq!(part.in_song(), Some((1000, &*name)));
        let at = |v: &[f32], i: usize| [v[2 * i], v[2 * i + 1]].map(|s| (s * 32_768.0).round() as i32);
        let v = part.read(500, 100).unwrap();
        assert_eq!((v.len(), at(&v, 0), at(&v, 599)), (1200, [1000, -1000], [1599, -1599]));
        let v = part.earlier(400).read(500, 100).unwrap();
        assert_eq!(at(&v, 0), [600, -600]);
        assert_eq!(part.earlier(4000).in_song(), Some((0, &*name)), "not before the song");
        tape.write_song(dir.path(), 48_000).unwrap();
        assert_eq!(Tape::open_song(&path, 48_000).unwrap().frames(), 5000, "written again");
        assert_eq!(Tape::open_song(&path, 24_000).unwrap().frames(), 2500, "at the rate of the audio");
    }
}
