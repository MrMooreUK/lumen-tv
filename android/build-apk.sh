#!/bin/sh
# Builds the Google TV / Android TV app: dist/LumenTV.apk (64-bit and 32-bit ARM TVs).
# Needs the Android SDK (build-tools 35, platform 35), NDK 27 in ~/Library/Android/sdk, and a JDK.
# The signing password stays off git: android/keystore.pass (one line) or $LUMEN_KS_PASS.
# Reuse the same keystore for every release, or an update will not install over the old one.
set -e
cd "$(dirname "$0")/.."

SDK="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
NDK="${ANDROID_NDK_HOME:-$SDK/ndk/27.2.12479018}"
BT="$SDK/build-tools/35.0.0"
JAR="$SDK/platforms/android-35/android.jar"
# The NDK's compilers for whatever computer builds the app (one prebuilt folder per build host).
TC="$(ls -d "$NDK"/toolchains/llvm/prebuilt/*/bin | head -1)"
export PATH="$HOME/.cargo/bin:$PATH"

# The signing key every TV already trusts. Never make a new one here: an APK signed with any
# other key will not install over the app, and the app's own update check refuses it.
KS="$HOME/.android/lumen-tv.keystore"
if [ ! -f "$KS" ]; then
  echo "Missing signing key: $KS" >&2
  echo "Restore it from your backup. Building with a new key would make an APK no TV accepts as an update." >&2
  exit 1
fi

PASS_FILE="android/keystore.pass"
if [ -n "${LUMEN_KS_PASS:-}" ]; then
  KS_PASS="$LUMEN_KS_PASS"
elif [ -f "$PASS_FILE" ]; then
  KS_PASS=$(tr -d '\n' < "$PASS_FILE")
else
  echo "Missing signing password. Put it in android/keystore.pass or set LUMEN_KS_PASS." >&2
  exit 1
fi

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TC/aarch64-linux-android24-clang"
export CC_aarch64_linux_android="$TC/aarch64-linux-android24-clang"
export AR_aarch64_linux_android="$TC/llvm-ar"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$TC/armv7a-linux-androideabi24-clang"
export CC_armv7_linux_androideabi="$TC/armv7a-linux-androideabi24-clang"
export AR_armv7_linux_androideabi="$TC/llvm-ar"

OUT=target/apk
mkdir -p "$OUT/javac" "$OUT/lib/arm64-v8a" "$OUT/lib/armeabi-v7a" dist
# The video engine (AndroidX Media3 ExoPlayer, open source) and its helpers, pinned with checksums.
python3 -I android/fetch-libs.py
mkdir -p "$OUT/jars" "$OUT/rules"
CP="$JAR"
PROGRAM=""
for lib in android/libs/*.aar android/libs/*.jar; do
  name=$(basename "$lib")
  case "$lib" in
    *.aar)
      unzip -o -q "$lib" classes.jar -d "$OUT/jars/tmp"
      mv "$OUT/jars/tmp/classes.jar" "$OUT/jars/${name%.aar}.jar"
      unzip -o -q -p "$lib" proguard.txt > "$OUT/rules/${name%.aar}.pro" 2>/dev/null || true
      # Native parts (the FFmpeg sound decoders) for the two ARM kinds of TV.
      for abi in arm64-v8a armeabi-v7a; do
        unzip -o -q -j "$lib" "jni/$abi/*.so" -d "$OUT/lib/$abi" 2>/dev/null || true
      done
      jar="$OUT/jars/${name%.aar}.jar";;
    *) jar="$lib";;
  esac
  CP="$CP:$jar"
  PROGRAM="$PROGRAM $jar"
done
# Small Java helpers: the update installer's result receiver and the built-in video player.
javac --release 8 -classpath "$CP" -d "$OUT/javac" android/java/tv/lumen/player/*.java
(cd "$OUT/javac" && jar cf ../app-classes.jar tv)
# R8 keeps only the parts of the engine the player uses (and the consumer rules each library ships).
RULES=""
for r in "$OUT"/rules/*.pro; do [ -s "$r" ] && RULES="$RULES --pg-conf $r"; done
java -cp "$BT/lib/d8.jar" com.android.tools.r8.R8 --release --min-api 24 --lib "$JAR" \
  --output "$OUT" --pg-conf android/keep.pro $RULES "$OUT/app-classes.jar" $PROGRAM

cargo build --release --lib --target aarch64-linux-android
cargo build --release --lib --target armv7-linux-androideabi

"$TC/llvm-strip" -o "$OUT/lib/arm64-v8a/liblumen_tv.so" target/aarch64-linux-android/release/liblumen_tv.so
"$TC/llvm-strip" -o "$OUT/lib/armeabi-v7a/liblumen_tv.so" target/armv7-linux-androideabi/release/liblumen_tv.so

"$BT/aapt" package -f -M android/AndroidManifest.xml -S android/res -I "$JAR" -F "$OUT/unsigned.apk"
(cd "$OUT" && "$BT/aapt" add unsigned.apk classes*.dex lib/arm64-v8a/*.so lib/armeabi-v7a/*.so >/dev/null)
"$BT/zipalign" -f -p 4 "$OUT/unsigned.apk" "$OUT/aligned.apk"

# Signed with the existing key checked at the top ($KS); updates install over the top only with it.
"$BT/apksigner" sign --ks "$KS" --ks-pass "pass:$KS_PASS" --key-pass "pass:$KS_PASS" --ks-key-alias lumentv \
  --out dist/LumenTV.apk "$OUT/aligned.apk"
"$BT/apksigner" verify dist/LumenTV.apk
ls -l dist/LumenTV.apk
