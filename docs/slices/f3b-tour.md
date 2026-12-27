# Slice F3b tour: the smart index job

Smart search needs to know what's in every photo before anyone searches. F3b
builds that knowledge on the phone: it downloads the text reader once, then
reads the text in each photo and keeps it in a small database. It can be
paused, it survives being killed, and it only ever reads photos it hasn't
read before. Search over that text arrives in F3c.

Checkpoint: **pause, kill, reopen: only new files are indexed.** Done on the
emulator (section 6).

## 1. Where it lives

| Part | What it does |
|---|---|
| `crates/tungstate-smart` | New crate. The index (`store.rs`), the model download (`models.rs`), the OCR reader (`reader.rs`) and the loop that ties them together (`job.rs`). No Tauri, no Android. |
| `crates/tungstate-gui/src/smart.rs` | The app side: settings, starting and stopping the run, the keep-alive, progress events. |
| `ReadingKeeper.kt` | Android: the "Reading photos for smart search" notification with its Pause button, and the wake lock. |
| Settings → Smart search | The switch, a progress line with its buttons, Wi-Fi only, and "Remove its files". |

The index is its own SQLite file (`smart/smart.db`), beside the journal and
the name index. It holds one row per photo: path, size, modified time, which
passes have run, whether it failed, and the text.

## 2. Incremental, and why it survives a kill

A photo is "done" when its row matches the photo's current size and modified
time and has the pass's bit set. `due()` compares the phone's photo list with
the table in one read and returns what's left, newest first. So:

- a new photo has no row, so it's due;
- an edited photo has a different size or time; the upsert in `keep()` clears
  its bits, so it's due again;
- a photo that couldn't be decoded is marked failed and not retried until it
  changes;
- a photo the system can't hand over right now ("busy") is skipped without
  being marked, so the next run tries it again.

Each photo is written as soon as it's read (WAL, `synchronous=NORMAL`). A
kill loses at most the photo in hand. There's no separate "position" to keep
in step: the table is the position.

Deleted photos are dropped by `forget_others()`, and only after the name
index refreshed successfully with a non-empty list. A failed refresh must
never look like "every photo was deleted".

## 3. The download

The two OCR models (12 MB) come from our own GitHub pre-release `models-1`,
pinned by length and BLAKE3 hash in `models.rs`. They aren't bundled: the
app download stays small and people who never switch this on never pay for
it.

- It resumes: a half-finished file stays as `name.part` and the next try asks
  for the rest with a `Range` header. A server that ignores the range gets a
  clean restart.
- A file that arrives the wrong length or with the wrong hash is deleted, with
  "The download arrived damaged and was thrown away. Try again."
- "Download on Wi-Fi only" (on by default) asks Android whether the network
  is metered before starting.
- HTTPS uses `rustls` with the Mozilla root list built in. `reqwest`'s default
  verifier needs Java-side setup on Android, which this crate doesn't have.

The `models-1` release is marked as not latest, so the updater, which reads
`releases/latest`, doesn't see it.

## 4. Reading at 1280 px, not 512

F3a planned to read Android's 512 px thumbnails. On a real screenshot that
missed "61 GB free of 128 GB": the text was too small. At 1280 px on the long
side it read the line, and took about the same time (164 ms on the Mac). The
plugin's `thumbnail` call makes the 1280 px copy, so full 12 MP photos are
never decoded in Rust.

## 5. When it runs

It never runs on a schedule. With smart search switched on:

- **While Tungstate is open**, it reads in the background of the app. Leaving
  the app (Home, screen off) halts it; coming back starts it again, and that
  is also when new photos are noticed.
- **"Keep going with the screen off"** (or "Build index now" from paused)
  starts a run that holds a foreground-service notification and a wake lock,
  like transfers. The notification shows "209 of 221" and a Pause button.
  The service starts at the moment of the tap, while the app is in front.
  Android 12+ refuses foreground services started from the background.
- **Pause** (in the app or the notification) stops after the current photo
  and stays paused, across restarts, until you press Build index now.

The keep-alive is its own service (`dataSync` type, for local file
processing) so a transfer and a reading run can both hold one at once.

## 6. Checked on the emulator

With 160 photos to start:

| Step | Result |
|---|---|
| Switch on | Downloaded 12 MB over HTTPS, then read about 2.6 photos a second. |
| Pause at 84, force-stop, reopen | Still "Paused at 84"; Build index now carried on from 84. |
| Add 60 photos, reopen | Started at 161 of 221: only the new ones. |
| Kill at about 199, reopen | Carried on from 210. |
| Home for 15 s | Count stayed put; resumed when the app came back. |
| Keep going, then lock the screen | Read 65 → 126 in 20 s with the screen off; the notification showed. |
| Add 120 more, reopen, Keep going, Pause in the notification | "Paused at 279 of 341"; the notification went away. |
| Switch off, Remove its files | The row disappears and the 12 MB plus the index are gone. |

The app's native library grew from 55.0 to 62.0 MB uncompressed.

## 7. Tests

`crates/tungstate-smart/src/tests.rs` covers incremental reads, pause, being
killed (reopening the database file), deleted, unreadable and busy photos,
clearing really giving the space back, and the download (resume, a server
ignoring the range, a damaged file, a stopped download keeping its part)
against a local test server. One ignored test downloads the real models from
GitHub and checks them against the pins:

```sh
cargo test -p tungstate-smart -- --include-ignored
```

The Settings copy is tested in `ui/scripts/phone-smart.test.mjs`. The harness
has scenes for every state: `?smart=off|fetch|wifi|reading|kept|paused|done|removable`.

## 8. Not checked

- The text it stored. Release builds can't be opened with `run-as`, so this
  was checked on the Mac, not the phone. F3c's search shows it.
- A real phone, battery and heat over a long run.
- Play Console: the foreground-service declaration may need "local file
  processing" added alongside transfers.
