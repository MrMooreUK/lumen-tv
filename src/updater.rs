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
}

#[derive(Clone, Debug)]
pub enum Status {
    Idle,
    Checking,
    Current,
    Available { version: String, url: String, sha_url: String, bytes: u64 },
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
}

impl Default for Update {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Update { status: Status::Idle, tx, rx }
    }
}

impl Update {
    fn busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Downloading { .. })
    }

    pub fn check(&mut self, ctx: &eframe::egui::Context) {
        if self.busy() {
            return;
        }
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
        let Status::Available { version, url, sha_url, bytes } = self.status.clone() else { return };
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
                        Status::Available { version: rel.version, url: rel.url, sha_url: rel.sha_url, bytes: rel.bytes }
                    } else {
                        Status::Current
                    };
                }
                Msg::Checked(Err(e)) => self.status = Status::Failed(e),
                Msg::Progress { got, total } => {
                    if let Status::Downloading { version, .. } = &self.status {
                        let version = version.clone();
                        self.status = Status::Downloading { version, got, total };
                    }
                }
                Msg::File(Ok(path)) => match crate::platform::install_apk(&path) {
                    Ok(()) => self.status = Status::Installing,
                    Err(e) => self.status = Status::Failed(e),
                },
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
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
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
    Ok(Release { version, url: apk.browser_download_url.clone(), sha_url: sha.browser_download_url.clone(), bytes: apk.size })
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

fn download(url: &str, sha_url: &str, bytes: u64, tx: &Sender<Msg>, ctx: &eframe::egui::Context) -> Result<PathBuf, String> {
    let http = agent();
    let expect = parse_sha(&get_text(&http, sha_url)?)?;
    let dir = crate::platform::cache_dir().ok_or_else(|| "No cache folder on this device.".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("LumenTV-update.apk");
    let partial = dir.join("LumenTV-update.apk.partial");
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
        assert_eq!(version_name(), "1.7");
        assert_eq!(version_code(), 8);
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
}
