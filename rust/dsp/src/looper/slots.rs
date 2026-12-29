//! What the slots hold: emptying them, and the one step back that `Undo` can take.

use std::sync::atomic::Ordering::Release;

use super::*;

impl Looper {
    /// Clears `slot`, or marks it to be cleared once its fade-out is done.
    pub(super) fn delete(&mut self, slot: usize, sink: &mut impl Sink) {
        if slot >= SLOTS {
            return sink.event(LoopEvent::Refused { slot: Some(slot), why: Refusal::Slot });
        }
        if self.in_use(slot) {
            return sink.event(LoopEvent::Refused { slot: Some(slot), why: Refusal::Busy });
        }
        if self.queued.is_some_and(|(s, _)| s == slot) {
            self.queued = None;
        }
        if self.fades(slot) {
            self.hurry_fade();
        }
        if self.voice.is_some_and(|v| v.slot == slot) {
            (self.song, self.queued, self.origin) = (None, None, None);
            self.fade_out();
            sink.event(LoopEvent::Stopped);
        }
        if self.fades(slot) {
            self.clearing[slot] = true;
            self.invalidate_slot(slot);
        } else {
            self.clear(slot, sink);
        }
    }

    /// Stops at once and empties every slot, with nothing to undo.
    pub(super) fn reset(&mut self, sink: &mut impl Sink) {
        if let Some(e) = self.export.take() {
            sink.free(e.into);
        }
        (self.origin, self.song, self.queued) = (None, None, None);
        (self.voice, self.fading, self.layering) = (None, None, None);
        self.clearing = [false; SLOTS];
        for slot in 0..SLOTS {
            self.forget(slot, sink);
            if self.slots[slot].buffer.is_some() {
                self.empty(slot, sink);
                self.invalidate_slot(slot);
                sink.event(LoopEvent::Cleared { slot });
            }
        }
        self.semitones = 0;
        sink.event(LoopEvent::Stopped);
    }

    pub(super) fn clear(&mut self, slot: usize, sink: &mut impl Sink) {
        if self.slots[slot].buffer.is_none() {
            return;
        }
        self.keep(slot, true, sink);
        self.invalidate_slot(slot);
        sink.event(LoopEvent::Cleared { slot });
    }

    /// Empties `slot` and lets its buffer go.
    pub(super) fn empty(&mut self, slot: usize, sink: &mut impl Sink) {
        Self::free(std::mem::take(&mut self.slots[slot]), sink);
    }

    fn free(slot: Slot, sink: &mut impl Sink) {
        slot.buffer.into_iter().chain(slot.layers.into_iter().flatten()).for_each(|b| sink.free(b));
    }

    /// Moves the loop in `slot`, if it holds one, to where `Undo` finds it.
    fn keep(&mut self, slot: usize, deleted: bool, sink: &mut impl Sink) {
        if self.slots[slot].len == 0 {
            return self.empty(slot, sink);
        }
        let held = std::mem::take(&mut self.slots[slot]);
        self.set_undo(Some(self.undo_to(slot, Before::Loop { held, deleted })), sink);
    }

    /// A new loop is about to go into `slot`: the loop there is kept, but one deleted earlier is not its past.
    pub(super) fn make_room(&mut self, slot: usize, sink: &mut impl Sink) {
        if std::mem::take(&mut self.clearing[slot]) {
            self.clear(slot, sink);
        }
        self.reset_volume_of_new_part(slot);
        let deleted = |u: &Undo| u.slot == slot && matches!(u.before, Before::Loop { deleted: true, .. });
        if self.undo.as_ref().is_some_and(deleted) {
            self.forget(slot, sink);
        }
        self.keep(slot, false, sink);
    }

    /// Whether `Undo` holds a whole loop of `slot`, not only another range of it.
    pub(super) fn keeps_loop(&self, slot: usize) -> bool {
        self.undo.as_ref().is_some_and(|u| u.slot == slot && matches!(u.before, Before::Loop { .. }))
    }

    /// Drops what `Undo` holds for `slot`.
    pub(super) fn forget(&mut self, slot: usize, sink: &mut impl Sink) {
        if self.undo.as_ref().is_some_and(|u| u.slot == slot) {
            self.set_undo(None, sink);
        }
    }

    pub(super) fn undo_to(&self, slot: usize, before: Before) -> Undo {
        Undo { slot, clock: self.clock, semitones: self.semitones, before }
    }

    pub(super) fn set_undo(&mut self, next: Option<Undo>, sink: &mut impl Sink) {
        if let Some(Undo { before: Before::Loop { held, .. }, .. }) = std::mem::replace(&mut self.undo, next) {
            Self::free(held, sink);
        }
    }

    /// Whether the tempo and the pitch have to stay for the loops in other slots than `slot`.
    pub(super) fn tempo_fixed(&self, slot: usize) -> bool {
        self.slots.iter().enumerate().any(|(i, s)| i != slot && s.len > 0)
    }

    /// Why `u` can't be undone now.
    pub(super) fn undo_refusal(&self, u: &Undo) -> Option<Refusal> {
        if self.in_use(u.slot) || self.clearing[u.slot] {
            Some(Refusal::Busy)
        } else if (u.clock, u.semitones) != (self.clock, self.semitones) && self.tempo_fixed(u.slot) {
            Some(Refusal::Tempo)
        } else {
            None
        }
    }

    /// The slot whose loop from before `Undo` can bring back now.
    pub(super) fn undoable(&self) -> Option<usize> {
        self.undo.as_ref().filter(|u| self.undo_refusal(u).is_none()).map(|u| u.slot)
    }

    /// A part that plays goes on playing, at the same place of the grid; a stopped one stays stopped.
    pub(super) fn undo(&mut self, slot: usize, sink: &mut impl Sink) {
        if self.undoable() != Some(slot) && self.top_layer() == Some(slot) {
            return self.undo_layer(slot, sink);
        }
        let why = match self.undo.as_ref().filter(|u| u.slot == slot) {
            None => Some(Refusal::Empty),
            Some(u) => self.undo_refusal(u),
        };
        if let Some(why) = why {
            return sink.event(LoopEvent::Refused { slot: Some(slot), why });
        }
        let Some(Undo { clock, semitones, before, .. }) = self.undo.take() else { return };
        let newer_clock = std::mem::replace(&mut self.clock, clock);
        let newer_semitones = std::mem::replace(&mut self.semitones, semitones);
        let s = &mut self.slots[slot];
        let newer = match before {
            Before::Range { start, len } => {
                let range = Before::Range { start: s.start, len: s.len };
                (s.start, s.len) = (start, len);
                Some(range)
            }
            Before::Loop { held, .. } => {
                let held = std::mem::replace(s, held);
                (held.len > 0).then_some(Before::Loop { held, deleted: false })
            }
        };
        self.undo = newer.map(|before| Undo { slot, clock: newer_clock, semitones: newer_semitones, before });
        self.invalidate_slot(slot);
        if self.fades(slot) {
            self.fading = None;
        }
        let playing = self.voice.take_if(|v| v.slot == slot);
        if clock != newer_clock {
            let old = self.free.take().unwrap_or(newer_clock);
            self.regrid(old);
            sink.event(LoopEvent::Tempo { bpm: clock.bpm, beats_per_bar: clock.beats_per_bar });
            if self.origin.is_some() {
                self.queued = None;
                self.start_transport();
            }
        }
        let bars = (self.slots[slot].len / clock.samples_per_bar()) as u32;
        sink.event(LoopEvent::Restored { slot, bars });
        if let Some(v) = playing {
            self.song = None;
            let start = if clock == newer_clock { v.start } else { self.now };
            self.switch_to(slot, start, sink);
        }
    }

    /// The number of a new audio, for `LoopState::slot_audio`.
    pub(super) fn number(&mut self) -> u64 {
        self.numbered += 1;
        self.numbered
    }

    /// The same for a loop and the `layers` over it.
    pub(super) fn numbers(&mut self, layers: usize) -> [u64; TRACKS] {
        std::array::from_fn(|i| if i <= layers { self.number() } else { 0 })
    }

    pub(super) fn invalidate_slot(&self, slot: usize) {
        for (shown, audio) in self.state.slot_audio[slot].iter().zip(self.slots[slot].audio) {
            shown.store(audio, Relaxed);
        }
        self.state.slot_revision[slot].fetch_add(1, Release);
    }

    /// Whether `slot` holds a loop that is not about to be cleared.
    pub(super) fn holds(&self, slot: usize) -> bool {
        self.slots[slot].len > 0 && !self.clearing[slot]
    }

    /// Whether `slot` is being played over or copied out.
    pub(super) fn in_use(&self, slot: usize) -> bool {
        self.layering.is_some_and(|l| l.slot == slot) || self.export.as_ref().is_some_and(|e| e.slot == slot)
    }
}
