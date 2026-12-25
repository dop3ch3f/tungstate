#!/bin/sh
# Builds the app bundle for Google Play, and checks it before anyone uploads
# it: from committed code, signed with the upload key, with the version in
# tauri.android.conf.json. Raise `versionCode` there for every upload; Play
# refuses one it has seen.
#   JAVA_HOME must be an arm64 JDK 17 to 24.
#   TUNGSTATE_RC_GOOGLE_KEY is RevenueCat's public key for the Play app
#   (goog_…). Without one the app sells nothing and locks nothing.
# Usage: deploy/store/build-android.sh OUTDIR
set -eu
out=${1:?where to put the bundle}
mkdir -p "$out"
out=$(cd "$out" && pwd)
cd "$(dirname "$0")/../../crates/tungstate-gui"
fingerprint="ED:A0:47:29:79:C7:06:17:CD:33:FB:D0:19:E6:08:FB:DF:2B:7A:15:1B:57:6D:37:19:ED:45:EB:FA:5B:A5:F5"
die() { echo "stopped: $1" >&2; exit 1; }

[ -z "$(git status --porcelain -- ../..)" ] || die "there are uncommitted changes, and they would go in the bundle"
[ -f gen/android/keystore.properties ] || die "gen/android/keystore.properties is missing, so it would be unsigned"

case "${TUNGSTATE_RC_GOOGLE_KEY:-}" in
  goog_?*) ;;
  *) die "TUNGSTATE_RC_GOOGLE_KEY is not RevenueCat's Google key (goog_…), so everyone would get the app for free" ;;
esac

name=$(sed -n 's/.*"version": "\(.*\)".*/\1/p' tauri.android.conf.json)
code=$(sed -n 's/.*"versionCode": \([0-9]*\).*/\1/p' tauri.android.conf.json)
(cd ui && TAURI_APP_PATH=.. npm run tauri -- android build --target aarch64 --aab)
# The build writes the phone's own list of permissions over the desktop's.
git checkout -- gen/schemas

aab=gen/android/app/build/outputs/bundle/universalRelease/app-universal-release.aab
"$JAVA_HOME/bin/keytool" -printcert -jarfile "$aab" | grep -q "$fingerprint" || die "not signed with the upload key"
built=$(sed -n 's/tauri.android.versionCode=//p' gen/android/app/tauri.properties)
[ "$built" = "$code" ] || die "built version code $built, expected $code"

cp "$aab" "$out/tungstate-$name-$code.aab"
echo "ready: $out/tungstate-$name-$code.aab"
