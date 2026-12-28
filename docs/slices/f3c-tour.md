# Slice F3c tour: search inside photos and documents

The search box on Files home now finds a file by a word inside it, as well
as by its name. Type `gate` and the photo of a boarding pass turns up; type
`rent` and the lease and the tax return do. Under each such match is the
line it was found in, with the matched words in bold.

Checkpoint: **find a screenshot by a word in it.**

It only looks inside files once smart search is switched on in Settings.
When it is off, the empty search says so and points there.

## 1. What gets read

| Kind | How | Needs the download |
|---|---|---|
| Photos | OCR, as in F3b | yes (12 MB, once) |
| PDF | the text inside it, page by page (`pdf-extract`) | no |
| `.docx`, `.xlsx`, `.pptx` | the words in their XML | no |
| `.odt`, `.ods`, `.odp`, `.epub` | the same | no |
| `.txt`, `.md`, `.csv` | as they are | no |

Documents are read first in each run. They need no download and take
moments each, so they're searchable even while the text reader downloads,
or while it waits for Wi-Fi.

Not read: old binary Office files (`.doc`, `.xls`, `.ppt`) and RTF. Each
would need a parser of its own, and they're rare on phones. A scanned PDF
has no text layer, so it is recorded as read with no words; reading its
pages with OCR is possible later.

### Limits, and why

- **64 KB of text per document**, about 25 pages. Receipts, tickets and
  letters fit whole. A book's later chapters don't get searched, but a phone
  full of e-books won't grow the index by hundreds of megabytes.
- **Documents over 64 MB are skipped.** A PDF is read whole into memory.
- **32 MB read out of any one part of a zipped document.** A zip can unpack
  to far more than its own size; a test checks a 5 MB part that zips to
  next to nothing.
- **A damaged PDF can't crash the app.** `pdf-extract` calls `unwrap` freely
  inside; the read runs under `catch_unwind`, and a panic becomes "can't
  read this one", recorded so it isn't tried again until the file changes.
- **Password-locked PDFs** are skipped. Ones "encrypted" with an empty
  password, common for bank statements and tickets, open.

## 2. How a search finds words

The index from F3b gains full-text search, the same SQLite FTS5 setup the
name index uses: each typed word is the start of a word, every one must
match, accents are ignored. Typed text goes through the name index's own
`match_expr`, so nothing typed can be read as query syntax in either index.

SQLite's `snippet()` gives the dozen words around the best match, with each
matched word between two control characters (`\u0002`, `\u0003`). Control
characters can't be confused with anything a file contains (the store
replaces any that turn up), and the window splits on them and draws plain
text with bold runs. There is no HTML in a snippet, ever.

A one-line row could cut the match off at the edge, so the window keeps
only two words before the first match.

### The schema change

F3b's table was `pictures`, keyed by path. Version 2 of the index:

- renames it to `files`, since documents live there too;
- gives it an `INTEGER PRIMARY KEY`. The search table points at rows by
  number, and SQLite may renumber rows of a table without one when it
  vacuums, which would point every match at the wrong file;
- copies the old rows across, so F3b's reading isn't lost (tested on a file
  laid out as F3b left it).

Each step and its version number are one transaction.

## 3. One list of matches

`find_names` asks both indexes and returns one list:

1. names, as before (at most 1,000);
2. if smart search is on, files whose words match, best first (at most
   1,000). One already found by name stays a name match.
3. Those are looked up in the name index (`at_paths`), so a file deleted or
   hidden since it was read stays out, and size and date are current.
4. Past 1,000 in all, the list is sorted in the window's order and cut.
   `Order::compare` is that order in Rust, and a test checks it against
   SQL's for all four orders.

The count is exact unless the words matched more than 1,000 files. Past
that it can't check the rest against the name index without reading them
all.

## 4. Settings and the notification

The counts cover photos and documents together: "Reading 1,236 of 4,120",
"All 4,120 photos and documents read". The switch is now "Read text in
photos and documents". The notification says "Reading for smart search".

## 5. Rust you haven't seen before

- **`std::panic::catch_unwind`** turns a panic in the closure into an
  `Err`. It's for code you don't control; inside our own code a panic
  still means a bug.
- **`impl FnMut(&Item) -> Result<…>` as an argument.** `run` no longer
  knows what reading is: photos pass a closure that opens and OCRs,
  documents one that parses. `picture_words` builds the first from a
  `Source` and a `Reader`.
- **`impl Add for Progress`** lets `docs + photos` add two counts.

## 6. Checked

- `cargo test -p tungstate-smart`: 25 tests, 11 of them new (search, query
  syntax, edits and deletions, ranking, the migration, stray markers, every
  document kind, damaged, missing, oversized and zip-bomb documents).
- `cargo test -p tungstate-index`: 19 (lookup by path, the order in Rust).
- UI: node tests for the Settings copy and the snippet split; `vue-tsc`;
  `check-css`.
- Harness shots of the list and detailed views, empty and nothing-found
  lines with smart search on and off, Clean light and dark.
- Emulator (Android 14), release APK `~/.tungstate-demo/apk/tungstate-f3c.apk`,
  upgraded over F3b's (so the index moved from version 1 to 2 on the phone):
  - `free` found a screenshot whose only "free" is in the picture
    ("…61 GB **free** of 128 GB…");
  - `boiler` found a Word file by its text, `meter` a PDF;
  - after the Word file was deleted, `boiler` found nothing.

The APK grew 2.3 MB (65.5 to 67.9 MB), for `pdf-extract`, `lopdf` and
quick-xml.

## 7. Not checked

- A real phone, and a phone with thousands of documents: how long the
  first read takes, and how big the index gets.
- PDFs from the wild. `pdf-extract` reads most text PDFs; some with unusual
  font encodings come out garbled or empty. They're recorded as read, so
  search just doesn't find them.
