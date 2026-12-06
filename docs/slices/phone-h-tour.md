# Phone slice H tour: previews for almost everything, and lists that hold still

Two reports from the user's S24:

- **Lists flickered and sometimes ignored scrolling.** This happened in every list.
- **Video previews did not show**, and Info said only "Video".

They asked for previews of "almost everything and anything", on the phone
and on connections, and a badge for everything else.

## 1. Lists that hold still

**What was wrong:**

1. **The copy screen rebuilt every row each time it scrolled one line.** Its
   rows were keyed by position plus path, so every key changed when the first
   drawn row did. They are now keyed by path.
2. **Every thumbnail blinked when its row came back into view.** A row that
   scrolls out is taken down. Android's web view does not cache what the
   app's own `thumb:` scheme answers, so the row came back showing its mark,
   asked Rust again, and the picture popped in later.
3. **A flick landed on blank space.** Only six rows were drawn either side of
   the screen, and the phone scrolls on its own thread ahead of the page's
   script.
4. **Each scroll event redrew every row.** `scroll.top` changed every pixel,
   and the span was a fresh array every time.
5. **A row at the edge of what was drawn came and went** with each pixel the
   scroll wobbled while a flick settled. Each time it came back, it asked for
   its picture again (see section 4).
6. **The copy screen pulled the list away from a finger.** It followed the
   busy file 4 s after the *first* touch, even mid-hold or mid-glide.

**What changed:**

- **`virtual.ts`:**
  - `rowsInView` keeps a whole screenful drawn either side by default.
  - `useScroll` reads the scroll position at most once a frame.
  - `useSpan` / `keptSpan` keep the same span while the rows on screen are
    well inside it, then move it a screenful at a time. The computed returns
    its previous value when nothing changed (Vue 3.4+), so nothing redraws.
- **`pictures.ts`:**
  - `wantPicture` fetches each thumbnail once and keeps up to 500 as object
    URLs, least recently shown first out.
  - The newest ask goes first, six at a time.
  - An ask whose row has gone before its turn is never sent.
  - "No picture" is remembered for five minutes.
- **`PThumb`:** a kept picture is shown at once, over the mark, never faded
  in.
- **`MovingScreen`:** follows the busy file only with no finger on the list,
  no glide in progress, and 4 s of quiet.

## 2. Previews for almost everything

Every kind and how it is made, in `previews/peek.rs` (Rust) and `Previews.kt`
(Android):

| Kind | On the phone | On a connection |
|---|---|---|
| Photos | Android's decoders, then the media library's thumbnail | EXIF preview from the first 66 KB, else fetched whole up to 40 MB |
| Camera RAW | The JPEG every RAW carries (Rust), else Android (DNG) | Same, from the first 2 MB |
| SVG | Served as itself; the `<img>` draws it, scripts off | Same, up to 2 MB |
| Video | Media library thumbnail, then `createVideoThumbnail`, then a key frame at 1 s, then at 0 | A sparse copy (below), first key frame |
| Songs | The tag's cover (Rust), else Android, else the media library | Tag cover from the head, else a sparse copy |
| PDF | First page, `PdfRenderer` | Fetched whole up to 40 MB |
| Text and code | First lines drawn as a page | First 16 KB, drawn the same way |
| EPUB, CBZ, Office, iWork | Cover or thumbnail inside the zip | Same, read through the zip's index by ranged reads |
| App installers | Their icon | Fetched whole up to 40 MB |
| Anything else | A badge with its ending ("ZIP", "ISO") | Same |

**Why the phone's videos failed:** each way to a picture can fail on
some file, and there was only one way. Now each kind tries its ways in
turn, and every failure is logged under `TungstatePreview`. That is how
the S24 named its undecodable clip.

**Sparse copies** (`pieces_needed`, `sparse_copy`): a local file as long as
the original, holding only what a first frame or a cover needs. Everything
else is a hole the filesystem does not store.

- **MP4, MOV, M4A:** the `moov` index, wherever it is (phones write it last),
  plus the first 8 MB of `mdat`.
- **MP3:** its whole ID3 tag.
- **Other formats:** the first 8 MB.

A 4 GB video costs about 8 MB. The phone is told `how = "start"`, so it takes
the first key frame and never a middle one, which is not there.

**RAW without knowing RAW:** every format keeps ready-made JPEGs, each
pointed at in its own way. `jpeg_inside` looks for JPEG's start marker and
lets the decoder stop at its own end. It takes the first one at least half
the edge asked for, which spares decoding a 24 MP original for a list.

**Zip covers through a connection:** `Ranged` is a `Read + Seek` over
`read_range` with eight 256 KB blocks kept. The zip reader seeks to the index
at the end, then to the one entry. Tested with a cover in front of 3 MB of
filler.

**Song covers in Rust:** Samsung's decoder refused a well-formed MP3 that
ffmpeg wrote, so the cover is read from the ID3v2.3/2.4 `APIC` frame or the
FLAC `PICTURE` block first.

## 3. Info

Info now shows:

- the **type**, with its ending: "MP4 video (.mp4)", "NEF RAW photo", "EPUB
  book";
- for a photo, video or song on the phone, a new plugin command `media_info`
  (`MediaMetadataRetriever` + `MediaExtractor`) adds:
  - format;
  - length;
  - picture size (upright, as it plays);
  - frame rate;
  - video and sound codecs, in plain names ("HEVC (H.265)", "AAC, 48.0 kHz,
    stereo");
  - bitrate.

Files on a connection show the type line only; the rest would mean fetching
them.

## 4. The loop the S24 found

One clip, `VID_20250213_114956_369.mp4`, fails every way: the decoder says
`unimplemented`. It was decoded hundreds of times a minute, which kept all
four decoder threads busy, and the rows behind it waited with no picture.

It stopped when the window closed, and did not come back on a fresh visit.
The likely cause was section 1, item 5: a row at the edge coming and going.

Fixed at three levels:

- **`keptSpan`:** an edge row no longer flickers in and out.
- **`pictures.ts`:** "no picture" is remembered for five minutes.
- **Rust:** `remembering` keeps this session's failures by cache name. The
  name holds size and time, so a changed file is tried again. The known
  failure is answered before waiting for a connection's turn.

A 404 now carries `Access-Control-Allow-Origin`, so a failed `fetch()` no
longer asks a second time through an `<img>`.

## Verified

- **Rust:** 22 preview tests:
  - kinds;
  - ranged reads across block edges;
  - EPUB 2 and 3 covers;
  - CBZ, PPTX, and a DOCX with no thumbnail;
  - a cover read through a connection;
  - RAW JPEG search;
  - shrinking;
  - ID3 sizes, and ID3v2.3/2.4 and FLAC covers;
  - the sparse MP4 copy (index and first frames byte-identical, under half
    fetched);
  - damaged boxes;
  - SVG sniffing;
  - the failure memory;
  - the gate.

  clippy `-D warnings` and fmt are clean.
- **UI:** 113 `node --test` tests:
  - span wobble and moves;
  - the picture cache (one fetch, newest first, dropped asks never sent,
    failures not re-asked);
  - type names, badges, which rows ask;
  - media rows.

  `vue-tsc` and `check-css` are clean.
- **The S24, release build:**
  - **Videos (490):**
    - previews show and fast flicks stay steady;
    - Info for an HEVC clip reads "HEVC (H.265), 1280 × 720, 0:06, 30 fps,
      AAC 44.1 kHz mono, 2.2 Mbit/s".
  - **A test folder:**
    - previews show for PDF, EPUB, CBZ, PPTX, ODT, RAW, SVG, Rust, Markdown,
      FLAC and MP3 covers, and MKV, WebM, HEVC and H.264 video;
    - ZIP and ISO show badges.

    The folder was removed afterwards.

## Not yet

- **Connection previews on a real server.** They are covered by tests on a
  local backend, but not tried against Area51 or Docker this slice. The
  emulator's system images were deleted on Dec 4, so it could not boot.
- **iPhone:** the plugin's `thumbnail` is not written there yet.
- **Desktop:** pictures, RAW, SVG and covers, but no video frames, PDF pages
  or text pages, which need Android's decoders.
- **Word files saved without a thumbnail** show their badge; drawing a real
  first page would need a document renderer.
