# song_parts

Finds the parts of a song (verse, chorus, bridge, ...) in a WAV or MP3 file, as a command line tool and as a
library.

```sh
song_parts "My Song.mp3"                      # a table
song_parts "My Song.mp3" --json               # for other programs
song_parts "My Song.mp3" --beat --json        # only tempo and meter, several guesses with scores
song_parts "My Song.mp3" --key --json         # only the key, several guesses with scores
song_parts "My Song.mp3" --als "My Song.als"  # locators in Ableton Live
```

`--als` writes `My Song parts.als` beside the Live Set: a copy with a locator where each part begins. The set
itself is not changed, and neither Max for Live nor a remote script is needed.

- `--beat` needs only a few bars and no `--meter`. The first guess is the best one; the others are often the half or
  the double tempo, for a person or a language model that knows more about the music to choose from. The scores
  only rank the guesses, they are no probabilities. `start_s` is where a bar of the likeliest meter begins.
- `--key` names a major key together with its relative minor, as both have the same notes, and starts anew where the
  key changes. `score` says how well the chords fit, 0 to 1; two guesses close to each other mean that it is not
  sure. `minor_share` says which of the two is at home: 0 is major, 1 is minor, around 0.5 it is open. It needs
  chords, but no steady beat.
- The song needs a steady beat; `--meter` sets the beats in a bar. It may be up to 12 minutes long.
- The Live Set must have one tempo all the way. If the song doesn't begin at the start of the arrangement,
  `--at` says at which second.
- A recording that is itself a clip in the arrangement must be warped at the tempo of the set, or not at all.
- The names are guesses; the same name is the same part.

## As a library

```rust,no_run
let stereo = song_parts::decode("My Song.mp3".as_ref(), 48_000)?;
if let Some(found) = song_parts::find(&stereo, 48_000, 4) {
    for part in &found.parts {
        println!("{} at {:.1} s, {} bars", part.name, part.start_s, part.bars);
    }
}
# Ok::<(), song_parts::Error>(())
```

With `default-features = false`, only the analysis of samples is left, with `realfft` as its one dependency. The
feature `files` adds song files and Live Sets, without what the command line tool needs.

Licensed under MIT OR Apache-2.0.
