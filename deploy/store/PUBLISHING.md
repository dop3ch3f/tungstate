# Putting Tungstate on Google Play

Work from top to bottom. Listing text is in `copy/play.md`. Google changes its
forms often: where the wording differs, the facts below still hold.

## 1. Before the first upload

- [x] The privacy and support pages open:
      `https://ifeanyiibekie.com/tungstate/privacy/` and `/support/`
- [ ] The signing backup is stored off this Mac
- [ ] `node deploy/store/check-copy.mjs` passes

## 2. Make the app

Play Console › Create app: name `Tungstate`, English, **App**, **Free**.
Free, because the purchase is inside the app. A free app can never be made
paid later.

## 3. Build and upload

Raise `versionCode` in `tauri.android.conf.json` for every upload and commit.

```sh
export JAVA_HOME=/Library/Java/JavaVirtualMachines/jdk-19.jdk/Contents/Home
export TUNGSTATE_RC_GOOGLE_KEY=goog_...   # RevenueCat › Project › API keys
deploy/store/build-android.sh ~/Desktop
```

Upload the `.aab` to **Internal testing** first. In-app products can only be
made once Google has a build that includes billing.

### Listing

Text and pictures: [README.md](README.md) says which file goes in which field.

## 4. The product

"Permanent" marks what cannot be renamed, or what the app looks for by name.

### RevenueCat, before the first upload

| Asked for | Answer | |
|---|---|---|
| Project name | `Tungstate` | can change |
| Project | its own, not shared with another app; the iPhone app joins it later | permanent |
| App to add | Google Play, name `Tungstate Android` | can change |
| Package name | `com.ifeanyiibekie.tungstate` | permanent |
| Entitlement | identifier `pro`, description "Tungstate, bought once" | permanent |
| Offering | identifier `default`, set as the default (current) offering | permanent |
| Package in it | identifier **Lifetime** from the list (`$rc_lifetime`), not a custom one | permanent |
| Restore behaviour | Transfer to new App User ID (already chosen) | can change |

The key for the build is the Play app's public one, `goog_...`. Not the Test
Store key: release builds made with it crash on purpose. Not a secret key
(`sk_...`) either.

RevenueCat also needs a Google service account (a JSON file, which is a
secret: never commit or send it). Its guide:
<https://www.revenuecat.com/docs/service-credentials/creating-play-service-credentials>.
Google can take 36 hours to accept it, so do it early.
Made on 2026-12-25 in its own Google Cloud project, `tungstate-play-336ab8`.
The file is kept outside the repo. In Play Console its email needs access to
Tungstate with these account permissions: view app information, view financial
data, manage orders and subscriptions, manage store presence.

### Google Play, after the first upload

Play Console › Monetize with Play › Products › One-time products:

| Asked for | Answer | |
|---|---|---|
| Product ID | `tungstate.lifetime` | permanent, even if deleted |
| Name | `Tungstate, yours to keep` | can change |
| Purchase option ID | `buy` | treat as permanent |
| Type | Buy, not Rent | |
| Price | $19.99, then **activate** it | can change |

### RevenueCat, once the product exists

1. Import `tungstate.lifetime` under the Play app.
2. Set it to **non-consumable**. Otherwise RevenueCat uses the purchase up:
   Google lets the person buy it again and a reinstall may not restore it.
3. Attach it to `pro`, and to the Lifetime package in `default`.

### Try it

- Play Console › Settings › Licence testing: add your Google account, so a
  test purchase costs nothing.
- On the phone, installed from the test link: start the free day, buy,
  reinstall, then Restore a purchase.

## 5. App content forms

**Privacy policy:** `https://ifeanyiibekie.com/tungstate/privacy/`

**App access:** everything can be reached without an account. For servers,
say: "Files on the phone need no login. Connecting to a server needs the
user's own NAS." Give a test server if the reviewer asks.

**Ads:** no. **Target audience:** 18 and over. **Category:** Tools.

**Content rating:** no to violence, sex, gambling, user content and location
sharing. Yes to digital purchases.

### Data safety

- Collects or shares user data? **Yes**, because of RevenueCat.
- **Financial info › Purchase history**: collected, not shared, required.
  Purpose: app functionality. RevenueCat is a service provider, which Google
  does not count as sharing.
- Files, photos and videos: **not collected**. They go to servers the person
  owns and chose, and never to us.
- Encrypted in transit? **Yes** for what is collected.
- Can people ask for deletion? **Yes**, by email; the privacy page says how.

### All files access

- Core use: **File management**.
- Why: "Tungstate is a file manager. People browse internal storage and SD
  cards, and copy, move, rename and delete files of any type in any folder,
  including to and from their own NAS. Duplicates and Organise work on whole
  folders of mixed files. MediaStore covers only media, and the Storage Access
  Framework asks folder by folder and does not allow access to the top of
  storage or Download."
- Video: allow access, browse, move a PDF from Download to a NAS folder.

### Photo and video permissions

Each box takes 250 characters.

- Read media images: "Tungstate is a file manager. Free up lists all photos by age, copies the ones the user picks to their own NAS, checks each copy, then asks Android to remove the originals. The picker only returns photos picked by hand and can't remove originals."
- Read media video: "Tungstate is a file manager. Free up lists all videos by age, copies the ones the user picks to their own NAS, checks each copy, then asks Android to remove the originals. The picker only returns videos picked by hand and can't remove originals."
- Video: Free up, from the list to the removal prompt.

### Foreground service: data sync

- Task: **uploading or downloading data the user chose**. On Android 14 and
  later this is a user-initiated data transfer job.
- If interrupted: "The copy the person started stops part-way when the screen
  turns off."
- Video: tap Move here, lock the screen, show the notification with its Stop
  button.

One phone recording can cover all three if each part is easy to find.
Upload it to YouTube as unlisted.

## 6. Testing, then production

If Play Console asks for a closed test, it wants 12 people opted in for 14
days in a row. Start that as soon as the internal test works.

Then promote the same build to Production, start at 20% of users, and watch
Android vitals for a few days before going to 100%.
