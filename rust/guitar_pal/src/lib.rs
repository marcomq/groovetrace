//! GrooveTrace: a guitar effect for the phone, microphone in, loudspeaker or headphones out.
//!
//! ```text
//! engine           Guitar::start: audio, control routes and the threads beside them   ← start reading here
//! audio            the devices, by the crate `cpal_duplex`: its output callback pulls the microphone through dsp::Chain
//! control          mq-bridge: commands in, reports out (the diagram is there)
//! headphones       watches whether headphones are connected
//! mic_analysis     the listening thread: dry microphone → 16 kHz chunks on [audio.mic]
//! loop_control     the looper's control side: slot names, buffers, reports on [loop.status]
//! record_trigger   the record button: listen, find the loop (dsp::repeat), cut it, play it on in time
//! originals        the parts as recorded, for another tempo or pitch; on disk when they are long
//! fine_cut         start and end of the last take, to the millisecond
//! latency_control  measures how late the microphone hears the output
//! song             songs on disk: a folder with song.json and one WAV per loop, saved and loaded by engine::songs
//! song_key         the key of the song, for the circle of fifths
//! export           a part or the whole song as a WAV file, rendered faster than it plays
//! import           a finished song from a WAV or MP3 file: its sections, kept whole or turned into parts
//! backing_control  plays such a song beside the loops: commands to the audio thread, old songs back
//! music            the mq-bridge middleware `music`: audio chunks → notes, chords, beats on [music.events]
//! ```
//!
//! The sound itself never goes through mq-bridge: microphone → ring → `dsp::Chain` → loudspeaker, all inside
//! the audio callbacks. The DSP is the crate `dsp`; the Godot node is the crate `guitar_godot`. Only the
//! emulated device for tests (`audio::memory`) takes the microphone from a topic and plays onto one.

pub mod audio;
mod backing_control;
pub mod control;
mod engine;
mod export;
mod fine_cut;
pub mod import;
mod latency_control;
pub mod loop_control;
mod mic_analysis;
pub mod music;
mod originals;
mod platform;
mod record_trigger;
pub mod song;
mod song_key;

pub use control::Command;
pub use dsp::Params;
pub use dsp::backing::BackingCommand;
pub use dsp::looper::LAYERS;
pub use dsp::params::KNOBS;
pub use engine::{Guitar, Info};
pub use export::Export;
pub use fine_cut::{Cut, FineCut};
pub use import::{Import, Part, Sheet};
pub use loop_control::{LoopAction, LoopStatus};
pub use music::Music;
pub use record_trigger::TakeSettings;
pub use song_parts::key::Key;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("audio: {0}")]
    Audio(String),
    #[error("routes: {0}")]
    Routes(String),
    #[error("song: {0}")]
    Song(String),
}

impl From<song_parts::Error> for Error {
    fn from(e: song_parts::Error) -> Self {
        Self::Song(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Sets up logging where the platform needs it (Android: stderr to logcat); once, before anything else.
pub fn init() {
    platform::init_log();
}
