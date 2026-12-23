//! Playback and recording.
//!
//! Streams normally play in the built-in player (video.rs, player_ui.rs). This file also keeps the
//! optional hand-off to another player app on the TV (the original's "Use external player"): the
//! app is opened directly (no "Open with" chooser) and told the stream type up front.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Settings → Player choices (index stored in `Settings::player`). 0 is the built-in player
/// (src/video.rs); the rest hand the stream to another app on the TV.
pub const PLAYERS: [&str; 5] = [
    "Built-in player (fastest)",
    "Just Player",
    "MX Player",
    "VLC",
    "Ask every time",
];

/// Android package names, in the order "Automatic" tries them: Just Player (ExoPlayer, quickest to
/// start HLS/TS), MX Player, VLC.
pub const PACKAGES: [&[&str]; 3] = [
    &["com.brouken.player"],
    &["com.mxtech.videoplayer.ad", "com.mxtech.videoplayer.pro"],
    &["org.videolan.vlc"],
];

/// Which player apps to try, in order, for a Settings → Player choice. Empty = let the TV ask.
pub fn candidates(choice: usize) -> Vec<&'static str> {
    match choice {
        1..=3 => PACKAGES[choice - 1].to_vec(),
        4 => vec![],
        _ => PACKAGES.iter().flat_map(|p| p.iter().copied()).collect(),
    }
}

/// Stream type from the address, so the player can pick its decoder without probing.
pub fn mime_for(url: &str) -> &'static str {
    let lower = url.to_ascii_lowercase();
    let scheme = lower.split("://").next().unwrap_or("");
    if scheme == "rtsp" || scheme == "rtsps" {
        return "application/x-rtsp";
    }
    if scheme == "udp" || scheme == "rtp" {
        return "video/mp2t";
    }
    let path = lower.split(['?', '#']).next().unwrap_or(&lower);
    if path.ends_with(".m3u8") || path.contains("/hls/") {
        "application/x-mpegURL"
    } else if path.ends_with(".mpd") {
        "application/dash+xml"
    } else if path.ends_with(".ism") || path.ends_with(".isml") || path.contains(".ism/manifest") {
        "application/vnd.ms-sstr+xml"
    } else if path.ends_with(".ts")
        || path.ends_with(".m2ts")
        || path.ends_with(".mts")
        || path.contains("/live/")
    {
        "video/mp2t"
    } else if path.ends_with(".mp4") || path.ends_with(".m4v") || path.ends_with(".mov") {
        "video/mp4"
    } else if path.ends_with(".mkv") {
        "video/x-matroska"
    } else if path.ends_with(".webm") {
        "video/webm"
    } else if path.ends_with(".avi") {
        "video/x-msvideo"
    } else if path.ends_with(".flv") {
        "video/x-flv"
    } else if path.ends_with(".mp3") {
        "audio/mpeg"
    } else if path.ends_with(".aac") {
        "audio/aac"
    } else {
        "video/*"
    }
}

/// Open the stream in the TV's player app. Returns the name of the app used.
pub fn play(url: &str, title: &str, ua: Option<&str>, choice: usize) -> Result<String, String> {
    crate::platform::open_video(
        url,
        title,
        ua,
        mime_for(url),
        &candidates(choice),
        matches!(choice, 0 | 4),
    )
}

pub struct RecHandle {
    pub stop: Arc<AtomicBool>,
    pub bytes: Arc<AtomicU64>,
    pub done: Arc<AtomicBool>,
    pub error: Arc<std::sync::Mutex<Option<String>>>,
}

/// Most bytes a single recording may write, including a file resumed after the app restarts.
/// About 2 to 4 hours of a typical IPTV stream (4-8 Mbps), or about an hour of a high-bitrate
/// HD stream. Many Android TVs and USB sticks are 16-32 GB and already hold the system and
/// apps, so 8 GB leaves room and stops one long recording from filling the volume. There is
/// no free-space check: the standard library has no portable one, and the cap is the bound.
pub const RECORD_MAX: u64 = 8 << 30;

pub(crate) fn record_cap_message(cap: u64) -> String {
    format!("Stopped at {} GB; the file can be played", cap >> 30)
}

fn hls_read_err(e: std::io::Error) -> String {
    if e.to_string().contains("larger than the limit") {
        format!(
            "The stream playlist is larger than {} MB",
            crate::loader::HLS_MAX >> 20
        )
    } else {
        e.to_string()
    }
}

/// Write `data` until `cap` (counting bytes already in the file). Errors when the cap is hit;
/// any bytes up to the cap are kept, so the partial file can be played.
fn write_capped(
    f: &mut impl Write,
    data: &[u8],
    bytes: &AtomicU64,
    cap: u64,
) -> Result<(), String> {
    let used = bytes.load(Ordering::Relaxed);
    if used >= cap {
        return Err(record_cap_message(cap));
    }
    if data.is_empty() {
        return Ok(());
    }
    let room = cap - used;
    let n = (data.len() as u64).min(room) as usize;
    f.write_all(&data[..n]).map_err(|e| e.to_string())?;
    bytes.fetch_add(n as u64, Ordering::Relaxed);
    if n < data.len() {
        return Err(record_cap_message(cap));
    }
    Ok(())
}

/// Close the recording file the way a normal stop does: flush what was written, then drop it.
fn finalise(mut f: std::fs::File) -> Result<(), String> {
    f.flush().map_err(|e| e.to_string())
}

/// Copy a live stream (direct TS / HTTP) to `file` until `stop_at` or until stopped.
pub fn record(url: String, file: String, stop_at: i64, ua: String) -> RecHandle {
    let h = RecHandle {
        stop: Arc::new(AtomicBool::new(false)),
        bytes: Arc::new(AtomicU64::new(0)),
        done: Arc::new(AtomicBool::new(false)),
        error: Arc::new(std::sync::Mutex::new(None)),
    };
    record_with_cap(h, url, file, stop_at, ua, RECORD_MAX)
}

fn record_with_cap(
    h: RecHandle,
    url: String,
    file: String,
    stop_at: i64,
    ua: String,
    cap: u64,
) -> RecHandle {
    let (stop, bytes, done, err) = (
        h.stop.clone(),
        h.bytes.clone(),
        h.done.clone(),
        h.error.clone(),
    );
    std::thread::spawn(move || {
        let ua = if ua.is_empty() {
            "LumenTV/1.0".to_string()
        } else {
            ua
        };
        let stopped = || stop.load(Ordering::Relaxed) || chrono::Utc::now().timestamp() >= stop_at;
        // Live streams drop now and then. Reconnect and keep appending to the same file until the
        // programme ends or the recording is stopped, instead of ending at the first hiccup.
        let mut last_err: Option<String> = None;
        while !stopped() {
            match record_once(&url, &file, stop_at, &ua, &stop, &bytes, cap) {
                Ok(Ended::Finished) => {
                    last_err = None;
                    break;
                }
                Ok(Ended::Capped) => {
                    // The size cap is final: reconnecting would only hit it again.
                    last_err = Some(record_cap_message(cap));
                    break;
                }
                Ok(Ended::Dropped) => {}
                Err(e) if e == ENCRYPTED => {
                    // Trying again cannot help.
                    last_err = Some(e);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
            // Wait a moment before trying again (still answering the stop button).
            let until = std::time::Instant::now() + RECONNECT_WAIT;
            while std::time::Instant::now() < until && !stopped() {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
        if let Some(e) = last_err {
            // Shown in the recordings list and kept in the saved state, so no logins in it.
            *err.lock().unwrap() = Some(crate::redact::redact_urls(&e));
        }
        done.store(true, Ordering::Relaxed);
    });
    h
}

const ENCRYPTED: &str = "This channel is encrypted and can't be recorded";

/// Pause between attempts when a recorded stream drops.
const RECONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Why one connection of a recording ended.
enum Ended {
    /// The programme ended, the user stopped it, or the stream said it was complete.
    Finished,
    /// The connection closed early: try again.
    Dropped,
    /// The file reached the size cap. Not retried: the recording ends here.
    Capped,
}

/// One connection's worth of recording, appended to `file`.
fn record_once(
    url: &str,
    file: &str,
    stop_at: i64,
    ua: &str,
    stop: &AtomicBool,
    bytes: &AtomicU64,
    cap: u64,
) -> Result<Ended, String> {
    let stopped = || stop.load(Ordering::Relaxed) || chrono::Utc::now().timestamp() >= stop_at;
    if let Some(p) = Path::new(file).parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let resp = crate::loader::http()
        .get(url)
        .header("User-Agent", ua)
        .call()
        .map_err(|e| e.to_string())?;
    let base = {
        use ureq::ResponseExt;
        resp.get_uri().to_string()
    };
    let ctype = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut body = resp.into_body().into_reader();
    // Append, so a recording resumed after a drop or an app restart keeps what it already has.
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .map_err(|e| e.to_string())?;
    bytes.store(
        f.metadata().map(|m| m.len()).unwrap_or(0),
        Ordering::Relaxed,
    );
    if bytes.load(Ordering::Relaxed) >= cap {
        finalise(f)?;
        return Ok(Ended::Capped);
    }
    let mut buf = vec![0u8; 1 << 16];
    // HLS (most IPTV services): the address is a playlist of short video pieces, so
    // follow it and join the pieces into one file. Capped counts the first chunk too,
    // and errors instead of silently cutting a huge playlist short.
    let mut playlist = crate::loader::Capped::new(&mut body, crate::loader::HLS_MAX);
    let first = playlist.read(&mut buf).map_err(hls_read_err)?;
    if ctype.contains("mpegurl") || buf[..first].starts_with(b"#EXTM3U") {
        let mut text = buf[..first].to_vec();
        playlist.read_to_end(&mut text).map_err(hls_read_err)?;
        drop(playlist);
        let text = String::from_utf8_lossy(&text).into_owned();
        let res = record_hls(text, base, &mut f, stop_at, ua, stop, bytes, cap);
        // record_hls returns when stopped, at the end time, at the end of a finished stream,
        // or when the size cap is reached.
        finalise(f)?;
        return res;
    }
    drop(playlist);
    if first == 0 {
        return Err("The stream sent no data".into());
    }
    if let Err(e) = write_capped(&mut f, &buf[..first], bytes, cap) {
        if e == record_cap_message(cap) {
            finalise(f)?;
            return Ok(Ended::Capped);
        }
        return Err(e);
    }
    loop {
        if stopped() {
            finalise(f)?;
            return Ok(Ended::Finished);
        }
        let n = match body.read(&mut buf) {
            Ok(n) => n,
            // A read error mid-programme is a dropped connection, not the end of the recording.
            Err(_) => return Ok(Ended::Dropped),
        };
        if n == 0 {
            return Ok(Ended::Dropped);
        }
        if let Err(e) = write_capped(&mut f, &buf[..n], bytes, cap) {
            if e == record_cap_message(cap) {
                finalise(f)?;
                return Ok(Ended::Capped);
            }
            return Err(e);
        }
    }
}

/// Resolve a playlist entry against the playlist's own address.
fn join(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let b = base.split(['?', '#']).next().unwrap_or(base);
    if let Some(r) = rel.strip_prefix("//") {
        return format!("{}//{}", b.split("//").next().unwrap_or("http:"), r);
    }
    if rel.starts_with('/') {
        let after = b.find("//").map(|i| i + 2).unwrap_or(0);
        let host_end = b[after..].find('/').map(|i| after + i).unwrap_or(b.len());
        return format!("{}{}", &b[..host_end], rel);
    }
    match b.rfind('/') {
        Some(i) => format!("{}{}", &b[..=i], rel),
        None => rel.to_string(),
    }
}

fn fetch_text(url: &str, ua: &str) -> Result<(String, String), String> {
    let resp = crate::loader::http()
        .get(url)
        .header("User-Agent", ua)
        .call()
        .map_err(|e| e.to_string())?;
    let base = {
        use ureq::ResponseExt;
        resp.get_uri().to_string()
    };
    let text = resp
        .into_body()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok((text, base))
}

/// Record an HLS stream: pick the best quality, then keep fetching the playlist and appending
/// each new piece until `stop_at`, the stop button, or the end of the stream.
#[allow(clippy::too_many_arguments)] // one recording job, split further would only add a struct
fn record_hls(
    mut text: String,
    mut base: String,
    f: &mut std::fs::File,
    stop_at: i64,
    ua: &str,
    stop: &AtomicBool,
    bytes: &AtomicU64,
    cap: u64,
) -> Result<Ended, String> {
    let stopped = || stop.load(Ordering::Relaxed) || chrono::Utc::now().timestamp() >= stop_at;
    if text.contains("#EXT-X-STREAM-INF") {
        let mut best: Option<(u64, String)> = None;
        let mut bw = 0u64;
        for l in text.lines().map(str::trim) {
            if let Some(a) = l.strip_prefix("#EXT-X-STREAM-INF:") {
                bw = a
                    .split(',')
                    .find_map(|kv| kv.trim().strip_prefix("BANDWIDTH="))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
            } else if !l.is_empty() && !l.starts_with('#') && best.as_ref().is_none_or(|b| bw > b.0)
            {
                best = Some((bw, l.to_string()));
            }
        }
        let (_, v) = best.ok_or("Empty stream playlist")?;
        (text, base) = fetch_text(&join(&base, &v), ua)?;
    }
    if text.contains("#EXT-X-KEY:METHOD=AES") || text.contains("#EXT-X-KEY:METHOD=SAMPLE") {
        return Err(ENCRYPTED.into());
    }
    let mut prev: std::collections::HashSet<String> = Default::default();
    let mut wrote_map = false;
    loop {
        let target = text
            .lines()
            .find_map(|l| l.strip_prefix("#EXT-X-TARGETDURATION:"))
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(6.0);
        let (map, segs) = pieces(&text, &base);
        if !wrote_map {
            // fMP4 streams start with an init piece.
            if let Some(m) = &map {
                match fetch_piece(m, f, ua, &stopped, bytes, cap)? {
                    PieceEnd::Stopped => return Ok(Ended::Finished),
                    PieceEnd::Capped => return Ok(Ended::Capped),
                    PieceEnd::Wrote => {}
                }
            }
            wrote_map = true;
        }
        for s in segs.iter().filter(|s| !prev.contains(&s.key())) {
            // A piece that fails to download is skipped (as a player would), not fatal.
            // The size cap is not a download failure, so it is not skipped.
            match fetch_piece(s, f, ua, &stopped, bytes, cap) {
                Ok(PieceEnd::Stopped) => return Ok(Ended::Finished),
                Ok(PieceEnd::Capped) => return Ok(Ended::Capped),
                _ => {}
            }
        }
        if text.contains("#EXT-X-ENDLIST") {
            return Ok(Ended::Finished);
        }
        prev = segs.iter().map(Piece::key).collect();
        // Wait about half a piece before asking for the playlist again.
        let until = std::time::Instant::now()
            + std::time::Duration::from_secs_f64((target / 2.0).clamp(1.0, 10.0));
        while std::time::Instant::now() < until {
            if stopped() {
                return Ok(Ended::Finished);
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        match fetch_text(&base, ua) {
            Ok((t, b)) => (text, base) = (t, b),
            Err(_) => std::thread::sleep(std::time::Duration::from_secs(2)),
        }
    }
}

/// One piece of an HLS stream: an address, optionally just a byte range of it.
struct Piece {
    url: String,
    range: Option<(u64, u64)>,
}

impl Piece {
    fn key(&self) -> String {
        match self.range {
            Some((n, o)) => format!("{}#{}-{}", self.url, o, n),
            None => self.url.clone(),
        }
    }
}

/// "len[@offset]"; without an offset the range follows the previous one in the same file.
fn byterange(
    v: &str,
    last_end: &std::collections::HashMap<String, u64>,
    url: &str,
) -> Option<(u64, u64)> {
    let v = v.trim().trim_matches('"');
    let (n, o) = match v.split_once('@') {
        Some((n, o)) => (n.trim().parse().ok()?, o.trim().parse().ok()?),
        None => (v.parse().ok()?, last_end.get(url).copied().unwrap_or(0)),
    };
    Some((n, o))
}

/// The init piece (fMP4) and media pieces listed in a media playlist.
fn pieces(text: &str, base: &str) -> (Option<Piece>, Vec<Piece>) {
    let mut map = None;
    let mut out = vec![];
    let mut pending: Option<String> = None;
    let mut last_end: std::collections::HashMap<String, u64> = Default::default();
    for l in text.lines().map(str::trim) {
        if let Some(a) = l.strip_prefix("#EXT-X-MAP:") {
            let attr = |k: &str| {
                a.split(&format!("{k}=\""))
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .map(str::to_string)
            };
            if let Some(u) = attr("URI") {
                let url = join(base, &u);
                let range = attr("BYTERANGE").and_then(|r| byterange(&r, &last_end, &url));
                map = Some(Piece { url, range });
            }
        } else if let Some(r) = l.strip_prefix("#EXT-X-BYTERANGE:") {
            pending = Some(r.to_string());
        } else if !l.is_empty() && !l.starts_with('#') {
            let url = join(base, l);
            let range = pending.take().and_then(|r| byterange(&r, &last_end, &url));
            if let Some((n, o)) = range {
                last_end.insert(url.clone(), o + n);
            }
            out.push(Piece { url, range });
        }
    }
    (map, out)
}

/// How writing one HLS piece ended.
enum PieceEnd {
    Wrote,
    /// Recording was stopped part-way.
    Stopped,
    /// The file reached the size cap.
    Capped,
}

/// Append one piece to the file.
fn fetch_piece(
    p: &Piece,
    f: &mut std::fs::File,
    ua: &str,
    stopped: &dyn Fn() -> bool,
    bytes: &AtomicU64,
    cap: u64,
) -> Result<PieceEnd, String> {
    if stopped() {
        return Ok(PieceEnd::Stopped);
    }
    let mut req = crate::loader::http().get(&p.url).header("User-Agent", ua);
    if let Some((n, o)) = p.range {
        req = req.header("Range", &format!("bytes={}-{}", o, o + n.max(1) - 1));
    }
    let resp = req.call().map_err(|e| e.to_string())?;
    // Never write more than the range, even if the server ignores it and sends the whole file.
    let ranged = resp.status().as_u16() == 206;
    let (skip, mut left) = match p.range {
        Some((n, o)) if !ranged => (o, n),
        Some((n, _)) => (0, n),
        None => (0, u64::MAX),
    };
    let mut r = resp.into_body().into_reader();
    if skip > 0 {
        std::io::copy(&mut (&mut r).take(skip), &mut std::io::sink()).map_err(|e| e.to_string())?;
    }
    let mut buf = vec![0u8; 1 << 16];
    while left > 0 {
        if stopped() {
            return Ok(PieceEnd::Stopped);
        }
        let want = buf.len().min(left.min(usize::MAX as u64) as usize);
        let n = r.read(&mut buf[..want]).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if let Err(e) = write_capped(f, &buf[..n], bytes, cap) {
            if e == record_cap_message(cap) {
                return Ok(PieceEnd::Capped);
            }
            return Err(e);
        }
        left -= n as u64;
    }
    Ok(PieceEnd::Wrote)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_types() {
        assert_eq!(mime_for("http://x/live/u/p/1.ts"), "video/mp2t");
        assert_eq!(
            mime_for("https://x/a/index.m3u8?token=1"),
            "application/x-mpegURL"
        );
        assert_eq!(mime_for("http://x/movie/u/p/9.mkv"), "video/x-matroska");
        assert_eq!(mime_for("http://x/stream"), "video/*");
        assert_eq!(mime_for("http://x/live/u/p/12"), "video/mp2t");
        assert_eq!(
            mime_for("https://x/manifest.mpd?t=1"),
            "application/dash+xml"
        );
        assert_eq!(mime_for("rtsp://cam/stream"), "application/x-rtsp");
        assert_eq!(mime_for("udp://@239.1.1.1:1234"), "video/mp2t");
        assert_eq!(mime_for("http://x/film.webm"), "video/webm");
        assert_eq!(candidates(3), vec!["org.videolan.vlc"]);
        assert!(candidates(4).is_empty());
        assert_eq!(candidates(0).len(), 4);
        assert_eq!(
            join("http://h:8/a/b/index.m3u8?t=1", "seg1.ts"),
            "http://h:8/a/b/seg1.ts"
        );
        assert_eq!(
            join("http://h:8/a/b/index.m3u8", "/x/seg1.ts"),
            "http://h:8/x/seg1.ts"
        );
        assert_eq!(join("https://h/a/i.m3u8", "//cdn/s.ts"), "https://cdn/s.ts");
        let pl = "#EXTM3U\n#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"721@0\"\n#EXTINF:6,\n#EXT-X-BYTERANGE:100@721\nmain.mp4\n#EXTINF:6,\n#EXT-X-BYTERANGE:50\nmain.mp4\n";
        let (m, p) = pieces(pl, "http://h/v/prog.m3u8");
        assert_eq!(m.unwrap().range, Some((721, 0)));
        assert_eq!(p[0].range, Some((100, 721)));
        assert_eq!(p[1].range, Some((50, 821)));
        assert_eq!(p[1].url, "http://h/v/main.mp4");
    }

    #[test]
    fn a_huge_hls_playlist_errors_instead_of_being_cut_short() {
        // Same pattern as record(): a first 64 KB read, then the rest, under one cap.
        let cap = 1000u64;
        let src = vec![b'a'; 2000];
        let mut body = src.as_slice();
        let mut r = crate::loader::Capped::new(&mut body, cap);
        let mut buf = vec![0u8; 64]; // smaller stand-in for the 64 KB first read
        let first = r.read(&mut buf).unwrap();
        assert_eq!(first, 64);
        let mut text = buf[..first].to_vec();
        let err = r.read_to_end(&mut text).unwrap_err();
        assert!(err.to_string().contains("larger than the limit"), "{err}");
        assert_eq!(text.len() as u64, cap);
        assert_eq!(
            hls_read_err(err),
            "The stream playlist is larger than 10 MB"
        );
    }

    #[test]
    fn a_recording_stops_at_the_size_cap_and_keeps_the_file() {
        let dir = std::env::temp_dir().join("lumen-tv-rec-cap");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("cap.ts");
        let _ = std::fs::remove_file(&path);
        let mut f = std::fs::File::create(&path).unwrap();
        let bytes = AtomicU64::new(0);
        let cap = 1000u64;
        write_capped(&mut f, &[1; 800], &bytes, cap).unwrap();
        let err = write_capped(&mut f, &[2; 300], &bytes, cap).unwrap_err();
        assert_eq!(err, record_cap_message(cap));
        assert_eq!(bytes.load(Ordering::Relaxed), cap);
        drop(f);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), cap);
        // A file already at the cap (a resume) does not grow.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        let bytes = AtomicU64::new(cap);
        assert!(write_capped(&mut f, &[3; 10], &bytes, cap).is_err());
        drop(f);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), cap);
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            record_cap_message(RECORD_MAX),
            "Stopped at 8 GB; the file can be played"
        );
        assert!(record_cap_message(RECORD_MAX).chars().count() <= 40);
    }

    #[test]
    fn recording_reconnects_after_the_stream_drops() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // First connection sends one chunk then hangs up mid-programme; the second sends another.
        std::thread::spawn(move || {
            for chunk in [b"FIRST-".as_slice(), b"SECOND".as_slice()] {
                let (mut c, _) = listener.accept().unwrap();
                let mut req = [0u8; 1024];
                let _ = c.read(&mut req);
                let _ = c.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nConnection: close\r\n\r\n",
                );
                let _ = c.write_all(chunk);
            }
        });
        let dir = std::env::temp_dir().join(format!("lumen-rec-{}", std::process::id()));
        let file = dir.join("rec.ts");
        let _ = std::fs::remove_file(&file);
        let stop_at = chrono::Utc::now().timestamp() + 30;
        let h = super::record(
            format!("http://127.0.0.1:{port}/live/1.ts"),
            file.to_string_lossy().into_owned(),
            stop_at,
            String::new(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while h.bytes.load(std::sync::atomic::Ordering::Relaxed) < 12
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        h.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        while !h.done.load(std::sync::atomic::Ordering::Relaxed)
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(std::fs::read(&file).unwrap(), b"FIRST-SECOND");
        assert!(
            h.done.load(std::sync::atomic::Ordering::Relaxed),
            "a stopped recording finishes"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Counts connections and answers each with `body`, then hangs up.
    fn counting_server(
        content_type: &'static str,
        body: Vec<u8>,
    ) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { break };
                h.fetch_add(1, Ordering::Relaxed);
                let mut req = [0u8; 1024];
                let _ = c.read(&mut req);
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n"
                );
                let _ = c.write_all(&body);
            }
        });
        (port, hits)
    }

    fn wait_done(h: &RecHandle) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !h.done.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(h.done.load(Ordering::Relaxed), "the recording finishes");
    }

    /// True if this process still has `path` open.
    fn still_open(path: &std::path::Path) -> bool {
        let want = std::fs::canonicalize(path).unwrap();
        std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| {
                std::fs::read_link(e.path())
                    .map(|p| p == want)
                    .unwrap_or(false)
            })
    }

    #[test]
    fn the_size_cap_ends_the_reconnect_loop_without_a_retry() {
        let cap = 100_000u64;
        let (port, hits) = counting_server("video/mp2t", vec![7u8; 150_000]);
        let dir = std::env::temp_dir().join(format!("lumen-rec-cap-{}", std::process::id()));
        let file = dir.join("cap.ts");
        let _ = std::fs::remove_file(&file);
        let stop_at = chrono::Utc::now().timestamp() + 60;
        let h = RecHandle {
            stop: Arc::new(AtomicBool::new(false)),
            bytes: Arc::new(AtomicU64::new(0)),
            done: Arc::new(AtomicBool::new(false)),
            error: Arc::new(std::sync::Mutex::new(None)),
        };
        let h = record_with_cap(
            h,
            format!("http://127.0.0.1:{port}/live/1.ts"),
            file.to_string_lossy().into_owned(),
            stop_at,
            String::new(),
            cap,
        );
        wait_done(&h);
        // Longer than the reconnect wait, so a retry would have connected again.
        std::thread::sleep(RECONNECT_WAIT + std::time::Duration::from_secs(1));
        assert_eq!(
            hits.load(Ordering::Relaxed),
            1,
            "the cap is not retried as a dropped connection"
        );
        assert_eq!(
            std::fs::metadata(&file).unwrap().len(),
            cap,
            "bytes up to the cap are kept"
        );
        assert_eq!(h.bytes.load(Ordering::Relaxed), cap);
        let msg = h.error.lock().unwrap().clone();
        assert_eq!(msg, Some(record_cap_message(cap)));
        assert!(matches!(
            crate::app::recording_finish(cap, msg),
            crate::store::RecState::Failed(_)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_recording_stopped_at_the_cap_is_closed_and_playable() {
        let cap = 100_000u64;
        let (port, _) = counting_server("video/mp2t", vec![9u8; 150_000]);
        let dir = std::env::temp_dir().join(format!("lumen-rec-cap-closed-{}", std::process::id()));
        let file = dir.join("cap.ts");
        let _ = std::fs::remove_file(&file);
        let stop_at = chrono::Utc::now().timestamp() + 60;
        let h = RecHandle {
            stop: Arc::new(AtomicBool::new(false)),
            bytes: Arc::new(AtomicU64::new(0)),
            done: Arc::new(AtomicBool::new(false)),
            error: Arc::new(std::sync::Mutex::new(None)),
        };
        let h = record_with_cap(
            h,
            format!("http://127.0.0.1:{port}/live/1.ts"),
            file.to_string_lossy().into_owned(),
            stop_at,
            String::new(),
            cap,
        );
        wait_done(&h);
        assert!(
            !still_open(&file),
            "the file is closed once the recording is done"
        );
        let data = std::fs::read(&file).unwrap();
        assert_eq!(data.len() as u64, cap);
        assert!(data.iter().all(|&b| b == 9), "what was written is intact");
        let msg = h.error.lock().unwrap().clone().unwrap();
        let state = crate::app::recording_finish(data.len() as u64, Some(msg));
        assert!(
            crate::app::App::can_play_recording(&state, data.len() as u64),
            "the partial file can still be played"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn an_hls_recording_stops_at_the_cap_without_a_retry() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let playlists = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pl = playlists.clone();
        std::thread::spawn(move || {
            for c in listener.incoming() {
                let Ok(mut c) = c else { break };
                let mut req = [0u8; 1024];
                let n = c.read(&mut req).unwrap_or(0);
                let req = String::from_utf8_lossy(&req[..n]).into_owned();
                if req.starts_with("GET /live/seg") {
                    let _ = c.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nConnection: close\r\n\r\n",
                    );
                    let _ = c.write_all(&vec![5u8; 30_000]);
                } else {
                    let k = pl.fetch_add(1, Ordering::Relaxed);
                    // A live playlist with no ENDLIST, with one new piece each time it is asked for.
                    let body = format!(
                        "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXT-X-MEDIA-SEQUENCE:{k}\n#EXTINF:2,\nseg{k}.ts\n"
                    );
                    let _ = write!(
                        c,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nConnection: close\r\n\r\n{body}"
                    );
                }
            }
        });
        let cap = 50_000u64;
        let dir = std::env::temp_dir().join(format!("lumen-rec-hls-cap-{}", std::process::id()));
        let file = dir.join("cap.ts");
        let _ = std::fs::remove_file(&file);
        let stop_at = chrono::Utc::now().timestamp() + 60;
        let h = RecHandle {
            stop: Arc::new(AtomicBool::new(false)),
            bytes: Arc::new(AtomicU64::new(0)),
            done: Arc::new(AtomicBool::new(false)),
            error: Arc::new(std::sync::Mutex::new(None)),
        };
        let h = record_with_cap(
            h,
            format!("http://127.0.0.1:{port}/live/index.m3u8"),
            file.to_string_lossy().into_owned(),
            stop_at,
            String::new(),
            cap,
        );
        wait_done(&h);
        let asked = playlists.load(Ordering::Relaxed);
        std::thread::sleep(RECONNECT_WAIT + std::time::Duration::from_secs(1));
        assert_eq!(
            playlists.load(Ordering::Relaxed),
            asked,
            "the cap is not retried"
        );
        assert_eq!(std::fs::metadata(&file).unwrap().len(), cap);
        assert!(
            !still_open(&file),
            "the file is closed once the recording is done"
        );
        assert_eq!(
            h.error.lock().unwrap().clone(),
            Some(record_cap_message(cap))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
