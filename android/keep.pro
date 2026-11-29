# R8 rules for the app's Java code (build-apk.sh). Rust calls these classes over JNI by name, so
# they and their methods must survive shrinking untouched. Everything else in the video engine is
# shrunk to what the player actually uses.
-keep class tv.lumen.player.** { *; }
# The engine finds the FFmpeg sound decoder by name, and its native code calls back into it.
-keep class androidx.media3.decoder.ffmpeg.** { *; }
-dontobfuscate
-dontwarn **
-ignorewarnings
