//! Loops on their way in and out: loaded, placed, exported, and spans of the history captured.

use std::sync::atomic::Ordering::Release;

use super::*;

/// Frames an export copies in a callback of `block` frames.
pub(super) fn export_frames(block: usize) -> u64 {
    (COPY_SPEED * block as u64).max(1)
}

/// Whether `layers` are `n` without a gap, `frames` long each.
fn are_layers(layers: &Layers, n: usize, frames: u64) -> bool {
    let fits = |l: &[f32]| l.len() as u64 == 2 * frames;
    layers.iter().enumerate().all(|(i, l)| if i < n { l.as_deref().is_some_and(fits) } else { l.is_none() })
}

impl Looper {
    pub(super) fn load(&mut self, slot: usize, audio: Box<[f32]>, bars: u32, sink: &mut impl Sink) {
        let frames = bars as u64 * self.clock.samples_per_bar();
        let why = if slot >= SLOTS || bars == 0 || ((audio.len() / 2) as u64) < frames {
            Some(Refusal::Slot)
        } else if [self.voice, self.fading.map(|f| f.voice)].iter().flatten().any(|v| v.slot == slot)
            || self.in_use(slot)
        {
            Some(Refusal::Busy)
        } else {
            None
        };
        if let Some(why) = why {
            sink.event(LoopEvent::Refused { slot: Some(slot), why });
            return sink.free(audio);
        }
        self.forget(slot, sink);
        self.reset_volume_of_new_part(slot);
        self.put(slot, audio, bars, sink);
    }

    /// `slot` holds the `bars` bars in `audio` from now on, instead of what is still there.
    fn put(&mut self, slot: usize, audio: Box<[f32]>, bars: u32, sink: &mut impl Sink) {
        self.clearing[slot] = false;
        self.empty(slot, sink);
        let numbers = self.numbers(0);
        let len = bars as u64 * self.clock.samples_per_bar();
        self.slots[slot] = Slot { audio: numbers, ..Slot::holding(audio, len, bars) };
        self.invalidate_slot(slot);
        sink.event(LoopEvent::Loaded { slot, bars });
    }

    pub(super) fn stack(&mut self, slot: usize, layers: Layers, muted: u16, sink: &mut impl Sink) {
        let heard = layers.iter().flatten().count();
        let bare = |s: &Slot| s.len > 0 && s.layers.iter().all(Option::is_none);
        let why = match self.slots.get(slot) {
            Some(s) if bare(s) && are_layers(&layers, heard, s.len) => self.in_use(slot).then_some(Refusal::Busy),
            _ => Some(Refusal::Slot),
        };
        if let Some(why) = why {
            sink.event(LoopEvent::Refused { slot: Some(slot), why });
            return layers.into_iter().flatten().for_each(|l| sink.free(l));
        }
        let numbers = self.numbers(heard);
        let s = &mut self.slots[slot];
        (s.layers, s.heard, s.muted, s.audio) = (layers, heard, muted, numbers);
        self.invalidate_slot(slot);
    }

    pub(super) fn retime(
        &mut self,
        bpm: f32,
        semitones: i32,
        audio: [Option<Box<[f32]>>; SLOTS],
        layers: [Layers; SLOTS],
        revisions: [u64; SLOTS],
        sink: &mut impl Sink,
    ) {
        let clock = BarClock::new(self.rate, bpm, self.clock.beats_per_bar);
        let (old_bar, bar) = (self.clock.samples_per_bar(), clock.samples_per_bar());
        let in_use = self.origin.is_some()
            || self.listening
            || self.fading.is_some()
            || self.layering.is_some()
            || self.export.is_some();
        let fits = |slot: usize| {
            let frames = audio[slot].as_ref().map_or(0, |a| (a.len() / 2) as u64);
            let Slot { len, heard, .. } = self.slots[slot];
            let new_len = len / old_bar * bar;
            (len > 0) == audio[slot].is_some()
                && frames >= new_len
                && are_layers(&layers[slot], heard, new_len)
                && revisions[slot] == self.state.slot_revision[slot].load(Relaxed)
        };
        if in_use || !(0..SLOTS).all(fits) {
            sink.event(LoopEvent::Refused { slot: None, why: Refusal::Busy });
            return audio.into_iter().chain(layers.into_iter().flatten()).flatten().for_each(|a| sink.free(a));
        }
        self.set_undo(None, sink);
        for (slot, (audio, layers)) in audio.into_iter().zip(layers).enumerate() {
            let Some(audio) = audio else { continue };
            let Slot { len, heard, muted, solo, .. } = self.slots[slot];
            let bars = len / old_bar;
            self.empty(slot, sink);
            let numbers = self.numbers(heard);
            let new = Slot::holding(audio, bars * bar, bars as u32);
            self.slots[slot] = Slot { layers, heard, muted, solo, audio: numbers, ..new };
            self.invalidate_slot(slot);
        }
        let old = self.click_clock();
        (self.clock, self.free, self.semitones) = (clock, None, semitones);
        self.regrid(old);
        sink.event(LoopEvent::Retimed { bpm: clock.bpm });
    }

    #[allow(clippy::too_many_arguments, reason = "the fields of `LoopCommand::Place`")]
    pub(super) fn place(
        &mut self,
        slot: usize,
        audio: Box<[f32]>,
        bars: u32,
        tempo: Option<(f32, u32)>,
        anchor: u64,
        adjust: bool,
        sink: &mut impl Sink,
    ) {
        let clock = tempo.map_or(self.clock, |(bpm, beats)| BarClock::new(self.rate, bpm, beats));
        let short = ((audio.len() / 2) as u64) < bars as u64 * clock.samples_per_bar();
        let why = if slot >= SLOTS || bars == 0 || short {
            Some(Refusal::Slot)
        } else if self.in_use(slot) || (adjust && self.slots[slot].heard > 0) {
            Some(Refusal::Busy)
        } else if clock != self.clock && self.tempo_fixed(slot) {
            Some(Refusal::Tempo)
        } else {
            None
        };
        let placed = self.state.places.load(Relaxed) + 1;
        if let Some(why) = why {
            self.state.place_refused.store(placed, Relaxed);
            self.state.places.store(placed, Release);
            sink.event(LoopEvent::Refused { slot: Some(slot), why });
            return sink.free(audio);
        }
        if !(adjust && self.keeps_loop(slot)) {
            self.make_room(slot, sink);
        }
        if tempo.is_some() {
            (self.clock, self.free) = (clock, None);
            self.semitones = if adjust { self.semitones } else { 0 };
            sink.event(LoopEvent::Tempo { bpm: self.clock.bpm, beats_per_bar: self.clock.beats_per_bar });
        }
        if self.fades(slot) {
            self.fading = None;
        } else {
            self.hurry_fade();
        }
        if self.voice.is_some_and(|v| v.slot == slot) {
            self.voice = None;
        }
        (self.song, self.queued) = (None, None);
        self.put(slot, audio, bars, sink);
        let anchor = anchor.min(self.now);
        self.origin = Some(anchor);
        let beat = self.clock.samples_per_beat();
        self.click_beat = ((self.now - anchor) as f64 / beat).ceil() as u64;
        self.next_click = anchor + self.clock.beat_at(self.click_beat);
        self.switch_to(slot, anchor, sink);
        self.state.places.store(placed, Release);
    }

    pub(super) fn export(&mut self, slot: usize, whole: bool, into: Box<[f32]>, sink: &mut impl Sink) {
        let seam = self.seam();
        let range = |s: &Slot| {
            let (from, most) = if whole { (0, u64::MAX) } else { (s.start, s.len + seam) };
            (from, most.min(s.buffered().saturating_sub(from)))
        };
        let why = match self.slots.get(slot) {
            None => Some(Refusal::Slot),
            Some(s) if s.len == 0 || self.clearing[slot] => Some(Refusal::Empty),
            Some(_) if self.export.is_some() || self.in_use(slot) => Some(Refusal::Busy),
            Some(s) if whole && s.heard > 0 => Some(Refusal::Busy),
            Some(s) if ((into.len() / 2) as u64) < range(s).1 + s.heard as u64 * s.len => Some(Refusal::Slot),
            Some(_) => None,
        };
        if let Some(why) = why {
            sink.event(LoopEvent::Refused { slot: Some(slot), why });
            return sink.exported(Exported::refused(slot, into));
        }
        let (from, frames) = range(&self.slots[slot]);
        self.export = Some(Export { slot, from, into, frames, done: 0 });
    }

    /// Copies the next piece of the export; hands it over once complete.
    pub(super) fn export_step(&mut self, block: usize, sink: &mut impl Sink) {
        let Some(e) = &mut self.export else { return };
        let s = &self.slots[e.slot];
        let Some(buf) = &s.buffer else { return };
        let all = e.frames + s.heard as u64 * s.len;
        let upto = all.min(e.done + export_frames(block));
        while e.done < upto {
            let (source, at, end) = match e.done.checked_sub(e.frames) {
                None => (Some(buf), e.from + e.done, e.from + e.frames),
                Some(k) => (s.layers[(k / s.len) as usize].as_ref(), k % s.len, s.len),
            };
            let n = (end - at).min(upto - e.done);
            if let Some(source) = source {
                let (to, from) = (2 * e.done as usize, 2 * at as usize);
                let samples = 2 * n as usize;
                e.into[to..to + samples].copy_from_slice(&source[from..from + samples]);
            }
            e.done += n;
        }
        if e.done == all
            && let Some(e) = self.export.take()
        {
            let (s, revision) = (&self.slots[e.slot], self.state.slot_revision[e.slot].load(Relaxed));
            sink.exported(Exported {
                slot: e.slot,
                audio: e.into,
                from: e.from,
                frames: e.frames,
                len: s.len,
                layers: s.heard,
                revision,
                numbers: s.audio,
            });
        }
    }

    /// Copies the next piece of the capture, as far as it is played; hands it over once complete.
    pub(super) fn capture_step(&mut self, block: usize, sink: &mut impl Sink) {
        let Some(c) = &mut self.capture else { return };
        let frames = (c.into.len() / 2) as u64;
        let upto = frames.min(self.now.saturating_sub(c.from)).min(c.done + COPY_SPEED * block as u64);
        if upto > c.done {
            self.history.read(c.from + c.done, self.now, &mut c.into[2 * c.done as usize..2 * upto as usize]);
            c.done = upto;
        }
        if c.done == frames
            && let Some(c) = self.capture.take()
        {
            sink.captured(c.from, c.into);
        }
    }
}
