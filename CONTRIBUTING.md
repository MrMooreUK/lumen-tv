# Contributing

Thanks for helping with Lumen TV. Please open an issue before sending a large change so we can agree on direction first.

## Branch workflow

- Branch from `main` (for example `fix/<slug>` or `feature/<slug>`) and open a pull request into `main`. Do not push directly to `main`.
- Pull requests are squash-merged and the branch is deleted afterwards. Keep the PR title short and plain.
- Do not create tags or releases, and do not run `android/publish.sh`. Releases are cut by the maintainer only.
- Never commit signing keys, `android/keystore.pass`, `*.keystore`, `*.apk`, playlists, provider URLs or IPTV credentials. `.gitignore` blocks the common ones, but check your diff.
- Do not change `android/AndroidManifest.xml` versions in a feature PR. The maintainer bumps them at release time.

## Local checks

You need a recent stable Rust toolchain. The host build needs no Android SDK.

```sh
cargo test --locked
cargo fmt --all -- --check
cargo clippy --locked --all-targets
```

`cargo test --locked` must pass. Every test is an inline `#[cfg(test)]` module in the `src/*.rs` file it covers.

`cargo fmt` and `cargo clippy` currently report existing findings. CI shows them as advisory checks until that backlog is cleared. Do not make a large unrelated formatting change inside a feature PR. Keep new code free of new warnings.

### Android compile check

CI compiles the TV library for 64-bit and 32-bit ARM. To run the same check locally, install the Android NDK 27, add the Rust targets, and point the C compiler at the NDK:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi
TC="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$TC/aarch64-linux-android24-clang"
export AR_aarch64_linux_android="$TC/llvm-ar"
export CC_armv7_linux_androideabi="$TC/armv7a-linux-androideabi24-clang"
export AR_armv7_linux_androideabi="$TC/llvm-ar"
cargo check --locked --lib --target aarch64-linux-android
cargo check --locked --lib --target armv7-linux-androideabi
```

This does not sign or package an APK.

## Docs

- If you add, remove or change a user-facing feature, update [docs/FEATURES.md](docs/FEATURES.md) (feature to test map) and add a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md).
- Behaviour that other code depends on is described in [MECHANICS.md](MECHANICS.md).
- `docs/` is the live GitHub Pages site. It publishes when a change reaches `main`, so keep changes there small and check them in a browser at phone and desktop widths.
- Brand files are described in [BRANDING.md](BRANDING.md). Do not change them in an unrelated PR.

## License

By contributing you agree that your contribution is licensed under the [Apache License 2.0](LICENSE), the same as the project.

## Pull request checklist

- `cargo test --locked` output from your branch is in the PR description.
- CI is green. Changes under `.github/workflows/` get a security review before merge.
- No secrets, keys, playlists or provider links in the diff, the description or the screenshots.
