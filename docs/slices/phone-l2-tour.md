# Phone slice L2 tour: the free day and the purchase

The paywall is on screen, as in the approved mockups. The first time someone
uses a tool they are offered a free day. After it ends, the tools need the
purchase. Browsing, renaming, deleting, new folders and Put back stay free.

## How a tool starts

1. The screen asks the engine to run it, as before.
2. `Paid::require` (`src/entitlement.rs`) allows it, or refuses with an error
   starting `locked:`.
3. `useUnlock.run` catches only that refusal and opens `PUnlock.vue`. Once the
   day starts or the purchase goes through, it runs the same job again.
4. "Not now" answers `null`. The clipboard, the ticked copies or a paused run
   stay as they were, and nothing is shown as an error.

The engine decides, so a screen that forgets to ask still cannot run a tool.
Resuming a transfer the phone interrupted is never locked: it was paid for, or
in the free day, when it started.

| File | What it has |
|---|---|
| `phone/lib/unlock.ts` | the words and the clock, pure and tested |
| `phone/state/useUnlock.ts` | the state, `run`, and the store calls |
| `phone/ui/PUnlock.vue` | the sheet |
| `phone/files/FilesHome.vue` | the "17 h left" line and the ⋯ menu |

## Decisions worth knowing

- **No internet is not a lock.** The free day is kept on the phone, so it
  starts and is read without the store. Before this, starting it offline
  saved the day and then reported an error.
- **Someone who already paid may see no sheet.** A refused tool asks the store
  again and waits up to a second before the sheet opens.
- **A build with no RevenueCat key sells and locks nothing.** That suits
  people who build it themselves, and it would be a disaster on Google Play,
  so `deploy/store/build-android.sh` refuses to build without `TUNGSTATE_RC_GOOGLE_KEY`.

## Try it

`npx vite --port 5175`, then `phone.html?phone&android&unlock=fresh` (or
`trial`, `over`, `owned`). `&store=down` fails the store and `&store=nothing`
finds no purchase to restore. A debug build on a phone uses a stand-in store
and a five-minute day.

## Not yet

- RevenueCat and Google Play have not been reached from the app. That needs
  the `goog_` key, the product and a Play test account.
- The Files home search button in the mockup. Search is inside folders today.
