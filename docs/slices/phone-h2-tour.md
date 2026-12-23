# Phone slice H2 tour: a Moving list that holds still, and video previews that arrive

Two reports from the S24 on alpha.20:

- **The Moving screen's file list still flickered** while a move ran.
- **Videos often showed only their "MP4" badge**, on the phone and on
  connections. The ask: a frame from every video, as Telegram shows, and a
  fix that lasts.

Decided with the user before building: the list keeps following the busy
file, but gently. The Moving list gets no pictures. Testing in the browser and
the emulator, the S24 later.

---

## 1. The Moving list

**Reproduced first.** `phone.html?busy` (in `src/dev/phone-mock.ts`) plays a
400-file Move at the engine's pace:

- `advanced` every 50 ms;
- photos finishing several a second;
- a video every so often.

A probe (headless Chrome, 4× CPU throttle, outside the repo) logged the list's
top edge, the header's height, every scroll and every layout shift for 15 s.

| | Before | After |
|---|---|---|
| Header heights seen | 319 and 350 px | 344 px |
| List top edges seen | 363 and 394 px | 388 px |
| Layout shifts | 110 (score 0.22) | 3 (0.0002) |
| Scrolls | a 60 px jump per file, 200–300 ms apart | smooth glides, ≥ 2 s apart |
| Frames over 34 ms | 0 | 0 |

Two causes, both seen in the log:

1. **A jump per file.** The list put the busy file on its second line every
   time one finished, so with photos it jumped several times a second and
   every visible line repainted.
2. **A header that changed height.** "of 3.7 GB · about 3 minutes left"
   wrapped beside the big number and unwrapped as the numbers changed. The
   list is `flex: 1` below it, so its top edge moved 31 px up and down.

No frame went over budget, so redrawing the rows every frame was not a cause;
the shared `touch()` in `useTransfer` was left alone.

**What changed:**

- **`nextFollow`** (`phone/lib/progress.ts`) is pure and tested. It holds the
  list still while the busy file is on screen above the last two lines, so
  quick files walk down a list that does not move. When it nears the bottom or
  goes off screen, one page turn brings it back to the second line. At most
  one glide every 2 s, and never with a finger on the list or within 4 s of
  one.
- **`MovingScreen.vue`** asks it whenever the busy file changes and on the
  1 s tick, so a long file still gets its owed page turn. It glides with
  `scrollTo({ behavior: "smooth" })`, or jumps under reduced motion. Scroll
  events during its own glide (`glidingUntil`) are not taken for a hand.
- **The header keeps its height.** `.sum` is two lines and never wraps.
  `.counts` doesn't wrap. Changing numbers use `tabular-nums`.
- **The bar keeps its length.** The `.pc` label had a fixed width added
  after the probe showed the bar shrinking when "Sending 60%" became
  "Checking it arrived 0%".

The trade-off of following gently: with quick files, the busy row can slip
below the screen for up to 2 s before the page turns.

---

## 2. Why videos showed "MP4"

Every way a preview could fail **for a moment** was kept as if it had failed
**for good**:

- Rust kept any failure in a set for the whole session: a busy decoder, an
  SMB error during a move, a slow answer.
- The window kept any non-picture answer for 5 minutes.
- A connection whose open session the NAS had ended was never reopened, so
  every later picture through it failed.
- Nothing had a time limit. A clip a decoder hung on held its thread, and the
  window's six slots waited on answers that never came; every row behind them
  stayed on its badge.
- Four videos were decoded at once on the same lane as photos. Phones have
  only a few hardware decoders.
- **A picture that took over 30 s was thrown away**, found on the emulator
  (see Verified). Android's web view (wry) gives a custom-scheme answer 30 s,
  then drops it. Three 40 MB clips on Docker Samba took longer than that
  through the emulator's network: their frames were made and cached, but
  the rows never heard, and showed "MP4" until the folder was opened again.

## 3. Failures that heal (Rust, `previews.rs`)

`Misses` replaces the session-long set. A picture that could not be made is
one of three `Miss`es:

- **`Never`**: every way ran and none could make one.
  - Kept by cache name, which holds the file's size and time, so a changed
    file is tried afresh.
  - Written to `never.txt` in the pictures folder. It is not a `.jpg`, so
    cache trimming leaves it alone. Rewritten whole (via `.part` and a
    rename) on each new entry; these are rare.
  - Tried again after 7 days, in case a system update brought the codec.
- **`Later`**: a decoder that was busy or too slow, a file that would not
  open. Tried again after 15 s, then 1 min, then 5 min; one more miss gives
  up until the app starts again. A give-up is not written down: nothing showed
  the file itself is at fault.
- **`Unreached`**: as `Later`, and the connection's open backend is dropped
  so the next try connects afresh.

Each kind of file says which it is: a read that failed is `Later` or
`Unreached`, a file read whole that held no picture is `Never`. One
exception: a zip cover on a connection is always `Later`, since a failed range
read and a missing cover look the same from there.

**The phone's decoders** say which with the rejection's code: `never` or
`later`. Rust reads it from `PluginInvokeError::InvokeRejected` (`miss_of`).
Anything without a code counts as `Later`, so an older plugin can never make a
"never".

**The window is told** with the status:

- `404`: never;
- `503` with `Retry-After: <seconds>`: ask again then. `Access-Control-Expose-Headers`
  lets the window's `fetch()` read it.

**Reconnecting** (`Previews::reach`, `stat_or_reopen`): when `stat` fails on
the kept backend, it is dropped and a fresh one tried once. A `stat` that
still fails is answered `503` after 15 s rather than `404`.

**No endless wait for a turn.** Pictures from connections take turns, three at
a time. `Gate::enter_within` gives up after 10 s and answers `503` after
5 s, so a server that stopped answering doesn't pile up threads waiting
behind it. The turn is now taken before `stat`, which goes over the network
too.

**Made in the background** (`Jobs`). A request no longer makes the picture
itself. It starts a job for that file and edge, or joins the one already
running, and waits at most 8 s (`ANSWER_WITHIN`). If the picture isn't ready
by then, the answer is **`202` with `Retry-After: 2`**. The job carries on,
and the window's next ask joins it or finds the picture in the cache. No
request comes near the web view's 30 s, and none holds one of its threads
for long.

**A log line for every badge.** Any picture that fails, or takes over 5 s, is
logged at info level with its answer and time, so the S24's log will say why
a file shows its badge.

## 4. The window asks again (`engine/pictures.ts`)

- **`503`**: the ask waits `Retry-After` (held to between 250 ms and 10 min)
  and goes back in the queue, but only if a row still shows the file. If not,
  it is forgotten, and asked afresh should the row come back.
- **Five "not now"s running**: no picture, for 5 minutes, as a `404` is.
- **`202`**: asked again after `Retry-After`, without counting as a miss, up
  to 60 times (about three minutes on screen).
- **20 s without an answer**: the fetch is aborted, its slot goes to the rows
  behind it, and it is asked again after 10 s.
- `wantPicture`'s `done` settles only with a final answer, so `PThumb` needed
  no change.

## 5. Android decoding that doesn't jam (`Previews.kt`, `PhotosPlugin.kt`)

- **Lanes.** Video frames and song covers go to `frames` (2 threads); photos,
  pages and text stay on `pictures` (4). `Previews.usesDecoder` picks.
- **8 s a way.** `within` runs each way on a cached pool and waits with
  `Future.get(timeout)`. A native decoder ignores interruption, so a hung one
  costs that pool thread while the lane carries on.
- **`firstOf`** throws `Missed(forGood)`: for good when every way ran and gave
  nothing, "not now" when any timed out or ran out of memory, or the file
  itself would not open. The emulator caught a first version that counted any
  `IOException` as "not now": Android's thumbnail calls report "cannot decode
  this" as an `IOException` too, so a broken clip was asked for again and
  again. Now the file is opened once at the end to tell the two apart.
- **Ways to a video frame, in order:**
  1. the media library's thumbnail;
  2. `createVideoThumbnail`;
  3. `MediaMetadataRetriever` on a **file descriptor** (`framed`), at 1 s,
     then at 0;
  4. `getFrameAtIndex(0)` (Android 9+);
  5. **new: `softwareFrame`.** One of Android's software decoders
     (`isSoftwareOnly`, Android 10+) is fed the first key frame, then the end
     of the stream, so it gives up the frame at once. `toBitmap` reads the
     YUV frame one pixel in `step` (a 4K frame for a list reads one in
     fifteen) in fixed-point BT.601. `upright` turns it as the clip plays.
     10-bit HDR frames come in another layout and are left to the ways
     before.
- **`thumbnail` always answers.** It catches `Throwable`, since Rust waits on
  the answer and an `Error` escaping the lane would leave it waiting forever.

## 6. Connection videos: does 8 MB hold the first frame?

`real_phone_videos_show_their_first_frame_from_a_sparse_copy`
(`peek_tests.rs`, `#[ignore]`; run with `--ignored`, needs ffmpeg) encodes
three clips as phones write them: index last, sound interleaved, and noise so
the key frames are as big as a real scene's.

- 1080p H.264 MP4, 38 MB;
- 4K HEVC MP4, 46 MB, with a 6.2 MB first key frame;
- 1080p H.264 MKV.

Each is read through `pieces_needed` + `sparse_copy` (about 8.5 MB) and must
give its first frame.

It failed at first, but ffmpeg was decoding on past the key frame into the
holes. Android's frame grabber stops after the key frame, so the test decodes
key frames only (`-skip_frame nokey`) and checks the frame written rather than
ffmpeg's exit. The frames from the partial copies are **pixel-identical** to
the originals' (PSNR ∞). The partial read was never the problem; the failure
memory was.

## 7. The window was never allowed to fetch (`tauri.conf.json`)

The build with sections 3–5 made every frame on the emulator, logged them, and
still showed "MP4" on every tile. Through the web view's DevTools, every
`fetch` of a picture failed in under a millisecond:

> Refused to connect to 'http://thumb.localhost/…' because it violates the
> following Content Security Policy directive: "default-src 'self'".

The app's policy allowed pictures in `<img>` (`img-src`) but had no
`connect-src`, so script could not fetch them. `ask()` took the failure for "not
fetchable on this platform" and handed the bare address to the `<img>`. On a
quick picture that works, which hid the fault. On a slow one the `<img>` gets
the empty `202`, fails, and never asks again. The browser mock has no policy,
so every test passed.

This also means the kept copies from the fast-lists slice never worked on
Android: every row scrolled back into view asked Rust again.

**What changed:** `connect-src 'self' thumb: http://thumb.localhost`, and
`blob:` in `img-src` for the kept copies. `ipc:` was left out on purpose:
adding it would move every command onto Tauri's other IPC path, a separate
change. A node test reads the shipped policy and fails without both sources.

## 8. The Secure Folder (alpha.22, found on the S24)

Every video in Samsung's Secure Folder showed "MP4". The log had each one
answered `Never` in under 12 µs, so nothing had tried to decode them.

The Secure Folder is an Android user of its own (150). It has no
`/storage/emulated/0`, so `own_storage` fell back to `/sdcard`, and
`allowed_local` only let through paths under `/storage/`. A work profile
would have hit the same thing.

- `shared_storage` (`volumes.rs`) now follows `/sdcard` to the real folder,
  `/storage/emulated/150`. The media library names files that way too, so its
  ready-made thumbnails are found.
- `on_shared_storage` (`previews.rs`) accepts `/sdcard` as well, for recent
  folders kept under the old name.

---

## Verified

**Browser** (`phone.html?busy`, headless Chrome, 4× CPU throttle): the table
in section 1.

**Tests:** `npm test` 125 of 125; `cargo test --workspace` 837 of 837, both in
parallel and one at a time; `clippy -D warnings`, `fmt --check`, `vue-tsc` and
`check-css` clean.

- `npm test`: the follow policy (still band, page turn, rate limit, hands,
  nothing busy); pictures (503 retried while wanted, forgotten when scrolled
  away, five misses give up, a hang frees its slot, `Retry-After` parsing,
  seven "still making" answers, and the shipped policy).
- `cargo test`: the failure memory (never isn't retried, backoff then a
  session give-up not written down, a success resets, `never.txt` round trip
  and 7-day expiry, trimming to the newest half), reconnecting a connection
  that stopped answering, the gate's time limit, and a background job that
  outlives its asker and is joined, not run twice.
- The ffmpeg sparse-copy test (section 6), run locally.

**Android emulator** (Android 14, arm64, release APK built without the
unreleased purchase work):

- **Phone's own Videos**, 64 clips, all with frames:
  - 4K HEVC;
  - a portrait clip, upright;
  - a clip in a `.nomedia` folder, made by way 2 after way 1 gave nothing;
  - a broken clip, which keeps its badge.

  After a fling down and back, rows return already drawn (the kept copies, now
  that fetch works).
- **Docker Samba, a folder of uncached clips**, opened once and left open:

  | Clip | Result |
  |---|---|
  | MKV | made in 17.0 s, appeared in place |
  | 4K HEVC | made in 19.1 s, appeared in place |
  | 1080p H.264 | waited 10 s for a turn, answered "try in 5 s", made in 19.4 s and appeared in place |
  | broken | "never" in 10.4 s, logged once, not asked again |

  All three frames were on screen by 45 s. Before the CSP fix, the same clips
  were made in 20–25 s but never shown.

## Not yet

- **The S24 itself.** Install the APK, then read `adb logcat -s
  TungstatePreview` while scrolling Videos, DCIM and WhatsApp/Telegram
  folders, to confirm nothing still fails for a reason this didn't cover.
- **Area51.** Connection previews were tried against Docker Samba, not the
  NAS.
- **iPhone** still has no `thumbnail`.
- **10-bit HDR** clips that every hardware way refuses still get their badge:
  the software way reads 8-bit frames only.
