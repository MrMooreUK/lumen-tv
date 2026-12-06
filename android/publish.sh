#!/bin/sh
# Publishes the built app as a GitHub release so TVs can update from Settings → General.
# Run android/build-apk.sh first. Needs git and the GitHub CLI (gh) signed in to the repo's owner.
set -e
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/.*android:versionName="\([^"]*\)".*/\1/p' android/AndroidManifest.xml | head -1)
[ -n "$VERSION" ] || { echo "No versionName in android/AndroidManifest.xml" >&2; exit 1; }
[ -f dist/LumenTV.apk ] || { echo "Build first: sh android/build-apk.sh" >&2; exit 1; }
export PATH="$HOME/.cargo/bin:$PATH"

# Every TV offers this release at launch, so publish only committed, tested code.
[ -z "$(git status --porcelain)" ] || { echo "Commit or stash your changes first." >&2; exit 1; }
cargo test --locked --quiet || { echo "Tests failed. Not publishing." >&2; exit 1; }

# Release notes: this version's section of CHANGELOG.md ("## $VERSION" up to the next "## ").
# The TV shows them in Settings → General under What's new.
NOTES=$(awk -v v="## $VERSION" '$0 == v {on=1; next} on && /^## / {exit} on' CHANGELOG.md)
[ -n "$NOTES" ] || NOTES="Lumen TV $VERSION."

# The checksum the TV checks before installing.
shasum -a 256 dist/LumenTV.apk | awk '{print $1}' > dist/LumenTV.apk.sha256

git push origin main
gh release create "v$VERSION" dist/LumenTV.apk dist/LumenTV.apk.sha256 \
  --title "$VERSION" --notes "$NOTES"
echo "Published v$VERSION"
