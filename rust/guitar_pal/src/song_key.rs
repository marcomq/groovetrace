//! The key of the song, on a thread of its own: found anew whenever the parts are saved or loaded, from the copies
//! made for that.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};

use dsp::looper::LoopSnapshot;
use song_parts::key::{Key, chords, of_parts};

#[derive(Default)]
struct Keys {
    /// Of most of the song.
    main: Option<Key>,
    slots: HashMap<usize, Option<Key>>,
}

/// Its thread ends when it is dropped, after the key it may be looking for.
pub(crate) struct SongKey {
    parts: mpsc::Sender<Vec<(usize, Vec<f32>)>>,
    keys: Arc<Mutex<Keys>>,
}

impl SongKey {
    pub fn start(rate: f32) -> Self {
        let (parts, songs) = mpsc::channel::<Vec<(usize, Vec<f32>)>>();
        let keys = Arc::new(Mutex::new(Keys::default()));
        let found = keys.clone();
        let spawned = std::thread::Builder::new().name("guitar-key".into()).spawn(move || {
            while let Ok(first) = songs.recv() {
                let newest = songs.try_iter().last().unwrap_or(first);
                let (slots, chords): (Vec<_>, Vec<_>) =
                    newest.into_iter().map(|(slot, audio)| (slot, chords(&audio, rate))).unzip();
                let song = of_parts(&chords);
                let slots = slots.into_iter().zip(song.parts).collect();
                *found.lock().unwrap_or_else(|e| e.into_inner()) = Keys { main: song.main, slots };
            }
        });
        if let Err(e) = spawned {
            eprintln!("guitar_pal: no key: {e}");
        }
        Self { parts, keys }
    }

    /// All parts of the song, by slot, from `heard`.
    pub fn listen(&self, parts: Vec<(usize, Vec<f32>)>) {
        let _ = self.parts.send(parts);
    }

    /// The key of the part playing, else of most of the song; `None` without parts or when it is unsure.
    pub fn now(&self, st: &LoopSnapshot) -> Option<Key> {
        if st.slot_bars.iter().all(|&bars| bars == 0) {
            return None;
        }
        let keys = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        st.playing.and_then(|slot| keys.slots.get(&slot)).unwrap_or(&keys.main).clone()
    }
}

/// What is heard of a part, in mono: stereo `tracks`, the loop and then its layers, without those `muted` (bits as
/// in `LoopSnapshot::slot_muted`), `samples` of each.
pub(crate) fn heard<'a>(tracks: impl Iterator<Item = &'a [f32]>, muted: u32, samples: usize) -> Vec<f32> {
    let mut mono = vec![0.0; samples / 2];
    for (_, track) in tracks.enumerate().filter(|(i, _)| muted >> i & 1 == 0) {
        for (to, from) in mono.iter_mut().zip(track.as_chunks::<2>().0) {
            *to += 0.5 * (from[0] + from[1]);
        }
    }
    mono
}
