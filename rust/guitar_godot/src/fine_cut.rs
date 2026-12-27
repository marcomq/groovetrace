//! The fine cut of the last take: its picture, what another start and end come to, and how the seam sounds. All
//! places are frames of the take.

use godot::prelude::*;
use guitar_pal::{Command, FineCut};

use crate::GuitarNode;

#[godot_api(secondary)]
impl GuitarNode {
    /// Makes `fine_cut` have the part in `slot`, soon after; `loop_event` "refused" when it can't.
    #[func]
    fn open_fine_cut(&self, slot: i64) {
        self.send(Command::OpenCut { slot: slot.max(0) as usize });
    }

    /// The last take, while the part in `slot` is cut out of it: its number `take`, `frames`, `rate`, the loop's `start` and `end`, whether
    /// its length is `free` or whole bars of the other parts. Empty once the take is gone, until
    /// `open_fine_cut`.
    #[func]
    fn fine_cut(&self, slot: i64) -> VarDictionary {
        let Some(c) = self.cut_of(slot) else { return VarDictionary::new() };
        let end = c.start + c.len;
        vdict! {
            "take" => c.take_id() as i64,
            "frames" => c.frames() as i64,
            "rate" => c.rate() as f64,
            "start" => c.start as i64,
            "end" => end as i64,
            "free" => c.free,
        }
    }

    /// Where strings were struck in it; empty until that is known, soon after the take.
    #[func]
    fn fine_cut_strikes(&self, slot: i64) -> PackedInt32Array {
        self.cut_of(slot).map(|c| c.strikes().iter().map(|&at| at as i32).collect()).unwrap_or_default()
    }

    /// How loud it is, 0 to 1, in each of `points` pieces between `from` and `to`.
    #[func]
    fn fine_cut_wave(&self, slot: i64, from: i64, to: i64, points: i64) -> PackedFloat32Array {
        let points = points.clamp(0, 4096) as usize;
        self.cut_of(slot).map(|c| c.wave(frame(from), frame(to), points).into()).unwrap_or_default()
    }

    /// What a loop from `start` to `end` comes to: `start`, `end`, `bars`, `bpm`; empty when it can't be played.
    #[func]
    fn fine_cut_plan(&self, slot: i64, start: i64, end: i64) -> VarDictionary {
        let Some(c) = self.cut_of(slot).and_then(|c| c.plan(frame(start), frame(end))) else {
            return VarDictionary::new();
        };
        let end = c.start + c.len;
        vdict! { "start" => c.start as i64, "end" => end as i64, "bars" => c.bars as i64, "bpm" => c.bpm as f64 }
    }

    /// Cuts the part in `slot` from `start` to `end` of `take`; `take_event` says "took", or `loop_event` "refused"
    /// when there is another take by now.
    #[func]
    fn cut_take(&mut self, slot: i64, start: i64, end: i64, take: i64) {
        self.send(Command::CutTake {
            slot: slot.max(0) as usize,
            start: frame(start),
            end: frame(end),
            take: Some(take as u64),
        });
    }

    /// Stops the loops and plays the last second before `end`, then the first one after `start`, as the loop would.
    #[func]
    fn play_seam(&self, slot: i64, start: i64, end: i64) -> bool {
        let played = self.guitar.as_ref().map(|g| g.play_seam(slot.max(0) as usize, frame(start), frame(end)));
        let ok = matches!(played, Some(Ok(true)));
        self.report(played.map(|r| r.map(|_| ())));
        ok
    }
}

impl GuitarNode {
    fn cut_of(&self, slot: i64) -> Option<FineCut> {
        self.guitar.as_ref()?.fine_cut(usize::try_from(slot).ok()?)
    }
}

fn frame(at: i64) -> usize {
    at.max(0) as usize
}
