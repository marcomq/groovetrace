# GrooveTrace

For guitarists who practise alone: record a part without a count-in, and the app finds tempo, bars and loop by itself.
`README.md` describes how it works and is kept true with every change.

## Commands

| | |
|---|---|
| `./check.sh` | after a change, about a minute; skips what is green already |
| `./check.sh full` | once, before handing over; about 13 minutes, after a change to the interface alone 3 |
| `ONLY=trim,layers ./build.sh test-app` | parts of the app test; in a copy, it replaces the library of an open app |
| `./build.sh guitarset` | after changes to the detection of length, tempo or key |
| `./build.sh install` | debug build on the phone; ask first |

## Order of work

1. Answer the user's questions first, in the text, before any long command.
2. Finish all open points, then run `./check.sh full` once. No test run without a change since the last green one.
3. A message that arrives during work goes on the list; say that it did. Nothing leaves the list silently.
4. Say what runs and how long before anything over 3 minutes, and run it in the background. Report every 5 minutes.

## Features

- A risky idea (recognition, a foreign interface) gets a probe outside the app first: real data and a number to reach.
- Look into `../llm_pal` and `../trippy_synth` for an existing solution before writing one.
- Looks: show a picture or two before building. Keep what the user called good.
- Rather allow too much than too little: a hint instead of a lock or a grey button. Ask before taking anything away.
- Removed by decision, not to come back: voice control, Link and sharing, Guard, count-in, AbletonOSC.
- Interface texts are English in the code, with an entry in all nine `.po` files of `godot/translations`.

## Bugs

- Reproduce first: a failing test, a log or a recording. No fix on a guess; without evidence, add logging and say so.
- Fix the class, not the case: look in which other states of the table the same can happen, and test those too.
- Reported twice means the first fix or answer was wrong. Stop, repeat the user's wording, start from the evidence.

## Tests

- A new or changed control has a case in `godot/tests/app_test.gd`, which fails for any control that nothing presses,
  and a column in its table `STATES`: what can be pressed in which state. Change the table first, then the code.
- Speaker, headphones and "perhaps headphones" (`_plug`) are three different cases for metronome, layers and delay.
- Tests check what the user sees or hears, not that a function was called.
- No wall-clock waits: wait for a condition. The app test runs at 6 times real time, on CI on a slow machine.
- Recognition is judged on real recordings (`guitarset`). Made-up signals only show that the code runs.
- A failure that comes and goes is a bug, in the test or in the app. Never run it again until it is green.

## Limits

- No commit or push unless asked. Leave everything ready and name the files.
- Never read `~/.config/groovetrace/signing.env`; `build.sh` loads it. User data of the installed app is only read.
- No subagents unless asked. Only one session writes to this working tree.

## Map

- `rust/dsp`: analysis, clock, looper, effects; no device access. `rust/song_parts`: parts, chords, onsets of a song file.
- `rust/cpal_duplex`: microphone in, sound out; knows nothing of the app.
- `rust/guitar_pal`: recording, storage, routes; start at `src/lib.rs`. `rust/guitar_godot`: the Godot extension.
- `godot/`: interface and settings; `main.gd` ties the panels together.
- Record: `looper_panel.gd` → `main.gd` → `guitar_godot/src/lib.rs` → `guitar_pal/src/record_trigger.rs` (finds the loop,
  own thread) → `dsp/src/looper.rs` on the audio thread. Nothing there may lock, allocate or wait.
