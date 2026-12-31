//! What goes into the looper and what comes out of it.

use super::{LAYERS, SLOTS, SONG_PARTS, TRACKS};

/// The layers over one loop, the oldest first and none left out between them.
pub type Layers = [Option<Box<[f32]>>; LAYERS];

/// When a queued slot takes over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    NextBar,
    /// When the loop that plays now comes round to its start.
    LoopEnd,
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant, reason = "a boxed song would be freed on the audio thread")]
pub enum LoopCommand {
    /// Only while stopped. With loops, which are cut to the grid, only the metronome's own tempo until the next one
    /// plays or is recorded.
    Tempo {
        bpm: f32,
        beats_per_bar: u32,
    },
    /// Plays only the bars from `start` to `end` of the ones `slot` holds; the others stay to choose from.
    Trim {
        slot: usize,
        start: u32,
        end: u32,
    },
    /// Plays `slot` endlessly: at once when stopped, else at the `switch`. Its own slot again cancels a queued switch.
    Play {
        slot: usize,
        switch: Switch,
    },
    /// At once; a `FadeOut` that still sounds is cut short.
    Stop,
    /// As `Stop`, but the loop fades out over `seconds`.
    FadeOut {
        seconds: f32,
    },
    /// Sets the volume of the part in `slot`: 1 as recorded, up to `MAX_GAIN`. A new part starts at 1.
    Volume {
        slot: usize,
        gain: f32,
    },
    Delete {
        slot: usize,
    },
    /// Swaps what `slot` holds with what it held before the last `Delete`, `Place` or `Trim`: a second `Undo` brings the newer
    /// loop back. Else takes the newest layer off. Only for `LoopSnapshot::undo`.
    Undo {
        slot: usize,
    },
    /// Adds what is played to the loop that plays in `slot`, as a layer of its own, until the next `Layer` or until
    /// another loop plays. `buffer` from `layer_buffer`. Refused over a loudspeaker and above `LAYERS`.
    Layer {
        slot: usize,
        buffer: Box<[f32]>,
    },
    /// Puts back the layer `Undo` took off. Only for `LoopSnapshot::redo`.
    Redo {
        slot: usize,
    },
    /// Copies the loop in `slot` with its seam, and after it each layer, into `into` and hands them to `Sink::exported`.
    /// `whole`: all bars the slot holds, those trimmed away too; refused with layers.
    /// One at a time; refused while the slot is empty or played over.
    Export {
        slot: usize,
        whole: bool,
        into: Box<[f32]>,
    },
    /// Puts a loop of `bars` bars at this tempo into `slot`, e.g. from a file: stereo, its seam after it.
    /// Refused while the slot plays or is played over.
    Load {
        slot: usize,
        audio: Box<[f32]>,
        bars: u32,
    },
    /// Puts `layers`, each exactly as long as the loop, over the one just loaded into `slot`; `muted` as in
    /// `LoopSnapshot::slot_muted`.
    Stack {
        slot: usize,
        layers: Layers,
        muted: u16,
    },
    /// Silences a track of `slot`: 0 is the loop, 1 its first layer.
    Mute {
        slot: usize,
        track: usize,
        on: bool,
    },
    /// Only the tracks with this on are heard, muted or not.
    Solo {
        slot: usize,
        track: usize,
        on: bool,
    },
    /// Clicks on every beat: of the loops, or without one, of the tempo set.
    Metronome(bool),
    /// Whether the clicks are heard. Silent, the metronome goes on: its beats, and how the strikes sit on them.
    Click(bool),
    /// The metronome joins who is playing already, before the first part: its beat 0 is what the microphone heard at
    /// frame `heard`.
    Join {
        bpm: f32,
        beats_per_bar: u32,
        heard: u64,
    },
    /// What is played now becomes a take (`Capture`): over a loudspeaker, the metronome is silent meanwhile.
    Listening(bool),
    /// Another buffer for the microphone's history, from `history_buffer`: it bounds the length of a take. What the
    /// old one holds is gone; it stays until a running take or capture is through.
    History {
        buffer: Box<[f32]>,
    },
    /// Stops at once and empties every slot.
    Reset,
    /// Copies the microphone's history from frame `from` (`LoopSnapshot::frame`) into `into`, stereo, and hands it to
    /// `Sink::captured` once that much is played; what it no longer holds stays silent. One at a time.
    Capture {
        from: u64,
        into: Box<[f32]>,
    },
    /// Puts a loop of `bars` bars into `slot` and plays it as if it had begun at frame `anchor`, bar 0 there:
    /// the loop goes on where the player is. With `tempo` (bpm, beats per bar), that tempo first; another one than
    /// now is refused while another slot holds a loop. `adjust`: another cut of the take placed there before, so
    /// `Undo` still goes back to the loop from before that take.
    Place {
        slot: usize,
        audio: Box<[f32]>,
        bars: u32,
        tempo: Option<(f32, u32)>,
        anchor: u64,
        adjust: bool,
    },
    /// All loops at another tempo or pitch, as long as before in bars: `audio` holds each one again, with its seam, and
    /// `layers` what is over it, made from the loop at `revisions` (`LoopState::slot_revision`). Only while nothing sounds and no take runs; refused if a
    /// loop changed since. Nothing from before can be undone afterwards.
    Retime {
        bpm: f32,
        semitones: i32,
        audio: [Option<Box<[f32]>>; SLOTS],
        layers: [Layers; SLOTS],
        revisions: [u64; SLOTS],
    },
    /// The loops about to be loaded were already moved by so many semitones, for `LoopSnapshot::semitones`.
    Semitones(i32),
    /// Plays `parts[..len]`, (slot, times) each, from the end of the loop playing now; after the last, again
    /// from `parts[again]`. Any other `Play`, `Stop` or `Place` ends it.
    Song {
        parts: [(usize, u32); SONG_PARTS],
        len: usize,
        again: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Nothing recorded in the slot.
    Empty,
    /// The slot is in use, or something else runs that this would disturb.
    Busy,
    /// The tempo changes only while stopped and with all slots empty.
    Tempo,
    /// No such slot.
    Slot,
    /// A layer over the loudspeaker would record the loop with it.
    Speaker,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoopEvent {
    /// `slot` plays `bars` bars from bar `start` on, of the `available` ones it holds.
    Trimmed {
        slot: usize,
        bars: u32,
        bpm: f32,
        start: u32,
        available: u32,
    },
    Playing {
        slot: usize,
    },
    Queued {
        slot: usize,
    },
    Stopped,
    Cleared {
        slot: usize,
    },
    Loaded {
        slot: usize,
        bars: u32,
    },
    /// `Undo` brought this loop back.
    Restored {
        slot: usize,
        bars: u32,
    },
    /// A layer is recorded, undone or put back: so many play now.
    Layers {
        slot: usize,
        layers: u32,
    },
    Tempo {
        bpm: f32,
        beats_per_bar: u32,
    },
    /// All loops play at this tempo from now on.
    Retimed {
        bpm: f32,
    },
    Refused {
        slot: Option<usize>,
        why: Refusal,
    },
}

/// A loop copied out by `LoopCommand::Export`.
#[derive(Debug)]
pub struct Exported {
    pub slot: usize,
    pub(super) audio: Box<[f32]>,
    /// Where the copy begins in what the slot holds.
    pub from: u64,
    /// Of the loop with its seam; 0: the export was refused.
    pub frames: u64,
    /// Of each layer.
    pub(super) len: u64,
    pub(super) layers: usize,
    pub revision: u64,
    /// As in `LoopState::slot_audio`.
    pub numbers: [u64; TRACKS],
}

impl Exported {
    pub(super) fn refused(slot: usize, audio: Box<[f32]>) -> Self {
        Self { slot, audio, from: 0, frames: 0, len: 0, layers: 0, revision: 0, numbers: [0; TRACKS] }
    }

    /// The loop, stereo, with its seam.
    pub fn audio(&self) -> &[f32] {
        &self.audio[..2 * self.frames as usize]
    }

    /// The layers over it, stereo, without a seam: they go round.
    pub fn layers(&self) -> impl Iterator<Item = &[f32]> {
        let (start, len) = (2 * self.frames as usize, 2 * self.len as usize);
        (0..self.layers).map(move |i| &self.audio[start + i * len..start + (i + 1) * len])
    }

    /// All samples held, layers included.
    pub fn samples(&self) -> usize {
        2 * (self.frames as usize + self.layers * self.len as usize)
    }

    pub fn into_buffer(self) -> Box<[f32]> {
        self.audio
    }
}

/// Where the looper's reports and spent buffers go: rings to other threads, in the app.
pub trait Sink {
    fn event(&mut self, e: LoopEvent);
    fn free(&mut self, buffer: Box<[f32]>);
    /// From `LoopCommand::Export`.
    fn exported(&mut self, copy: Exported) {
        self.free(copy.into_buffer());
    }
    /// `audio` holds the microphone's history from frame `from` on, from `LoopCommand::Capture`.
    fn captured(&mut self, from: u64, audio: Box<[f32]>) {
        let _ = from;
        self.free(audio);
    }
}
