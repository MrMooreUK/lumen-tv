<p align="center">
  <img src="assets/brand/banner.png" alt="Lumen TV: IPTV player for Google TV and Android TV" width="760"/>
</p>

<p align="center">
  <a href="https://github.com/MrMooreUK/lumen-tv/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/MrMooreUK/lumen-tv/ci.yml?branch=main&style=for-the-badge&label=CI"></a>
  <a href="https://github.com/MrMooreUK/lumen-tv/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/MrMooreUK/lumen-tv?style=for-the-badge&label=release"></a>
  <a href="https://github.com/MrMooreUK/lumen-tv/blob/main/LICENSE"><img alt="License" src="https://img.shields.io/badge/license-Apache%202.0-blue?style=for-the-badge"></a>
  <a href="https://github.com/MrMooreUK/lumen-tv/releases/latest/download/LumenTV.apk"><img alt="Latest APK downloads" src="https://img.shields.io/github/downloads/MrMooreUK/lumen-tv/latest/LumenTV.apk?style=for-the-badge&label=latest%20APK%20downloads"></a>
</p>

<p align="center">
  <img alt="Platform: Android TV and Google TV" src="https://img.shields.io/badge/platform-Android%20TV%20%7C%20Google%20TV-3ddc84?style=for-the-badge&logo=androidtv&logoColor=white">
  <img alt="Rust edition 2024" src="https://img.shields.io/badge/rust-edition%202024-dea584?style=for-the-badge&logo=rust&logoColor=white">
  <a href="https://mrmooreuk.github.io/lumen-tv/"><img alt="Launch site" src="https://img.shields.io/badge/launch%20site-mrmooreuk.github.io%2Flumen--tv-805bff?style=for-the-badge"></a>
</p>

<p align="center">
  <strong>A free, open source IPTV player for Google TV and Android TV, built for the remote.</strong><br/>
  Bring your own M3U or Xtream Codes playlist. No channels are included.
</p>

**[Website](https://mrmooreuk.github.io/lumen-tv/) · [Install on your TV](https://mrmooreuk.github.io/lumen-tv/#install) · [Download the latest APK](https://github.com/MrMooreUK/lumen-tv/releases/latest/download/LumenTV.apk)**

TV shortcut: **[is.gd/lumentvapk](https://is.gd/lumentvapk)** downloads the official APK from GitHub Releases.

---

## Highlights

- **Live TV and guide:** channel zapping, an info banner, pause and seek, and a programme guide.
- **Movies and shows:** browse and search them from the same remote-first screens.
- **Recordings, reminders and a parental PIN.**
- **Own player:** Media3 ExoPlayer on the TV's hardware decoders, in a full-screen player. Just Player, MX Player, or VLC can be chosen instead in Settings → Player.
- **Phone setup:** Settings → Playlists shows a QR code so a phone on the same network can add a playlist.
- **Themes:** Aurora is the default on new installs. Choose another in Settings → Appearance → Theme. The app saves your selection automatically.
- **Signed in-app updates:** checked against GitHub Releases, with a checksum, package, versionCode and signing certificate check before Android installs anything. See [Updates](#updates).

The full feature list with the tests behind each feature is in [docs/FEATURES.md](docs/FEATURES.md). How the app behaves in detail is in [MECHANICS.md](MECHANICS.md). Release history is in [CHANGELOG.md](CHANGELOG.md).

`cargo run` opens a 960×540 preview window of the same screens for build checks. Video plays on the TV.

## Contents

- [Build the TV app](#build-the-tv-app)
- [Check playback on Android TV](#check-playback-on-android-tv)
- [Updates](#updates)
- [Contributing](CONTRIBUTING.md), [Security](SECURITY.md), [Branding](BRANDING.md)
- [License](#license)

## Build the TV app

Needs the Android SDK (build-tools 35, platform 35), NDK 27, a JDK, Python 3, and Rust targets `aarch64-linux-android` and `armv7-linux-androideabi`. The first build downloads the video engine libraries listed in `android/libs.lock` into `android/libs/` and checks their checksums.

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
# One line, not committed. Same password every time you sign.
echo 'your-password' > android/keystore.pass
chmod 600 android/keystore.pass
android/build-apk.sh
```

The signing key must already be at `~/.android/lumen-tv.keystore`; `build-apk.sh` stops with an error if it is missing instead of making a new one. Keep an offline backup: losing it means no TV can update. An update installs over the existing app only when it is signed with that same key, and only when `android:versionCode` in `android/AndroidManifest.xml` is higher.

## Check playback on Android TV

Generate three synthetic 720p HLS channels (25, 50 and 60 fps) using FFmpeg. On a computer on the same network as the TV, replace `192.168.1.20` with that computer's LAN address.

```sh
python3 android/playback-fixtures.py /tmp/lumen-playback http://192.168.1.20:8080
python3 -m http.server 8080 --directory /tmp/lumen-playback
```

Add `http://192.168.1.20:8080/playback.m3u` in Settings → Playlists. On each fixture channel, check that the first OK press starts the preview, a second OK opens full screen without reconnecting, and Back returns to the running preview. Browse to a different row and back to the preview, then switch channels. Leave the 50 and 60 fps channels running for at least two minutes and repeat the check on the provider channel that previously stalled.

With the video full screen, use Hold OK → Stream info → Detailed. Compare the decoded and acquired frame rates. A TV running at a lower refresh rate than the stream may acquire fewer frames. To exercise buffering, stop the fixture server until the buffer runs down, then restart it. Check automatic live reconnect separately with the provider stream. Use the `Buffering`, `Decoder dropping frames`, or `Picture stalled` status to see where playback is waiting.

## Updates

The app checks GitHub once in the background each time it starts. When a newer release exists it shows a pop-up: **Update now**, **Later**, or **Skip this version** (which stops the pop-up for that version only). A failed check stays silent. Settings → General → **Check for updates** checks by hand and shows the release notes under What's new. On the TV, **Download and install** fetches the latest GitHub release and Android asks you to confirm. The first time, the TV asks you to allow Lumen TV to install unknown apps.

A release has to be a public GitHub release of this repo:

- Tag `v<versionName>`, for example `v1.2`. The tag is only shown; it does not decide what counts as newer.
- A line `versionCode: N` in the release body, where N is `android:versionCode` of the APK. The TV offers the release only when N is higher than its own versionCode, and refuses a release without that line.
- Assets named exactly `LumenTV.apk` and `LumenTV.apk.sha256` (the SHA-256 hex of that APK). No other asset is used.

```sh
git checkout main && git pull
sh android/publish.sh "$(git rev-parse HEAD)"   # tests, builds from HEAD, checks the APK, pushes main, creates release v<versionName>
```

`publish.sh` refuses to run unless HEAD on main is the commit you name and the working tree is clean, and refuses if the tests fail or the tag exists. It builds `dist/LumenTV.apk` itself from that HEAD, checks the APK's package, versionCode and signing certificate, and adds `versionCode: N` and `Commit: <SHA>` lines after the `## <versionName>` section of `CHANGELOG.md` in the release notes. The TV hides those two lines from What's new.

The app accepts the file only from `https://github.com/MrMooreUK/lumen-tv/releases/download/…`, follows redirects only to `objects.githubusercontent.com` or `release-assets.githubusercontent.com` over HTTPS, and checks the checksum. Before handing the APK to Android's installer it checks the package is `tv.lumen.player`, the versionCode is higher than the installed one and equal to the release's `versionCode` line, and the APK is signed only by the Lumen TV certificate (SHA-256 `F3:28:17:C4:…:E2:EB`, in `src/updater.rs`). Any mismatch deletes the file.

The copy already on a TV does not grow an update button by itself. Install 1.1 once. Later versions can be installed from the app.

## License

Lumen TV is licensed under the [Apache License 2.0](LICENSE). The bundled Roboto fonts keep their own licence, in `assets/fonts/LICENSE-Roboto.txt`.
