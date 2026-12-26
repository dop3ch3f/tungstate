# Slice F1d tour: a new app icon

The plan said to redraw the WO tile. Three redraws of it were shown (a UV
glow, a cleaner periodic tile, a crystal) and the user turned down all three.
Six broader directions followed, some without letters at all. The user chose
the **card stack**: three files fanned out in the Clean look's section
colours. Sketches: `/tmp/logo2/sheet.png`. The finished icon was checked in
`/tmp/logo3/sheet.png` and on the emulator's app drawer.

---

## 1. One drawing, five jobs

The icon is drawn once as SVG and rendered for every place it appears. Every
source lives in `crates/tungstate-gui/icons/` and is meant to be edited by
hand:

- `android-foreground.svg`: the adaptive icon's front layer. Android crops
  it to a circle, a squircle or whatever the launcher likes, keeping about
  the middle two-thirds. The stack is scaled to stay inside that.
- `android-monochrome.svg`: new. Android 13 tints this layer for "themed
  icons". Until now `ic_launcher.xml` pointed the monochrome slot at the
  coloured foreground, which only worked because the old icon was flat ink.
  A single colour would melt three overlapping cards into one blob, so the
  back cards are cut with a gap where the front one overlaps, and the front
  card's lines are cut out of it.
- `android-legacy.svg`: launchers older than Android 8 draw the icon as is.
  This one carries its own rounded ground; `android.sh` cuts the round
  variant from it.
- `source.svg`: the desktop icon on macOS's grid, an 824 tile with room for
  its shadow. `tauri icon` makes the `.icns`, the `.ico` and the PNGs from a
  render of it.
- `ios-and-play.svg`: full bleed and opaque. iOS rejects an icon with
  transparency, and `tauri icon` had written the iPhone set from the desktop
  render, corners and all, so those PNGs are re-rendered from this as PNG24.
  `docs/brand/play-icon-512.png` comes from it too. Upload that in Play
  Console as the store listing icon; it isn't part of the app bundle.

## 2. The drawing

Each card is one `<rect>` in `<defs>`, anchored at its bottom centre and
placed with `<use>`. Fanning the back two is then just `rotate(±14)` about a
point under the stack, plus a slide outwards.

The front card's shadow is an `feDropShadow`, which `rsvg-convert` (2.63)
renders. The stack's visual centre sits 191 units above that pivot, so every
source places the pivot at `512 + 191 × scale` and the stack lands centred
whatever its size.

The ground is a pale blue gradient, `#f8faff` to `#e2eafb`, and the Android
background vector in `gen/android/.../drawable/ic_launcher_background.xml`
matches it.

## 3. What did not change

The WO periodic tile is still the wordmark and the small mark in the desktop
app's sidebar (`ui/Mark.vue`). `docs/brand/README.md` now says which is which,
and how to rebuild every icon.

The desktop icon files changed too. Desktop users see the new icon the next
time a desktop release is tagged.

## 4. Checked

- Each source rendered and compared with the old icon, as launchers show it:
  - a Pixel circle and a Samsung squircle;
  - real home-screen size;
  - a themed icon;
  - the desktop tile.
- Every iPhone icon PNG confirmed opaque (three channels).
- A release APK installed on the `tungstate_test` emulator: the new icon in
  the app drawer, centred, beside Google's own.
