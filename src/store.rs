//! Saved state: playlists, EPG sources, settings, favourites, history, reminders, recordings.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum SourceKind {
    M3u,
    Xtream,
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

pub const CATCHUP_TYPES: [(CatchupType, &str); 4] =
    [(CatchupType::None, "None"), (CatchupType::Auto, "Auto"), (CatchupType::XtreamCodes, "Xtream Codes"), (CatchupType::Flussonic, "Flussonic")];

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

#[derive(Clone, Debug, Serialize, Deserialize)]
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
            SourceKind::M3u => self.location.clone(),
            SourceKind::Xtream => format!(
                "{}/get.php?username={}&password={}&type=m3u_plus&output=ts",
                self.location.trim_end_matches('/'),
                self.username,
                self.password
            ),
        }
    }
    pub fn epg_urls(&self) -> Vec<String> {
        let mut v = self.epg.clone();
        if let Some(u) = xtream_epg_from_playlist(&self.playlist_url()) {
            if !v.contains(&u) {
                v.push(u);
            }
        }
        v
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reminder {
    pub channel_key: String,
    pub channel_name: String,
    pub title: String,
    pub start: i64,
    pub stop: i64,
    pub fired: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum RecState {
    Scheduled,
    Recording,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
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
/// "Start recording before / stop after, min" (p077.C3028).
pub const REC_OFFSETS: [i64; 10] = [0, 1, 2, 3, 4, 5, 10, 15, 20, 30];
/// "Update interval, hours", 0 = Manually (`ʾˆ.ᵎ` / p084.C3240).
pub const EPG_INTERVALS: [i64; 8] = [0, 2, 4, 8, 16, 24, 48, 72];
/// "Don't require PIN after unlocking" modes, ruled by `ʽʾ.ʻˋ.ˎ` (p056.C2302.m5147).
pub const PIN_MODES: [&str; 7] = ["Always require", "Until switching to not blocked channel", "Until next app start", "During 10 min", "During 30 min", "During 1 h", "During 2 h"];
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
            rec_before_min: 0,
            rec_after_min: 0,
            recordings_dir: crate::platform::recordings_dir().to_string_lossy().into_owned(),
            recent_count: 10,
            pin: String::new(),
            sort: 0,
            transparency: 1,
            epg_interval_h: 24,
            reminder_popup_s: 0,
            pin_mode: 2,
            panel_timeout_s: 5,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Saved {
    pub settings: Settings,
    pub playlists: Vec<PlaylistSource>,
    pub favorites: Vec<String>,
    pub history: Vec<String>,
    pub hidden: Vec<String>,
    pub blocked: Vec<String>,
    pub blocked_groups: Vec<String>,
    pub my_list: Vec<String>,
    pub watch_seconds: Vec<(String, u64)>,
    pub reminders: Vec<Reminder>,
    pub recordings: Vec<Recording>,
    pub last_channel: Option<String>,
    pub next_id: u64,
}

pub fn dir() -> PathBuf {
    crate::platform::data_dir()
}


pub fn load() -> Saved {
    std::fs::read(dir().join("state.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(s: &Saved) {
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    if let Ok(b) = serde_json::to_vec_pretty(s) {
        let tmp = d.join("state.json.tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(tmp, d.join("state.json"));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn xtream_guide_link_rule() {
        assert_eq!(
            super::xtream_epg_from_playlist("http://h:8080/get.php?username=u&password=p&type=m3u_plus&output=ts").as_deref(),
            Some("http://h:8080/xmltv.php?username=u&password=p")
        );
        assert_eq!(super::xtream_epg_from_playlist("http://h/list.m3u"), None);
    }
}
