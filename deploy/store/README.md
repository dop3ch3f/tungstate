# Tungstate store kit

> **Uploading to Google Play? Follow [PUBLISHING.md](PUBLISHING.md).** This
> file says what is here and how to change it.

Every word and picture in the Google Play listing lives here. Change it here
first, then upload it, so the repo always matches the store.

```
copy/play.md     the listing text, with each field's character limit
android/         the finished pictures, ready to upload
src/             the icon drawing
build.mjs        makes the pictures
build/fields/    each text field as a plain file to paste (not committed)
```

## What to upload

| Play Console field | File |
|---|---|
| App name, short and full description, what's new | `copy/play.md` |
| App icon | `android/icon-512.png` |
| Feature graphic | `android/feature-graphic-1024x500.png` |
| Phone screenshots | `android/phone/*.png`, in number order |

Tablet screenshots are optional and not made yet. iPhone is parked; its files
would go in `ios/` and `copy/app-store.md`.

## Change the text

1. Edit `copy/play.md`.
2. `node deploy/store/check-copy.mjs` checks the limits.
3. `node deploy/store/print-copy.mjs` writes `build/fields/*.txt` to paste from.
   Copying out of the Markdown can bring a heading along.

Files come first in every field: Google allows All files access only to an app
whose listing says it manages files.

## Change the pictures

Run from the top of the repo, after any change to how the phone app looks:

```sh
node deploy/store/build.mjs            # everything
node deploy/store/build.mjs phone      # the screenshots
node deploy/store/build.mjs 03-moving  # one of them
```

- **Words, colours and order:** `SHOTS` in `build.mjs`.
- **The files and servers shown:** `crates/tungstate-gui/ui/src/dev/phone-mock.ts`, wherever it says
  `shop`. Sample photos are in `crates/tungstate-gui/ui/src/dev/shop/`, with credits.
- **The icon:** `src/icon.svg`. The one on the phone is
  `crates/tungstate-gui/icons/android-foreground.svg`; change both together.

The screenshots are the app's own screens running in Chrome with sample data,
not captures from a phone. Look at each one before uploading it.
