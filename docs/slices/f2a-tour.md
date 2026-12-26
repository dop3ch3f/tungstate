# Slice F2a tour: search the whole phone by name

Files home has a search field at the top. Type a word and every file and
folder on the phone with a word starting that way turns up: `inv mar` finds
`Invoice-March-2026.pdf`, and `invoice` also finds `MyInvoiceTemplate.xlsx`.
The matches open in the file window, so everything a folder can do works on
them: tick, copy, move, share, delete, sort, the three views.

Phone only. Connections are not searched; that was the plan.

---

## 1. Where the names come from

Android already keeps an index of every file and folder in shared storage,
the same one the category tiles read (`MediaStore`, table `Files`). Reading
it is seconds; walking the disk through Android's storage layer would be
minutes on a full phone. So the app does not walk. A Kotlin command, `names`,
reads that index a page of 2,000 rows at a time, in id order, and the Rust
side writes each page into our own index.

Android 11 and later number every change (`GENERATION_MODIFIED`). After the
first read the app remembers the highest number it saw, and the next refresh
asks only for rows changed since. A deleted file leaves no row to read, so
the refresh also asks for every id still there (`nameIds`) and drops the
rest. If Android rebuilds its own index (its `version` changes), every id
means something else, so ours starts over.

Android 7 to 10 have no change numbers: each refresh reads every row. Fine
for a phone that old; it is the same work as the first read.

The refresh runs only while the app is open, and only when Files home or a
search opens. Two refreshes within 30 seconds are one.

## 2. Our index: a new crate, and not in the journal

`crates/tungstate-index` holds the index: one SQLite file, `names.db`, in the
app's cache folder.

The plan said "a table in the journal". I moved it out, for three reasons:

- It is a copy of what is on the disk, not a record of anything we did.
  Android may clear the cache folder; we rebuild. A schema change empties it
  rather than migrating it (`SCHEMA` in `lib.rs`).
- A first read writes a quarter of a million rows. The journal has one
  writer, so a transfer would wait behind them.
- It stays out of the journal's archives (`storage.rs` exports every table
  it lists), which would otherwise carry 250,000 file names around.

### The search itself

SQLite's full-text search (FTS5), which the bundled SQLite already compiles
in. The table is "external content": the names live once in `names`, and
three triggers keep `names_fts` in step on insert, delete and update.

Each typed word becomes a prefix term, `"inv"* "mar"*`, and every one must
match. Only letters and digits get through `match_expr`, so nothing a person
types can be read as query syntax (`NEAR`, quotes, a column filter). A test
throws `"`, `NEAR(`, `name:invoice` and `AND OR` at it.

FTS5 splits at spaces, dots, dashes and underscores, but it can't see that
`MyInvoice2024` is three words. So each row also stores `words`: the name
plus the parts hiding inside its words (`My Invoice 2024`). The split is in
`parts()`: lower case to upper, letters to digits, and before the last
capital of a run, so `PDFFile` is `PDF File`.

Accents and case are ignored (`remove_diacritics 2`): `cafe` finds `Café`.
Hidden files (a dot anywhere in the path) are left out unless the window's
Show hidden files is on.

### The cap

A search lists at most 1,000 matches, picked in the window's sort order, and
says "First 1,000 of 52,310" when there are more. Changing the sort asks
again, since a different order picks a different thousand. Folders come
first, as everywhere else.

## 3. The window

`useWindows` has a fourth kind of place, `{ kind: "search", query }`, beside
home, folder and category. `FileWindow` loads it with `find_names`, and its
header swaps the title for the search field. The field updates the place
120 ms after the last keystroke, with `:value` and `@input` rather than
`v-model`, because Android keyboards compose whole words.

Each match shows its folder under its name ("Internal storage › Download").
Tapping a folder result opens it, and Back from there, however deep you
went, returns to the search. That is `cameFrom` on the window, and the Back
decision moved into `useWindows.up()` so a node test can check it. The
selection menu gains **Show in its folder** for any file in a search or a
category.

While the first read is under way, the search says "Getting ready to search:
42,000 names read so far." Progress arrives as the `index://progress` event.

## 4. Rust you haven't seen before

- **`swap` as a one-step claim.** `index_refresh` does
  `building.swap(true, …)`: it sets the flag and returns the old value in one
  atomic step. If two windows ask at once, only one sees `false`, so only one
  thread starts. Reading the flag and then setting it would leave a gap
  between the two.
- **`let` chains** (Rust 2024): `if let Some(index) = &search.index && let
  Err(error) = refresh(…)` is one condition. Before 2024 it needed two nested
  `if`s.
- **`#[cfg(target_os = "android")]` twice.** `refresh` has a real version on
  Android and a do-nothing one elsewhere, so the desktop build compiles
  without the phone plugin's calls.

## 5. Checked

- `cargo test -p tungstate-index`: 13 tests (prefixes, words inside words,
  accents, hidden files, odd query syntax, the cap and order, renames, the
  sweep, marks, reopening, a new schema starting over).
- UI: 146 node tests, two of them new for Back from a search; `vue-tsc`,
  `check-css`.
- Workspace clippy with `-D warnings`, `fmt --check`, the gui and plugin
  tests.
- Harness shots in Clean light and dark and in Retro, list, detailed and tiles,
  plus the waiting and nothing-found lines (`?find=WORDS`, `?index=reading`).
- Emulator (Android 14), release APK `~/.tungstate-demo/apk/tungstate-f2a.apk`:
  - `inv` found the folder and three files, including `MyInvoiceTemplate`;
  - files added later turned up after a refresh that read only the changes;
  - a file deleted with `rm` dropped out of the results;
  - Back from a folder opened in the results returned to the search.

## 6. Not checked yet

- **The first read on a full phone.** The emulator has a few dozen files.
  The S24 has around 250,000 rows; I expect 10 to 30 seconds for the first
  read, but I haven't measured it. Each later refresh also reads every id
  (about 2 MB of JSON) to catch deletions.
- Android 10 and older (the read-everything path).
