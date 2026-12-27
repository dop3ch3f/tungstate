# Slice F2c tour: the storage map

Files home gets a **Storage map** row under the volume bars. It opens a
picture of the phone where each folder is a block sized by the space it
takes and coloured by what's mostly in it. Tap a block to go inside it; Back
or the crumb chips go back out. Hold a block for its breakdown and two
actions: **Open in Files** and **Find duplicates here**.

## 1. Where the sizes come from

The name index from F2a already holds every file's path and size, so the map
asks it rather than walking the disk. `NameIndex::sizes(folder, most)` in
`crates/tungstate-index/src/sizes.rs` reads every file under the folder with
one range query (`path > 'folder/' AND path < 'folder0'`; `0` is the
character after `/`, so the range is exactly "inside this folder"). A new
index on `path` makes that a seek, not a scan; the schema number went to 2,
so phones rebuild the index once on update.

Each file is added to the child folder it sits under, and to that folder's
kind totals (pictures, videos, music, documents, archives, other, decided by
the file ending). The biggest 40 children become blocks; the rest are lumped
into one "N more folders" block, and files sitting directly in the folder
make a "Files here" block. Both of those open in Files rather than zooming.

## 2. Apps and system

At the top of a volume, the map adds a striped **Apps and system** block:
the space Android reports as used, less everything the index could see. That
is apps, their private data and Android itself, which no file manager is
allowed to look inside. Tapping it explains that and points to Android's
Settings. Without it the map would show 50 GB of folders on a phone that
says 110 GB used, and the gap would look like a bug.

## 3. Drawing it

`phone/lib/treemap.ts` is the squarified layout (Bruls, Huizing and van
Wijk): it fills the box a strip at a time, picking each strip's length to
keep blocks as close to square as it can, so labels fit. Four node tests
cover it: areas match the weights and fill the box, nothing overlaps, equal
weights come out near square, and empty input gives empty blocks.

`MapWindow.vue` measures its area with a `ResizeObserver` and places blocks
in pixels. Names show only when a block can fit them; blocks too thin to see
are left out. The key under the map lists only the colours drawn on it.

Blocks that aren't one folder ("Files here", "N more folders", Apps and
system) have a dashed edge. I first faded them, which sank their labels on
dark themes.

## 4. Find duplicates here

The plan said the map "can mark duplicates". I took that as a way to start a
duplicate search from the map rather than painting duplicates onto it:
counting duplicates means reading files, which a map that opens instantly
can't do. Holding a block and choosing **Find duplicates here** opens the
Duplicates tab with that folder picked (`nav.lookIn`; `PPlaces` puts a
handed-over folder first if it isn't in its list). Say if you meant the
other thing.

## 5. Checked

- Index crate: 16 tests (3 new: sizes split by child folder, with a
  look-alike sibling `DCIMx` kept out; the rest lumped together past the
  cap; a file's kind from its ending).
- 151 node tests (4 new), `vue-tsc`, `check-css`, workspace clippy, `fmt`.
- Harness shots: Clean, Retro and Paper, light and dark; zoomed in; the hold
  sheet.
- Emulator (Android 14), APK `~/.tungstate-demo/apk/tungstate-f2c.apk`, with
  a test folder of 40 MB, 6 MB and 3 MB files. The map showed it, zooming in
  gave Big 40 MB, Small 6.0 MB and Files here 3.0 MB, the hold sheet showed
  the breakdown, Open in Files went to the folder and Back returned to the
  map, and Find duplicates here opened Duplicates with the folder picked.

Not checked: how long the map takes on a full phone (one query over up to
~250k rows for the top level).
