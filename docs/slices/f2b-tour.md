# Slice F2b tour: four more categories

Files home's grid grows from six tiles to nine, three full rows:

| | | |
|---|---|---|
| Images | Videos | Music |
| Documents | Downloads | Screenshots |
| Chat apps | Large files | Archives |

Each tile opens a file window like the others, so every file in it can be
sorted, searched, ticked, copied, moved, shared and deleted.

## 1. What each one holds

All of it is decided in `files()` in `PhotosPlugin.kt`, the same function
the first six use. Each category also has a filter Android applies before
anything reaches our code (`categoryFilters`), so a list reads thousands of
rows rather than every file on the phone.

- **Screenshots:** pictures inside any folder called `Screenshots`
  (Android's `Pictures/Screenshots`, Samsung's `DCIM/Screenshots`). The
  filter checks the type first, so the path pattern only runs over photos.
- **Large files:** 100 MB or more, of any kind. 100 × 1024 × 1024 bytes,
  because the app shows sizes in those units, so the tile's "100 MB" and
  the rule agree.
- **Archives:** zip, rar, 7z, tar, gzip and friends, plus installer files
  (`.apk`, `.apks`, `.xapk`). This replaces the old **Apps** tile, which
  held only `.apk` files and read as "the apps installed on this phone". Its
  filter lets through files Android typed only as "some bytes"
  (`application/octet-stream`), so the ending decides for those.
- **Chat apps:** one tile for WhatsApp, WhatsApp Business, Telegram and
  Signal, sized as their total. It opens a sheet listing the apps that have
  files here, each with its count and size, and each opens its own list.
  `CHAT_FOLDERS` names where each keeps its media: the newer
  `Android/media/<app>/` and the older top-level folders. Signal keeps its
  media private, so only what someone saved shows up.

A file can be in more than one: a screenshot is also an image, a 2 GB video
is also large, a zip in Download is also a download.

## 2. Names

I renamed two things from the plan, and you can reverse either:

- "Archives & installers" became **Archives**. The long name wrapped onto
  two lines on its tile and was cut off as the window title.
- The Apps tile is gone; its files are in Archives. Keeping both would have
  made ten tiles, one alone on a fourth row.

## 3. Window side

`CATEGORIES` in `look.ts` lists every category a window can show; `TILES`
is the grid, where one entry, `chats`, stands for the four chat apps. A
node test checks the grid is full rows and that every category can be
reached, from its own tile or through Chat apps.

Four new marks, in both styles: pixel art in `pixels.ts` for Retro (a crop
frame, a speech bubble, a weight, a box), and Lucide's `Scan`,
`MessageCircle`, `Weight` and `Archive` for the other looks. Three new
colours in `tokens.css`: teal, green and yellow.

## 4. Checked

- 147 node tests (one new), `vue-tsc`, `check-css`, workspace clippy,
  `fmt --check`, the gui and plugin tests.
- Harness shots: Clean and Retro, light and dark; the Chat apps sheet.
- Emulator (Android 14), APK `~/.tungstate-demo/apk/tungstate-f2b.apk`, with
  one file of each kind added. Every tile's size matched what was added
  (Screenshots 303 B, Chat apps 670 B, Large files 101 MB, Archives 12 B),
  the sheet listed WhatsApp and Telegram only, and each list held the
  right files.

Not checked: Signal and WhatsApp Business on a real phone, and how long
the tile counts take on a full one (one pass, as before, with three more
filters in it).
