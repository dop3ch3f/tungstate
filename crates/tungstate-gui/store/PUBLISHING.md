# Putting Tungstate on Google Play

Work from top to bottom. Listing text is in `copy/play.md`. Google changes its
forms often: where the wording differs, the facts below still hold.

## 1. Before the first upload

- [ ] The privacy and support pages open:
      `https://ifeanyiibekie.com/tungstate/privacy/` and `/support/`
- [ ] The signing backup is stored off this Mac
- [ ] `node store/check-copy.mjs` passes

## 2. Make the app

Play Console › Create app: name `Tungstate`, English, **App**, **Free**.
Free, because the purchase is inside the app. A free app can never be made
paid later.

## 3. Build and upload

Raise `versionCode` in `tauri.android.conf.json` for every upload and commit.

```sh
export JAVA_HOME=/Library/Java/JavaVirtualMachines/jdk-19.jdk/Contents/Home
export TUNGSTATE_RC_GOOGLE_KEY=goog_...   # RevenueCat › Project › API keys
crates/tungstate-gui/store/build-android.sh ~/Desktop
```

Upload the `.aab` to **Internal testing** first. In-app products can only be
made once Google has a build that includes billing.

## 4. The product

- Play Console › Monetize › In-app products: ID `tungstate.lifetime`, one-time,
  $19.99, **active**.
- RevenueCat: add the Play app (`com.ifeanyiibekie.tungstate`) and its service
  account. Import the product, attach it to the entitlement `pro`, and put it
  in the **current** offering as the **Lifetime** package. The app looks for
  exactly those.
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

- Core use: file management and moving photos off the phone.
- Why: "Free up lists the person's photos and videos by age, copies the ones
  they choose to their own server, checks each copy, then asks Android to
  remove the originals. It needs the whole library, over and over, so a photo
  picker does not fit."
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
