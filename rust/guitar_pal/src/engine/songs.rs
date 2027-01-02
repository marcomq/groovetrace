//! Saving the parts as a song and loading one: between the looper and the files of `crate::song`.

use std::collections::HashMap;
use std::path::Path;

use dsp::clock::BarClock;
use dsp::looper::LAYERS;

use super::*;
use crate::loop_control::filled_up;
use crate::originals::{Original, Tape};
use crate::record_trigger::Job;
use crate::song::{self, SavedLayer, SavedLoop, SavedOriginal, Song};
use crate::song_key::heard;

impl Guitar {
    /// The songs saved in `dir`.
    pub fn songs(&self, dir: &Path) -> Vec<String> {
        song::list(dir)
    }

    /// Saves the loops, their names and the tempo as the song `name` in `dir`, over one of that name.
    pub fn save_song(&self, dir: &Path, name: &str) -> Result<()> {
        let folder = song::folder(dir, name)?;
        let state = &self.audio.loop_state;
        let revisions: [u64; SLOTS] = std::array::from_fn(|s| state.slot_revision[s].load(Ordering::Relaxed));
        let st = state.snapshot();
        if st.layering {
            return Err(Error::Song("stop the recording first".into()));
        }
        let full: Vec<usize> = (0..SLOTS).filter(|&s| st.slot_bars[s] > 0).collect();
        if full.is_empty() {
            return Err(Error::Song("nothing recorded yet".into()));
        }
        let names = self.slot_names();
        let bar = |bpm| BarClock::new(self.audio.sample_rate as f32, bpm, st.beats_per_bar).samples_per_bar();
        let (mut audio, mut loops, mut originals) = (Vec::new(), Vec::new(), Vec::new());
        let mut tapes: Vec<(String, Arc<Tape>)> = Vec::new();
        for slot in full {
            let copy = wait_for_export(&self.loop_control, slot, false)?;
            let now = state.snapshot();
            let same_grid = (now.bpm, now.beats_per_bar, now.semitones) == (st.bpm, st.beats_per_bar, st.semitones);
            if copy.revision != revisions[slot] || now.slot_bars[slot] != st.slot_bars[slot] || !same_grid {
                return Err(Error::Song("a part changed meanwhile, please save again".into()));
            }
            let muted = |track: usize| st.slot_muted[slot] >> track & 1 == 1;
            let layer = |i| SavedLayer { file: song::layer_file_name(slot, &names[slot], i), muted: muted(1 + i) };
            let file = song::file_name(slot, &names[slot]);
            let layers: Vec<SavedLayer> = (0..copy.layers().count()).map(layer).collect();
            let mut saved = Vec::new();
            for (track, file) in std::iter::once(&file).chain(layers.iter().map(|l| &l.file)).enumerate() {
                let original = self.loop_control().original(copy.numbers[track]);
                let needed = |o: &Original| o.in_song().is_some() || (o.bpm, o.semitones) != (st.bpm, st.semitones);
                let Some(o) = original.filter(needed) else { continue };
                let trimmed = if track == 0 { copy.from / bar(st.bpm) * bar(o.bpm) } else { 0 };
                if let Some((start, file)) = o.in_song() {
                    let start = Some(start + trimmed as usize);
                    saved.push(SavedOriginal { track, file: file.into(), bpm: o.bpm, semitones: o.semitones, start });
                    if tapes.iter().all(|(name, _)| name != file) {
                        tapes.push((file.into(), o.tape().clone()));
                    }
                    continue;
                }
                let (file, (bpm, semitones)) = (song::original_file_name(file), (o.bpm, o.semitones));
                let frames = st.slot_bars[slot] as u64 * bar(bpm);
                originals.push((file.clone(), o.cut(trimmed as usize, usize::MAX, bpm), frames as usize));
                saved.push(SavedOriginal { track, file, bpm, semitones, start: None });
            }
            loops.push(SavedLoop {
                slot,
                bars: st.slot_bars[slot],
                file,
                gain: st.slot_gain[slot],
                muted: muted(0),
                layers,
                originals: saved,
            });
            audio.push(copy);
        }
        let song = Song {
            bpm: st.bpm,
            beats_per_bar: st.beats_per_bar,
            rate: self.audio.sample_rate,
            names: names.to_vec(),
            loops,
            semitones: st.semitones,
        };
        let pcm: Vec<Vec<&[f32]>> =
            audio.iter().map(|copy| std::iter::once(copy.audio()).chain(copy.layers()).collect()).collect();
        let part = |(l, tracks): (&SavedLoop, &Vec<&[f32]>)| {
            let samples = 2 * (l.bars as u64 * bar(st.bpm)) as usize;
            (l.slot, heard(tracks.iter().copied(), st.slot_muted[l.slot], samples))
        };
        self.song_key.listen(song.loops.iter().zip(&pcm).map(part).collect());
        song::write_all(&folder, &song, &pcm, &originals, &tapes)
    }

    /// The slots the song `name` in `dir` has loops for.
    pub fn song_slots(&self, dir: &Path, name: &str) -> Vec<usize> {
        let song = song::folder(dir, name).and_then(|folder| song::read(&folder));
        song.map(|s| s.loops.iter().map(|l| l.slot).collect()).unwrap_or_default()
    }

    /// Deletes the song `name` from `dir`; the loops in the looper stay.
    pub fn delete_song(&self, dir: &Path, name: &str) -> Result<()> {
        song::delete(dir, name)
    }

    /// Replaces the loops, names and tempo with the song `name` from `dir`; the looper stops.
    pub fn load_song(&self, dir: &Path, name: &str) -> Result<()> {
        let folder = song::folder(dir, name)?;
        let song = song::read(&folder)?;
        let rate = self.audio.sample_rate;
        let bar = BarClock::new(rate as f32, song.bpm, song.beats_per_bar).samples_per_bar() as usize;
        if song.names.len() > SLOTS {
            return Err(Error::Song(format!("{name}: has more than {SLOTS} parts")));
        }
        if song.loops.iter().any(|l| l.layers.len() > LAYERS) {
            return Err(Error::Song(format!("{name}: a part has at most {LAYERS} layers")));
        }
        // Songs saved before 2026-12-28 have 8 names.
        let names = filled_up(song.names.clone());
        let (mut loops, mut parts) = (Vec::new(), Vec::new());
        let read = |file: &str| {
            let (from, pcm) = song::read_wav(&folder.join(file))?;
            Ok::<_, Error>(if from == rate { pcm } else { song::resample(&pcm, from, rate) })
        };
        let mut tapes: HashMap<&str, Arc<Tape>> = HashMap::new();
        for l in &song.loops {
            let samples = 2 * l.bars as usize * bar;
            let mut pcm = read(&l.file)?;
            pcm.resize(pcm.len().max(samples), 0.0);
            let layer = |saved: &SavedLayer| {
                let mut pcm = read(&saved.file)?;
                pcm.resize(samples, 0.0);
                Ok(pcm.into_boxed_slice())
            };
            let layers = l.layers.iter().map(layer).collect::<Result<Vec<_>>>()?;
            let tracks = std::iter::once(&pcm[..]).chain(layers.iter().map(|l| &**l));
            parts.push((l.slot, heard(tracks, l.muted_tracks().into(), samples)));
            let mut originals = Vec::new();
            for o in l.originals.iter().filter(|o| o.track <= layers.len()) {
                if let Some(start) = o.start {
                    if !tapes.contains_key(&*o.file) {
                        match Tape::open_song(&folder.join(&o.file), rate) {
                            Ok(tape) => drop(tapes.insert(&o.file, Arc::new(tape))),
                            Err(e) => eprintln!("guitar_pal: {name}: the imported song is lost: {e}"),
                        }
                    }
                    if let Some(tape) = tapes.get(&*o.file) {
                        let start = (start as u64 * rate as u64 / song.rate.max(1) as u64) as usize;
                        originals.push((o.track, Original::of_song(tape.clone(), start, o.bpm, o.semitones)));
                    }
                    continue;
                }
                let bar = BarClock::new(rate as f32, o.bpm, song.beats_per_bar).samples_per_bar() as usize;
                match read(&o.file) {
                    Ok(mut pcm) if (0.5..=2.0).contains(&(song.bpm / o.bpm)) => {
                        pcm.resize(pcm.len().max(2 * l.bars as usize * bar), 0.0);
                        originals.push((o.track, Original::new(pcm.into(), o.bpm, o.semitones)));
                    }
                    // The part plays without it too.
                    Ok(_) => eprintln!("guitar_pal: {name}: {}: not at {} BPM", o.file, o.bpm),
                    Err(e) => eprintln!("guitar_pal: {name}: a recording is lost: {e}"),
                }
            }
            loops.push((l, pcm.into_boxed_slice(), layers, originals));
        }
        let mut loop_control = self.loop_control();
        if !loop_control.set_names(names) {
            return Err(Error::Song(format!("{name}: the slot names must differ")));
        }
        loop_control.act(LoopAction::Reset, None).map_err(Error::Song)?;
        loop_control.tempo(song.bpm, song.beats_per_bar).map_err(Error::Song)?;
        loop_control.send(LoopCommand::Semitones(song.semitones)).map_err(Error::Song)?;
        for (l, audio, layers, originals) in loops {
            loop_control.load(l.slot, audio, l.bars).map_err(Error::Song)?;
            if !layers.is_empty() {
                loop_control.stack(l.slot, layers, l.muted_tracks()).map_err(Error::Song)?;
            }
            loop_control.load_originals(l.slot, originals);
            loop_control.volume(l.slot, l.gain).map_err(Error::Song)?;
        }
        let _ = loop_control.job(Job::Loaded);
        self.song_key.listen(parts);
        Ok(())
    }
}
