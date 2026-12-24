# Launching on the App Store and Google Play

Audited 2026-12-24 at alpha.23. Modelled on Debt Manager's store kit
(`debtor_tracker/store`): copy with checked character limits, paste-ready
fields, rendered screenshots, and one guide to follow top to bottom.

## Where each app stands

**Android: the features are done.** Files, Free up, Duplicates, Organise and
Connections have been used on the S24. What is left is the shop side.

**iPhone: not yet an app worth selling.** The photo library is a stub that
answers "not read on iPhone yet", so Free up does nothing, and Duplicates and
Organise are hidden because an iPhone app cannot walk the phone's folders. No
build has run on a real iPhone.

## Blockers

| | Android | iPhone |
|---|---|---|
| Paywall | done on screen; a real purchase not tried yet | same screens, and the iPhone half has never been built |
| Version | done: 1.0.0, one place to raise it | fixed at 1.0.0 |
| Signing | done: upload key made, backed up | needs a distribution profile (Xcode makes it) |
| Settings | done: no longer says it is a TV app | no reason given for local network or photos; the app would be refused the NAS, or crash on photos |
| Forms | All files access, foreground transfers, photo access and Data safety, with a video of each | App Privacy, a privacy manifest, encryption questions |
| Both | privacy policy and support pages, listing copy, screenshots, feature graphic | |

All files access is the main risk on Google Play. It is allowed for file
managers, so the listing has to lead with managing files.

Already fine: Android target version 36, 16 KB pages, no cleartext web
traffic from the page, Restore purchases in the paywall code.

## Slices

Android goes first, on its own (decided 2026-12-24). iPhone is parked, not
dropped; its column above is where to pick it up.

1. **L1, Android ready to upload: done.** `store/build-android.sh` builds the
   bundle and refuses one that is unsigned, uncommitted or misnumbered.
2. **L2, the unlock sheet: built.** Left: trial and purchase tried with a Play
   test account, once the RevenueCat key and the product exist.
3. **L3, store kit: part done.** Listing copy, form answers and
   `PUBLISHING.md` are in `crates/tungstate-gui/store/`. The privacy and
   support pages are live at `ifeanyiibekie.com/tungstate/`. The icon,
   feature graphic and screenshots come from `store/art/make.mjs`. Left: the
   permission video.
4. **Closed test** on Play, on real phones and more than one brand of NAS.
5. **Launch.**

Later, for iPhone: Free up through the photo library, local network and photo
permissions, a real iPhone, TestFlight.

## Only the owner can do

- Make the app records in App Store Connect and Play Console.
- Make the products: `tungstate.lifetime` on both, and a free "1-day Trial"
  item on the App Store. Apple asks for that style of name.
- In Play Console the app is **Free**, with the purchase inside it. A free app
  can never be made paid later; the trial needs it free.
- Make a RevenueCat project for tungstate, separate from Debt Manager's. Its
  entitlement identifier must be exactly `pro`; Debt Manager's first buyer
  stayed locked out over that.
- Check whether the Play account needs a 12-person, 14-day closed test, which
  Google asks of personal accounts opened after November 2023.
- Press submit.
