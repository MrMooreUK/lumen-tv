//! Update check. The TV downloads the latest APK from this project's public GitHub releases
//! and hands it to Android's installer. The release tag is the version (`v1.2`), and the
//! release must contain `LumenTV.apk` plus `LumenTV.apk.sha256` (the hex digest).

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

const MANIFEST: &str = include_str!("../android/AndroidManifest.xml");
pub const GITHUB_REPO: &str = "MrMooreUK/lumen-tv";
const API: &str = "https://api.github.com/repos/MrMooreUK/lumen-tv/releases/latest";
const ASSET_PREFIX: &str = "https://github.com/MrMooreUK/lumen-tv/releases/download/";
/// Refuse an update larger than this. The app itself is far smaller.
const MAX_BYTES: u64 = 80 * 1024 * 1024;

pub fn version_name() -> &'static str {
    manifest_attr("android:versionName=\"")
}

pub fn version_code() -> u32 {
    manifest_attr("android:versionCode=\"").parse().unwrap_or(0)
}

fn manifest_attr(pat: &str) -> &'static str {
    let Some(i) = MANIFEST.find(pat) else { return "" };
    let rest = &MANIFEST[i + pat.len()..];
    match rest.find('"') {
        Some(end) => &rest[..end],
        None => "",
    }
}

/// `v1.10` is newer than `1.9`. Missing pieces count as 0, so `1.1` equals `v1.1.0`.
pub fn is_newer(remote: &str, local: &str) -> bool {
    let r = parts(remote);
    let l = parts(local);
    for i in 0..r.len().max(l.len()) {
        let a = r.get(i).copied().unwrap_or(0);
        let b = l.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

fn parts(s: &str) -> Vec<u32> {
    s.trim()
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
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
    Available { version: String, url: String, sha_url: String, bytes: u64, notes: String },
    Downloading { version: String, got: u64, total: u64 },
    Installing,
    Installed,
    Failed(String),
}

enum Msg {
    Checked(Result<Release, String>),
    Progress { got: u64, total: u64 },
    File(Result<PathBuf, String>),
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
        Update { status: Status::Idle, tx, rx, quiet: false, fresh: None }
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
        matches!(self.status, Status::Current | Status::Available { .. } | Status::Downloading { .. } | Status::Installing | Status::Installed)
    }

    /// Download size of the version on offer, in bytes (0 if unknown).
    pub fn offered_bytes(&self) -> u64 {
        if let Status::Available { bytes, .. } = self.status { bytes } else { 0 }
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
        let Status::Available { version, url, sha_url, bytes, .. } = self.status.clone() else { return };
        if !crate::platform::installs_here() {
            self.status = Status::Failed("Installing happens on the TV.".into());
            return;
        }
        if let Err(e) = crate::platform::ensure_install_allowed() {
            self.status = Status::Failed(e);
            return;
        }
        self.status = Status::Downloading { version: version.clone(), got: 0, total: bytes };
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = download(&url, &sha_url, bytes, &tx, &ctx);
            let _ = tx.send(Msg::File(r));
            ctx.request_repaint();
        });
    }

    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Checked(Ok(rel)) => {
                    self.status = if is_newer(&rel.version, version_name()) {
                        if std::mem::take(&mut self.quiet) {
                            self.fresh = Some(rel.version.clone());
                        }
                        Status::Available { version: rel.version, url: rel.url, sha_url: rel.sha_url, bytes: rel.bytes, notes: rel.notes }
                    } else {
                        Status::Current
                    };
                    self.quiet = false;
                }
                // A launch check that fails (offline, rate limited) leaves Settings as if unchecked.
                Msg::Checked(Err(e)) => {
                    self.status = if std::mem::take(&mut self.quiet) { Status::Idle } else { Status::Failed(e) };
                }
                Msg::Progress { got, total } => {
                    if let Status::Downloading { version, .. } = &self.status {
                        let version = version.clone();
                        self.status = Status::Downloading { version, got, total };
                    }
                }
                Msg::File(Ok(path)) => {
                    let r = crate::platform::install_apk(&path);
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
    let resp = ureq::get(API)
        .header("User-Agent", format!("LumenTV/{}", version_name()))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(http_err)?;
    let mut body = String::new();
    resp.into_body().into_reader().take(1_000_000).read_to_string(&mut body).map_err(|e| e.to_string())?;
    release_from_json(&body)
}

pub fn release_from_json(body: &str) -> Result<Release, String> {
    let gh: GhRelease = serde_json::from_str(body).map_err(|_| "GitHub sent an unexpected response.".to_string())?;
    let apk = gh
        .assets
        .iter()
        .find(|a| a.name == "LumenTV.apk")
        .or_else(|| gh.assets.iter().find(|a| a.name.ends_with(".apk")))
        .ok_or_else(|| "The latest release has no APK.".to_string())?;
    let sha_name = format!("{}.sha256", apk.name);
    let sha = gh.assets.iter().find(|a| a.name == sha_name).ok_or_else(|| "The latest release has no checksum.".to_string())?;
    if !allowed_asset_url(&apk.browser_download_url) || !allowed_asset_url(&sha.browser_download_url) {
        return Err("The release file is not on this project's GitHub releases.".into());
    }
    if apk.size > MAX_BYTES {
        return Err("The published update is unreasonably large.".into());
    }
    let version = gh.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    if version.is_empty() {
        return Err("The release has no version.".into());
    }
    let notes = release_notes(gh.body.as_deref().unwrap_or(""));
    Ok(Release { version, url: apk.browser_download_url.clone(), sha_url: sha.browser_download_url.clone(), bytes: apk.size, notes })
}

/// Release text fit for the TV: Markdown headings and bullets turned into plain lines, blank
/// runs collapsed, at most `NOTES_LINES` lines.
const NOTES_LINES: usize = 12;
fn release_notes(body: &str) -> String {
    let mut out: Vec<String> = vec![];
    for line in body.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let l = l.trim_start_matches('#').trim();
        let l = match l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            Some(rest) => format!("• {}", rest.trim()),
            None => l.to_string(),
        };
        out.push(l.replace('`', ""));
        if out.len() == NOTES_LINES {
            out.push("…".into());
            break;
        }
    }
    out.join("\n")
}

fn allowed_asset_url(url: &str) -> bool {
    url.starts_with(ASSET_PREFIX) && !url.contains("..") && !url.contains('@') && !url.contains('\\')
}

fn trusted_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host == "github.com" || host.ends_with(".githubusercontent.com")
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

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(180))).build().into()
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
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        // Also older naming (`LumenTV-1.2.apk` and the like) if any was ever left behind.
        let ours = name == UPDATE_FILE || name == PARTIAL_FILE || (name.starts_with("LumenTV") && (name.ends_with(".apk") || name.ends_with(".apk.partial")));
        if ours && e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn download(url: &str, sha_url: &str, bytes: u64, tx: &Sender<Msg>, ctx: &eframe::egui::Context) -> Result<PathBuf, String> {
    let dir = crate::platform::cache_dir().ok_or_else(|| "No cache folder on this device.".to_string())?;
    clear_downloads_in(&dir);
    let r = download_to(&dir, url, sha_url, bytes, tx, ctx);
    if r.is_err() {
        clear_downloads_in(&dir);
    }
    r
}

fn download_to(dir: &std::path::Path, url: &str, sha_url: &str, bytes: u64, tx: &Sender<Msg>, ctx: &eframe::egui::Context) -> Result<PathBuf, String> {
    let http = agent();
    let expect = parse_sha(&get_text(&http, sha_url)?)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let dest = dir.join(UPDATE_FILE);
    let partial = dir.join(PARTIAL_FILE);
    let total = if bytes == 0 { MAX_BYTES } else { bytes.min(MAX_BYTES) };
    let mut file = std::fs::File::create(&partial).map_err(|e| format!("Could not save the update: {e}"))?;
    let resp = http
        .get(url)
        .header("User-Agent", format!("LumenTV/{}", version_name()))
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(http_err)?;
    let final_url = { use ureq::ResponseExt; resp.get_uri().to_string() };
    if !trusted_host(&final_url) {
        return Err("The download was redirected away from GitHub.".into());
    }
    let mut reader = resp.into_body().into_reader().take(MAX_BYTES + 1);
    let mut hasher = Sha256::new();
    let mut got = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Download stopped: {e}"))?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > MAX_BYTES {
            let _ = std::fs::remove_file(&partial);
            return Err("The download was larger than an app update.".into());
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| format!("Could not save the update: {e}"))?;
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

fn get_text(http: &ureq::Agent, url: &str) -> Result<String, String> {
    let resp = http.get(url)
        .header("User-Agent", format!("LumenTV/{}", version_name()))
        .header("Accept", "text/plain")
        .call()
        .map_err(http_err)?;
    let final_url = { use ureq::ResponseExt; resp.get_uri().to_string() };
    if !trusted_host(&final_url) {
        return Err("The checksum was redirected away from GitHub.".into());
    }
    let mut body = String::new();
    resp.into_body().into_reader().take(256).read_to_string(&mut body).map_err(|e| e.to_string())?;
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

    #[test]
    fn version_comes_from_the_manifest() {
        assert_eq!(version_name(), "2.3.2");
        assert_eq!(version_code(), 18);
        assert!(is_newer(version_name(), "2.3.1"));
    }

    #[test]
    fn newer_compares_numbers() {
        assert!(is_newer("v1.2", "1.1"));
        assert!(is_newer("1.10", "1.9"));
        assert!(!is_newer("v1.1", "1.1.0"));
        assert!(!is_newer("v1.0", "1.1"));
    }

    #[test]
    fn parses_a_release_and_rejects_a_foreign_url() {
        let ok = r#"{"tag_name":"v1.2","assets":[
            {"name":"LumenTV.apk","browser_download_url":"https://github.com/MrMooreUK/lumen-tv/releases/download/v1.2/LumenTV.apk","size":12},
            {"name":"LumenTV.apk.sha256","browser_download_url":"https://github.com/MrMooreUK/lumen-tv/releases/download/v1.2/LumenTV.apk.sha256","size":64}
        ]}"#;
        let rel = release_from_json(ok).unwrap();
        assert_eq!(rel.version, "1.2");
        assert!(is_newer(&rel.version, "1.1"));
        let bad = ok.replace("github.com/MrMooreUK/lumen-tv", "github.com/other/lumen-tv");
        assert!(release_from_json(&bad).is_err());
        assert!(parse_sha("ABCDEF0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789  LumenTV.apk").is_ok());
        assert!(parse_sha("nope").is_err());
    }

    #[test]
    fn launch_check_announces_once_and_fails_quietly() {
        let ctx = eframe::egui::Context::default();
        let rel = |v: &str| Release { version: v.into(), url: String::new(), sha_url: String::new(), bytes: 1, notes: String::new() };

        let mut u = Update::default();
        u.quiet = true;
        u.status = Status::Checking;
        u.tx.send(Msg::Checked(Ok(rel("999.0")))).unwrap();
        u.poll(&ctx);
        assert!(matches!(u.status, Status::Available { .. }));
        assert_eq!(u.take_announcement().as_deref(), Some("999.0"));
        assert_eq!(u.take_announcement(), None);

        let mut u = Update::default();
        u.quiet = true;
        u.status = Status::Checking;
        u.tx.send(Msg::Checked(Err("offline".into()))).unwrap();
        u.poll(&ctx);
        assert!(matches!(u.status, Status::Idle));
        assert_eq!(u.take_announcement(), None);

        // A check from Settings shows its error and is never announced as a pop-up.
        let mut u = Update::default();
        u.status = Status::Checking;
        u.tx.send(Msg::Checked(Ok(rel("999.0")))).unwrap();
        u.poll(&ctx);
        assert_eq!(u.take_announcement(), None);
    }

    #[test]
    fn clearing_downloads_removes_only_update_files() {
        let d = std::env::temp_dir().join(format!("lumen-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("art")).unwrap();
        for f in [UPDATE_FILE, PARTIAL_FILE, "LumenTV-2.1.apk", "art/poster", "keep.txt"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        clear_downloads_in(&d);
        let mut left: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, vec!["art".to_string(), "keep.txt".to_string()]);
        assert!(d.join("art/poster").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn release_notes_become_plain_lines() {
        let n = release_notes("## Added\n\n- Skip this version\n* `Faster` posters\n\nPlain text");
        assert_eq!(n, "Added\n• Skip this version\n• Faster posters\nPlain text");
        let long: String = (0..30).map(|i| format!("- line {i}\n")).collect();
        assert_eq!(release_notes(&long).lines().count(), NOTES_LINES + 1);
        assert_eq!(release_notes(""), "");
    }
}
