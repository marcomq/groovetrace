# GrooveTrace

An Android and macOS guitar looper with reverb, echo and a display for notes, chords and tempo.

<img src="docs/demo.webp" width="300" alt="Setting the metronome, recording a phrase to the click, which becomes a loop, adding a layer, playing the song and changing the effects">

| Metronome | Fretboard | Layers | Effects |
|---|---|---|---|
| <img src="docs/screenshots/metronome.webp" width="200" alt="The metronome shows how early or late each stroke is, here 12 ms behind the beat"> | <img src="docs/screenshots/fretboard.webp" width="200" alt="The notes of G major on the guitar's fretboard, with root, third and fifth in colour"> | <img src="docs/screenshots/layers.webp" width="200" alt="The layers of a part, each with Mute and Solo, and their export"> | <img src="docs/screenshots/effects.webp" width="200" alt="Faders for hall, echo and output"> |

## First session

1. Build with the [commands below](#build). Allow microphone access for recording. Start at low volume. Use headphones,
   turn on the metronome and play the loop twice: that way its start and end are found best.
2. Tap **Record**, play a repeating phrase, then tap **Done**. Listen to the detected loop and choose
   another length if needed. Hold a part, or tap **Edit**, to rename or trim it, or to change the tempo or the pitch.
   Put the parts in order under **Arrange**.
3. To get a part or the song onto a computer, export it as a WAV file: hold the part, or open **Library**.

No account or network is required.

### The key in the circle of fifths

The circle of fifths shows the key of the parts as a pair: the major key in orange and its relative minor in turquoise,
which have the same notes. The likelier one is stronger, and both are alike when it stays open. It appears a few seconds
after a part is recorded and follows the part that plays. While the key is unsure, the bar number is there instead.

A tap on the circle, or **Fretboard** above the controls, shows where the notes of that key lie on the guitar, the bass with
four or five strings, or the ukulele, with
the root, third and fifth in colour. It follows the parts. A key chosen from the list
corrects the one heard, on the circle too, until the song is another one; **Key: auto** in the list takes that back. It needs free space above the
controls: close the metronome if it does not appear.

### When the guitar itself is heard

The loops are always heard, with their reverb and echo. The microphone is heard only with **Hear the guitar live
(headphones)** in the settings, which is off by default:

| Output | Switch off | Switch on |
|---|---|---|
| Headphones | silent | the guitar with the effects |
| Loudspeaker of the phone | silent | silent, it would howl |
| Unknown (macOS and other computers) | silent | the guitar with the effects |

On a computer the app can't tell headphones from loudspeakers: with the switch on and loudspeakers it can howl.
On the phone, the microphone may reach the loudspeaker for up to two seconds after the headphones are unplugged.

## Layout

| Component | Responsibility |
|---|---|
| `rust/dsp` | DSP, analysis, sample clock and loop processing. No device or network access. |
| `rust/song_parts` | Finds the parts of a song file: a library for the import, and a command line tool that also marks them in Ableton Live Sets. Also holds the chord and onset detection that `dsp` uses. |
| `rust/cpal_duplex` | Microphone in, sound out, with little delay and without crackles, on top of cpal. Knows nothing of this app, see its [README](rust/cpal_duplex/README.md). |
| `rust/guitar_pal` | Ties them together: recording, song storage, mq-bridge routes. Start reading at `src/lib.rs`, which lists the modules, and `src/engine.rs`. |
| `rust/guitar_godot` | Godot extension. Exposes controls and events. |
| `godot/` | Pedal, part buttons, settings and arrangements, analyzer and dial. |

The audio callbacks run the microphone through the clean stage, looper and effects. Local
mq-bridge topics carry controls, reports and a separate microphone copy for analysis.

What happens from **Record** to the loop that plays:

```text
Record ─► guitar_godot ─► [fx.control] Command::Take ─► guitar_pal::record_trigger (own thread)
                                                          │ copies what was played out of the looper's ring
                                                          │ dsp::repeat finds tempo, passes and the loop
                                                          ▼
          Godot ◄─ [loop.status] ◄─ loop_control ─► dsp::looper (audio thread) plays it on in time
```

The looper (`dsp::looper`) always keeps the last minutes in its ring; a tap on **Record** only marks a place in it.

## Build

```sh
./check.sh           # after a change: format, clippy, quick tests, screens; in a copy, skips what is green already
./check.sh full      # all tests, once before handing over
./build.sh test      # the quick tests, for every change; `cd rust && cargo test -p dsp` for the DSP only (seconds)
./build.sh test-all  # all tests, for changes to looper, recording or audio and before a merge; CI runs these
./build.sh test-ui   # the screens only: dialogs fit a phone, buttons work (seconds, needs Godot)
./build.sh guitarset # length, tempo and key on 180 recordings of real guitarists (GuitarSet, CC BY 4.0), against what was
                     # found so far; for changes to the detection. Loads 700 MB the first time
./build.sh test-app  # the whole app without a window: presses every control and measures the sound (needs Godot);
                     # `ONLY=fine_cut,trim` in front runs only these parts
./build.sh demo      # renders build/demo-*.wav from synthetic chords, to listen to
./build.sh godot     # macOS: builds the extension and starts the app
./build.sh desktop   # packs the app for this computer in build/: macOS arm64, Linux or Windows x86_64 (Git Bash)
./build.sh install   # Android arm64: builds the APK and installs it over adb
./build.sh aab       # the signed app bundle for Google Play, build/groovetrace.aab
./build.sh log       # Android logcat of the app
```

Own recordings: `cd rust && cargo run --release -p dsp --example render -- in.wav out.wav --reverb_mix 0.4 --room 0.7`
(knobs: `dsp::params::KNOBS`).

Needs Godot 4.7, its export templates and [cargo-about](https://github.com/EmbarkStudios/cargo-about) for `desktop` and `install`, and for Android cargo-ndk and the NDK
(`ANDROID_NDK_HOME`). Linux also needs `libasound2-dev`.

### Releases

The GitHub workflow **Release** builds the Android, Linux, Windows and macOS apps. Started by hand, it keeps them
as artifacts of the run; a tag `v<version>` that matches `rust/Cargo.toml` publishes them as a release. It also
checks that the extension compiles for iOS; there is no iOS app yet. The APK is signed with the repository secrets
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_ALIAS` and `ANDROID_KEYSTORE_PASSWORD`.

The run also keeps the artifact `google-play`: the app bundle (`.aab`) to upload in the Play Console. Google Play takes
each version only once, so raise the version in `rust/Cargo.toml` before the next upload.

The macOS app is not notarized. After unpacking a download, run
`xattr -dr com.apple.quarantine "GrooveTrace.app"` once. On Linux and Windows, keep the library next to the program.

## Listening

A thread brings a dry copy of the microphone to 16 kHz and puts it on `audio.mic` in chunks of 64 ms, as
mq-bridge-onnx reads audio: float32 PCM with `tensor_dtype`, `tensor_shape` and `audio_sample_rate`. The route
`music` takes them to `music.events` through the middleware `music` (`guitar_pal::music`), which sends JSON
instead of audio:

| `kind` | Fields |
|---|---|
| `onset` | `at` (s since the route's first chunk) |
| `note`, `note_off` | `midi` (69 = A4), `name` ("E2"), `freq`, `cents` off the tempered pitch |
| `chord` | `name` ("Am", "G7", "E5"), `root` (0 = C), `quality`, `score`; all `null` when no chord sounds any more |
| `beat`, `beat_off` | `bpm`; `beat_off` when nothing was struck for 4 s or the tempo is gone |
| `frame` | every 64 ms with `frames: true`: `level_db`, `freq`, `clarity`, `chroma` (12 values, C first), `flux`, `bpm` |

Notes: YIN on a low-passed frame of 64 ms; a note needs its fundamental, else it is taken for a chord (D3 A3 D4
F#4 are harmonics 2 to 5 of D2). Chords: the spectral peaks folded onto 12 pitch classes, matched against
templates that include each note's first harmonics (major, minor, 7, maj7, m7, 5, dim, sus4), with a bonus
for the bass note; a chord changes only with a new strum. Rhythm: spectral-flux onsets, the tempo from the
flux's autocorrelation over 6 s (prior around 120 BPM), the beat's phase from where the flux lines up with it.
After a strum, notes wait 64 ms and chords 256 ms, until their frame holds only the new sound.

## Looper

Up to 16 named parts share a bar grid. The first automatic recording establishes the tempo.
The time signature is chosen in the settings or in the metronome. A new part always takes the tempo of the parts there are;
to play them all faster, slower, higher or lower, see [Tempo and pitch](#tempo-and-pitch).
**Done** automatically cuts the take and starts playback. Where the length could be read in two ways, the other
one is offered below, e.g. 12 bars or 8 at a slower tempo. **Edit**, or holding a part, has
**Trim bars …** for its first and last bar and **Fine cut …** for any part without layers. **Apply and play** auditions the new
range, and the suggested cut can be restored. **Fine cut …** moves the start and the end to the millisecond: roughly on the picture of the whole
take, then closely around one of them, by dragging or in steps. Both snap to where strings were struck unless
**Snap to strikes** is off, and **▶ Play seam** plays the passage from the end into the start. The first part may get
any length, its tempo follows; for later ones the length stays whole bars and the end follows the start.
Only the latest take is kept whole. An older or loaded part is cut out of the bars it holds: a start moved later leaves
a moment of silence at its end.
**Undo** takes back the last deleted part, retake or trim, one step; pressing it again after a retake or
trim returns the newer version. Without one of these, it takes the newest layer off. It is forgotten when another song is opened or the app is closed.
Hold a part to set its volume or to export it as WAV; **Library** exports the whole song in its order.
In **Library**, ✕ next to a saved song deletes it for good, after a question; the parts in the looper stay.
**Fade out on Stop** in the settings lets a loop fade away instead of stopping at once.
A part can be recorded for up to 10 minutes; **Longest recording** in the settings changes that to 1-30 minutes.
Of a longer take, only the end is kept. The looper keeps the clean stereo input in a ring of that length, 23 MB a
minute at 48 kHz. Loop seams crossfade over 5 ms.
Over the loudspeaker, recording over a playing loop is restricted to avoid recording the speaker again.

### Layers

**+ Layer** records what you play over the part that plays, from the tap until **■ Done**. Each pass adds to the
layer, and you hear it from the next pass on. A layer also ends when another part comes, on Stop, and when the
headphones go. A part holds up to eight layers, 23 MB per minute of loop each. **Undo** takes them off one by one,
**↷** puts them back; a new layer replaces the ones taken off. A part with layers can't be trimmed.

**Edit → Layers: mute, solo, export …** lists the loop and each of its layers. **Mute** silences one and is saved with
the song. **Solo** plays only the ones chosen, until the window is closed. **Export layers …** writes a ZIP file with
one WAV for the loop and one for each layer, muted ones too, all of the same length. The other WAV exports leave out
what is muted. A saved song keeps its layers apart. In songs saved by older versions they are mixed into the loop and
stay so.

Layers need headphones: over the loudspeaker the microphone would record the loop again. A computer can't tell
whether headphones are connected, so there it is up to you. The first **+ Layer** over headphones asks to
measure the sound delay if it isn't known, and gives a hint where nobody can tell; without it, layers from Bluetooth
headphones come late.

### Tempo and pitch

**Edit** has a tempo and, below it, −12 to +12 semitones. One button applies both, to all parts at once:
**Play all parts at 96 BPM, +2 semitones**. The tempo goes from half to double the one the parts were recorded at;
**Edit** and the metronome say which tempos all parts can reach.
Changing one leaves the other as it is, and layers stay apart. Every change is made from the original recording, so
changing often costs no quality and going back brings the original back. Songs keep it too, beside the part as it plays
now (`2 Verse recorded.wav`). Trims, cuts, undo and layers keep it; a layer has its own, at the tempo it was played at.
What was done before a change can't be undone after it.
The further from the original pitch, the less it sounds like a real guitar.

### Sound delay

Headphones play late; Bluetooth ones by a few hundred ms. **Measure the sound delay** plays five short tones
while you hold one earphone to the microphone (over the loudspeaker: just keep quiet), and finds how late they arrive (up to 1 s). The app asks for it
when headphones without a value are connected, and for the loudspeaker while the metronome is on, and keeps the value for each pair of output and microphone;
**Measure …** in the settings does it again. Tones not heard clearly give no value. Layers and
what the metronome says of your timing are moved by it. Parts recorded with the metronome are moved by it too, to go on with the clicks; without it,
they need no delay and play on where they were heard.

Bluetooth changes its delay now and then. The app can't hear that, but the output reports how late it is. When that has
moved by more than 15 ms since the measuring, the app says so and offers to measure again. It doesn't correct
the value by itself, and headphones that report nothing, or something wrong, go unnoticed.

On some phones (seen on a Mi 9 SE) the fast microphone mode loses samples. The app notices within seconds and goes on in the
normal mode, which was 31 ms later there. From then on it starts in that mode, until **Restore defaults**. That mode has a value of its own; until it is measured, the other one is used.

### Tuner and metronome

**Tuner** finds the string you play (standard tuning: guitar E A D G B E, bass E A D G, with five strings B E A D G, or ukulele
G C E A with a high or low G) and shows how many cents it is off; green is
within 5 cents.

**Metronome** opens the metronome, which then runs; closed, it is off. The switch beside it is only for the sound: without
it, the beats and how you play to them are still shown. Opened while something is recorded, it is only shown, so that
it changes nothing, and starts once the recording has ended.

While a part plays, your hits are shown as well, once the sound delay is measured. Over the loudspeaker the microphone
hears the part, too: the app knows what it plays and takes that away, for which it needs about two seconds. The louder the
loudspeaker is beside the guitar, the more hits it misses; headphones are more exact.

It clicks at the tempo set with − and +, or with **Tap**, and shows the beats as dots, as late as the sound is heard (the sound delay, or what the
output reports until that is measured). The time signature goes from 2/4 to 7/4. The first part
recorded with it takes its tempo and time signature; after that it
starts at those of the parts. The clicks stay where they are when the part begins to loop, and what you played a little
late or early stays so; only a part that starts clearly beside a click takes the clicks along. While nothing plays you can still set it to practise; as soon as a part plays or is
recorded, it goes back to theirs. **Play the parts at … BPM** takes all parts along to the tempo set, see
[Tempo and pitch](#tempo-and-pitch). Over the loudspeaker the click is silent while
the microphone records, so it is never in the recording, and the dots go on. With headphones it stays audible.
The effects and the volume leave the click as it is; its own volume, and whether the first beat is accented, are in ⚙.

Before the first part the metronome stands on **Auto** and sets itself by what you play: just play. It shows its guess of
tempo and time signature and keeps correcting it; once the guess holds, after 5 to 10 seconds, the click joins in on your
beat. Tap, − and + or a time signature set by hand switch Auto off, a tap on Auto listens anew. The time signature is a
guess from accents and chord changes: 4/4, unless another one is clearly heard. A tap on it changes it; set 6/4 by hand.
The click always joins in, with loose or syncopated playing on the best guess: if it is wrong, set it by hand or switch
the metronome off. Over the loudspeaker the click is to be heard as well, except while the microphone records.
With parts it starts at their tempo. While none plays, a tap on **Auto** finds the tempo you play now, for the metronome only.

Play along, and every strike is a mark that rises through a lane: left of the middle is early, right is late. To be
always a little late or early is a style, not a mistake: the green band moves to where your strikes gather, and only
strikes beside it turn yellow (over 20 ms) or orange (over 45 ms). Beats and the eighths between them have a place of
their own, so a swing is fine too; when you play only offbeats, band and words are about those. Above them stands what it amounts to, e.g. "Steady, laid back: 18 ms behind the beat",
or that you are slowing down or speeding up against the click. This needs the sound delay measured once, except with the click switched off
and the tempo found by Auto.

### Microphone

**Microphone** in the settings (⚙) lists the connected microphones. On Android these are the built-in one, the one at
the back of the phone, USB and headset; on a computer the system's default and every input by name. A headset's
microphone is not used unless chosen. On Android, Bluetooth microphones are left out, as they come only in call quality.

The same commands go to `fx.control` as JSON, slots by name:

| `kind` | Fields |
|---|---|
| `take` | none; records, again: finds the loop and plays it |
| `retake` | `slot` (an index); records that part again |
| `take_length` | `bars`; another length the last take offered |
| `trim_take` | `slot` (an index), `start`, `end` in bars |
| `cut_take` | `slot` (an index), `start`, `end` in frames of the last take; `take` (optional): its number, refused if there is another one by now |
| `loop` | `action`: `play`, `clear`, `stop`, `reset`; `slot` (not for `stop`, `reset`) |
| `undo` | none; takes back the last delete, retake or trim, else the newest layer |
| `redo` | none; puts the layer back |
| `layer` | none; records over the part that plays, again: done |
| `metronome` | `on` |
| `tempo` | `bpm`, `beats_per_bar`; refused while there are parts |
| `click` | `on`; whether the metronome is heard, it goes on without |
| `auto_metronome` | `on`; finds tempo and time signature in what is played, then the metronome joins in |
| `retime` | `bpm`, `semitones` (from the recorded pitch, 0 if left out); all parts, while nothing plays |
| `mute`, `solo` | `slot`, `track` (0 is the loop, 1 its first layer), `on` |
| `part_volume` | `slot`, `gain` (1 = as recorded) |
| `stop_fade` | `seconds`; 0 stops at once |

`loop.status` reports, by `kind`:

- about one part, with its `slot` (an index into the names): `took`, `playing`, `queued`, `cleared`, `loaded` and
  `restored` (`bars`), `layers` (`layers`)
- about a take on its way, without a `slot`: `listening`, `hearing` (`bars`, `passes`, `bpm`), `cutting`, `missed`
  (`why`: silence, full, busy, reset)
- about the metronome with `auto_metronome`: `groove` (`bpm`, `beats_per_bar`, `done`: no longer corrected)
- about all parts, without a `slot`: `stopped`, `tempo` (`bpm`, `beats_per_bar`), `retiming`, `retimed` (`bpm`)
- `refused` (`why`: empty, busy, tempo, range, slot, speaker, take), whose `slot` is null when it is not about one part

`Guitar::loop_state` gives the bar and the beat for every UI frame.

### Pedal

Bluetooth pedals and page turners act as keyboards. By default Page Down records and ends the take,
Page Up plays and stops the song, → plays the next part, and ← starts and ends a layer. The settings change the keys.
Tested with simulated key presses, not yet with a real pedal.

### Import a song

**Library → Import a song** opens a WAV or MP3 file of up to 12 minutes, finds its beat and its sections and
shows them before anything is saved. The names (verse, chorus, bridge, ...) are guesses: ▶ plays a section,
a tap renames it, renames all that sound like it, or joins it with the next. The song becomes loops, shown
and used like recorded parts:

- **As one song** makes a single loop of everything.
- **As parts** makes a loop of every different section and an arrangement of their order, up to 16 parts
  of any length. When there are more, neighbouring sections that come only once are joined; the dialog says
  why when a song still doesn't fit.

The song needs a steady beat, in the meter chosen in the settings. The detection has been measured with
synthetic songs and one real recording. When a voice is louder than the band, verses may not be recognised as
the same part.

### Song parts on the command line

`song_parts` finds the same parts without the app, as a table or with `--json` for other programs:

```sh
cd rust && cargo install --path song_parts
song_parts "My Song.mp3"
song_parts "My Song.mp3" --als "My Song.als"
```

`--als` writes `My Song parts.als` beside the Live Set: a copy with a locator where each part begins, for
recording a part again or over it. The set itself is not changed. It needs neither Max for Live nor
a remote script. The set must have one tempo all the way. If the song doesn't begin at the start of the arrangement,
`--at` says at which second. The locators follow the recording, not the bar lines of the Live Set. A recording that
is itself a clip in the arrangement is refused when it is warped to another tempo; export the song from Live first.

`song_parts "My Song.mp3" --beat` lists up to five possible tempos, the most likely first, with a score and the likely
meters of each; `--json` gives the same to other programs. The app finds the tempo of a take with the same code.

`--key` names the key as a major key and its relative minor, which have the same notes, and which of the two is more
likely; where the key changes, a new line begins.

## Translations

The app is in English, German, Spanish, French, Italian, Brazilian Portuguese, Dutch, Polish, Japanese and Korean, and
its English texts are the keys. `./build.sh pot` collects them in
`godot/translations/groovetrace.pot`. For another language:

1. Make a `.po` file from it, for example `godot/translations/sv.po`, with Poedit or `msginit`, and translate it.
2. Add it in Godot under **Project Settings → Localization → Translations**. The app then follows the system's language.

Texts put together in a script need `tr()` around the whole phrase; Godot translates fixed ones by itself. Some errors
come from Rust and stay English for now.

## License

MIT OR Apache-2.0. See `NOTICE.md` for reused code and dependencies.
