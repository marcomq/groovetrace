# Ideas and open points

GrooveTrace stays a simple looper that listens: it finds tempo, bars and parts by itself. An idea has to help while the
guitar is in your hands. Nothing here is decided.

## Ideas from comparing with Riffkeep

Compared by its Google Play description and screenshots; the app itself was not tried.

| Idea | Rating | Why |
|---|---|---|
| Rescue the last 30–60 s | Worth doing first | The looper already keeps everything played in a ring, so a phrase played before **Record** was tapped is still there. It needs a button and the existing loop detection. |
| Search in the library | Later | Useful from a few dozen songs on. Small. |
| Favourites | Later | A star that sorts songs to the top. Small, and may make tags unnecessary. |
| Notes for a song | Later | One text field for tuning, capo and chords. Lyrics could use the same field. |
| Drum machine | Not as a pattern editor | It leads towards a DAW. A few fixed grooves in place of the click would fit; they need sounds with a clear license. |
| Timeline editor, more effects | No | That is what a DAW is for. |

Put off: MIDI controllers. Bluetooth pedals that act as keyboards already work. Undecided: lyrics.

## Google Play

The build makes an APK for installing directly. The store needs more:

- **App bundle:** new apps are uploaded as AAB, not APK. In Godot this needs a Gradle build (`gradle_build/use_gradle_build`,
  now off) and the export format AAB. `build.sh` and the release workflow know only the APK.
- **Target API level:** new apps have to target
  [Android 16 (API 36)](https://support.google.com/googleplay/android-developer/answer/11926878) since 2026-08-31.
  Check what the Godot template sets.
- **16 KB pages:** native libraries have to support them. `libguitar_pal_godot.so` does; check Godot's own library in
  the finished bundle.
- **Privacy policy:** a public page, linked in the store and in the app, because the app uses the microphone. It can be
  short: recordings stay on the device, and the app has no internet permission. The data safety form says the same.
- **Testing:** personal developer accounts created after 2023-11-13 need a
  [closed test with 12 testers for 14 days](https://support.google.com/googleplay/android-developer/answer/14151465)
  first.
- **App ID:** `io.github.marcomq.groovetrace` can't be changed after the first upload. Keep the upload key safe.

## Messages from Rust

The app shows these as they come, in English. To translate them, Rust would send a short code and the app the text, as
it already does for refused commands (`why` in `godot/main.gd`).

| Where | Messages |
|---|---|
| `rust/guitar_pal/src/loop_control.rs` | no record button; the record button stopped; can't name slot …; the looper is not running; no loop recorded yet; nothing to undo; nothing to redo; no part plays; a part has at most 8 layers |
| `rust/guitar_pal/src/import/parts.rs` | There are … different parts; the looper holds 8. …; The song has … sections; an arrangement holds …; No bars were found in this song.; The tempo changes too much in …. |
| `rust/guitar_pal/src/lib.rs` | audio: …; routes: …; song: … |
| `rust/cpal_duplex/src/lib.rs` | no Android context for audio; no output device; no microphone; microphone: …; output: … |
| Reading and writing files | the messages of the system and of the decoders, passed through |
