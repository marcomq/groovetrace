//! Other bars of a loop: which of the bars a slot holds are played.

use super::*;

impl Looper {
    pub(super) fn trim(&mut self, slot: usize, start: u32, end: u32, sink: &mut impl Sink) {
        if slot >= SLOTS || start >= end || end > self.slots[slot].held_bars || !self.holds(slot) {
            return sink.event(LoopEvent::Refused { slot: Some(slot), why: Refusal::Slot });
        }
        if self.in_use(slot) || self.slots[slot].heard > 0 {
            return sink.event(LoopEvent::Refused { slot: Some(slot), why: Refusal::Busy });
        }
        self.drop_undone(slot, sink);
        if !self.keeps_loop(slot) {
            let before = Before::Range { start: self.slots[slot].start, len: self.slots[slot].len };
            self.set_undo(Some(Undo { slot, clock: self.clock, before }), sink);
        }
        let bar = self.clock.samples_per_bar();
        let s = &mut self.slots[slot];
        (s.start, s.len) = (start as u64 * bar, (end - start) as u64 * bar);
        let available = s.held_bars;
        self.invalidate_slot(slot);
        sink.event(LoopEvent::Trimmed { slot, bars: end - start, bpm: self.clock.bpm, start, available });
        self.play(slot, Switch::NextBar, sink);
    }
}
