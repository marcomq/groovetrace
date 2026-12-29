# Notices

GrooveTrace, Copyright (c) 2026 Marco Mengelkoch, is licensed under MIT OR Apache-2.0 (see `LICENSE-MIT`,
`LICENSE-APACHE`).

## Origin of reused code

| Part | From | Note |
|---|---|---|
| `rust/cpal_duplex` (duplex setup, mic ring, device choice) | glo-mobile `rust/glo-core/src/audio.rs` | Written by the same author, who licenses it here under MIT OR Apache-2.0. glo-mobile as a whole is GPL-3.0 because of its firmware; no firmware or port code is used here. |
| `rust/dsp/src/display.rs` (spectrum bands, triggered waveform), `godot/flower.gdshader` (flower and loudspeaker) | glo-mobile (flono) `rust/glo-core/src/spectrum.rs`, `godot/glo.gdshader` | Same author, licensed here under MIT OR Apache-2.0. The shader's water caustic (after a Shadertoy original) is replaced by own noise. |
| `rust/cpal_duplex/src/android.rs` (JavaVM/Context lookup), `rust/guitar_pal/src/platform/` (logcat) | llm_pal (MIT OR Apache-2.0) | Same author. |
| `rust/guitar_pal/src/mic_analysis.rs` (`Resampler16k`), the 16 kHz chunk format of `music::pcm_message` | llm_pal `rust/pal/src/hear/resample.rs`, `hear/event.rs` | Same author. |
| `build.sh`, `godot/export_presets.cfg`, `.github/workflows/release.yml` | llm_pal, trippy-synth | Same author. |

The DSP in `rust/dsp` (reverb, echo, looper) is written for this project.
The listening and the song analysis (`rust/song_parts`) follow published methods, without code from them: YIN (A. de Cheveigné, H. Kawahara, JASA
2002), chord templates with harmonics (E. Gómez, PhD thesis, UPF 2006), the tempo prior (D. Ellis, "Beat
tracking by dynamic programming", JNMR 2007).

## Dependencies

| Component | License |
|---|---|
| Godot Engine and its third-party components (APK runtime) | MIT and others (`Engine.get_copyright_info()`) |
| godot-rust (gdext) | MPL-2.0 |
| cpal | Apache-2.0 |
| symphonia (MP3 decoder) | MPL-2.0 |
| mq-bridge, tokio, serde, rtrb, realfft/rustfft, rubato, hound, async-trait, thiserror and other crates | MIT and/or Apache-2.0 |

`cargo deny check licenses bans sources` (config in `rust/deny.toml`) checks that no GPL dependency comes in.

The app shows the full license texts under **Settings → Licenses**. `./build.sh licenses` collects those of the Rust
crates with `cargo about` (config in `rust/about.toml`).
