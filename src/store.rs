//! Saved state: playlists, EPG sources, settings, favourites, history, reminders, recordings.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub enum SourceKind {
    #[default]
    M3u,
    Xtream,
    /// MAG / Ministra portal. `location` is the portal address, `username` is the MAC.
    Stalker,
}

/// Per-playlist catch-up type: the four choices of the picker in classes3.dex `ʾʽ.ˋ`
/// (jadx p081.C3112): typeNone, typeAuto, typeXtreamCodes, typeFlussonic.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
pub enum CatchupType {
    None,
    #[default]
    Auto,
    XtreamCodes,
    Flussonic,
}

pub const CATCHUP_TYPES: [(CatchupType, &str); 4] = [
    (CatchupType::None, "None"),
    (CatchupType::Auto, "Auto"),
    (CatchupType::XtreamCodes, "Xtream Codes"),
    (CatchupType::Flussonic, "Flussonic"),
];

/// Guide address for an Xtream-style playlist link: cut everything from "&type=" and swap
/// "get.php?" for "xmltv.php?" — the rule in classes3.dex `ʾˋ.ʻ` case 7 (jadx p079.C3048, lines 389-403).
pub fn xtream_epg_from_playlist(url: &str) -> Option<String> {
    if !url.contains("get.php?") {
        return None;
    }
    let cut = match url.find("&type=") {
        Some(i) => &url[..i],
        None => url,
    };
    Some(cut.replacen("get.php?", "xmltv.php?", 1))
}

// Every saved type fills missing fields with defaults, so a file written by an older or newer
// version still loads instead of counting as damaged.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlaylistSource {
    pub id: u64,
    pub name: String,
    pub kind: SourceKind,
    /// URL or local file path for M3U; server address for Xtream.
    pub location: String,
    pub username: String,
    pub password: String,
    pub enabled: bool,
    pub epg: Vec<String>,
    #[serde(default)]
    pub catchup: CatchupType,
}

impl PlaylistSource {
    pub fn playlist_url(&self) -> String {
        match self.kind {
            SourceKind::M3u | SourceKind::Stalker => self.location.clone(),
            // The login is percent-encoded: a password with "&", "#", "+" or a space would
            // otherwise cut the link short or be read as another parameter by the server.
            SourceKind::Xtream => format!(
                "{}/get.php?username={}&password={}&type=m3u_plus&output=ts",
                self.location.trim().trim_end_matches('/'),
                crate::xtream::enc(&self.username),
                crate::xtream::enc(&self.password)
            ),
        }
    }
    pub fn epg_urls(&self) -> Vec<String> {
        let mut v = self.epg.clone();
        if let Some(u) = xtream_epg_from_playlist(&self.playlist_url())
            && !v.contains(&u)
        {
            v.push(u);
        }
        v
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Reminder {
    pub channel_key: String,
    pub channel_name: String,
    pub title: String,
    pub start: i64,
    pub stop: i64,
    pub fired: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub enum RecState {
    Scheduled,
    Recording,
    Done,
    Failed(String),
    /// Also what a state from a newer version reads as.
    #[default]
    #[serde(other)]
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Recording {
    pub id: u64,
    pub channel_key: String,
    pub channel_name: String,
    pub title: String,
    pub url: String,
    pub start: i64,
    pub stop: i64,
    pub file: String,
    pub state: RecState,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: usize,
    pub font_size: usize,
    pub show_numbers: bool,
    pub show_clock: bool,
    pub clock_pos: usize,
    pub dim_past: bool,
    pub show_progress: bool,
    pub show_favorites_cat: bool,
    pub show_all_cat: bool,
    pub epg_offset_min: i64,
    pub past_days: i64,
    pub player: usize,
    pub custom_player: String,
    pub user_agent: String,
    pub update_on_start: bool,
    pub remind_before_min: i64,
    /// A release the user chose to skip at the launch pop-up. Settings → General still offers it.
    pub skipped_update: String,
    /// Look for a new version in the background when the app starts (at most once a day).
    pub check_updates_on_start: bool,
    /// Stream info while watching: 0 off, 1 compact, 2 detailed (`stream_info::MODES`).
    pub stream_info: u8,
    /// When the last launch check got an answer from GitHub, unix seconds.
    pub last_update_check: i64,
    pub rec_before_min: i64,
    pub rec_after_min: i64,
    pub recordings_dir: String,
    pub recent_count: usize,
    pub pin: String,
    pub sort: usize,
    pub transparency: usize,
    pub epg_interval_h: i64,
    pub reminder_popup_s: i64,
    pub pin_mode: usize,
    /// "Panels timeout, sec": how long the info banner stays over the video.
    pub panel_timeout_s: i64,
    /// What Up / Down do while watching TV: index into `UP_DOWN_ACTIONS`.
    pub up_down: usize,
    /// Sleep timer. 0 = off, -1 = end of the current programme, otherwise minutes.
    pub sleep_min: i64,
    /// Default sound sync for a stream with no saved offset. Positive values play the sound later than the picture.
    pub audio_offset_ms: i64,
    /// 0 = device chip, then FFmpeg. 1 = device only. 2 = FFmpeg first.
    pub audio_decoder: usize,
    /// Send AC3, E-AC3 and DTS straight to the TV when it accepts them.
    pub audio_passthrough: bool,
    /// Switch the TV to the stream's refresh rate while watching (e.g. 50 Hz for 25 / 50 fps
    /// channels), so motion is even instead of juddering on a 60 Hz screen.
    pub match_frame_rate: bool,
    /// When an episode ends, play the next one after a short countdown ("Up next").
    pub autoplay_next: bool,
    /// Look up ratings on Wikidata for films and shows the provider gives none for.
    pub wikidata_ratings: bool,
    /// How the picture fills the screen: index into `video::PICTURE_SIZES`.
    pub picture_size: usize,
}

// Option lists exactly as the original's pickers build them (classes3.dex, jadx class in brackets).
/// "Past days to keep EPG": 1..=21 (`ʾˈ.ˆ` / p084.C3210).
pub const PAST_DAYS: std::ops::RangeInclusive<i64> = 1..=21;
/// "Recent channel count" (`ʽᐧ.ˋ` / p072.C2849).
pub const RECENT_COUNTS: [i64; 5] = [0, 5, 10, 15, 20];
/// "Remind before program start, min" (ReminderTimeOffsetFragment / p077.C3038).
pub const REMIND_BEFORE: [i64; 10] = [0, 1, 2, 3, 4, 5, 10, 15, 20, 30];
/// "Popup timeout, sec", 0 = None (p077.C3037).
pub const POPUP_TIMEOUTS: [i64; 7] = [0, 5, 10, 15, 20, 30, 60];
/// "Panels timeout, sec": 1..=10 then 15, 20, 25, 30 (p072.C2862, built as `listOf(1..10) + [15, 20, 25, 30]`).
pub const PANEL_TIMEOUTS: [i64; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 20, 25, 30];
/// Up / Down while watching, two of the original's remote-button actions (p067.C2714.m5414):
/// 3 / 4 "Turn on previous / next channel" and 11 / 12 "Show info panel for previous / next
/// channel" with "Press OK to turn on channel" (p083.C3193). The original never offers channel
/// actions for OK, hold OK or Back.
pub const UP_DOWN_ACTIONS: [&str; 2] = [
    "Turn on previous / next channel",
    "Show info panel for previous / next channel",
];
/// Sleep timer. -1 waits until the programme being watched ends.
pub const SLEEP_MINUTES: [i64; 8] = [0, 15, 30, 45, 60, 90, 120, -1];
pub const AUDIO_DECODERS: [&str; 3] = ["Device, then FFmpeg", "Device only", "FFmpeg first"];
/// Default sound sync choices in Settings, in milliseconds. A single stream can be nudged further.
pub const AUDIO_OFFSETS: [i64; 21] = [
    -500, -450, -400, -350, -300, -250, -200, -150, -100, -50, 0, 50, 100, 150, 200, 250, 300, 350,
    400, 450, 500,
];
/// How far one press moves a stream's sound sync.
pub const SYNC_STEP_MS: i64 = 50;
/// Furthest a single stream's sound can sit from its picture.
pub const SYNC_LIMIT_MS: i64 = 2_000;
const SYNC_KEEP: usize = 200;

/// One stream's saved sound sync. `ms` is absolute: 0 is kept, because the default may not be 0.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StreamSync {
    pub key: String,
    pub ms: i64,
}

/// Move a sync value by one press and stop at ±2 s.
pub fn nudge_sync(ms: i64, delta: i64) -> i64 {
    (ms + delta).clamp(-SYNC_LIMIT_MS, SYNC_LIMIT_MS)
}

/// Saved offset for `key`, or `default_ms` when this stream has none. Always inside ±2 s.
pub fn stream_sync_ms(rows: &[StreamSync], key: Option<&str>, default_ms: i64) -> i64 {
    let ms = match key {
        Some(k) if !k.is_empty() => rows
            .iter()
            .find(|r| r.key == k)
            .map(|r| r.ms)
            .unwrap_or(default_ms),
        _ => default_ms,
    };
    ms.clamp(-SYNC_LIMIT_MS, SYNC_LIMIT_MS)
}

/// Remember an absolute offset for this stream. Newest first, and only the last 200.
pub fn remember_sync(rows: &mut Vec<StreamSync>, key: &str, ms: i64) {
    if key.is_empty() {
        return;
    }
    let ms = ms.clamp(-SYNC_LIMIT_MS, SYNC_LIMIT_MS);
    rows.retain(|r| r.key != key);
    rows.insert(
        0,
        StreamSync {
            key: key.to_string(),
            ms,
        },
    );
    rows.truncate(SYNC_KEEP);
}

/// Drop this stream's offset so it follows the default again.
pub fn forget_sync(rows: &mut Vec<StreamSync>, key: &str) {
    rows.retain(|r| r.key != key);
}

/// Short line for the menu and the sync card.
pub fn sync_label(ms: i64) -> String {
    if ms == 0 {
        "in sync".into()
    } else if ms > 0 {
        format!("sound {ms} ms later")
    } else {
        format!("sound {} ms sooner", ms.abs())
    }
}

pub fn sleep_name(m: i64) -> String {
    match m {
        0 => "Off".into(),
        -1 => "End of programme".into(),
        n => format!("{n} min"),
    }
}

pub fn offset_name(ms: i64) -> String {
    if ms == 0 {
        "0".into()
    } else if ms > 0 {
        format!("+{ms} ms (sound later)")
    } else {
        format!("−{} ms (sound sooner)", ms.abs())
    }
}
/// "Start recording before / stop after, min" (p077.C3028).
pub const REC_OFFSETS: [i64; 10] = [0, 1, 2, 3, 4, 5, 10, 15, 20, 30];
/// "Update interval, hours", 0 = Manually (`ʾˆ.ᵎ` / p084.C3240).
pub const EPG_INTERVALS: [i64; 8] = [0, 2, 4, 8, 16, 24, 48, 72];
/// "Don't require PIN after unlocking" modes, ruled by `ʽʾ.ʻˋ.ˎ` (p056.C2302.m5147).
pub const PIN_MODES: [&str; 7] = [
    "Always require",
    "Until switching to not blocked channel",
    "Until next app start",
    "During 10 min",
    "During 30 min",
    "During 1 h",
    "During 2 h",
];
/// Channels sorting choices (`ʽʾ.ʻˋ` / p056.C2302.m5139).
pub const SORTS: [&str; 3] = ["By order in playlist", "By name", "By watch time"];
/// PIN dialog (`ʽʾ.ˉˉ` / p056.C2345): 4 digits, 5 wrong tries, then 60 s wait.
pub const PIN_DIGITS: usize = 4;
pub const PIN_TRIES: u32 = 5;
pub const PIN_LOCKOUT_S: f64 = 60.0;

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: crate::theme::DEFAULT_THEME,
            font_size: 1,
            show_numbers: true,
            show_clock: true,
            clock_pos: 1,
            dim_past: true,
            show_progress: true,
            show_favorites_cat: true,
            show_all_cat: true,
            epg_offset_min: 0,
            past_days: 1,
            player: 0,
            custom_player: String::new(),
            user_agent: String::new(),
            update_on_start: true,
            remind_before_min: 2,
            skipped_update: String::new(),
            check_updates_on_start: true,
            stream_info: 0,
            last_update_check: 0,
            rec_before_min: 0,
            rec_after_min: 0,
            recordings_dir: crate::platform::recordings_dir()
                .to_string_lossy()
                .into_owned(),
            recent_count: 10,
            pin: String::new(),
            sort: 0,
            transparency: 1,
            epg_interval_h: 24,
            reminder_popup_s: 0,
            pin_mode: 2,
            panel_timeout_s: 5,
            up_down: 0,
            sleep_min: 0,
            audio_offset_ms: 0,
            audio_decoder: 0,
            audio_passthrough: true,
            match_frame_rate: false,
            autoplay_next: true,
            wikidata_ratings: true,
            picture_size: 0,
        }
    }
}

/// A film or episode left in the middle. Live TV is never stored here (it has no length).
/// `key` is the channel key, or the stream address for catch-up and recordings.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WatchProgress {
    pub key: String,
    pub title: String,
    pub pos_ms: u64,
    pub dur_ms: u64,
    /// When it was saved, unix seconds. Newest first in `Saved::progress`.
    pub at: i64,
}

/// Ignore the first few seconds, and drop a title that was watched to the end.
pub const PROGRESS_MIN_MS: i64 = 15_000;

/// Position worth keeping, or nothing if it is too early, finished, or a live stream.
pub fn kept_position(pos_ms: i64, dur_ms: i64) -> Option<u64> {
    if dur_ms <= 0 || pos_ms < PROGRESS_MIN_MS {
        return None;
    }
    if pos_ms as f64 >= dur_ms as f64 * 0.95 {
        return None;
    }
    Some(pos_ms as u64)
}

/// A favourites list the user made and named (Favorites itself is `Saved::favorites`).
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct FavList {
    pub name: String,
    /// Channel keys, in the order shown.
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Saved {
    pub settings: Settings,
    pub playlists: Vec<PlaylistSource>,
    /// Channel keys, in the order shown in Favorites.
    pub favorites: Vec<String>,
    /// The user's own lists, shown under Favorites.
    pub fav_lists: Vec<FavList>,
    /// Playlist groups hidden from Live TV and the guide (their channels too), by name.
    pub hidden_groups: Vec<String>,
    /// Group names in the order chosen with Move. Groups not listed follow in playlist order.
    pub group_order: Vec<String>,
    pub history: Vec<String>,
    pub hidden: Vec<String>,
    pub blocked: Vec<String>,
    pub blocked_groups: Vec<String>,
    pub my_list: Vec<String>,
    /// Films and episodes saved to watch later (separate from My list).
    pub watch_later: Vec<String>,
    /// Films and episodes marked watched. Separate from a half-finished resume point.
    pub watched: Vec<String>,
    pub watch_seconds: Vec<(String, u64)>,
    pub reminders: Vec<Reminder>,
    pub recordings: Vec<Recording>,
    pub last_channel: Option<String>,
    pub next_id: u64,
    pub progress: Vec<WatchProgress>,
    /// Per-stream sound sync. Empty means every stream uses `settings.audio_offset_ms`.
    pub sync: Vec<StreamSync>,
}

pub fn dir() -> PathBuf {
    crate::platform::data_dir()
}

/// The saved state, plus a message when it could not be read as it was.
///
/// `save` keeps the previous good copy as `state.json.prev`, so a damaged or missing
/// `state.json` falls back to it. A file that does not parse is moved aside to
/// `state.json.bad-<unix time>` (never overwritten). A file that exists but cannot be opened
/// (a storage error, not damage) is left alone, and saving is switched off for this run so it
/// is not replaced by an empty state.
pub fn load() -> (Saved, Option<String>) {
    load_from(&dir())
}

static SAVE_BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

enum Read {
    Ok(Box<Saved>),
    Missing,
    Damaged,
    Unreadable(String),
}

fn read(path: &std::path::Path) -> Read {
    let mut last = String::new();
    // A storage error at boot can be brief: try three times.
    for attempt in 0..3 {
        match std::fs::read(path) {
            Ok(b) => {
                return serde_json::from_slice(&b).map_or(Read::Damaged, |s| Read::Ok(Box::new(s)));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
            Err(e) => last = e.to_string(),
        }
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    Read::Unreadable(last)
}

/// Move channel keys saved by older versions to today's form (`m3u::channel_key`).
pub fn migrate(mut s: Saved) -> Saved {
    use crate::m3u::migrate_key as m;
    fn list(v: &mut Vec<String>) {
        let mut seen = std::collections::HashSet::new();
        *v = std::mem::take(v)
            .into_iter()
            .map(|k| crate::m3u::migrate_key(&k))
            .filter(|k| seen.insert(k.clone()))
            .collect();
    }
    for v in [
        &mut s.favorites,
        &mut s.history,
        &mut s.hidden,
        &mut s.blocked,
        &mut s.my_list,
        &mut s.watch_later,
        &mut s.watched,
    ] {
        list(v);
    }
    for (k, _) in s.watch_seconds.iter_mut() {
        *k = m(k);
    }
    for r in s.reminders.iter_mut() {
        r.channel_key = m(&r.channel_key);
    }
    for r in s.recordings.iter_mut() {
        r.channel_key = m(&r.channel_key);
    }
    for p in s.progress.iter_mut() {
        p.key = m(&p.key);
    }
    for x in s.sync.iter_mut() {
        x.key = m(&x.key);
    }
    s.last_channel = s.last_channel.map(|k| m(&k));
    s
}

fn load_from(d: &std::path::Path) -> (Saved, Option<String>) {
    let (s, msg) = load_raw(d);
    (migrate(s), msg)
}

fn load_raw(d: &std::path::Path) -> (Saved, Option<String>) {
    let main = d.join("state.json");
    let prev = d.join("state.json.prev");
    let damaged = match read(&main) {
        Read::Ok(s) => return (*s, None),
        Read::Unreadable(e) => {
            SAVE_BLOCKED.store(true, std::sync::atomic::Ordering::Relaxed);
            return (
                Saved::default(),
                Some(format!(
                    "Saved playlists and settings could not be opened ({e}). They are left as they are, and changes are not saved until Lumen TV is restarted."
                )),
            );
        }
        Read::Missing => false,
        Read::Damaged => true,
    };
    let aside = if damaged {
        let bad = d.join(format!("state.json.bad-{}", chrono::Utc::now().timestamp()));
        std::fs::rename(&main, &bad)
            .ok()
            .and_then(|_| bad.file_name().map(|n| n.to_string_lossy().into_owned()))
    } else {
        None
    };
    match read(&prev) {
        Read::Ok(s) => {
            let msg = damaged.then(|| "Saved settings were damaged. The previous saved copy was restored; recent changes may be missing.".to_string());
            (*s, msg)
        }
        _ if !damaged => (Saved::default(), None),
        _ => {
            let kept = aside
                .map(|n| format!(" The old file is kept as {n}."))
                .unwrap_or_default();
            (
                Saved::default(),
                Some(format!(
                    "Saved playlists and settings were damaged. Starting fresh.{kept}"
                )),
            )
        }
    }
}

pub fn save(s: &Saved) {
    save_to(&dir(), s)
}

/// Each copy handed to the disk gets the next number. The disk never takes an older copy after
/// a newer one, so a slow background write can't undo a later save (such as the one at exit).
static SAVE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Held while writing, and remembers the newest copy written.
static SAVE_WRITE: std::sync::Mutex<u64> = std::sync::Mutex::new(0);

/// Save without holding up the caller. The file write and its flush to storage (which can take
/// a large fraction of a second on a TV) run on a background thread, so playback and scrolling
/// don't hitch. If saves pile up, only the newest is written.
pub fn save_in_background(s: &Saved) {
    type SaveJob = (u64, Vec<u8>);
    use std::sync::mpsc::{Sender, channel};
    static TX: std::sync::Mutex<Option<Sender<SaveJob>>> = std::sync::Mutex::new(None);
    if SAVE_BLOCKED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Ok(b) = serde_json::to_vec(s) else { return };
    let seq = SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let mut tx = TX.lock().unwrap();
    let tx = tx.get_or_insert_with(|| {
        let (tx, rx) = channel::<SaveJob>();
        std::thread::spawn(move || {
            while let Ok(mut job) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    job = newer;
                }
                write_bytes(&dir(), job.0, &job.1);
            }
        });
        tx
    });
    let _ = tx.send((seq, b));
}

fn save_to(d: &std::path::Path, s: &Saved) {
    if SAVE_BLOCKED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Ok(b) = serde_json::to_vec(s) else { return };
    let seq = SAVE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    write_bytes(d, seq, &b);
}

fn write_bytes(d: &std::path::Path, seq: u64, b: &[u8]) {
    use std::io::Write;
    let mut newest = SAVE_WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if seq < *newest {
        return;
    }
    *newest = seq;
    let _ = std::fs::create_dir_all(d);
    let tmp = d.join("state.json.tmp");
    let main = d.join("state.json");
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(b)?;
        f.sync_all()
    });
    if written.is_err() {
        return;
    }
    // Keep the last good copy, then put the new one in place. A crash between the two renames
    // leaves no state.json, and `load` falls back to state.json.prev.
    if main.exists() {
        let _ = std::fs::rename(&main, d.join("state.json.prev"));
    }
    let _ = std::fs::rename(tmp, main);
}

#[cfg(test)]
mod tests {
    #[test]
    fn xtream_guide_link_rule() {
        assert_eq!(
            super::xtream_epg_from_playlist(
                "http://h:8080/get.php?username=u&password=p&type=m3u_plus&output=ts"
            )
            .as_deref(),
            Some("http://h:8080/xmltv.php?username=u&password=p")
        );
        assert_eq!(super::xtream_epg_from_playlist("http://h/list.m3u"), None);
    }

    #[test]
    fn xtream_login_is_encoded_in_links() {
        let pl = super::PlaylistSource {
            id: 1,
            name: "X".into(),
            kind: super::SourceKind::Xtream,
            location: " http://h:8080/ ".into(),
            username: "me@home".into(),
            password: "p&x#1 +=".into(),
            enabled: true,
            epg: vec![],
            catchup: super::CatchupType::Auto,
        };
        assert_eq!(
            pl.playlist_url(),
            "http://h:8080/get.php?username=me%40home&password=p%26x%231%20%2B%3D&type=m3u_plus&output=ts"
        );
        assert_eq!(
            pl.epg_urls(),
            vec![
                "http://h:8080/xmltv.php?username=me%40home&password=p%26x%231%20%2B%3D"
                    .to_string()
            ]
        );
        // Plain logins are unchanged.
        let plain = super::PlaylistSource {
            username: "u".into(),
            password: "p".into(),
            location: "http://h".into(),
            ..pl
        };
        assert_eq!(
            plain.playlist_url(),
            "http://h/get.php?username=u&password=p&type=m3u_plus&output=ts"
        );
    }

    #[test]
    fn progress_keeps_the_middle_of_a_film() {
        assert_eq!(super::kept_position(0, 0), None);
        assert_eq!(super::kept_position(10_000, 3_600_000), None);
        assert_eq!(
            super::kept_position(30 * 60 * 1000, 2 * 3_600_000),
            Some(30 * 60 * 1000)
        );
        assert_eq!(super::kept_position(96 * 60 * 1000, 100 * 60 * 1000), None);
    }

    #[test]
    fn a_saved_sync_overrides_the_default_and_zero_is_kept() {
        let mut rows = Vec::new();
        assert_eq!(super::stream_sync_ms(&rows, Some("bbc"), 100), 100);
        super::remember_sync(&mut rows, "bbc", 0);
        assert_eq!(rows.len(), 1);
        assert_eq!(super::stream_sync_ms(&rows, Some("bbc"), 100), 0);
        super::remember_sync(&mut rows, "bbc", 250);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].ms, 250);
        super::forget_sync(&mut rows, "bbc");
        assert!(rows.is_empty());
        assert_eq!(super::stream_sync_ms(&rows, Some("bbc"), 100), 100);
        assert_eq!(super::stream_sync_ms(&rows, None, 100), 100);
    }

    #[test]
    fn nudge_stops_at_two_seconds_and_the_list_keeps_the_newest() {
        assert_eq!(super::nudge_sync(1_950, super::SYNC_STEP_MS), 2_000);
        assert_eq!(super::nudge_sync(2_000, super::SYNC_STEP_MS), 2_000);
        assert_eq!(super::nudge_sync(-1_950, -super::SYNC_STEP_MS), -2_000);
        assert_eq!(super::nudge_sync(-2_000, -super::SYNC_STEP_MS), -2_000);
        let mut rows = Vec::new();
        super::remember_sync(&mut rows, "late", 9_000);
        assert_eq!(rows[0].ms, 2_000);
        for i in 0..201 {
            super::remember_sync(&mut rows, &format!("k{i}"), i as i64);
        }
        assert_eq!(rows.len(), 200);
        assert_eq!(rows[0].key, "k200");
        assert!(rows.iter().all(|r| r.key != "k0"));
    }

    #[test]
    fn sync_label_reads_in_plain_language() {
        assert_eq!(super::sync_label(0), "in sync");
        assert_eq!(super::sync_label(200), "sound 200 ms later");
        assert_eq!(super::sync_label(-50), "sound 50 ms sooner");
    }

    #[test]
    fn old_state_without_sync_still_loads() {
        let s: super::Saved =
            serde_json::from_str(r#"{"settings":{"audio_offset_ms":50}}"#).unwrap();
        assert!(s.sync.is_empty());
        assert_eq!(s.settings.audio_offset_ms, 50);
    }

    #[test]
    fn damaged_state_falls_back_to_the_previous_copy_and_is_kept() {
        let d = std::env::temp_dir().join(format!("lumen-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // Missing: defaults, no message.
        let (_, msg) = super::load_from(&d);
        assert!(msg.is_none());
        // Two saves: the first becomes state.json.prev.
        let mut s = super::Saved {
            favorites: vec!["one".into()],
            ..Default::default()
        };
        super::save_to(&d, &s);
        s.favorites = vec!["two".into()];
        super::save_to(&d, &s);
        assert_eq!(super::load_from(&d).0.favorites, vec!["two".to_string()]);
        // Damaged: the previous copy is restored and the damaged bytes are kept aside.
        std::fs::write(d.join("state.json"), b"{\"playlists\": [ truncated").unwrap();
        let (got, msg) = super::load_from(&d);
        assert_eq!(got.favorites, vec!["one".to_string()]);
        assert!(msg.unwrap().contains("previous saved copy"));
        let bad: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("state.json.bad-")
            })
            .collect();
        assert_eq!(bad.len(), 1);
        // Damaged with no previous copy: fresh start with a message naming the kept file.
        std::fs::remove_file(d.join("state.json.prev")).unwrap();
        std::fs::write(d.join("state.json"), b"nope").unwrap();
        let (got, msg) = super::load_from(&d);
        assert!(got.favorites.is_empty());
        assert!(msg.unwrap().contains("state.json.bad-"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn older_or_newer_files_still_load() {
        // A playlist missing fields, a recording in a state this version does not know.
        let j = r#"{"playlists":[{"id":3,"name":"P","location":"http://x"}],
                    "recordings":[{"id":1,"title":"T","state":"Paused"}]}"#;
        let s: super::Saved = serde_json::from_str(j).unwrap();
        assert_eq!(s.playlists[0].name, "P");
        assert_eq!(s.playlists[0].kind, super::SourceKind::M3u);
        assert_eq!(s.recordings[0].state, super::RecState::Cancelled);
    }
}
