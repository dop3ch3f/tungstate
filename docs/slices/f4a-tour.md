# Slice F4a tour: photo tools

Four tools, for photos on the phone:

- **Shrink**: the same picture as a smaller file. It is re-saved at a
  sharing quality, keeping its size in pixels.
- **Resize**: fewer pixels. Large (3840 px on the long side), Medium
  (1920) or Small (1280).
- **Convert to JPG**: a JPG copy of a HEIC (or PNG, or WebP) photo, for
  apps and computers that can't open HEIC.
- **Remove location**: a copy of a JPG without where it was taken.

They're in two places. On **Files home**, a new **Photo tools** row
opens the Camera folder ready to choose photos: tap photos, then the
button at the bottom ("Shrink 3 photos"). In any folder, a long-press
selection's **More** sheet lists the tools that fit what's selected.

Each tool saves a new file next to the photo: `IMG_1234 (smaller).jpg`,
`IMG_1234 (1920 px).jpg`, `IMG_1234 (no location).jpg`, `IMG_1234.jpg`
for a converted HEIC. Shrink, Resize and Remove location then ask
**Keep the original?**: Replace the original or Keep both, with **Do the
same for the other N photos**. Converting keeps both without asking.

Using a tool is paid, like every tool that writes files.

## 1. Nothing is deleted behind your back

Replacing doesn't happen during the run. The run only notes which
originals you chose to replace. When it ends, with the app on screen, the
app asks Android to delete them, and **Android shows its own delete
prompt**. Only the originals Android then reports gone are counted, and
for each one the new file takes the original's name (`IMG_1234
(smaller).jpg` becomes `IMG_1234.jpg`), so galleries and links still find
it. Decline the prompt and both stay.

The list of originals to replace lives in the engine. The window never
names them, so nothing it says can widen what gets deleted (the same rule
Free up uses).

## 2. How each file is made

All in shared Rust (`crates/tungstate-tools`), so the desktop can have
it later:

- **Upright first.** A phone often saves a photo sideways with a note
  saying "turn this". Re-saved pixels are turned upright, and the note is
  reset, so no viewer turns it twice.
- **Dates and camera kept.** The EXIF block is rebuilt from the original:
  date taken, camera, exposure, and the location too (except for Remove
  location). Two things are left out on purpose: the old thumbnail
  (it would show the old picture) and the maker's private notes (they
  point at byte positions that move when the block is rebuilt).
- **Colour kept.** A JPG's colour profile is copied over. HEIC is turned
  into ordinary sRGB by Android's decoder, so it needs none.
- **Same date on disk.** The new file gets the original's modified time,
  so galleries sort the two together.
- **Remove location doesn't re-save the picture.** It copies the JPG
  piece by piece, dropping the GPS part of the EXIF block (and any XMP
  block that mentions GPS), and copies the compressed picture byte for
  byte. Quality can't change, and anything after the picture (the video
  of a motion photo) is kept.
- **Checked before it's named.** The new file is written under a hidden
  `.name.part`, flushed to disk, read back and decoded in full, and only
  then renamed. A failed check leaves nothing behind.

Shrink skips a photo when it would save less than a tenth; Resize skips
one already that size or smaller. The end of the run says how many were
skipped and why.

## 3. Measured

`jpeg-encoder` was chosen over the `image` crate's own JPEG writer. On a
15-megapixel photo at quality 80 it made a 16% smaller file in the same
time, and still scored better than `image` at quality 75 (whose file is
about the same size). It uses 4:2:0 colour and optimised tables, as camera
apps do.

On this Mac, the same 15-megapixel photo (5.3 MB) shrank to 2.1 MB in
0.3 s; Resize to 1280 px took 0.23 s.

## 4. HEIC

Nothing in pure Rust decodes HEIC, so the phone does: a new plugin
command, `decode`, has Android's `ImageDecoder` read it (upright, in
sRGB) and write the raw pixels to the cache, 64 rows at a time so a
50-megapixel photo isn't held twice. Rust takes it from there. The EXIF
inside the HEIC is read by `kamadak-exif`, which knows the container.

Android 8 and older can't decode HEIC; there, those photos are reported
as not done. Removing location from a HEIC isn't offered: only a JPG can
lose its location for now.

## 5. Running

Like Free up: one run at a time, on its own thread, holding the transfer
slot, so the notification that keeps it going with the screen off is the
transfers' one. A transfer started meanwhile is refused with a reason
instead of waiting for ever. **Stop** finishes the photo in hand.

New files are handed to Android's media scanner at the end, so they show
in galleries and in the categories without waiting.

A phone pauses a hidden web view, so events can be missed. When the app
comes back, it asks the engine where the run is (`photo_tools_status`):
still going, waiting on a question, or over.

## 6. Rust you haven't seen before

- **`Condvar::wait_timeout_while`**: the run waits for your answer. It
  sleeps until the window answers or Stop is pressed, waking every half
  second to keep the notification alive.
- **A trait as a seam.** The run loop (`work`) talks to an `Around`
  trait (say how far, ask, has Stop been pressed) instead of the app. The
  app passes the real one; tests pass a script of answers, so "replace,
  and do the same for the rest" is tested without a phone.
- **`File::set_modified`** gives the new file the original's date.
- **`#[serde(tag = "kind")]`** reads `{"kind":"resize","side":"medium"}`
  straight into `Tool::Resize { side }`. A Resize with no size is refused
  before anything runs.

## 7. Checked

- `tungstate-tools`: 12 tests (shrink, the too-small skip leaving nothing
  behind, a turned photo coming out upright, resize, PNG, location gone
  from EXIF and XMP with the picture bytes unchanged, HEIC through the
  outside decoder, numbering, settle). The run loop: 6 tests (keep or
  replace, "do the same", Stop while asked, convert never asks).
- Real camera photos on this Mac: a Nikon photo lost all 10 GPS fields
  and kept its date and camera; a photo marked "turned" came out upright.
- On the Android emulator with the new build:
  - Files home shows Photo tools; Shrink opens Camera ready to choose.
  - Shrank two JPGs: replaced the first, kept the second. Android asked
    to delete one photo; after Allow, the 2.1 MB copy took the original's
    name and date, and the other copy sat beside its original. The end
    said "Saved 3.1 MB".
  - Converted two HEICs to JPG without a question; both upright, dates kept.
  - Remove location on the GPS photo: the copy has no GPS, same date taken.
  - Long-press More offers only the tools that fit the selection.
- `cargo fmt`, clippy (`-D warnings`), the whole workspace's tests in
  parallel and one thread at a time; UI type check, CSS check, 171 UI tests.

## 8. Not checked

- A real phone. Everything above ran on the emulator with test photos.
- HEICs from a phone camera (the test ones came from the Mac), and
  50-megapixel photos' memory use.
- Android 9 and 10: there's no delete prompt, so Replace can't remove the
  original there. The originals stay; this wasn't tried.
- Long batches on a phone (hundreds of photos) and how hot or slow it gets.
- The paywall with a store key: the build had none, so nothing was locked.
- Gallery dates for old camera photos. Android works out "date taken"
  from the GPS time when a photo has no time zone in it, so an old
  camera's photo loses its gallery date along with its location. Phone
  cameras write the time zone, so their copies keep it. Tungstate's own
  lists use the file date, which is kept.
