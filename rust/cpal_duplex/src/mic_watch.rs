//! Opens the microphone again when it keeps losing samples. On a Mi 9 SE about one start in seven gets a stream that
//! delivers 4 to 20 % too little until it is closed; the system reports no error. Only Android's low latency mode does
//! that, so the new stream goes without it and is later; a microphone that is well must be left alone.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::Result;
use crate::stats::Stats;

/// How long the frames are counted before each decision.
const WINDOW: Duration = Duration::from_secs(1);
/// A new stream delivers unevenly at first.
const SETTLE: Duration = Duration::from_millis(300);
/// Less than this share of the sample rate is a loss: clocks differ by far less, and a block more or less is 2 %.
const ENOUGH: f32 = 0.97;
/// Windows in a row with a loss before a stream that was well is given up: a single stall passes by itself.
const LASTING: usize = 2;
/// The most tries in a row; the first should do, outside the low latency mode none of 58 streams lost samples.
const MOST_TRIES: usize = 10;

/// Decides from what arrives when to open the microphone again.
#[derive(Default)]
struct Flow {
    lossy: usize,
    tries: usize,
}

impl Flow {
    /// After a window in which `share` of the frames arrived.
    fn reopen(&mut self, share: f32) -> bool {
        if share >= ENOUGH {
            *self = Self::default();
            return false;
        }
        self.lossy += 1;
        let again = self.tries < MOST_TRIES && (self.tries > 0 || self.lossy >= LASTING);
        self.tries += usize::from(again);
        again
    }
}

/// Holds the microphone's stream and closes it when dropped.
pub struct MicWatch {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl MicWatch {
    /// `open` is called after the old stream is closed. When it still fails at the last try, `Stats::failed` is set.
    pub fn start<S: Send + 'static>(
        stream: S,
        rate: u32,
        stats: Arc<Stats>,
        open: impl FnMut() -> Result<S> + Send + 'static,
    ) -> Self {
        Self::with_times(stream, rate, stats, open, SETTLE, WINDOW)
    }

    fn with_times<S: Send + 'static>(
        stream: S,
        rate: u32,
        stats: Arc<Stats>,
        mut open: impl FnMut() -> Result<S> + Send + 'static,
        settle: Duration,
        window: Duration,
    ) -> Self {
        let (stop, stopped) = channel::<()>();
        let wait = move |time| stopped.recv_timeout(time) == Err(RecvTimeoutError::Timeout);
        let thread = std::thread::spawn(move || {
            let (mut stream, mut flow) = (Some(stream), Flow::default());
            if !wait(settle) {
                return;
            }
            loop {
                let (since, before) = (Instant::now(), stats.input_frames.load(Relaxed));
                if !wait(window) || stats.failed.load(Relaxed) {
                    return;
                }
                let arrived = stats.input_frames.load(Relaxed).wrapping_sub(before);
                let share = arrived as f32 / (rate as f32 * since.elapsed().as_secs_f32());
                if !flow.reopen(share) {
                    continue;
                }
                eprintln!("cpal_duplex: {:.0} % of the microphone arrive, opening it again", 100.0 * share);
                drop(stream.take());
                match open() {
                    Ok(new) => stream = Some(new),
                    Err(e) => {
                        eprintln!("cpal_duplex: {e}");
                        if flow.tries >= MOST_TRIES {
                            stats.failed.store(true, Relaxed);
                        }
                    }
                }
                if !wait(settle) {
                    return;
                }
            }
        });
        Self { stop: Some(stop), thread: Some(thread) }
    }
}

impl Drop for MicWatch {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use super::*;

    fn reopened(shares: &[f32]) -> Vec<bool> {
        let mut flow = Flow::default();
        shares.iter().map(|&s| flow.reopen(s)).collect()
    }

    #[test]
    fn a_microphone_that_is_well_or_stalls_once_is_left_alone() {
        assert_eq!(reopened(&[1.0, 0.98, 1.02, 0.5, 1.0, 0.0, 1.0]), [false; 7]);
    }

    #[test]
    fn a_lasting_loss_opens_it_again_until_it_is_well() {
        // As measured on a Mi 9 SE.
        let shares = [1.0, 0.887, 0.89, 0.86, 0.94, 1.0, 0.85, 1.0];
        assert_eq!(reopened(&shares), [false, false, true, true, true, false, false, false]);
    }

    #[test]
    fn it_gives_up_after_a_while_and_starts_over_once_it_was_well() {
        let mut flow = Flow::default();
        assert_eq!((0..50).filter(|_| flow.reopen(0.9)).count(), MOST_TRIES);
        assert!(!flow.reopen(1.0));
        assert_eq!((0..50).filter(|_| flow.reopen(0.9)).count(), MOST_TRIES);
    }

    /// Counts the open streams, and delivers only `share` of the frames until it is dropped.
    struct Fake {
        open: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl Fake {
        fn new(open: &Arc<AtomicUsize>, stats: &Arc<Stats>, share: f64) -> Self {
            assert_eq!(open.fetch_add(1, Relaxed), 0, "the old stream is closed first");
            let stop = Arc::new(AtomicBool::new(false));
            let (stopped, stats) = (stop.clone(), stats.clone());
            let thread = std::thread::spawn(move || {
                let (start, mut sent) = (Instant::now(), 0);
                while !stopped.load(Relaxed) {
                    let due = (start.elapsed().as_secs_f64() * 48_000.0 * share) as usize;
                    stats.input_frames.fetch_add(due - sent, Relaxed);
                    sent = due;
                    std::thread::sleep(Duration::from_micros(500));
                }
            });
            Self { open: open.clone(), stop, thread: Some(thread) }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.stop.store(true, Relaxed);
            self.thread.take().unwrap().join().unwrap();
            self.open.fetch_sub(1, Relaxed);
        }
    }

    const QUICK: (Duration, Duration) = (Duration::from_millis(10), Duration::from_millis(200));

    #[test]
    fn the_streams_are_replaced_one_by_one_and_closed_at_the_end() {
        let (stats, open, opened) = (Arc::new(Stats::default()), Arc::default(), Arc::new(AtomicUsize::new(0)));
        let first = Fake::new(&open, &stats, 0.8);
        let (s, o, n) = (stats.clone(), open.clone(), opened.clone());
        let again = move || Ok(Fake::new(&o, &s, if n.fetch_add(1, Relaxed) < 2 { 0.8 } else { 1.0 }));
        let watch = MicWatch::with_times(first, 48_000, stats.clone(), again, QUICK.0, QUICK.1);
        std::thread::sleep(Duration::from_millis(1700));
        assert_eq!((opened.load(Relaxed), open.load(Relaxed)), (3, 1), "two more bad ones, then a good one stays");
        drop(watch);
        assert_eq!(open.load(Relaxed), 0);
        assert!(!stats.failed.load(Relaxed));
    }

    #[test]
    fn a_microphone_that_cannot_be_opened_any_more_is_reported() {
        let stats = Arc::new(Stats::default());
        let no = || Err::<(), _>(crate::Error::NoMicrophone);
        let watch = MicWatch::with_times((), 48_000, stats.clone(), no, QUICK.0, Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(stats.failed.load(Relaxed));
        drop(watch);
    }
}
