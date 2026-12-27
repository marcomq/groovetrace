//! What the microphone heard: always written, whether anybody records or not.

/// The last minutes of input, stereo, by frame number. Older frames are written over.
pub(super) struct MicHistory {
    samples: Box<[f32]>,
}

impl MicHistory {
    /// `samples` from `history_buffer`.
    pub fn new(samples: Box<[f32]>) -> Self {
        Self { samples }
    }

    /// Goes on in `samples`, without what was heard so far; the old buffer comes back.
    pub fn replace(&mut self, samples: Box<[f32]>) -> Box<[f32]> {
        std::mem::replace(&mut self.samples, samples)
    }

    /// How many frames it goes back.
    pub fn frames(&self) -> u64 {
        (self.samples.len() / 2) as u64
    }

    pub fn write(&mut self, frame: u64, left: f32, right: f32) {
        let at = 2 * (frame % self.frames()) as usize;
        (self.samples[at], self.samples[at + 1]) = (left, right);
    }

    /// Copies the frames from `from` on, as many as fit `into`; the next one to be written is `now`. What is already
    /// written over comes out silent.
    pub fn read(&self, from: u64, now: u64, into: &mut [f32]) {
        let oldest = now.saturating_sub(self.frames());
        let (mut from, mut into) = (from, into);
        while !into.is_empty() {
            let at = from % self.frames();
            let n = ((into.len() / 2) as u64).min(self.frames() - at);
            let (piece, rest) = into.split_at_mut(2 * n as usize);
            piece.copy_from_slice(&self.samples[2 * at as usize..2 * (at + n) as usize]);
            let lost = oldest.saturating_sub(from).min(n);
            piece[..2 * lost as usize].fill(0.0);
            (from, into) = (from + n, rest);
        }
    }
}
