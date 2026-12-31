//! Microphone in, sound out, a few milliseconds apart, on top of cpal.
//!
//! ```text
//! microphone ─► input callback: Unwrap (Android) ─► ring ─► output callback: MicBuffer ─► your `render` ─► output
//!                         └► your `tap`
//! ```
//!
//! cpal opens the devices; what is added here is what a phone needs to stay low and clean at once:
//! - `Duplex` opens both streams and hands every block to one closure,
//! - `MicBuffer` bridges the two callbacks with the smallest reserve that holds, and fades where it doesn't,
//! - `devices` picks the microphone and tells headphones from the loudspeaker on Android,
//! - `Headphones` reports changes to that status on a background thread,
//! - `init` fetches the Android context, without which cpal panics,
//! - `Stats` counts dropouts and tells the latency the devices report, also while it changes (Bluetooth).
//!
//! The microphone on the headphones, at half the volume:
//!
//! ```no_run
//! use cpal_duplex::{Duplex, Options};
//!
//! let duplex = Duplex::start(
//!     &Options::default(),
//!     |_rate| {
//!         move |mic: Option<&[f32]>, out: &mut [f32]| {
//!             for (frame, mic) in out.chunks_exact_mut(2).zip(mic.unwrap_or_default()) {
//!                 frame.fill(0.5 * *mic);
//!             }
//!         }
//!     },
//!     |_mic_frame| {},
//! )?;
//! std::thread::sleep(std::time::Duration::from_secs(10)); // it plays until it is dropped
//! println!("{} ms", duplex.latency_ms());
//! # Ok::<(), cpal_duplex::Error>(())
//! ```
//!
//! Nothing on the audio threads allocates, locks or prints, except when a stream fails for good.

#![warn(missing_docs)]

#[cfg(target_os = "android")]
mod android;
pub mod devices;
mod duplex;
mod headphones;
mod mic_buffer;
mod mic_watch;
mod stats;
mod unwrap;

pub use cpal;
pub use devices::{ANDROID_MICS, BUILTIN, headphones_connected, mic_sources};
pub use duplex::{Duplex, MAX_FRAMES, Mic, Options};
pub use headphones::Headphones;
pub use mic_buffer::{Breaks, MicBuffer};
pub use stats::{CLIPPED, Stats};

/// Why the audio could not start.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The Android context `init` looks for could not be found.
    #[error("no Android context for audio")]
    Context,
    /// The system has no default output.
    #[error("no output device")]
    NoOutput,
    /// None is connected.
    #[error("no microphone")]
    NoMicrophone,
    /// It could not be opened, e.g. without the permission to record.
    #[error("microphone: {0}")]
    Microphone(cpal::Error),
    /// It could not be opened.
    #[error("output: {0}")]
    Output(cpal::Error),
}

/// A result with this crate's [`enum@Error`].
pub type Result<T> = std::result::Result<T, Error>;

/// Sets the context cpal needs on Android before it lists devices or opens a stream; nothing elsewhere. `Duplex`
/// and `devices` call it themselves. It may be called again after a failure.
pub fn init() -> Result<()> {
    #[cfg(target_os = "android")]
    android::init()?;
    Ok(())
}
