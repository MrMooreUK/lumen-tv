#!/bin/sh
# Publishes one exact, clean commit as a GitHub release so TVs can update from Settings → General.
# Usage: sh android/publish.sh <commit>   where <commit> is HEAD on main, the commit being released.
# It builds dist/LumenTV.apk itself from that clean HEAD (android/build-apk.sh), so it needs
# everything build-apk.sh needs, plus git and the GitHub CLI (gh) signed in to the repo's owner.
#
# The release body ends with two machine-readable lines (the TV hides them from What's new):
#   versionCode: <android:versionCode from android/AndroidManifest.xml>
#   Commit: <full SHA of the released commit>
# The TV offers a release only when that versionCode is higher than its own, refuses a release
# without one, and checks the downloaded APK has the same versionCode before installing.
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

die() { echo "$*" >&2; exit 1; }

[ "$#" -eq 1 ] || die "Usage: sh android/publish.sh <commit SHA of HEAD>"
HEAD_SHA=$(git rev-parse --verify HEAD)
WANT=$(git rev-parse --verify --quiet "$1^{commit}") || die "Unknown commit: $1"
[ "$WANT" = "$HEAD_SHA" ] || die "HEAD is $HEAD_SHA, not $WANT. Check out the commit you are releasing."
[ "$(git symbolic-ref --quiet --short HEAD || true)" = main ] || die "Release from the main branch."

# Every TV offers this release at launch, so publish only committed, tested code.
[ -z "$(git status --porcelain --untracked-files=all)" ] || die "The working tree is not clean. Commit or stash your changes first."

VERSION=$(sed -n 's/.*android:versionName="\([^"]*\)".*/\1/p' android/AndroidManifest.xml | head -1)
CODE=$(sed -n 's/.*android:versionCode="\([0-9]*\)".*/\1/p' android/AndroidManifest.xml | head -1)
PKG=$(sed -n 's/.* package="\([^"]*\)".*/\1/p' android/AndroidManifest.xml | head -1)
[ -n "$VERSION" ] || die "No versionName in android/AndroidManifest.xml"
[ -n "$CODE" ] || die "No numeric versionCode in android/AndroidManifest.xml"
[ -n "$PKG" ] || die "No package in android/AndroidManifest.xml"
if git rev-parse --verify --quiet "refs/tags/v$VERSION" >/dev/null; then
  die "Tag v$VERSION already exists. Raise versionName and versionCode first."
fi

cargo test --locked --quiet || die "Tests failed. Not publishing."

# Build from this clean HEAD; never ship an APK left over from another build.
rm -f dist/LumenTV.apk dist/LumenTV.apk.sha256
sh android/build-apk.sh
[ -f dist/LumenTV.apk ] || die "The build did not produce dist/LumenTV.apk."
[ "$(git rev-parse --verify HEAD)" = "$HEAD_SHA" ] || die "HEAD moved during the build. Not publishing."
[ -z "$(git status --porcelain --untracked-files=all)" ] || die "The build changed tracked files. Not publishing."

# The TVs refuse anything else, so check before publishing: package, versionCode and signer.
SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
BT="$SDK/build-tools/35.0.0"
SIGNER=f32817c45dcd9af97d48bad5694d3edeaec42ea46bcf5074968740710103e2eb
BADGING=$("$BT/aapt" dump badging dist/LumenTV.apk | head -1)
case "$BADGING" in
  *"name='$PKG' versionCode='$CODE' "*) ;;
  *) die "dist/LumenTV.apk is not $PKG versionCode $CODE: $BADGING" ;;
esac
DIGESTS=$("$BT/apksigner" verify --print-certs dist/LumenTV.apk | sed -n 's/^Signer #[0-9]* certificate SHA-256 digest: //p' | sort -u)
[ "$DIGESTS" = "$SIGNER" ] || die "dist/LumenTV.apk is not signed with the Lumen TV key only. Not publishing."

# Release notes: this version's section of CHANGELOG.md ("## $VERSION" up to the next "## "),
# then the machine-readable lines. The TV shows the notes in Settings → General under What's new.
NOTES=$(awk -v v="## $VERSION" '$0 == v {on=1; next} on && /^## / {exit} on' CHANGELOG.md | grep -v -e '^versionCode:' -e '^Commit:' || true)
[ -n "$NOTES" ] || NOTES="Lumen TV $VERSION."
BODY=$(printf '%s\n\nversionCode: %s\nCommit: %s\n' "$NOTES" "$CODE" "$HEAD_SHA")

# The checksum the TV checks before installing.
shasum -a 256 dist/LumenTV.apk | awk '{print $1}' > dist/LumenTV.apk.sha256

git push origin "$HEAD_SHA:refs/heads/main"
gh release create "v$VERSION" dist/LumenTV.apk dist/LumenTV.apk.sha256 \
  --target "$HEAD_SHA" --title "$VERSION" --notes "$BODY"
echo "Published v$VERSION (versionCode $CODE) from $HEAD_SHA"
