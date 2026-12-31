//! What happens to every block of microphone, whatever drives it: the clean `dsp::Chain::front`, the looper (it
//! records that clean signal and adds the loops), `dsp::Chain::back` with the effects on both, and on top the
//! metronome and a finished song to play along with. The display gets pairs in mono: the microphone as the front left it, so the
//! flower follows the playing even when it isn't heard, and the result. The output callback of `cpal_duplex`
//! and the emulated device (`memory.rs`) both run it, so a test on the emulator runs the same code as the phone.

use std::sync::Arc;

use dsp::backing::Backing;
use dsp::chain::LIMIT;
use dsp::looper::{LoopState, Looper};
use dsp::{Chain, Params};

use crate::backing_control::BackingAudio;
use crate::latency_control::LatencyAudio;
use crate::loop_control::LoopAudio;

/// The largest block `run` takes at once.
pub use cpal_duplex::MAX_FRAMES;

pub struct Process {
    chain: Chain,
    looping: (Looper, LoopAudio),
    backing: (Backing, BackingAudio),
    latency: LatencyAudio,
    params: Arc<Params>,
    display: rtrb::Producer<f32>,
    pub left: Box<[f32]>,
    pub right: Box<[f32]>,
    mic: Box<[f32]>,
    clicks: Box<[f32]>,
}

impl Process {
    pub fn new(
        rate: u32,
        params: Arc<Params>,
        display: rtrb::Producer<f32>,
        looper: LoopAudio,
        backing: BackingAudio,
        latency: LatencyAudio,
    ) -> Self {
        Self {
            chain: Chain::new(rate as f32, params.clone()),
            looping: (Looper::new(rate as f32), looper),
            backing: (Backing::new(rate as f32), backing),
            latency,
            params,
            display,
            left: vec![0.0; MAX_FRAMES].into_boxed_slice(),
            right: vec![0.0; MAX_FRAMES].into_boxed_slice(),
            mic: vec![0.0; MAX_FRAMES].into_boxed_slice(),
            clicks: vec![0.0; MAX_FRAMES].into_boxed_slice(),
        }
    }

    pub fn loop_state(&self) -> Arc<LoopState> {
        self.looping.0.state()
    }

    /// Processes `mic` (at most `MAX_FRAMES`) into the first `mic.len()` frames of `left` and `right`.
    pub fn run(&mut self, mic: &[f32]) {
        let n = mic.len();
        let (left, right) = (&mut self.left[..n], &mut self.right[..n]);
        self.chain.front(mic, left, right);
        for ((m, l), r) in self.mic.iter_mut().zip(left.iter()).zip(right.iter()) {
            *m = 0.5 * (l + r);
        }
        let (looper, io) = &mut self.looping;
        let headphones = self.params.headphones();
        looper.set_offset_ms(self.params.latency_ms.get());
        looper.set_headphones(headphones);
        looper.set_monitor(self.params.monitor.get() > 0.5 && headphones != Some(false));
        looper.set_click(self.params.click_volume.get(), self.params.click_accent.get() > 0.5);
        while let Some(cmd) = io.next_command() {
            looper.command(cmd, io);
        }
        let clicks = &mut self.clicks[..n];
        looper.process(left, right, clicks, io);
        self.chain.back(left, right);
        for ((l, r), c) in left.iter_mut().zip(right.iter_mut()).zip(clicks.iter()) {
            (*l, *r) = (rounded(*l + c), rounded(*r + c));
        }
        let (backing, io) = &mut self.backing;
        io.run(backing, left, right);
        self.looping.0.played(left, right);
        self.latency.run(mic, left, right);
        for ((m, l), r) in self.mic.iter().zip(left.iter()).zip(right.iter()) {
            if self.display.slots() < 2 {
                break;
            }
            let _ = self.display.push(*m);
            let _ = self.display.push(0.5 * (l + r));
        }
    }
}

/// Never over 1: what the click adds over the limiter's `LIMIT` bends towards it instead of being cut off. Below
/// that nothing changes.
fn rounded(x: f32) -> f32 {
    let room = 1.0 - LIMIT;
    if x.abs() <= LIMIT { x } else { (LIMIT + room * ((x.abs() - LIMIT) / room).tanh()).copysign(x) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_over_the_limit_is_rounded_and_nothing_is_cut_off() {
        for i in -89..=89 {
            let x = i as f32 / 100.0;
            assert_eq!(rounded(x), x);
        }
        let loud: Vec<f32> = (0..=45).map(|i| rounded(LIMIT + i as f32 / 100.0)).collect();
        assert!(loud.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 0.0101), "no step: {loud:?}");
        assert!(loud.iter().all(|x| *x <= 1.0) && rounded(LIMIT + 0.15) < 0.99);
        assert_eq!(rounded(-1.2), -rounded(1.2));
    }
}
