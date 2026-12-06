# Lumen TV

IPTV player for Google TV and Android TV. It plays your own M3U or Xtream Codes playlist. No channels are included.

Live TV, a programme guide, movies, shows, search, recordings, reminders, and a parental PIN. The remote drives every screen. Video plays in the app's own full-screen player. It runs Media3 ExoPlayer on the TV's hardware decoders, with channel zapping, an info banner, and pause and seek. Just Player, MX Player, or VLC can be chosen instead in Settings → Player. Settings → Playlists shows a QR code so a phone on the same network can add a playlist.

`cargo run` opens a 960×540 preview window of the same screens for build checks. Video plays on the TV.

## Build the TV app

Needs the Android SDK (build-tools 35, platform 35), NDK 27, a JDK, Python 3, and Rust targets `aarch64-linux-android` and `armv7-linux-androideabi`. The first build downloads the video engine libraries listed in `android/libs.lock` into `android/libs/` and checks their checksums.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
# One line, not committed. Same password every time you sign.
echo 'your-password' > android/keystore.pass
chmod 600 android/keystore.pass
android/build-apk.sh
```

The keystore is created at `~/.android/lumen-tv.keystore` the first time and then reused. An update installs over the existing app only when it is signed with that same key, and only when `android:versionCode` in `android/AndroidManifest.xml` is higher.

## Updates

The app checks GitHub once in the background each time it starts. When a newer release exists it shows a pop-up: **Update now**, **Later**, or **Skip this version** (which stops the pop-up for that version only). A failed check stays silent. Settings → General → **Check for updates** checks by hand and shows the release notes under What's new. On the TV, **Download and install** fetches the latest GitHub release and Android asks you to confirm. The first time, the TV asks you to allow Lumen TV to install unknown apps.

A release has to be a public GitHub release of this repo:

- Tag higher than the current `android:versionName`, for example `v1.2` when the app is `1.1`.
- `android:versionCode` higher than the installed app.
- Assets named `LumenTV.apk` and `LumenTV.apk.sha256` (the SHA-256 hex of that APK).

```sh
sh android/build-apk.sh
sh android/publish.sh   # runs the tests, pushes main, writes the checksum, creates release v<versionName>
```

`publish.sh` refuses to run with uncommitted changes or failing tests. The release notes are the `## <versionName>` section of `CHANGELOG.md`.

The app accepts the file only from `https://github.com/MrMooreUK/lumen-tv/releases/download/…` and checks the checksum before installing.

The copy already on a TV does not grow an update button by itself. Install 1.1 once. Later versions can be installed from the app.
