//! The parts as they were recorded, for `record_trigger`'s `Job::Retime`: in memory, or on disk when they are too
//! much together.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The loop, then its layers, as interleaved stereo.
pub(crate) enum Tracks {
    Memory(Vec<Box<[f32]>>),
    /// One after the other, with the samples of each. The system deletes the file once it is closed.
    Disk(File, Vec<usize>),
}

impl Tracks {
    pub fn len(&self) -> usize {
        match self {
            Self::Memory(tracks) => tracks.len(),
            Self::Disk(_, samples) => samples.len(),
        }
    }

    /// The samples held in memory.
    pub fn in_memory(&self) -> usize {
        match self {
            Self::Memory(tracks) => tracks.iter().map(|t| t.len()).sum(),
            Self::Disk(..) => 0,
        }
    }

    pub fn get(&self, track: usize) -> io::Result<Cow<'_, [f32]>> {
        match self {
            Self::Memory(tracks) => Ok(Cow::Borrowed(&tracks[track])),
            Self::Disk(file, samples) => {
                let before: usize = samples[..track].iter().sum();
                let mut file = BufReader::new(file);
                file.seek(SeekFrom::Start(4 * before as u64))?;
                let mut bytes = [0; 4];
                (0..samples[track])
                    .map(|_| file.read_exact(&mut bytes).map(|()| f32::from_le_bytes(bytes)))
                    .collect::<io::Result<Vec<_>>>()
                    .map(Cow::Owned)
            }
        }
    }

    /// Moves them to a file in `dir`; after an error they are still in memory.
    pub fn move_to_disk(&mut self, dir: &Path) -> io::Result<()> {
        let Self::Memory(tracks) = self else { return Ok(()) };
        std::fs::create_dir_all(dir)?;
        let mut file = BufWriter::new(tempfile::tempfile_in(dir)?);
        for sample in tracks.iter().flatten() {
            file.write_all(&sample.to_le_bytes())?;
        }
        let samples = tracks.iter().map(|t| t.len()).collect();
        *self = Self::Disk(file.into_inner().map_err(|e| e.into_error())?, samples);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_come_back_from_disk_as_they_were() {
        let track = |n: usize, by: f32| (0..n).map(|i| (i as f32 * by).sin()).collect::<Box<[f32]>>();
        let recorded = [track(10_000, 0.1), track(6000, 0.2), track(8000, 0.3)];
        let mut tracks = Tracks::Memory(recorded.to_vec());
        let not_a_folder = std::env::current_exe().unwrap();
        assert!(tracks.move_to_disk(&not_a_folder).is_err());
        assert_eq!(tracks.in_memory(), 24_000, "still there after an error");
        tracks.move_to_disk(&std::env::temp_dir()).unwrap();
        assert_eq!((tracks.len(), tracks.in_memory()), (3, 0));
        for i in [2, 0, 1, 1] {
            assert_eq!(*tracks.get(i).unwrap(), *recorded[i], "track {i}");
        }
    }
}
