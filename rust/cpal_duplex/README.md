# cpal_duplex

Microphone in, sound out, a few milliseconds apart and without crackles, on top of [cpal](https://github.com/RustAudio/cpal).
Android, macOS, Linux and Windows. It is no fork: cpal opens the devices, this crate adds what every app with a live
microphone has to write again.

```rust
use cpal_duplex::{Duplex, Options};

let duplex = Duplex::start(
    &Options::default(),
    |_rate| {
        // Built once the sample rate is known; the closure below runs on the audio thread.
        move |mic: Option<&[f32]>, out: &mut [f32]| {
            for (frame, mic) in out.chunks_exact_mut(2).zip(mic.unwrap_or_default()) {
                frame.fill(*mic);
            }
        }
    },
    |_mic_frame| {}, // every microphone frame, e.g. for an analysis in another thread
)?;
println!("{} ms", duplex.latency_ms());
```

What it takes care of:

| | |
|---|---|
| Uneven callbacks | `MicBuffer` keeps the smallest reserve that holds. When it runs dry the sound fades instead of clicking; when clocks drift apart, the surplus is crossfaded away. |
| Buffer size | 192 frames on Android and macOS, clamped to what the device can. The platforms' own choice was 18 ms of queue on a phone and 512 frames on a Mac. Over Bluetooth on Android, and on Linux and Windows, the platform chooses. |
| Android context | Fetched even in a library loaded with dlopen (Godot, plain JNI); cpal panics without it. `init()` does it for an app that opens cpal streams of its own. |
| Devices | Built-in, back, USB and headset microphone on Android, where the default would follow a plugged-in headset; names elsewhere. Headphones or loudspeaker. |
| Overflow | A knock on some phones makes samples wrap from +1 to -1; that is undone. |
| Lost samples | Android's low latency microphone silently loses 4 to 20 % on some phones (seen on a Mi 9 SE). That is noticed within seconds, and the microphone goes on in the normal mode, which is later. Needs [this change to cpal](https://github.com/RustAudio/cpal/pull/1491), see `[patch.crates-io]` in `rust/Cargo.toml`. |
| Figures | Dropouts, clipped samples and the latency the devices report, also while it changes. |

`Options::mic: None` plays only, `mic_required: false` goes on when the microphone can't be opened, and `stereo_mic`
hands over interleaved stereo.

## Why not just cpal, or Rodio?

The hard part of a live microphone is not opening the devices but what lies between them. Microphone and output are two
streams with callbacks of their own: they start at different times, come in blocks of different sizes, and may run on
clocks that differ slightly. Whoever puts a queue in between has to choose: a short one runs dry and crackles, a long
one is safe but late. And even a well chosen length is wrong after a while, or on the next device.

This crate makes that choice while it runs. It starts with a short reserve, lets it grow only when it did run dry, and
takes out what piles up. Both are faded, so a gap is a short dip instead of a crackle. That is its one real advantage;
the rest of the table above is work saved.

| | Good for | With a live microphone |
|---|---|---|
| **cpal_duplex** | Hearing the microphone, or something made from it, at once | One closure with microphone and output, a reserve that adapts, figures about it |
| [cpal](https://github.com/RustAudio/cpal) | Full control over single streams | Two separate streams. Its `feedback` example joins them by a queue of fixed length, 150 ms by default, and prints a message when one side falls behind |
| [Rodio](https://github.com/RustAudio/rodio) | Playing files and sounds: decoders, mixer, effects, queues; also recording | Built on cpal. The microphone is a source like a file; both buffer sizes can be set, but its documentation describes no matching of the two sides |
| [Kira](https://github.com/tesselode/kira) | Game sound: mixer, tweens, clocks | Made for playback |
| [Oboe](https://github.com/google/oboe) | Android, in C++ | The nearest relative: `FullDuplexStream` joins both sides and `LatencyTuner` grows the output buffer after dropouts. Android only, and it brings a C++ build along |
| [RtAudio](https://github.com/thestk/rtaudio), [PortAudio](https://www.portaudio.com) | Desktop, in C and C++, with Rust bindings | Open both sides as one duplex stream |

The comparison is from the documentation and source of the others (December 2026), not from measurements against them.

**Take something else** when you only play sounds (Rodio, Kira) or only record (cpal). They fit better, and their
latency is not worse for lack of this crate: it does not make cpal itself faster.

**What it does not do:** decode files, mix, convert between sample rates (both devices run at one), or join both sides
into one stream of the system. The output is stereo. Latency on phones has not been measured with this version yet.

## Measured

`cargo run --release --example latency -- [frames] [seconds] [load]` plays silence and prints what the default devices
report. MacBook Air, built-in microphone and speakers, 20 s at 40 % load, no gap or dropout in any of them:

| Buffer | Microphone to output |
|---|---|
| 512 frames (what macOS chooses) | 35.8 ms |
| 192 frames (default) | 15.8 ms |
| 128 frames | 11.8 ms |

These are the devices' own figures plus the reserve, not a measurement through the air.

## Use

```toml
[dependencies]
cpal_duplex = "0.1"
```

Rust 1.88 or newer. What the app itself has to bring:

- Android: the permission `RECORD_AUDIO`, granted before `start`.
- macOS: `NSMicrophoneUsageDescription` in the app's `Info.plist`.
- Linux: the ALSA headers to build (`libasound2-dev` on Debian and Ubuntu).

cpal is reexported as `cpal_duplex::cpal`, and its types appear in the errors and in `devices`. A new breaking version of
cpal is therefore one of this crate too.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), as you like.
