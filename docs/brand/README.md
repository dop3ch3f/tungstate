# Brand

## The app icon

Since December 2026 the app icon is a **card stack**: three files fanned out
in the Clean look's section colours (Files' sky blue in front, Duplicates'
green and Organise's violet behind) on a pale blue ground. It says "your
files, put in order" at any size, and matches the look the phone opens in.

| Source (`crates/tungstate-gui/icons/`) | Becomes |
|---|---|
| `android-foreground.svg` | the adaptive icon's front layer |
| `android-monochrome.svg` | Android 13's themed icon: one colour, with gaps so three sheets still read |
| `android-legacy.svg` | the icon for launchers older than Android 8 |
| `source.svg` | every desktop icon, through `tauri icon` |
| `ios-and-play.svg` | the iPhone icons (opaque, full bleed) and `play-icon-512.png`, the Play listing icon |

The ground is `#f8faff` to `#e2eafb`, also set in
`gen/android/.../drawable/ic_launcher_background.xml`.

To rebuild, from `crates/tungstate-gui`:

```
rsvg-convert -w 1024 -h 1024 icons/source.svg -o /tmp/desk.png
npx --prefix ui tauri icon /tmp/desk.png --output icons
rm -rf icons/android icons/ios
sh icons/android.sh          # tauri icon overwrites the Android set; this puts ours back
rsvg-convert -w 1024 -h 1024 icons/ios-and-play.svg -o /tmp/full.png
# then resize /tmp/full.png into each gen/apple/.../AppIcon.appiconset PNG as PNG24 (no alpha)
```

## The periodic tile

<p align="center"><img src="wordmark.png" width="560" alt="tungstate"></p>

The WO tile was the app icon until December 2026. It is still the wordmark and
the small mark inside the desktop app. Three marks, all the same periodic
tile. They are not alternatives; each has a job.

| File | Use it for | Why |
|---|---|---|
| `mark-solid.svg` | the app icon until December 2026 | A filled tile is found fastest among thirty others in a dock, and `WO` stays legible at 16px. |
| `mark-outline.svg` | the wordmark, docs, anywhere with room | Matches the interface, where the fluorescent blue is spent sparingly and reserved for the file being verified right now. |
| `mark-compact.svg` | inside the product, 20–70px | Drops the name and corner marks. At that size they are noise, not detail. |

`wordmark.svg` locks the outline mark up with the name. Use it at 560px or wider.

## What the tile says

- **WO** — the tungstate anion, and the only part that has to survive at any size.
- **2−** and **4** — its charge and subscript, set at a fifth of `WO` and pushed
  into matched corners. Chemistry to anyone who looks, texture to anyone who
  does not. Keeping them out of the centre is what lets `WO` sit dead centre and
  large; set inline they crowd it and overflow the tile.
- **TUNGSTATE** — the name.

Tungsten is element 74, `W`. A tungstate is the WO₄²⁻ anion, and *scheelite* is
calcium tungstate, CaWO₄: a dense grey mineral that fluoresces bright blue-white
under ultraviolet light. That fluorescence is where the palette comes from.

## Colour

| | |
|---|---|
| Fluoresce | `#7fd4ff` |
| Ink, on the solid mark | `#0a2230` |
| Plate | `#23272c` → `#13161a` |

Edit the SVGs, never the PNGs.
