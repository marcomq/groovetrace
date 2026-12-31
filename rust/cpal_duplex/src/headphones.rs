//! Report the initial headphone status and subsequent changes, including an unknown status.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::headphones_connected;

const EVERY: Duration = Duration::from_secs(2);

/// Dropping the watcher stops polling and joins its thread.
pub struct Headphones {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Headphones {
    /// Return false from the callback to retry delivery on the next poll.
    pub fn watch(mut notify: impl FnMut(Option<bool>) -> bool + Send + 'static) -> std::io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new().name("cpal-headphones".into()).spawn(move || {
            let mut said = None;
            while !stopped.load(Ordering::Relaxed) {
                let connected = headphones_connected();
                if said != Some(connected) && notify(connected) {
                    said = Some(connected);
                }
                std::thread::park_timeout(EVERY);
            }
        })?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for Headphones {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
#[test]
fn the_first_observation_is_sent_even_when_the_route_is_unknown() {
    let now = headphones_connected();
    let (tx, rx) = std::sync::mpsc::channel();
    let watcher = Headphones::watch(move |status| tx.send(status).is_ok()).unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(now));
    drop(watcher);
    assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
}
