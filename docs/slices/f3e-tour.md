# Slice F3e tour: photos by what's in them

With "Find photos by what they show" on, two new things use what the
photo model saw in each photo:

- **Files home** gets a section, **In your photos**: People, Pets, Food,
  Places, Receipts and Documents, each a tile with its clearest photo as
  the cover and a count. A tile opens the group as a list you can sort,
  select and act on, like a category.
- **Organise** offers a new layout, **Sort photos by what they show**. It
  files each photo into `People/`, `Pets/`, `Food/`, `Places/`, `Receipts/`
  or `Documents/`. Photos the model hasn't looked at yet, or that show none
  of these, stay where they are. Preview and Put back work as for every
  layout, and moving is paid, as Organise always was.

Browsing is free. Nothing leaves the phone, and nothing new is downloaded:
it uses the vectors F3d already keeps.

## 1. How a photo is sorted

Each group has a few captions ("a photo of a dog", "a photo of a cat",
"a photo of a pet"). Each caption becomes a search vector, exactly as a
typed search does in F3d (its vector less "a photo"'s). A photo's score
for a group is its best caption's score, and it goes to the group it
scores highest for.

Two things the first try got wrong, both found by measuring:

- **Averaging a group's captions failed on people.** A group shot and a
  close-up of one face look nothing alike to the model, and their average
  matched neither: close-up portraits scored near zero. Taking the best
  caption fixed it.
- **No single cut-off separated right from wrong.** A living room with
  framed pictures scored as high for Documents as some real documents did.
  The fix is **decoys**: captions for common photos that belong to no
  group ("a screenshot", "a photo of a room", "a painting", "a photo of a
  car"). A photo whose best caption is a decoy goes nowhere. After that,
  a low floor (0.012) only has to turn away photos that look like nothing
  much.

A building decoy was tried and dropped: it took city skylines away from
Places, where people expect them.

**Screenshots are left out.** Android marks a screenshot only by keeping
it in a `Screenshots` folder, and the app already uses that rule for the
Screenshots category. A screenshot shows a screen more than anything in
it: an app screenshot with a dog photo in it went to Pets.

## 2. Measured

On 61 photos from Wikimedia Commons, plus 6 app screenshots:

| Group | Photos | Sorted right |
|---|---|---|
| People (groups, close-ups, a figure in a rice field) | 7 | 7 |
| Pets (cats, a dog) | 5 | 5 |
| Food (pasta, salads, a cake) | 9 | 9 |
| Places (cities at night, forests, a lake, an aurora, Times Square) | 11 | 11 |
| Receipts | 4 | 4 |
| Documents (contracts, letters, notebooks, whiteboards) | 16 | 16 |
| None of these: living rooms | 4 | 4 |
| None of these: old photos of laid dining tables | 4 | 2 |
| None of these: a drawing of a woman | 1 | 0 |

Every photo that belongs to a group went to the right one. The misses
are the other way: two sepia photos of laid tables went to Documents and
Food, and a drawing went to Documents. All 6 screenshots were left out.
Scores for a right group ran from 0.015 to 0.087.

The 0.012 floor made the same calls as anything from 0.010 to 0.015;
0.02 lost two people photos.

## 3. Built in, not worked out on the phone

The captions' vectors depend only on the captions and the pinned model.
So they're worked out once, on a computer, and built into the app as
`crates/tungstate-smart/src/groups.bin` (31 captions × 512 numbers, 62 KB).
Sorting the photos never loads the 65 MB text model.

The file starts with a BLAKE3 fingerprint of the captions in order. A
test fails if anyone edits a caption without writing the file again:

```
TUNGSTATE_MODELS=<folder with the models> \
  cargo test -p tungstate-smart --release -- --ignored writes_the_group_vectors
```

## 4. Keeping it quick

Sorting compares each photo with 31 captions: about 16,000 multiplications
a photo, so roughly 160 million for 10,000 photos, a fraction of a second.
`SmartIndex::sorted` keeps its answer until the index changes. It knows by
SQLite's `total_changes`, which counts every row any write touched,
triggers included. A Files home visit with nothing new costs nothing.

## 5. Organise

The rule engine learned one new fact about a file, `shows`, and one new
match, `match = { shows = "pets" }`. Like `source`, it comes from outside
the file, so it reads no bytes. The new layout is
`policies/by-content.toml`: six rules and no inbox, so a photo that
matches none stays put.

- It sits in its own list, `SMART_TEMPLATES`, not `TEMPLATES`. The
  desktop and the command line can't know what a photo shows, so their
  pickers don't offer a layout that would move nothing.
- The phone asks for it only while the photo model is on, through a new
  `compare::outcome` for one layout; `compare::against` is unchanged.
- Preview, Organise and the layout comparison fill in `shows` for each
  file in the folder before planning. Only a folder on the phone itself
  gets it; a connection never does.
- The rule checker learned that `shows = "pets"` doesn't hide
  `shows = "food"`. Before, it called the first rule a catch-all and
  warned that the other five could never match.

### Moved photos keep what was read

Organising moves photos, and smart search knew them by path, so each
moved photo would have been read and looked at again. Now, when a file
disappears from one path and a file with the same name, size and time
appears at another, what was read follows it. If two new files could
each be the one that moved, neither is taken for it, and both are read.
This also covers photos moved by any other app.

## 6. Rust you haven't seen before

- **`LazyLock`**: `static SORTER: LazyLock<Sorter>` decodes the built-in
  vectors the first time they're needed, then keeps them for the life of
  the app.
- **`include_bytes!`** puts a file's bytes into the program at compile
  time, so `groups.bin` ships inside the app.
- **`as_chunks::<4>()`** splits a byte slice into fixed-size arrays
  (`&[[u8; 4]]`), which `f32::from_le_bytes` takes directly.
- **`HashMap::entry(..).and_modify(..).or_insert(..)`** records "one
  file has this name, size and time" and turns it into "more than one"
  if another does, in one lookup.
- **`Arc<Vec<Shown>>`**: the kept answer is shared, not copied. Each
  caller gets a cheap pointer to the same list.

## 7. Checked

- `cargo test --workspace`: 916 passed. Core, smart, gui and index again
  with `--test-threads=1`: 413 passed. `clippy -D warnings` and
  `fmt --check` clean.
- UI: `vue-tsc`, `check-css` and 166 vitest tests pass.
- Harness shots: the In your photos section with the photo model on and
  gone with it off, the Pets and Documents lists, and the layout row in
  Organise.
- On the emulator, with the release APK and 14 photos (2 per group, plus
  2 living rooms) in the camera folder:
  - All six groups showed 2 photos each with the right cover. The living
    rooms and an existing screenshot were left out.
  - Pets listed the dog and the cat.
  - After moving all 14 into Pictures and restarting the app, nothing was
    read again, and Pets still opened both photos at their new paths.
  - Organise on Pictures offered "Sort photos by what they show" with
    12 of 17 files to move. The preview showed six folders of 2.
    Organise put each photo in the right folder and left the rooms.
    Put back returned all 12 and removed the empty folders.
  - The groups still held 2 each after both moves.

## 8. Not checked

- A real phone. Only the emulator ran this.
- Speed on 10,000 photos. The sum in section 4 is worked out, not timed.
- The floor and decoys come from 61 photos. Real camera rolls will have
  more in-between photos (a person holding a plate of food goes to
  whichever caption fits best).
- Organise on the camera folder on the emulator. Organise didn't offer
  that folder when the emulator ran, so the check above used Pictures.
  Camera (`DCIM/Camera`, not all of `DCIM`) was added straight after, at
  the user's request.
- Counts on Files home can include a photo deleted since the last smart
  run, until the next one. The group's list leaves it out once the name
  index has seen it go.
