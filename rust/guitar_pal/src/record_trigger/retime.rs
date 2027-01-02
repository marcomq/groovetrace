//! Rebuild parts and layers from their originals, then publish the new revisions together.

use dsp::looper::Layers;

use super::*;

/// `Job::Retime` keeps originals of up to this much together in memory, 70 MB at 48 kHz, and the others on disk.
const ORIGINALS_S: f32 = 180.0;
/// An octave either way.
const MAX_SEMITONES: i32 = 12;
/// The looper takes the new loops in with its next callback.
const RETIME_WAIT: Duration = Duration::from_secs(1);

impl Worker {
    pub(super) fn retime(&mut self, bpm: f32, semitones: i32) -> Result<(), &'static str> {
        let (rate, state) = lock(&self.loops).attached().ok_or("busy")?;
        let audio = std::array::from_fn::<_, SLOTS, _>(|s| state.audio(s));
        let revisions = audio.map(|a| a.0);
        let st = state.snapshot();
        if self.listening.is_some() || st.running || st.fading {
            return Err("busy");
        }
        if !(-MAX_SEMITONES..=MAX_SEMITONES).contains(&semitones) {
            return Err("range");
        }
        // The UI knows whole numbers: the one of the tempo now or of a recorded one is that tempo.
        let bar = |bpm| BarClock::new(rate, bpm, st.beats_per_bar).samples_per_bar() as usize;
        let mut originals: [Vec<Option<Original>>; SLOTS] = {
            let mut loops = lock(&self.loops);
            let mut original = |s: usize, track: usize| {
                let o = loops.original(audio[s].1[track])?;
                // Only the loop can be trimmed: layers are as long as what is left of it.
                let trimmed = if track == 0 { st.slot_start[s] as usize * bar(o.bpm) } else { 0 };
                Some(o.cut(trimmed, usize::MAX, o.bpm))
            };
            let tracks = |s: usize| if st.slot_bars[s] > 0 { 1 + st.slot_layers[s] as usize } else { 0 };
            std::array::from_fn(|s| (0..tracks(s)).map(|track| original(s, track)).collect())
        };
        let recorded = originals.iter().flatten().flatten().map(|o| o.bpm);
        let known = std::iter::once(st.bpm).chain(recorded).find(|known| known.round() == bpm);
        let bpm = known.unwrap_or(bpm);
        let clock = BarClock::new(rate, bpm, st.beats_per_bar);
        if alone(&st, None) || (clock.bpm, semitones) == (st.bpm, st.semitones) {
            return Ok(());
        }
        self.say(LoopStatus::Retiming);
        let seam = seam_frames(rate) as usize;
        let mut audio: [Option<Box<[f32]>>; SLOTS] = Default::default();
        let mut layers: [Layers; SLOTS] = Default::default();
        for slot in (0..SLOTS).filter(|&s| st.slot_bars[s] > 0) {
            if originals[slot].iter().any(Option::is_none) {
                let copy = wait_for_export(&self.loops, slot, false).map_err(|_| "busy")?;
                let round = |layer: &[f32]| [layer, &layer[..2 * seam]].concat().into_boxed_slice();
                let tracks = std::iter::once(copy.audio().into()).chain(copy.layers().map(round));
                for (original, track) in originals[slot].iter_mut().zip(tracks) {
                    original.get_or_insert_with(|| Original::new(track, st.bpm, st.semitones));
                }
            }
            let bars = st.slot_bars[slot] as usize;
            for (i, o) in originals[slot].iter().flatten().enumerate() {
                if !(0.5..=2.0).contains(&(clock.bpm / o.bpm)) {
                    return Err("range");
                }
                let (recorded, frames) = (bars * bar(o.bpm), bars * bar(clock.bpm));
                let track = o.read(recorded, seam).map_err(|e| {
                    eprintln!("guitar_pal: the original of slot {slot}: {e}");
                    "original"
                })?;
                let mut track = replay(&track, recorded, frames, seam, semitones - o.semitones, rate);
                if i == 0 {
                    audio[slot] = Some(track.into());
                } else {
                    track.truncate(2 * frames);
                    layers[slot][i - 1] = Some(track.into());
                }
            }
        }
        let retime = LoopCommand::Retime { bpm: clock.bpm, semitones, audio, layers, revisions };
        lock(&self.loops).send(retime).map_err(|_| "busy")?;
        self.forget_take();
        let start = Instant::now();
        let (mut made, mut all) = (HashMap::new(), true);
        for (slot, originals) in originals.into_iter().enumerate().filter(|(_, o)| !o.is_empty()) {
            let revision = revisions[slot] + 1;
            let now = || (state.snapshot().bpm, state.snapshot().semitones);
            let done =
                || state.slot_revision[slot].load(Ordering::Relaxed) == revision && now() == (clock.bpm, semitones);
            while !done() && start.elapsed() < RETIME_WAIT {
                std::thread::sleep(POLL);
            }
            // Refused, or edited again already: then this is not what the slot was made from.
            all &= done();
            if done() {
                made.extend(state.audio(slot).1.into_iter().zip(originals.into_iter().flatten()));
            }
        }
        let mut loops = lock(&self.loops);
        if all {
            loops.set_originals(made)
        } else {
            loops.add_originals(made)
        }
        Ok(())
    }

    /// Puts the originals on disk that are too much together. One that can't go there stays in memory.
    pub(super) fn fit_originals(&self) {
        let mut left = self.state().map_or(0, |(rate, _)| (ORIGINALS_S * rate) as usize);
        let tapes = lock(&self.loops).tapes();
        for tape in tapes {
            let used = tape.in_memory() / 2;
            if used <= left {
                left -= used;
            } else if let Err(e) = tape.move_to_disk(&self.temp_dir) {
                eprintln!("guitar_pal: an original stays in memory: {e}");
            }
        }
    }
}
