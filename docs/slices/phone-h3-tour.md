# Phone slice H3 tour: the transfer list stops moving

After H2 the list still felt glitchy on the S24. H2 had measured things
*moving*. The flicker that was left was rows *changing*.

## What was wrong

Measured over 15 s of the `?busy` mock (400 files), `flash.mjs` counting
frames in which the list visibly changed:

| | alpha.22 | now |
|---|---|---|
| List changed, times a second | 19.4 | 0.3 (2 at most, on the beat) |
| Rows that changed shape (words ↔ bar) | 47 | 0 |
| Frames it scrolled by itself | 83 | 0 |
| Shortest time a name stayed | not kept | 1 s |

## What changed

- **A card for the file on its way** (`.now`), with the name, bar and
  percentage. It has one height whatever it says. `nextShown` picks its file:
  it keeps the one it has until that file is done, and for 600 ms at least, so
  files quicker than that are passed over. When the engine sends several at
  once, the card says how many more.
- **A list that never scrolls by itself.** Every row has the same shape; only
  its mark and word change. "Show current file" appears over the list while
  that file is off screen, and one tap glides to it. Opening the screen
  part-way through starts at the current file.
- **One beat, twice a second** (`BEAT_MS`). The list, counts and totals are
  drawn from a copy of the ledger taken on the beat. The ledger itself is
  republished every frame, and the totals used to be recounted that often
  over every row. Only the card's bar follows the ledger directly.

`nextFollow` and its rules for hands and glides are gone. This replaces H2's
"keep following, gently": the user chose the card after trying it.

## Not yet

- Watching a real move on the S24.
