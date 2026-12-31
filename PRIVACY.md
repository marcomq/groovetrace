# GrooveTrace privacy policy

Last changed: 31 December 2026

This policy covers the app GrooveTrace (`io.github.marcomq.groovetrace`) by Marco Mengelkoch, on Android and on computers.

**In short: your recordings stay on your device. GrooveTrace sends no data to the developer or to anyone else.** It has
no account, no advertising and no analytics. The Android app does not have the permission to use the internet.

## Microphone

GrooveTrace is a looper, so it needs the microphone to hear and record your instrument. Android asks for your
permission first. You can take it back at any time in the Android settings; recording then no longer works.

Once you have allowed it, the microphone is on while the app is open, not only after a tap on **Record**. The app uses
the sound to show notes, chords and tempo and to find your loop. The last minutes (10 by default, 1 to 30 in the
settings) are held in memory, where new sound replaces the oldest, and are gone when the app is closed. Only what you
record as a part or layer is kept as described below. All of this is computed on your device.

GrooveTrace is not made to record in the background. Android 9 and later cut an app off from the microphone shortly
after you leave it.

## What is stored on your device

- **Recordings:** your parts, layers and saved songs. The parts you are working on are saved too, so that they are there
  at the next start.
- **Songs you import:** the app reads only the file you choose. Its working copy is deleted after the import; the loops
  made from it are kept. If you import a song as parts, the whole song is also kept in the folder of the saved song, so
  that you can still move where a part begins and ends. Deleting the saved song in **Library** deletes it too. While you
  work on these parts, a second copy is kept with them.
- **Settings:** including the names of connected headphones, loudspeakers and microphones, to remember the sound delay
  measured for each.

On Android this lies in the app's private storage, which other apps can't read, and is left out of Android's cloud
backup. On a computer it lies in your user folder, protected like your other files.

The app also writes technical messages, such as audio errors and device names, to the system log of your device and to
log files next to its settings, of which it keeps the last few. It does not send them anywhere.

## Sharing

The app shares nothing by itself. When you export a WAV or ZIP file, you choose where it goes. If you choose a cloud
folder, the provider of that folder receives the file under its own privacy policy.

If you install the app from Google Play, Google handles data about the installation, and crash reports depending on your
device settings, under [Google's privacy policy](https://policies.google.com/privacy).

## Keeping and deleting

Your data stays until you delete it. In the app, **Library** deletes saved songs, and **Settings → Delete all parts**
the parts you are working on. On Android, deleting the app's data or uninstalling it removes everything except files you
exported. On a computer, also delete the folder `app_userdata/guitar_pal` in Godot's data folder.

The developer has no copy of your data and so can't view, return or delete it.

## Contact

For questions about privacy, open an issue at <https://github.com/marcomq/groovetrace/issues>. Issues are public, so
please don't include anything private.

## Changes

If the app starts to handle data differently, this page changes with it. Earlier versions are in the
[history of this file](https://github.com/marcomq/groovetrace/commits/main/PRIVACY.md).
