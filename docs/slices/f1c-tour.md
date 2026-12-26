# Slice F1c tour: the Clean look, and line icons

The phone's new default look. Each tab sits on a field of its own colour,
pale by day and deep at night:

- Files: sky blue;
- Free up: indigo;
- Duplicates: green;
- Organise: violet;
- Settings: grey.

White cards float on that field with soft shadows and no outlines, and
whatever is chosen wears the tab's colour. Outside retro, the phone's pixel
icons give way to line icons.

Approved by the user from harness shots (`~/.tungstate-demo/phone-mockups/clean/r4`)
after one outside-critic round (6.5 light, 6 dark, then its fixes applied) and
their own note that the icons still read as retro.

---

## 1. One more look, and who gets it

`LOOKS` in `lib/theme.ts` gains `clean`, and `wearing()` sends it to
`data-theme="clean"` in either tone.

The default is now per platform. `pickOf(stored, fallback)` takes the
fallback, and `useTheme` passes `PHONE_DEFAULT` (Clean with the system) on a
phone and the old retro default on the desktop. A phone that never picked a
look is everyone on the Play build so far, since it had no picker; they all
open in Clean. Anyone who picks Retro with System is stored as the desktop
name `"system"`, which reads back as retro, so the pick sticks.

## 2. A colour per tab, in CSS alone

`PhoneApp.vue` puts `data-section` on its root: the current tab, with
Connections counting as Settings (`tabOf`). `tokens.css` keys on it:
`[data-theme="clean"] [data-section="dupes"]` sets `--field` and `--sec`, the
section's colour.

One CSS detail shapes the whole block. A custom property that refers to
another, such as `--p-on: var(--sec)`, is worked out on the element where it
is declared. Declared on `<html>`, it would freeze at Files' colour before any
section changed `--sec`. So every token built from `--sec` or `--field` is
declared again at the `[data-section]` level:

- `--p-on`, the chosen fill;
- `--p-dot` and `--p-picked`, for a radio's dot and its row;
- `--p-tab`, for the tab you're on.

The dark tone makes each card from the field itself: `color-mix(in srgb,
#ffffff 7%, var(--field))`. So a Duplicates card is a lifted green and an
Organise card a lifted violet, with nothing hand-picked per section.

New phone tokens this needed, all with retro values that keep retro unchanged:

- `--p-dot`, `--p-picked`: a chosen radio's dot and its row;
- `--p-tab`, `--p-tab-ink`, `--p-tab-edge`, `--p-tab-lift`: the tab you're on.
  Clean drops the raised card for a pill of the tab's colour. This had to be
  done with tokens: Vue drops anything after `:global(...)`, and check-css
  says so.

The warning and failure bars (`--warn-bar`, `--alarm-bar`) were only ever set
by retro, so outside it they came out see-through. Every look sets them now.

## 3. Line icons

`ui/Pixels.vue` draws hand-placed pixel art; the desktop's `Tile.vue` has
always swapped it for a line glyph outside retro. The phone now does the same,
through `phone/ui/PIcon.vue`. It draws both, and the theme hides one, so
changing looks needs no re-render.

The two `display` rules tie on specificity with Pixels' own `display: block`,
so PIcon writes `svg.pi-pixels`, one element heavier, and puts the retro rules
after it so they win the tie.

The icons are Lucide's (`lucide-vue-next`, ISC licence), mapped one to one in
`phone/lib/lines.ts`. Thirty icons drawn by hand would not have matched each
other; Lucide's share one grid and one stroke. Each is imported by name, so
only those thirty-odd reach the bundle. The lockfile change is only Lucide's
entry. The local npm would have dropped the `libc` fields Linux CI uses to
pick its native binaries, so the old lockfile was kept and the entry added by
hand.

## 4. The review

The critic's fixes that were taken:

- deeper fields, so cards stand off them;
- radios and chosen rows in the section colour;
- the current tab's label in plain text colour, readable on its pill;
- a deeper Files blue and Duplicates green, so white words on them pass
  contrast;
- stronger faint text;
- quieter dark outlines.

Not taken:

- layout changes, such as a fade above Free up's button. Clean is a palette
  and a set of shapes, not a new layout.
- the tab bar it saw cut off. That's the headless harness catching the bar
  mid-paint, and it happens in retro too.

## 5. Checked

- UI tests: 144, including the phone default and Clean round-trips.
- `vue-tsc`, `check-css`, `cargo check`, `clippy -D warnings`, `fmt --check`.
- Harness shots of six screens in Clean light and dark, Paper, Graphite, a
  long-press selection, and Retro, which keeps its pixels.
- On the `tungstate_test` emulator, after uninstalling first so nothing is
  stored:
  - it opens in Clean;
  - System follows the phone into dark;
  - the status bar icons follow too.
