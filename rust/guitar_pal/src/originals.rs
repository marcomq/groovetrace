//! The tracks of the parts as they were recorded, in memory, or on disk when they are too much together. Whatever is
//! made of a track at another tempo or pitch is made from there: stretched only once, it sounds best.
//!
//! ```text
//!   LoopState::slot_audio  the number of each track ──► LoopControl: Original, for those not as recorded
//!                                                         ├─ tape    shared by all cuts of it
//!                                                         └─ start, len, bpm, semitones
//! ```
//!
//! `record_trigger` makes them (`Job::Retime`) and cuts them along with their part, `Guitar::save_song` saves them.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::record_trigger::pass;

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
        let tape = Arc::new(Tape(Mutex::new(Samples::Memory(audio))));
        Self { tape, start: 0, len: usize::MAX, bpm, semitones }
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
        let mut tape = self.tape.read()?;
        let there = (tape.len() / 2).saturating_sub(self.start);
        if self.len < frames || there < frames {
            return Ok(pass(&tape, self.start, self.len.min(frames), frames, seam));
        }
        tape.truncate(2 * (self.start + frames + seam));
        tape.drain(..2 * self.start);
        Ok(tape)
    }
}

/// Interleaved stereo that never changes.
pub(crate) struct Tape(Mutex<Samples>);

enum Samples {
    Memory(Box<[f32]>),
    /// So many. The system deletes the file once it is closed.
    Disk(File, usize),
}

impl Tape {
    fn samples(&self) -> MutexGuard<'_, Samples> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The samples held in memory.
    pub fn in_memory(&self) -> usize {
        match &*self.samples() {
            Samples::Memory(audio) => audio.len(),
            Samples::Disk(..) => 0,
        }
    }

    fn read(&self) -> io::Result<Vec<f32>> {
        match &*self.samples() {
            Samples::Memory(audio) => Ok(audio.to_vec()),
            Samples::Disk(file, samples) => {
                let mut file = BufReader::new(file);
                file.seek(SeekFrom::Start(0))?;
                let mut bytes = [0; 4];
                (0..*samples).map(|_| file.read_exact(&mut bytes).map(|()| f32::from_le_bytes(bytes))).collect()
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
}
