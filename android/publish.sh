#!/bin/sh
# Publishes the built app as a GitHub release so TVs can update from Settings → General.
# Run android/build-apk.sh first. Needs git and the GitHub CLI (gh) signed in to the repo's owner.
set -e
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/.*android:versionName="\([^"]*\)".*/\1/p' android/AndroidManifest.xml | head -1)
[ -n "$VERSION" ] || { echo "No versionName in android/AndroidManifest.xml" >&2; exit 1; }
[ -f dist/LumenTV.apk ] || { echo "Build first: sh android/build-apk.sh" >&2; exit 1; }

# The checksum the TV checks before installing.
shasum -a 256 dist/LumenTV.apk | awk '{print $1}' > dist/LumenTV.apk.sha256

git push origin main
gh release create "v$VERSION" dist/LumenTV.apk dist/LumenTV.apk.sha256 \
  --title "$VERSION" --notes "Lumen TV $VERSION. Update from Settings → General → Check for updates."
echo "Published v$VERSION"
