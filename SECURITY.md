# Security policy

Please report suspected vulnerabilities privately. Do not post credentials, playlist URLs, unredacted logs or exploit details in public issues.

## Reporting

Use **Security → Report a vulnerability** on this repository. If that option is not available, contact the repository owner through a private contact method on their GitHub profile and ask for a secure channel before sending details.

Include the Lumen TV version (Settings → General), the Android TV or Google TV device and OS version, steps to reproduce, and the likely impact. Remove playlist URLs, usernames, passwords and tokens from anything you attach.

## Supported versions

Only the [latest release](https://github.com/MrMooreUK/lumen-tv/releases/latest) is supported. Update to it before checking whether a problem persists.

## How updates are protected

The in-app updater only trusts the official release of this repository:

- It downloads `LumenTV.apk` and `LumenTV.apk.sha256` from `https://github.com/MrMooreUK/lumen-tv/releases/download/` and follows redirects only to GitHub's release asset hosts over HTTPS.
- It checks the SHA-256 checksum, the package name `tv.lumen.player`, that the versionCode is higher than the installed one and matches the release's `versionCode:` line, and that the APK is signed only by the Lumen TV certificate.
- Any mismatch deletes the file and nothing is installed.

The details are in the Updates section of the [README](README.md) and in `src/updater.rs`. You can check a download yourself by comparing `sha256sum LumenTV.apk` with the published `LumenTV.apk.sha256`.

## What must never be committed

Signing keystores (`*.keystore`), `android/keystore.pass`, passwords, API tokens, IPTV playlists, provider URLs and any username or password for a provider. If one is committed by mistake, report it privately so it can be rotated and removed from history.
