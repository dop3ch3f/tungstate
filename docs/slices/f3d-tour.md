# Slice F3d tour: find photos by what they show

Smart search gains a second switch in Settings, **Find photos by what they
show**. When it's on, the phone downloads a photo model once (148 MB, Wi-Fi
only by default) and looks at every photo. A search then shows a row of the
photos that best match it, above the usual list: type "dog on a beach" and
the photo of a dog on a beach is first in the row, even if its name is
`IMG_4411.jpg` and it has no words in it.

Everything happens on the phone. The search words and the photos never
leave it.

## 1. The model

It's CLIP (OpenAI's ViT-B/32), the one F3a tried. CLIP is two models trained
together: one turns a photo into a list of 512 numbers (a vector), the other
turns a sentence into one. A photo and a sentence that describe the same
thing come out pointing the same way, so the dot product of the two vectors
says how well they match.

The files come from Xenova/clip-vit-base-patch32 (MIT), quantized to 8-bit,
and are self-hosted in the `models-1` release next to the OCR models:

| File | Bytes | What |
|---|---|---|
| `clip-vision.onnx` | 89,117,001 | photo → vector |
| `clip-text.onnx` | 64,504,507 | words → vector |
| `clip-tokenizer.json` | 1,486,000 | words → the pieces the text model takes |

The tokenizer has `"ignore_merges": false` added, which `rten-text` needs to
load it (found in F3a). The release notes say so. Lengths and BLAKE3 hashes
are pinned in `models.rs` as the set `LOOKS`, beside the text reader's `TEXT`.

### Its own switch and download

The photo model is ten times the size of the text reader, so it's a separate
choice. The switch only shows while smart search is on. "Download on Wi-Fi
only" covers both downloads. Turning the switch off keeps the model, and a
**Remove the photo model** row offers to delete it (148 MB) together with
what it saw. The words read from photos stay.

## 2. Looking at photos

`looks.rs` holds both halves:

- `PhotoLooks::look(&RgbImage)`: shrink the short side to 224 pixels, cut
  out the middle square, scale each colour channel the way CLIP was trained,
  run the image model, and make the vector length 1.
- `WordLooks::look(&str)`: split the words into pieces (at most 77 with the
  start and end markers), run the text model, make the vector length 1.

The job reads each photo **once** for both passes. Before, the job took a
closure that returned a photo's words. Now it takes one that returns a list
of `Reading`s: `Text(words)`, `Looks(vector)`, or `Failed(pass, why)`.
`picture_readings` opens the photo, then OCRs it and looks at it as needed.
If the OCR fails, the photo is still looked at, and the other way round.

Each file has a set of passes (`Text`, and now `Looks`) recorded as bits.
`due(items, passes)` returns each file with the passes it still needs, so
switching the photo model on after everything was read only looks at each
photo; it doesn't read it again.

If the photo model can't be had right now (no Wi-Fi, say), the run still
reads the photos' words, then Settings says "Waiting for Wi-Fi to download
the photo model".

## 3. Keeping the vectors

The index goes to schema version 3:

- A new table `looks (id, vector)`, one row per photo, keyed by the file's
  row in `files`. A table of its own, so a search reads 512-byte vectors and
  never walks past a document's text.
- Each number is stored as one byte (a step of 1/127): 512 bytes a photo,
  5 MB for 10,000. The error this adds to a score is about 0.002.
- Triggers delete a photo's vector when the file is deleted or changes size
  or date, so an edited photo is never found by what the old one showed.
- **A bug that would have hit here, fixed first.** Saving a pass used to
  overwrite the file's `text` column every time, so saving a photo's vector
  would have wiped its words. Now each pass writes only its own reading,
  and a changed file starts over. The text index trigger also skips updates
  that leave the text alone.

## 4. Searching

Scoring turned out to be the interesting part. CLIP's raw score flatters
busy photos. On five real photos (from Wikimedia Commons), a crowded Times
Square scored 0.23 for "receipt", as high as a beach photo scored for
"beach". No single cut-off separated right from wrong.

The fix: compare each photo with the search **and** with the plain caption
"a photo", and keep the difference. A busy photo matches "a photo" just as
well as it matches anything, so its lead disappears. In code that is one
subtraction, done once per search: `search = words − plain`, and a photo's
score is its dot product with `search`.

Measured on the same five photos:

| Search | The right photo | Best wrong photo |
|---|---|---|
| dog on a beach | +0.096 | −0.020 |
| birthday cake | +0.072 | −0.027 |
| northern lights | +0.047 | −0.005 |
| mountains | +0.046 | −0.006 |
| dog | +0.032 | −0.028 |
| beach | +0.020 | −0.013 |
| cat, pizza, car, receipt (none present) | n/a | −0.002 to −0.029 |

So a photo shows if it scores at least **0.015** (`LOOKS_FLOOR`): every
right photo above, nothing wrong. `looks_like` reads every vector, scores
each, keeps those over the floor, best first, at most 24. That's 5 million
multiplications for 10,000 photos, tens of milliseconds.

A search loads the text model on first use and lets it go when the app goes
to the background (it's 65 MB). Searches shorter than three letters don't
run it.

## 5. The row in search

`find_looks` is its own command, so the list of names and words never waits
for the model. The window asks 300 ms after typing stops, drops answers to
older searches, and puts the photos in a row above the list: "Photos that
look like “dog on a beach”", 92-pixel squares, scrolling sideways. Tap one
to open the viewer on the row's photos. The row sits outside the list's
scrolling, so the list's row recycling is unchanged.

When the row has photos but the list is empty, the line under it says "No
names or words inside files match “…”" instead of "Nothing on this phone
has…", which the photos would contradict.

## 6. Rust you haven't seen before

- **Something that can't cross threads.** `rten-text`'s tokenizer holds
  `Box<dyn Trait>` without `Send`, so the compiler refused to keep
  `WordLooks` in the app's shared state: every Tauri command runs on some
  thread, and shared state must be safe on any of them. The fix gives the
  model a thread of its own and talks to it over a channel (`mpsc`). Each
  search sends its words plus a one-off reply channel and waits for the
  vector. Dropping the last `Sender` ends the thread's `for` loop, which
  drops the model and frees the memory.
- **`Option<&mut dyn Looker>`**: the photo reader takes "maybe a looker".
  `looker.as_deref_mut()` borrows it again inside the loop without giving it
  up.
- **`total_cmp`** sorts floats. `f32` has no full ordering (NaN), so
  `sort_by(|a, b| b.score.total_cmp(&a.score))` is the idiom.
- **`RETURNING id`** on the upsert gives back the file's row id in the same
  statement, so the vector can be saved under it in one transaction.

## 7. Checked

- `cargo clippy --workspace --all-targets -D warnings` clean, `cargo fmt
  --check` clean, `cargo test --workspace` 904 passed; smart, index and app
  crates again one test at a time: 205 passed.
- New engine tests: a photo is opened once for both passes; switching the
  photo model on later keeps each photo's words (the bug in section 3 fails
  this test); a photo whose words fail is still looked at; an edited or
  deleted photo loses its vector; best match first and misses stay out;
  removing the photo model keeps the words and looks again next time.
- With the real model (`--ignored a_photo_is_found_by_words_for_what_it_shows`):
  a red picture is found by "a red square" and not by "a blue square".
- UI: `vue-tsc` clean, 166 window tests pass, CSS check clean. Harness shots
  of the row, the intro line, Settings with the switch off, on, downloading,
  kept, and smart search off.
- On the emulator, installed over F3c:
  - The index moved from version 2 to 3 with nothing read again.
  - Turning the switch on downloaded the photo model from the release
    (about 24 minutes on the emulator's slow network), then looked at the
    photos.
  - "dog on a beach" showed only the dog photo. "birthday cake", "northern
    lights" and "mountains" each showed their one photo. "cat" and "receipt"
    showed none.
  - Tapping a photo in the row opens the viewer.
  - Switching off and removing the model: the row went away, Settings said
    "Needs a 148 MB download" again, and a word inside a picture ("paid")
    still found it.

## 8. Not checked

- A real phone. Speed of looking at a big library, memory while the text
  model is loaded, and the download on real Wi-Fi are all unmeasured.
- The 0.015 floor comes from five photos. A larger set may want it nudged;
  it's one constant.
- Searches in languages other than English. CLIP was trained on English
  captions, so other languages will mostly miss. That waits for the
  multilingual model in the plan.
- Videos are not looked at yet.
