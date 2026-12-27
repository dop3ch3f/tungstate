# Slice F2d tour: old chat files

Free up gets a second job. A switch at the top picks between **Move photos
off** (what Free up always did) and **Old chat files**: everything WhatsApp,
WhatsApp Business, Telegram, Signal and Downloads have kept for longer than
an age you pick, ready to delete.

## 1. What it lists

It reuses the chat-app and Downloads lists from F2b
(`phone.categoryFiles`), so no new Android code. `phone/lib/oldfiles.ts`
keeps the files older than the cutoff, biggest first, and sorts each by
where it came from:

| Group | How it is told | Starts ticked |
|---|---|---|
| Statuses you viewed | inside WhatsApp's `.Statuses` folder | yes |
| Sent by you | inside a `Sent` folder | yes |
| Received | anything else in a chat app's folders | no |
| Downloads | the Downloads list | no |

Sent files are still on the other phone and statuses are gone from WhatsApp
anyway; a received file may be the only copy, so you tick those yourself.
Telegram and Signal keep no `Sent` folder, so all of theirs count as
received.

Other details:
- A file in two lists (Telegram's folder inside Download) is listed once,
  under the chat app.
- `.nomedia` is never listed: deleting it would put a hidden folder's
  pictures into the gallery.
- Files with no date are left out, since their age is unknown.
- The age is calendar months: 1, 3, 6 (the default) or 12.

I checked on the emulator that Android's file index includes the hidden
`.Statuses` folder (marked "not media"), so statuses come through the same
list as everything else.

## 2. Deleting

**A change from the plan.** The plan said removal would go through Android's
own delete prompt. That prompt only takes photos, videos and audio; it can't
remove documents, and it refuses the statuses Android marks "not media". So
deletion uses the app's own sheet ("Delete 3 files? 5.0 MB. They go for
good; the chats stay…") and the same journaled delete the Files tab uses.
Every file shows up in History.

The engine command is `clear_files` in `fileops.rs`. It differs from the
Files tab's `delete_entries` in three ways:
- It checks the paywall first: clearing old files is a paid tool, as
  planned. The unlock sheet names it "Old chat files".
- It goes on past a file that fails, rather than stopping at the first, and
  reports how many went, the space freed, and the first reason one stayed.
- It refuses folders, so a stray folder in the list can't take its contents
  with it.

## 3. Settings

Settings › Free up gains **Old chat files start at**. The age picked on the
Free up screen lasts until the app closes; Settings sets where each visit
starts. The choice is stored on the phone (`tungstate.oldfiles.months`).

## 4. Checked

- `clear_files`: a Rust test with a mix of real files, a missing one and a
  folder: two removed, 8 bytes freed, two failed, the folder's contents
  kept, every step journaled.
- 156 node tests (5 new for the grouping rules), `vue-tsc`, `check-css`,
  workspace clippy, `fmt`, the gui tests.
- Harness shots: the list in Clean light and dark and Retro, the filter
  sheet, the delete sheet, the result line, the unlock sheet, Settings.
- Emulator (Android 14), APK `~/.tungstate-demo/apk/tungstate-f2d.apk`. I
  seeded a WhatsApp status, a sent and a received image (all dated January),
  an old Telegram video and a fresh download. The list showed exactly the
  four old files in the right groups, with the status and sent file ticked.
  I ticked the video and deleted 3 files: they went from disk, the list
  reloaded with only the received image left, and the line said "Deleted
  3 files, 5.0 MB freed."

Not checked: a real WhatsApp folder with tens of thousands of files, and
WhatsApp Business and Signal on a real phone.
