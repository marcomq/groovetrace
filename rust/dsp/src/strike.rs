//! When a string is struck, to a few ms: the level of the pick's noise now against just before, sample by sample.
//! Made for the audio thread; `rhythm` hears softer strikes, but only to the hop.

use crate::filter::{Biquad, OnePole};

const NOW_S: f32 = 0.003;
const BEFORE_S: f32 = 0.05;
/// So many times the power just before is a strike, if it is at least `FLOOR` more.
const RATIO: f32 = 2.5;
const FLOOR: f32 = 3e-6;
/// A strum's strings, and the ringing after it, are one strike.
const GAP_S: f32 = 0.1;
/// The pick is heard up here, the strings that still ring hardly.
pub(crate) const PICK_HZ: f32 = 1500.0;
const DEAF_Q: f32 = 1.0;
/// `push_sure` waits so long, and listens for the second span of it.
const SURE_S: f32 = 0.014;
const LISTEN_S: f32 = 0.01;
/// Of a click over a phone's loudspeaker less than 0.4 % of the power is beside its tone, of a strike nearly all.
const BESIDE_TONE: f32 = 0.01;

pub struct Strikes {
    pick: OnePole,
    deaf: [Biquad; 4],
    now: OnePole,
    before: OnePole,
    gap: u32,
    wait: u32,
    loud: bool,
    /// The power of the last sample beside the metronome's tones, and with them.
    power: [f32; 2],
    heard: [f32; 2],
    sure: u32,
    listen: u32,
    unsure: u32,
}

impl Strikes {
    /// `deaf_to`: the metronome's two tones in Hz, which a loudspeaker plays into the microphone.
    pub fn new(rate: f32, [a, b]: [f32; 2]) -> Self {
        let pole = |hz| {
            let mut f = OnePole::new();
            f.set_cutoff(rate, hz);
            f
        };
        let slow = |s: f32| pole(1.0 / (std::f32::consts::TAU * s));
        Self {
            pick: pole(PICK_HZ),
            deaf: [a, a, b, b].map(|hz| Biquad::notch(rate, hz, DEAF_Q)),
            now: slow(NOW_S),
            before: slow(BEFORE_S),
            gap: (GAP_S * rate) as u32,
            wait: 0,
            loud: false,
            power: [0.0; 2],
            heard: [0.0; 2],
            sure: (SURE_S * rate) as u32,
            listen: (LISTEN_S * rate) as u32,
            unsure: 0,
        }
    }

    /// Whether a strike begins with `x`.
    pub fn push(&mut self, x: f32) -> bool {
        let pick = self.pick.highpass(x);
        self.push_pick(pick)
    }

    /// The same for the noise of the pick alone.
    fn push_pick(&mut self, all: f32) -> bool {
        let y = self.deaf.iter_mut().fold(all, |y, f| f.process(y));
        self.power = [y * y, all * all];
        let now = self.now.lowpass(y * y);
        let loud = now > RATIO * self.before.lowpass(y * y) + FLOOR;
        let struck = loud && !self.loud && self.wait == 0;
        self.loud = loud;
        self.wait = if struck { self.gap } else { self.wait.saturating_sub(1) };
        struck
    }

    /// Whether a strike began `sure_frames` before `x` that is not the metronome's own click.
    pub fn push_sure(&mut self, x: f32) -> bool {
        let pick = self.pick.highpass(x);
        self.push_sure_pick(pick)
    }

    /// The same for the noise of the pick alone.
    pub(crate) fn push_sure_pick(&mut self, pick: f32) -> bool {
        if self.push_pick(pick) {
            (self.unsure, self.heard) = (self.sure, [0.0; 2]);
            return false;
        }
        if self.unsure == 0 {
            return false;
        }
        if self.unsure <= self.listen {
            self.heard = [self.heard[0] + self.power[0], self.heard[1] + self.power[1]];
        }
        self.unsure -= 1;
        if self.unsure > 0 {
            return false;
        }
        let struck = self.heard[0] > BESIDE_TONE * self.heard[1];
        if !struck {
            self.wait = 0;
        }
        struck
    }

    pub fn sure_frames(&self) -> u64 {
        self.sure as u64
    }
}
