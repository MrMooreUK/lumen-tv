//! Update check. The TV downloads the latest APK from this project's public GitHub releases
//! and hands it to Android's installer. The release tag is the version shown (`v1.2`). The
//! release must contain exactly `LumenTV.apk` plus `LumenTV.apk.sha256` (the hex digest), and
//! its body must carry the Android versionCode on a line of its own: `versionCode: 19`
//! (android/publish.sh writes it). Only a versionCode above the installed one is offered, and
//! the downloaded APK must have this app's package, that versionCode and Lumen TV's signing
//! certificate before it goes to the installer.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

const MANIFEST: &str = include_str!("../android/AndroidManifest.xml");
pub const GITHUB_REPO: &str = "MrMooreUK/lumen-tv";
const API: &str = "https://api.github.com/repos/MrMooreUK/lumen-tv/releases/latest";
const ASSET_PREFIX: &str = "https://github.com/MrMooreUK/lumen-tv/releases/download/";
/// The only asset names the TV accepts. No other `.apk` in a release is ever used.
const APK_NAME: &str = "LumenTV.apk";
const SHA_NAME: &str = "LumenTV.apk.sha256";
/// The release body line that carries the versionCode, for example `versionCode: 19`.
pub const CODE_KEY: &str = "versionCode:";
/// The release body line publish.sh adds with the commit the APK was built from.
const COMMIT_KEY: &str = "Commit:";
/// SHA-256 of Lumen TV's signing certificate (CN=Lumen TV, RSA-2048, valid to 2054). An APK
/// signed by anything else is refused before Android's installer sees it.
pub const SIGNER_SHA256: [u8; 32] = [
    0xF3, 0x28, 0x17, 0xC4, 0x5D, 0xCD, 0x9A, 0xF9, 0x7D, 0x48, 0xBA, 0xD5, 0x69, 0x4D, 0x3E, 0xDE,
    0xAE, 0xC4, 0x2E, 0xA4, 0x6B, 0xCF, 0x50, 0x74, 0x96, 0x87, 0x40, 0x71, 0x01, 0x03, 0xE2, 0xEB,
];
/// Hosts GitHub hands release downloads off to. A redirect may lead only here. The two start
/// hosts are fixed by the code (`API` on api.github.com, `ASSET_PREFIX` on github.com) and are
/// never accepted as a redirect target.
const CDN_HOSTS: [&str; 2] = [
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// github.com answers an asset URL with one redirect to the CDN; allow a little slack, no more.
const MAX_HOPS: usize = 3;
/// Release metadata and the checksum are tiny: give up on a stalled connection after this.
const META_TIMEOUT: Duration = Duration::from_secs(20);
/// The whole APK download, body included.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
/// Refuse an update larger than this. The app itself is far smaller.
const MAX_BYTES: u64 = 80 * 1024 * 1024;

pub fn version_name() -> &'static str {
    manifest_attr("android:versionName=\"")
}

pub fn version_code() -> u32 {
    manifest_attr("android:versionCode=\"").parse().unwrap_or(0)
}

/// This app's Android package (`tv.lumen.player`). An update must be for the same package.
pub fn package_name() -> &'static str {
    manifest_attr(" package=\"")
}

fn manifest_attr(pat: &str) -> &'static str {
    let Some(i) = MANIFEST.find(pat) else {
        return "";
    };
    let rest = &MANIFEST[i + pat.len()..];
    match rest.find('"') {
        Some(end) => &rest[..end],
        None => "",
    }
}

/// Offer an update only for a strictly higher versionCode. The tag is display text only, so
/// `v2.3.2-rc1` is never "newer" than 2.3.2 unless its versionCode is. An unknown installed
/// code (0) offers nothing.
pub fn offers_update(remote_code: u32, installed_code: u32) -> bool {
    installed_code > 0 && remote_code > installed_code
}

/// The versionCode a release advertises: a line `versionCode: N` in its body. Missing,
/// unreadable, zero or two different values all refuse the update.
pub fn advertised_code(body: &str) -> Result<u32, String> {
    let mut found: Option<u32> = None;
    for line in body.lines() {
        let Some(v) = line.trim().strip_prefix(CODE_KEY) else {
            continue;
        };
        let v = v.trim();
        let code = if !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit()) {
            v.parse::<u32>().ok()
        } else {
            None
        };
        let code = code
            .filter(|c| *c > 0)
            .ok_or_else(|| "The release has an unreadable version code.".to_string())?;
        if found.is_some_and(|f| f != code) {
            return Err("The release gives two different version codes.".into());
        }
        found = Some(code);
    }
    found.ok_or_else(|| "The release does not give its version code.".to_string())
}

/// What Android's PackageManager reads from a downloaded APK (see platform::install_apk).
#[derive(Clone, Debug)]
pub struct ApkInfo {
    pub package: String,
    pub version_code: i64,
    /// DER-encoded certificates of the APK's current signers.
    pub signers: Vec<Vec<u8>>,
}

/// The last check before the installer: this app's package, a versionCode above the installed
/// one and equal to what the release advertised, and exactly one signer, Lumen TV's key.
pub fn verify_apk(info: &ApkInfo, installed_code: u32, advertised: u32) -> Result<(), String> {
    if info.package != package_name() {
        return Err("The update is for a different app.".into());
    }
    if !offers_update(
        u32::try_from(info.version_code).unwrap_or(0),
        installed_code,
    ) {
        return Err("The update is not newer than this version.".into());
    }
    if info.version_code != i64::from(advertised) {
        return Err("The update's version does not match the release.".into());
    }
    match info.signers.as_slice() {
        [one] if Sha256::digest(one).as_slice() == SIGNER_SHA256 => Ok(()),
        _ => Err("The update is not signed with Lumen TV's key.".into()),
    }
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    /// The versionCode the release body advertises.
    pub code: u32,
    pub url: String,
    pub sha_url: String,
    pub bytes: u64,
    /// The release description (what's new), trimmed.
    pub notes: String,
}

#[derive(Clone, Debug)]
pub enum Status {
    Idle,
    Checking,
    Current,
    Available {
        version: String,
        code: u32,
        url: String,
        sha_url: String,
        bytes: u64,
        notes: String,
    },
    Downloading {
        version: String,
        got: u64,
        total: u64,
    },
    Installing,
    Installed,
    Failed(String),
}

enum Msg {
    Checked(Result<Release, String>),
    Progress {
        got: u64,
        total: u64,
    },
    /// The verified-by-checksum APK and the versionCode the release advertised.
    File(Result<(PathBuf, u32), String>),
}

pub struct Update {
    pub status: Status,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// The running check was started at launch, not from Settings: a failure stays quiet.
    quiet: bool,
    /// A newer version found by the launch check, waiting to be announced once.
    fresh: Option<String>,
}

impl Default for Update {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Update {
            status: Status::Idle,
            tx,
            rx,
            quiet: false,
            fresh: None,
        }
    }
}

impl Update {
    fn busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Downloading { .. })
    }

    /// Launch check: runs on a background thread, says nothing unless a newer version exists.
    pub fn check_in_background(&mut self, ctx: &eframe::egui::Context) {
        if !matches!(self.status, Status::Idle) {
            return;
        }
        self.check(ctx);
        self.quiet = true;
    }

    /// True once a check has had an answer from GitHub (newer or not).
    pub fn answered(&self) -> bool {
        matches!(
            self.status,
            Status::Current
                | Status::Available { .. }
                | Status::Downloading { .. }
                | Status::Installing
                | Status::Installed
        )
    }

    /// Download size of the version on offer, in bytes (0 if unknown).
    pub fn offered_bytes(&self) -> u64 {
        if let Status::Available { bytes, .. } = self.status {
            bytes
        } else {
            0
        }
    }

    /// The version found by the launch check, handed out once.
    pub fn take_announcement(&mut self) -> Option<String> {
        self.fresh.take()
    }

    pub fn check(&mut self, ctx: &eframe::egui::Context) {
        if self.busy() {
            return;
        }
        self.quiet = false;
        self.status = Status::Checking;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = fetch_latest();
            let _ = tx.send(Msg::Checked(r));
            ctx.request_repaint();
        });
    }

    pub fn download(&mut self, ctx: &eframe::egui::Context) {
        let Status::Available {
            version,
            code,
            url,
            sha_url,
            bytes,
            ..
        } = self.status.clone()
        else {
            return;
        };
        if !crate::platform::installs_here() {
            self.status = Status::Failed("Installing happens on the TV.".into());
            return;
        }
        if let Err(e) = crate::platform::ensure_install_allowed() {
            self.status = Status::Failed(e);
            return;
        }
        self.status = Status::Downloading {
            version: version.clone(),
            got: 0,
            total: bytes,
        };
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = download(&url, &sha_url, bytes, &tx, &ctx).map(|p| (p, code));
            let _ = tx.send(Msg::File(r));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Checked(Ok(rel)) => {
                    self.status = if offers_update(rel.code, version_code()) {
                        if std::mem::take(&mut self.quiet) {
                            self.fresh = Some(rel.version.clone());
                        }
                        Status::Available {
                            version: rel.version,
                            code: rel.code,
                            url: rel.url,
                            sha_url: rel.sha_url,
                            bytes: rel.bytes,
                            notes: rel.notes,
                        }
                    } else {
                        Status::Current
                    };
                    self.quiet = false;
                }
                // A launch check that fails (offline, rate limited) leaves Settings as if unchecked.
                Msg::Checked(Err(e)) => {
                    self.status = if std::mem::take(&mut self.quiet) {
                        Status::Idle
                    } else {
                        Status::Failed(e)
                    };
                }
                Msg::Progress { got, total } => {
                    if let Status::Downloading { version, .. } = &self.status {
                        let version = version.clone();
                        self.status = Status::Downloading {
                            version,
                            got,
                            total,
                        };
                    }
                }
                Msg::File(Ok((path, code))) => {
                    // Package, versionCode and signer are checked first; a mismatch deletes the file.
                    let r = crate::platform::install_apk(&path, code);
                    // The installer has its own copy now (or refused it): the APK is not needed.
                    let _ = std::fs::remove_file(&path);
                    match r {
                        Ok(()) => self.status = Status::Installing,
                        Err(e) => self.status = Status::Failed(e),
                    }
                }
                Msg::File(Err(e)) => self.status = Status::Failed(e),
            }
        }
        if matches!(self.status, Status::Installing) {
            if let Some(result) = crate::platform::poll_install() {
                self.status = match result {
                    Ok(()) => Status::Installed,
                    Err(e) => Status::Failed(e),
                };
            } else {
                ctx.request_repaint_after(Duration::from_millis(400));
            }
        } else if self.busy() {
            // ~30 fps keeps the download bar moving smoothly.
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

fn fetch_latest() -> Result<Release, String> {
    let resp = get(
        meta_agent(),
        API,
        &[
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
        ],
    )?;
    let mut body = String::new();
    resp.into_body()
        .into_reader()
        .take(1_000_000)
        .read_to_string(&mut body)
        .map_err(|e| e.to_string())?;
    release_from_json(&body)
}

pub fn release_from_json(body: &str) -> Result<Release, String> {
    let gh: GhRelease = serde_json::from_str(body)
        .map_err(|_| "GitHub sent an unexpected response.".to_string())?;
    let (apk, sha) = select_assets(&gh.assets)?;
    if !allowed_asset_url(&apk.browser_download_url)
        || !allowed_asset_url(&sha.browser_download_url)
    {
        return Err("The release file is not on this project's GitHub releases.".into());
    }
    if apk.size > MAX_BYTES {
        return Err("The published update is unreasonably large.".into());
    }
    let version = gh
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    if version.is_empty() {
        return Err("The release has no version.".into());
    }
    let body = gh.body.as_deref().unwrap_or("");
    let code = advertised_code(body)?;
    let notes = release_notes(body);
    Ok(Release {
        version,
        code,
        url: apk.browser_download_url.clone(),
        sha_url: sha.browser_download_url.clone(),
        bytes: apk.size,
        notes,
    })
}

/// The two assets by their exact names. Anything else in the release is ignored.
fn select_assets(assets: &[GhAsset]) -> Result<(&GhAsset, &GhAsset), String> {
    let apk = assets
        .iter()
        .find(|a| a.name == APK_NAME)
        .ok_or_else(|| "The latest release has no LumenTV.apk.".to_string())?;
    let sha = assets
        .iter()
        .find(|a| a.name == SHA_NAME)
        .ok_or_else(|| "The latest release has no checksum.".to_string())?;
    Ok((apk, sha))
}

/// Release text fit for the TV: Markdown headings and bullets turned into plain lines, blank
/// runs and the machine lines (`versionCode:`, `Commit:`) left out, each line at most
/// `NOTE_LINE_CHARS` characters, at most `NOTES_LINES` lines and `NOTES_CHARS` in all.
const NOTES_LINES: usize = 12;
const NOTE_LINE_CHARS: usize = 200;
const NOTES_CHARS: usize = 1500;
fn release_notes(body: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut chars = 0;
    for line in body.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with(CODE_KEY) || l.starts_with(COMMIT_KEY) {
            continue;
        }
        let l = l.trim_start_matches('#').trim();
        let l = match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            Some(rest) => format!("• {}", rest.trim()),
            None => l.to_string(),
        };
        let l = cap_chars(&l.replace('`', ""), NOTE_LINE_CHARS);
        chars += l.chars().count();
        if out.len() == NOTES_LINES || chars > NOTES_CHARS {
            out.push("…".into());
            break;
        }
        out.push(l);
    }
    out.join("\n")
}

/// At most `max` characters, the last one an ellipsis when cut.
fn cap_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max - 1).collect();
    t.push('…');
    t
}

fn allowed_asset_url(url: &str) -> bool {
    url.starts_with(ASSET_PREFIX)
        && !url.contains("..")
        && !url.contains('@')
        && !url.contains('\\')
}

/// The lowercased host of an absolute `https://` URL with no user info and no explicit port.
fn https_host(url: &str) -> Option<String> {
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return None;
    }
    let uri: ureq::http::Uri = url.parse().ok()?;
    if uri.scheme_str() != Some("https") {
        return None;
    }
    let auth = uri.authority()?;
    if auth.as_str().contains('@') || auth.port().is_some() {
        return None;
    }
    Some(auth.host().to_ascii_lowercase())
}

/// Exactly GitHub's release download hosts; not raw., gist., avatars. or any other
/// *.githubusercontent.com host, which serve user content.
fn trusted_host(url: &str) -> bool {
    https_host(url).is_some_and(|h| CDN_HOSTS.contains(&h.as_str()))
}

/// One answer from a server: done, or a redirect to the given `Location`.
enum Hop<T> {
    Done(T),
    Redirect(Option<String>),
}

/// Follow redirects by hand so every hop is checked before it is requested: the start URL is
/// the caller's (fixed by the code or checked by `allowed_asset_url`), and each `Location`
/// must be an absolute https URL on `CDN_HOSTS`. Relative, http, foreign and too many hops
/// all fail closed.
fn follow<T>(
    start: &str,
    mut fetch: impl FnMut(&str) -> Result<Hop<T>, String>,
) -> Result<T, String> {
    let mut url = start.to_string();
    for _ in 0..=MAX_HOPS {
        match fetch(&url)? {
            Hop::Done(t) => return Ok(t),
            Hop::Redirect(loc) => {
                let loc = loc.unwrap_or_default();
                if !trusted_host(loc.trim()) {
                    return Err("The download was redirected away from GitHub.".into());
                }
                url = loc.trim().to_string();
            }
        }
    }
    Err("GitHub redirected the download too many times.".into())
}

type Resp = ureq::http::Response<ureq::Body>;

/// GET with the shared agent, following only allowlisted redirects.
fn get(http: &ureq::Agent, start: &str, headers: &[(&str, &str)]) -> Result<Resp, String> {
    follow(start, |url| {
        let mut req = http
            .get(url)
            .header("User-Agent", format!("LumenTV/{}", version_name()));
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = req.call().map_err(http_err)?;
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            Ok(Hop::Redirect(loc))
        } else {
            Ok(Hop::Done(resp))
        }
    })
}

fn http_err(e: ureq::Error) -> String {
    let s = e.to_string();
    if s.contains("404") {
        "No update has been published yet.".into()
    } else if s.contains("403") || s.contains("429") {
        "GitHub is limiting update checks. Try again in a little while.".into()
    } else {
        format!("Could not reach GitHub: {s}")
    }
}

/// HTTPS only, a hard deadline, and no automatic redirects (`get` follows them after checking).
fn build_agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .https_only(true)
        .max_redirects(0)
        .build()
        .into()
}

/// Shared agent for release metadata and the checksum (`META_TIMEOUT`).
fn meta_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| build_agent(META_TIMEOUT))
}

/// Shared agent for the APK itself (`DOWNLOAD_TIMEOUT`).
fn download_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| build_agent(DOWNLOAD_TIMEOUT))
}

const UPDATE_FILE: &str = "LumenTV-update.apk";
const PARTIAL_FILE: &str = "LumenTV-update.apk.partial";

/// Delete downloaded update files: the APK of a version already handed to the installer (or
/// installed), and any half-finished download. Called at launch and before each new download.
pub fn clear_downloads() {
    if let Some(dir) = crate::platform::cache_dir() {
        clear_downloads_in(&dir);
    }
}

fn clear_downloads_in(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        // Also older naming (`LumenTV-1.2.apk` and the like) if any was ever left behind.
        let ours = name == UPDATE_FILE
            || name == PARTIAL_FILE
            || (name.starts_with("LumenTV")
                && (name.ends_with(".apk") || name.ends_with(".apk.partial")));
        if ours && e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn download(
    url: &str,
    sha_url: &str,
    bytes: u64,
    tx: &Sender<Msg>,
    ctx: &eframe::egui::Context,
) -> Result<PathBuf, String> {
    let dir = crate::platform::cache_dir()
        .ok_or_else(|| "No cache folder on this device.".to_string())?;
    clear_downloads_in(&dir);
    let r = download_to(&dir, url, sha_url, bytes, tx, ctx);
    if r.is_err() {
        clear_downloads_in(&dir);
    }
    r
}

fn download_to(
    dir: &std::path::Path,
    url: &str,
    sha_url: &str,
    bytes: u64,
    tx: &Sender<Msg>,
    ctx: &eframe::egui::Context,
) -> Result<PathBuf, String> {
    if !allowed_asset_url(url) || !allowed_asset_url(sha_url) {
        return Err("The release file is not on this project's GitHub releases.".into());
    }
    let expect = parse_sha(&get_text(sha_url)?)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let dest = dir.join(UPDATE_FILE);
    let partial = dir.join(PARTIAL_FILE);
    let total = if bytes == 0 {
        MAX_BYTES
    } else {
        bytes.min(MAX_BYTES)
    };
    let mut file =
        std::fs::File::create(&partial).map_err(|e| format!("Could not save the update: {e}"))?;
    let resp = get(
        download_agent(),
        url,
        &[("Accept", "application/octet-stream")],
    )?;
    let mut reader = resp.into_body().into_reader().take(MAX_BYTES + 1);
    let mut hasher = Sha256::new();
    let mut got = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > MAX_BYTES {
            let _ = std::fs::remove_file(&partial);
            return Err("The download was larger than an app update.".into());
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("Could not save the update: {e}"))?;
        let _ = tx.send(Msg::Progress { got, total });
        ctx.request_repaint();
    }
    file.flush().ok();
    drop(file);
    let digest = format!("{:x}", hasher.finalize());
    if digest != expect {
        let _ = std::fs::remove_file(&partial);
        return Err("The download did not match the published checksum.".into());
    }
    std::fs::rename(&partial, &dest).map_err(|e| format!("Could not save the update: {e}"))?;
    Ok(dest)
}

fn get_text(url: &str) -> Result<String, String> {
    let resp = get(meta_agent(), url, &[("Accept", "text/plain")])?;
    let mut body = String::new();
    resp.into_body()
        .into_reader()
        .take(256)
        .read_to_string(&mut body)
        .map_err(|e| e.to_string())?;
    Ok(body)
}

fn parse_sha(text: &str) -> Result<String, String> {
    let tok = text.split_whitespace().next().unwrap_or("");
    if tok.len() == 64 && tok.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(tok.to_ascii_lowercase())
    } else {
        Err("The published checksum is not valid.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lumen TV's public signing certificate (DER), taken from the published v2.3.2 APK.
    const CERT: &[u8] = include_bytes!("../android/lumen-tv-signer.der");

    fn release_json(body: &str, assets: &[&str]) -> String {
        let assets: Vec<String> = assets
            .iter()
            .map(|n| format!(r#"{{"name":"{n}","browser_download_url":"https://github.com/MrMooreUK/lumen-tv/releases/download/v9.0/{n}","size":12}}"#))
            .collect();
        format!(
            r#"{{"tag_name":"v9.0","body":{},"assets":[{}]}}"#,
            serde_json::to_string(body).unwrap(),
            assets.join(",")
        )
    }

    #[test]
    fn version_comes_from_the_manifest() {
        assert_eq!(version_name(), "2.3.2");
        assert_eq!(version_code(), 18);
        assert_eq!(package_name(), "tv.lumen.player");
    }

    #[test]
    fn only_a_higher_version_code_is_an_update() {
        assert!(offers_update(19, 18));
        assert!(!offers_update(18, 18));
        assert!(!offers_update(17, 18));
        // An unreadable installed code offers nothing.
        assert!(!offers_update(19, 0));
    }

    #[test]
    fn version_code_comes_from_the_release_body() {
        assert_eq!(
            advertised_code("## 2.4\n- Faster\n\nversionCode: 19\nCommit: abc"),
            Ok(19)
        );
        assert_eq!(advertised_code("  versionCode:   20  "), Ok(20));
        assert_eq!(advertised_code("versionCode: 19\nversionCode: 19"), Ok(19));
        for bad in [
            "",
            "Lumen TV 2.4.",
            "versionCode:",
            "versionCode: abc",
            "versionCode: -1",
            "versionCode: 0",
            "versionCode: 19x",
            "versionCode: 9999999999",
            "versionCode: 19\nversionCode: 20",
            "- versionCode: 19",
        ] {
            assert!(advertised_code(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_rc_tag_is_not_newer_by_its_name() {
        // Under the old tag compare, 2.3.2-rc1 counted as 2.3.2.1. Now only the code decides.
        let rel =
            release_from_json(&release_json("versionCode: 18", &[APK_NAME, SHA_NAME])).unwrap();
        assert!(!offers_update(rel.code, version_code()));
        let rc =
            release_json("versionCode: 17", &[APK_NAME, SHA_NAME]).replace("v9.0", "v2.3.2-rc1");
        let rel = release_from_json(&rc).unwrap();
        assert_eq!(rel.version, "2.3.2-rc1");
        assert!(!offers_update(rel.code, version_code()));
        // A release without a code is refused outright.
        let none = release_json("Lumen TV 9.0.", &[APK_NAME, SHA_NAME]);
        assert_eq!(
            release_from_json(&none).unwrap_err(),
            "The release does not give its version code."
        );
    }

    #[test]
    fn parses_a_release_and_rejects_a_foreign_url() {
        let ok = release_json("- New\nversionCode: 19", &[APK_NAME, SHA_NAME]);
        let rel = release_from_json(&ok).unwrap();
        assert_eq!(rel.version, "9.0");
        assert_eq!(rel.code, 19);
        assert!(offers_update(rel.code, version_code()));
        assert_eq!(rel.notes, "• New");
        let bad = ok.replace("github.com/MrMooreUK/lumen-tv", "github.com/other/lumen-tv");
        assert!(release_from_json(&bad).is_err());
        assert!(
            parse_sha(
                "ABCDEF0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789  LumenTV.apk"
            )
            .is_ok()
        );
        assert!(parse_sha("nope").is_err());
    }

    #[test]
    fn assets_need_their_exact_names() {
        let body = "versionCode: 19";
        assert!(release_from_json(&release_json(body, &[APK_NAME, SHA_NAME])).is_ok());
        // No fallback to some other APK, even with a matching checksum file.
        assert_eq!(
            release_from_json(&release_json(body, &["Other.apk", "Other.apk.sha256"])).unwrap_err(),
            "The latest release has no LumenTV.apk."
        );
        assert!(release_from_json(&release_json(body, &["lumentv.apk", SHA_NAME])).is_err());
        assert!(release_from_json(&release_json(body, &["LumenTV.apk.zip", SHA_NAME])).is_err());
        assert_eq!(
            release_from_json(&release_json(body, &[APK_NAME])).unwrap_err(),
            "The latest release has no checksum."
        );
        let gh: GhRelease = serde_json::from_str(&release_json(
            body,
            &["Evil.apk", APK_NAME, "x.sha256", SHA_NAME],
        ))
        .unwrap();
        let (apk, sha) = select_assets(&gh.assets).unwrap();
        assert_eq!((apk.name.as_str(), sha.name.as_str()), (APK_NAME, SHA_NAME));
    }

    #[test]
    fn only_github_release_download_hosts_are_trusted() {
        assert!(trusted_host(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/1/2?X-Amz-Algorithm=AWS4-HMAC-SHA256&response-content-disposition=attachment%3B%20filename%3DLumenTV.apk"
        ));
        assert!(trusted_host(
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r&sv=2018-11-09&sr=b&sig=a%2Bb%3D&jwt=x.y.z"
        ));
        assert!(trusted_host(
            "https://Release-Assets.GitHubUserContent.com/a"
        ));
        for bad in [
            "https://raw.githubusercontent.com/MrMooreUK/lumen-tv/main/x.apk",
            "https://gist.githubusercontent.com/x",
            "https://avatars.githubusercontent.com/x",
            "https://evil.objects.githubusercontent.com/x",
            "https://objects.githubusercontent.com.evil.com/x",
            "https://github.com/MrMooreUK/lumen-tv/releases/download/v1/LumenTV.apk",
            "https://api.github.com/x",
            "http://objects.githubusercontent.com/x",
            "https://objects.githubusercontent.com:8443/x",
            "https://user@objects.githubusercontent.com/x",
            "https://evil.com@objects.githubusercontent.com/x",
            "https://objects.githubusercontent.com\\@evil.com/x",
            " https://objects.githubusercontent.com/x",
            "//objects.githubusercontent.com/x",
            "/github-production-release-asset/1",
            "",
        ] {
            assert!(!trusted_host(bad), "{bad:?}");
        }
    }

    #[test]
    fn redirects_cannot_leave_the_allowlist() {
        const START: &str =
            "https://github.com/MrMooreUK/lumen-tv/releases/download/v9.0/LumenTV.apk";
        const CDN: &str =
            "https://release-assets.githubusercontent.com/github-production-release-asset/1?sig=x";
        // The normal chain: github.com -> CDN -> file.
        let mut seen = vec![];
        let r = follow(START, |u| {
            seen.push(u.to_string());
            Ok(if u == START {
                Hop::Redirect(Some(CDN.into()))
            } else {
                Hop::Done("file")
            })
        });
        assert_eq!(r, Ok("file"));
        assert_eq!(seen, vec![START.to_string(), CDN.to_string()]);
        // No redirect at all is fine.
        assert_eq!(follow(START, |_| Ok(Hop::Done(1))), Ok(1));
        // A hop off the allowlist is refused before it is requested.
        for loc in [
            Some("https://raw.githubusercontent.com/x"),
            Some("http://objects.githubusercontent.com/x"),
            Some("/relative"),
            Some("https://github.com/x"),
            Some(""),
            None,
        ] {
            let mut calls = 0;
            let r: Result<(), String> = follow(START, |u| {
                calls += 1;
                assert_eq!(u, START, "never requests a refused hop");
                Ok(Hop::Redirect(loc.map(str::to_string)))
            });
            assert_eq!(
                r.unwrap_err(),
                "The download was redirected away from GitHub."
            );
            assert_eq!(calls, 1);
        }
        // A trusted hop that redirects off the allowlist is refused too.
        let r: Result<(), String> = follow(START, |u| {
            Ok(Hop::Redirect(Some(if u == START {
                CDN.into()
            } else {
                "https://evil.com/x".into()
            })))
        });
        assert!(r.is_err());
        // An endless loop between trusted hosts stops.
        let mut calls = 0;
        let r: Result<(), String> = follow(START, |_| {
            calls += 1;
            Ok(Hop::Redirect(Some(CDN.into())))
        });
        assert_eq!(
            r.unwrap_err(),
            "GitHub redirected the download too many times."
        );
        assert_eq!(calls, MAX_HOPS + 1);
        // A fetch error passes through.
        assert_eq!(
            follow::<()>(START, |_| Err("offline".into())).unwrap_err(),
            "offline"
        );
    }

    #[test]
    fn agents_are_https_only_without_auto_redirects() {
        for (a, t) in [
            (meta_agent(), META_TIMEOUT),
            (download_agent(), DOWNLOAD_TIMEOUT),
        ] {
            let c = a.config();
            assert!(c.https_only());
            assert_eq!(c.max_redirects(), 0);
            assert_eq!(c.timeouts().global, Some(t));
        }
        assert_eq!(META_TIMEOUT, Duration::from_secs(20));
    }

    /// The real chain: github.com asset URL -> GitHub's CDN, with the shared agents.
    #[test]
    #[ignore = "needs network: cargo test -- --ignored live_"]
    fn live_github_release_chain() {
        let sha = get_text(
            "https://github.com/MrMooreUK/lumen-tv/releases/download/v2.3.2/LumenTV.apk.sha256",
        )
        .unwrap();
        assert!(parse_sha(&sha).is_ok(), "{sha:?}");
        // Releases before this change carry no versionCode line, so they are refused, not offered.
        match fetch_latest() {
            Ok(rel) => assert!(rel.code > 0),
            Err(e) => assert_eq!(e, "The release does not give its version code."),
        }
    }

    #[test]
    fn the_pinned_signer_is_lumen_tvs_certificate() {
        assert_eq!(Sha256::digest(CERT).as_slice(), SIGNER_SHA256);
    }

    #[test]
    fn a_downloaded_apk_must_match_package_code_and_signer() {
        let good = ApkInfo {
            package: "tv.lumen.player".into(),
            version_code: 19,
            signers: vec![CERT.to_vec()],
        };
        assert_eq!(verify_apk(&good, 18, 19), Ok(()));

        let other_pkg = ApkInfo {
            package: "tv.lumen.player.evil".into(),
            ..good.clone()
        };
        assert_eq!(
            verify_apk(&other_pkg, 18, 19).unwrap_err(),
            "The update is for a different app."
        );

        // Not newer than installed (same, older, negative, huge), or unknown installed code.
        for code in [18, 17, -1, 0, i64::from(u32::MAX) + 1] {
            let i = ApkInfo {
                version_code: code,
                ..good.clone()
            };
            assert_eq!(
                verify_apk(&i, 18, 19).unwrap_err(),
                "The update is not newer than this version.",
                "{code}"
            );
        }
        assert!(verify_apk(&good, 0, 19).is_err());

        // Newer, but not what the release advertised.
        let i = ApkInfo {
            version_code: 20,
            ..good.clone()
        };
        assert_eq!(
            verify_apk(&i, 18, 19).unwrap_err(),
            "The update's version does not match the release."
        );

        let key_err = "The update is not signed with Lumen TV's key.";
        let mut other_cert = CERT.to_vec();
        other_cert[100] ^= 1;
        for signers in [
            vec![],
            vec![other_cert.clone()],
            vec![CERT.to_vec(), other_cert.clone()],
            vec![CERT.to_vec(), CERT.to_vec()],
        ] {
            let i = ApkInfo {
                signers,
                ..good.clone()
            };
            assert_eq!(verify_apk(&i, 18, 19).unwrap_err(), key_err);
        }
    }

    #[test]
    fn launch_check_announces_once_and_fails_quietly() {
        let ctx = eframe::egui::Context::default();
        let rel = |v: &str| Release {
            version: v.into(),
            code: 999,
            url: String::new(),
            sha_url: String::new(),
            bytes: 1,
            notes: String::new(),
        };

        let mut u = Update {
            quiet: true,
            status: Status::Checking,
            ..Update::default()
        };
        u.tx.send(Msg::Checked(Ok(rel("999.0")))).unwrap();
        u.poll(&ctx);
        assert!(matches!(u.status, Status::Available { .. }));
        assert_eq!(u.take_announcement().as_deref(), Some("999.0"));
        assert_eq!(u.take_announcement(), None);

        let mut u = Update {
            quiet: true,
            status: Status::Checking,
            ..Update::default()
        };
        u.tx.send(Msg::Checked(Err("offline".into()))).unwrap();
        u.poll(&ctx);
        assert!(matches!(u.status, Status::Idle));
        assert_eq!(u.take_announcement(), None);

        // A check from Settings shows its error and is never announced as a pop-up.
        let mut u = Update {
            status: Status::Checking,
            ..Update::default()
        };
        u.tx.send(Msg::Checked(Ok(rel("999.0")))).unwrap();
        u.poll(&ctx);
        assert_eq!(u.take_announcement(), None);
    }

    #[test]
    fn clearing_downloads_removes_only_update_files() {
        let d = std::env::temp_dir().join(format!("lumen-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("art")).unwrap();
        for f in [
            UPDATE_FILE,
            PARTIAL_FILE,
            "LumenTV-2.1.apk",
            "art/poster",
            "keep.txt",
        ] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        clear_downloads_in(&d);
        let mut left: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, vec!["art".to_string(), "keep.txt".to_string()]);
        assert!(d.join("art/poster").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn release_notes_become_plain_lines() {
        let n = release_notes("## Added\n\n- Skip this version\n* `Faster` posters\n\nPlain text");
        assert_eq!(
            n,
            "Added\n• Skip this version\n• Faster posters\nPlain text"
        );
        let long: String = (0..30).map(|i| format!("- line {i}\n")).collect();
        assert_eq!(release_notes(&long).lines().count(), NOTES_LINES + 1);
        assert_eq!(release_notes(""), "");
    }

    #[test]
    fn release_notes_are_capped() {
        // One huge line is cut to NOTE_LINE_CHARS characters, ending in an ellipsis.
        let n = release_notes(&"é".repeat(1_000_000));
        assert_eq!(n.chars().count(), NOTE_LINE_CHARS);
        assert!(n.ends_with('…'));
        let exact = "x".repeat(NOTE_LINE_CHARS);
        assert_eq!(release_notes(&exact), exact);
        // Many long lines stop at the total cap.
        let many: String = (0..12).map(|_| format!("{}\n", "y".repeat(500))).collect();
        let n = release_notes(&many);
        assert!(
            n.chars().count() <= NOTES_CHARS + NOTES_LINES + 1,
            "{}",
            n.chars().count()
        );
        assert!(n.ends_with('…'));
        assert!(n.lines().all(|l| l.chars().count() <= NOTE_LINE_CHARS));
        // The machine lines are not shown on the TV.
        assert_eq!(
            release_notes("- Faster\n\nversionCode: 19\nCommit: 0123abc"),
            "• Faster"
        );
    }
}
