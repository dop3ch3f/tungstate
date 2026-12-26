# Slice F1b tour: choose a look on the phone

The second slice after the Android launch. Settings gets a Look section: a
look (Retro, or Paper & graphite), then System, Light or Dark. Paper and
graphite were desktop themes; they are now one look's light and dark sides,
and the phone can wear them. The Clean look joins the list in F1c.

Shots: `~/.tungstate-demo/phone-mockups/themes/r2` (each screen in Retro,
Retro dark, Paper and Graphite).

---

## 1. A pick, not a name

The desktop has one list of five names: Match the system, Retro, Retro dark,
Graphite, Paper. The phone asks two questions instead, so `lib/theme.ts` now
remembers a `Pick`: `{ look, tone }`, where tone is `system`, `light` or
`dark`.

The desktop's list didn't have to change. `LEGACY` maps each of its five
names to a pick, and `useTheme()` still offers `choice` and `choose(name)`.
`choice` is now a `computed` that looks the pick up in that map, and is `null`
for the one pick the desktop has no name for (paper following the system).

Storage stays under the same localStorage key, `tungstate.theme`.
`storedOf(pick)` writes the desktop name whenever the pick has one, and
`"look/tone"` otherwise. So an older build, reading what a newer one wrote,
still understands everything except the one new combination, and treats that
as "system", which it always did for anything it didn't know.
`scripts/theme.test.mjs` pins both directions.

`wearing(pick, systemDark)` turns a pick into what goes on `<html>`:
`data-theme` plus `data-tone`. Paper with a dark tone wears `graphite`.

## 2. The status bar follows the app, not the system

Android draws the status bar over the page (`enableEdgeToEdge`), and by default
its icons follow the system's dark mode. Choose Retro light on a phone in dark
mode and the icons would be white on cream.

The photos plugin got a `bars` command (`PhotosPlugin.kt`):
`WindowCompat.getInsetsController(...).isAppearanceLightStatusBars`, and the
same for the navigation bar, on the UI thread. `wear()` calls it on Android
every time the look changes, including when the system flips while the pick
is "System". It needs the same four pieces as F1a's `visit`: the Kotlin
method, `build.rs`, `default.toml`, and the generated permission file.

## 3. The phone's shapes became tokens

The phone screens were drawn for retro only. Every `.vue` file under
`src/phone` had hand-written values:

- `2px solid var(--edge)` outlines (104 of them);
- `border-radius: 8px` or `6px`;
- `3px 3px 0` hard shadows, with a matching press-in `translate(3px, 3px)`.

These are now `--p-bw`, `--p-r`, `--p-r-sm`, `--p-lift`, `--p-lift-lg`,
`--p-press` and `--p-press-lg`. Retro's values sit in `:root`, so retro looks
exactly as it did. Paper and graphite override them with a 1px hairline, 14px
corners, soft shadows (none at all in graphite), and a slight `scale(0.97)`
for the press.

Three tokens carry meaning rather than shape:

- `--p-on`: the fill of whatever is chosen (a segment, a chip, the toast).
  Retro used `var(--edge)` as a fill, which only works while edges are black.
  In paper an edge is pale grey.
- `--p-box`: the outline of an empty tick box, radio or switch. Always 2px, and
  dark enough to find on a pale panel. With paper's hairline edge, empty boxes
  had all but disappeared.
- `--viewer-*`: the photo viewer stays dark in every look, but uses graphite's
  dark instead of retro's cream outside retro.

### The retro-dark fix carried from F1a

F1a's critic found the chosen segment in retro dark was a bright cream block.
That came from the same `background: var(--edge)`. Retro dark now sets
`--p-on` to a dark fill inside the cream outline, as its tokens comment
already said it should.

## 4. No more literal colours

The roughly 32 hex colours in phone files became tokens: white ink on colour
tiles is `--tint-ink`, dark ink on pale tiles `--tint-ink-dark`, the grey for
unnamed things `--tint-plain`, plus `--badge` and `--shade`.
`scripts/check-css.mjs` has a new rule, `literal-colour`, so a hex value in any
component's styles now fails `npm run build`. `tokens.css` is again the only
file with a colour in it, as its header has always claimed.

## 5. The picker

`SettingsScreen.vue` gets a Look group between Connections and Free up:

- **Two radio rows**, each with a small swatch of the look: its light and dark
  desks side by side, drawn in its own shapes (retro's outline and square
  corners, paper's hairline and curve).
- **A System / Light / Dark segment** under the rows. With System chosen, a
  line under it explains: "Light or dark with your phone".

Changing either one applies on the spot.

The harness takes `?look=paper` (and `?dark`) to shoot any look.

## 6. An outside critic, and what was left out

A fresh-context critic saw the four-theme shots and scored Paper 6.5 and
Graphite 6. Three of its points were taken:

- Retro dark's chosen fill was too muddy to find, so it's now lighter.
- Graphite's chosen segment was slate on slate. It now uses graphite's blue,
  the colour it already uses for anything live.
- Graphite's empty radio rings were close to the card colour, so `--p-box`
  is lighter there.

The bigger changes it asked for are left to F1c's Clean look:

- sliding segment thumbs;
- a single accent colour;
- lighter title weights;
- a pill-free tab bar.

Paper and graphite are the desktop's themes. Reshaping them would change the
desktop too, and the decision was phone first.

## 7. Checked

- UI tests: 142, including five new ones for picks.
- `vue-tsc`, `check-css` with the new rule, `cargo check`, `clippy -D
  warnings` and `fmt --check`.
- Harness shots of Settings, Files home, a folder, Add a connection, a sheet,
  Free up, Duplicates and Organise in all four themes.
- The desktop Settings shot in graphite and retro dark: its picker is
  unchanged.
- A release APK on the `tungstate_test` emulator:
  - Paper & graphite plus Dark wears graphite, and the status bar icons
    turn white;
  - the pick survives the app being closed and reopened;
  - Retro plus Light keeps dark icons on a phone in dark mode;
  - with System chosen, flipping the phone's dark mode flips the app and
    its icons both ways.
