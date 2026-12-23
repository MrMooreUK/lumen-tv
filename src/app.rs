//! Application state, background work, navigation rail and window frame.

use crate::loader::{self, Msg};
use crate::model::{Kind, Library};
use crate::nav::{Capture, Menu, Nav, Osk, Zone};
use crate::player::{self, RecHandle};
use crate::store::{self, RecState, Recording, Reminder, Saved};
use crate::theme::{self, alpha};
use crate::widgets::{self, Icon};
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, vec2};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Tv,
    Guide,
    Movies,
    Shows,
    Search,
    Recordings,
    Settings,
}

pub const NAV: [(Screen, Icon, &str); 7] = [
    (Screen::Search, Icon::Search, "Search"),
    (Screen::Tv, Icon::Tv, "TV"),
    (Screen::Guide, Icon::Guide, "Guide"),
    (Screen::Movies, Icon::Movie, "Movies"),
    (Screen::Shows, Icon::Shows, "Shows"),
    (Screen::Recordings, Icon::Record, "Library"),
    (Screen::Settings, Icon::Settings, "Settings"),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Cat {
    All,
    Favorites,
    /// One of the user's lists: index into `Saved::fav_lists`.
    List(usize),
    History,
    Group(usize),
}

/// Something being moved with Up / Down (Hold OK → Move), until OK or Back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Moving {
    /// A playlist group or one of the user's lists, in the groups column.
    Cat,
    /// The selected channel, inside Favorites or one of the user's lists.
    Channel,
}

pub struct Toast {
    pub text: String,
    pub until: f64,
    pub action: Option<String>,
}

pub enum PinAction {
    Play(usize),
    Preview(usize),
    Unlock,
}

pub struct Shot {
    pub path: String,
    pub frames: u32,
    pub requested: bool,
    pub done: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Forms {
    pub pl_name: String,
    pub pl_loc: String,
    pub pl_kind: usize,
    pub xt_user: String,
    pub xt_pass: String,
    pub pl_epg: String,
    pub epg_add: String,
    pub pin_new: String,
    /// Name for a new list, or the new name of one being renamed.
    pub list_name: String,
}

/// What the built-in player is showing.
pub struct Playback {
    pub title: String,
    pub url: String,
    pub ua: Option<String>,
    /// Live channel being watched (None for films, episodes, catch-up and recordings).
    /// Live TV is never given a resume point.
    pub channel: Option<usize>,
    /// Film or episode in the library.
    pub item: Option<usize>,
    /// Key in `Saved::progress`: the channel key, or the stream address for catch-up and recordings.
    pub resume_key: String,
    pub started: f64,
    /// Info banner shown until this time.
    pub banner_until: f64,
    pub status: crate::video::Status,
    /// When the current stall started, so a blink of buffering does not flash the spinner.
    pub buffer_since: Option<f64>,
    /// Channel whose info is shown by Up / Down in "show info" mode; OK turns it on.
    pub peek: Option<usize>,
    /// 1 = one picture. 2 or 4 = multi-view.
    pub panes: u8,
    /// Which pane has the sound, and the remote.
    pub pane: usize,
    /// Live channel in each pane.
    pub pane_ch: Vec<usize>,
    /// Waiting on a Stalker portal to hand back a stream address.
    pub link_wait: bool,
    /// Portal or player error shown instead of the engine's card.
    pub fail: Option<String>,
    /// Hold OK → Sound sync. Left / Right nudge this stream only.
    pub syncing: bool,
    /// Back was pressed once while watching: a second press before this time stops the stream.
    pub back_until: f64,
    /// Live TV preview: the channel plays in the small picture beside the channel list, and the
    /// rest of the app stays usable. OK on the same channel turns it full screen.
    pub mini: bool,
    /// Channel list over the video (OK on a live channel): the highlighted channel, and when it
    /// closes by itself if no key is pressed.
    pub list: Option<usize>,
    pub list_until: f64,
}

/// Which pane is heard. Multi-view follows the focused picture; one picture is always slot 0.
fn audible_slot(p: &Playback) -> usize {
    if p.panes > 1 { p.pane.min(3) } else { 0 }
}

/// Channel index, whether this is multi-view, resume key and url. Enough to name the stream after `p` is dropped.
fn playback_sync_inputs(p: &Playback, slot: usize) -> (Option<usize>, bool, String, String) {
    let ci = if p.panes > 1 {
        p.pane_ch.get(slot).copied()
    } else {
        p.channel.or(p.item)
    };
    (ci, p.panes > 1, p.resume_key.clone(), p.url.clone())
}

struct PortalLink {
    generation: u64,
    rx: std::sync::mpsc::Receiver<Result<String, String>>,
    slot: usize,
    title: String,
    ua: Option<String>,
    start_ms: i64,
    /// Hand the resolved address to another player app instead of the built-in one.
    external: bool,
    choice: usize,
    /// Close the built-in player once the other app has the stream.
    dismiss: bool,
}

struct SeriesJob {
    key: (u64, String),
    rx: std::sync::mpsc::Receiver<crate::xtream::LoadOut>,
}

struct VodJob {
    key: (u64, String),
    generation: u64,
    rx: std::sync::mpsc::Receiver<Option<crate::xtream::VodDetail>>,
}

/// One film or show found by Search.
#[derive(Clone)]
pub struct SearchTitle {
    pub kind: Kind,
    pub title: String,
    pub ids: Vec<usize>,
    /// Set when the query matched an episode title rather than the show name.
    pub blurb: String,
}

/// Movies / shows grid cache: (version, kind, genre, search, titles).
pub type VodCache = (
    u64,
    Kind,
    Option<usize>,
    String,
    std::rc::Rc<Vec<(String, Vec<usize>)>>,
);
/// Search cache: (query, (version, minute), hits).
pub type SearchCache = (String, (u64, i64), std::rc::Rc<crate::search::SearchHits>);
/// Wikidata results: (title, optional match).
type WdBatch = Vec<(String, Option<String>)>;
pub struct App {
    pub s: Saved,
    pub t: theme::Ui,
    pub lib: Library,
    pub art: crate::art::Art,
    pub loading: Option<String>,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub screen: Screen,
    pub cat: Cat,
    /// Hold OK → Move: Up / Down move this until OK or Back.
    pub moving: Option<Moving>,
    /// "New list…" from a channel: the channel to put in the list once it is named.
    pub list_for: Option<usize>,
    /// "Rename list": which list the keyboard is naming.
    pub rename_list: Option<usize>,
    pub sel: Option<usize>,
    /// Channel number being typed with the remote's digit keys.
    pub num_entry: Option<crate::nav::NumEntry>,
    pub query: String,
    pub toasts: Vec<Toast>,
    /// Built-in player on screen (see player_ui.rs).
    pub playing: Option<Playback>,
    /// Channel list the player's Up / Down step through.
    pub zap: Vec<usize>,
    pub now: i64,
    pub guide_t0: i64,
    pub guide_cat: Cat,
    pub guide_sel: Option<(usize, i64)>,
    pub vod_cat: Option<usize>,
    pub vod_sel: Option<usize>,
    pub vod_query: String,
    /// Season chip on the series page.
    pub vod_season: usize,
    /// Show currently open, so changing season does not reset it.
    pub vod_show: String,
    /// Episode the series page is on, so hold OK marks that episode.
    pub vod_row: Option<usize>,
    /// Next play starts at the beginning and drops the saved position.
    pub skip_resume: bool,
    /// The "Up next" card for the episode playing (player_ui.rs).
    pub(crate) up_next: Option<crate::player_ui::UpNext>,
    /// Episodes played one after another by the countdown with no key pressed; at 3 the card
    /// asks "Still watching?" instead of carrying on.
    pub(crate) auto_run: u32,
    /// egui time of this frame, for resume bookkeeping.
    pub frame_time: f64,
    /// Last time a resume position was written.
    pub progress_tick: i64,
    pub settings_tab: usize,
    pub lib_tab: usize,
    pub forms: Forms,
    pub recs: HashMap<u64, RecHandle>,
    pub shot: Option<Shot>,
    pub dirty: bool,
    pub last_save: f64,
    pub pin: Option<(PinAction, String)>,
    pub pin_fail: u32,
    pub pin_wait_until: f64,
    pub unlocked: bool,
    pub unlock_at: Option<f64>,
    pub last_epg_update: f64,
    pub fav: HashSet<String>,
    pub hidden: HashSet<String>,
    pub blocked: HashSet<String>,
    pub version: u64,
    pub list_cache: Option<(Cat, u64, Vec<usize>)>,
    pub guide_cache: Option<(Cat, u64, Vec<usize>)>,
    pub scroll_to_sel: bool,
    pub applied_style: (usize, usize),
    pub errors: Vec<String>,
    pub pending_offset: Option<f32>,
    /// Movies / shows grid for (version, kind, genre, search). Shared, not copied, each frame.
    pub vod_cache: Option<VodCache>,
    pub search_cache: Option<SearchCache>,
    pub nav: Nav,
    pub menu: Option<Menu>,
    pub osk: Option<Osk>,
    /// The speech screen is open and its answer has not come back yet.
    pub voice_pending: bool,
    /// The Mic key could not open the speech screen (a toast says so next frame).
    pub voice_failed: bool,
    /// Phone link (QR code → small web form on the home network), started on first use.
    pub phone: Option<crate::phone::PhoneLink>,
    pub phone_failed: bool,
    /// Context from the current frame, so a portal lookup can ask for another frame.
    pub(crate) ui_ctx: Option<eframe::egui::Context>,
    /// When the current sleep-timer countdown started (unix seconds).
    sleep_from: Option<i64>,
    portal: Option<PortalLink>,
    portal_gen: u64,
    /// Series catalogue from the provider, keyed by playlist id.
    series_catalog: HashMap<u64, Vec<crate::xtream::SeriesHit>>,
    /// Episode names and plots already fetched, keyed by playlist id and show name.
    series_info: HashMap<(u64, String), crate::xtream::SeriesDetail>,
    /// Shows that were asked and did not return details. Cleared when a playlist reloads.
    series_miss: HashSet<(u64, String)>,
    series_job: Option<SeriesJob>,
    /// Film details and failed lookups, keyed by playlist id and stream id.
    vod_info: HashMap<(u64, String), Option<crate::xtream::VodDetail>>,
    /// Ratings found on Wikidata, by film key or show name; `None` once looked up and missing.
    wd_found: HashMap<String, Option<String>>,
    /// Titles waiting for the Wikidata worker, and the channel to it (started on first use).
    wd_tx: Option<std::sync::mpsc::Sender<Vec<(String, crate::wikidata::Want)>>>,
    wd_rx: Option<std::sync::mpsc::Receiver<WdBatch>>,
    vod_job: Option<VodJob>,
    /// Gliding remote focus ring.
    pub ring: widgets::FocusRing,
    /// Screen-change fade: which screen is on show and since when.
    pub shown_screen: Option<Screen>,
    /// Which view of the screen was last drawn (a show's page, a Settings or Library tab), so
    /// moving between them gets the same fade-in as changing screens.
    shown_view: u64,
    pub screen_since: f64,
    /// First frame of the launch splash.
    splash_at: Option<f64>,
    /// The first playlist and guide load has finished.
    boot_loaded: bool,
    /// The first load showed its channels before the guide finished (Msg::Channels).
    early_lib: bool,
    /// The launch update check has been started.
    update_checked: bool,
    /// Latest stream info from the engine and the last minute of bitrate (stream_info.rs).
    pub(crate) stream_now: Option<crate::stream_info::Info>,
    pub(crate) stream_hist: std::collections::VecDeque<f32>,
    pub(crate) stream_polled: f64,
    /// Settings → Player → Test connection, while its screen is open (speedtest.rs).
    /// Settings → General reset button waiting for its second press: (which, until).
    pub(crate) reset_armed: Option<(usize, f64)>,
    pub(crate) speed: Option<crate::speedtest::SpeedTest>,
    /// Generation of the latest playlist load; results from older loads are ignored.
    load_gen: u64,
    library_gen: u64,
    pending_ratings: Vec<(usize, String)>,
    /// The launch check was started; record the time once GitHub answers.
    update_stamp_pending: bool,
    /// Messages from startup (a damaged save file) shown once the splash has gone.
    after_splash: Vec<String>,
    /// When the launch splash started fading out.
    splash_leave: Option<f64>,
    pub update: crate::updater::Update,
}

pub fn hm(t: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(t, 0)
        .single()
        .map(|d| d.format("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn day_label(t: i64, now: i64) -> String {
    use chrono::TimeZone;
    let d = |x: i64| {
        chrono::Local
            .timestamp_opt(x, 0)
            .single()
            .map(|d| d.date_naive())
    };
    match (d(t), d(now)) {
        (Some(a), Some(b)) if a == b => "Today".into(),
        (Some(a), Some(b)) if a == b.succ_opt().unwrap_or(b) => "Tomorrow".into(),
        (Some(a), Some(b)) if a == b.pred_opt().unwrap_or(b) => "Yesterday".into(),
        (Some(a), _) => a.format("%a %d %b").to_string(),
        _ => String::new(),
    }
}

/// How a finished recording is stored. An error (including the 8 GB size cap) is kept as
/// Failed even when some video was written, so the reason is visible; the file stays on disk.
pub(crate) fn recording_finish(bytes: u64, err: Option<String>) -> crate::store::RecState {
    use crate::store::RecState;
    match err {
        Some(e) => RecState::Failed(e),
        None if bytes == 0 => RecState::Failed("The channel sent no video".into()),
        _ => RecState::Done,
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shot: Option<String>) -> Self {
        Self::build(&cc.egui_ctx, shot)
    }

    /// `new` without the window: tests build the app from a bare egui context.
    pub(crate) fn build(ctx: &egui::Context, shot: Option<String>) -> Self {
        let screenshot = shot.is_some();
        if !screenshot {
            // An update APK from an earlier version is never needed once the app runs again.
            crate::updater::clear_downloads();
        }
        let (s, load_problem) = if screenshot {
            (Saved::default(), None)
        } else {
            store::load()
        };
        theme::install_fonts(ctx);
        let t = theme::Ui::new(s.settings.theme, s.settings.font_size);
        t.apply(ctx);
        let (tx, rx) = channel();
        let now = chrono::Utc::now().timestamp();
        let mut app = App {
            t,
            lib: Library::default(),
            loading: Some("Starting…".into()),
            tx,
            rx,
            screen: Screen::Tv,
            cat: Cat::All,
            moving: None,
            list_for: None,
            rename_list: None,
            sel: None,
            num_entry: None,
            query: String::new(),
            toasts: vec![],
            playing: None,
            zap: vec![],
            now,
            guide_t0: now - now.rem_euclid(1800),
            guide_cat: Cat::All,
            guide_sel: None,
            vod_cat: None,
            vod_sel: None,
            vod_query: String::new(),
            vod_season: 0,
            vod_show: String::new(),
            vod_row: None,
            skip_resume: false,
            up_next: None,
            auto_run: 0,
            frame_time: 0.0,
            progress_tick: 0,
            settings_tab: 0,
            lib_tab: 0,
            forms: Forms::default(),
            recs: HashMap::new(),
            shot: shot.map(|path| Shot {
                path,
                frames: 0,
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
            }),
            dirty: false,
            last_save: 0.0,
            pin: None,
            pin_fail: 0,
            pin_wait_until: 0.0,
            unlocked: false,
            unlock_at: None,
            last_epg_update: 0.0,
            fav: HashSet::new(),
            hidden: HashSet::new(),
            blocked: HashSet::new(),
            version: 0,
            list_cache: None,
            guide_cache: None,
            scroll_to_sel: true,
            art: crate::art::Art::new(ctx),
            applied_style: (usize::MAX, usize::MAX),
            errors: vec![],
            pending_offset: None,
            vod_cache: None,
            search_cache: None,
            nav: Nav::default(),
            menu: None,
            osk: None,
            voice_pending: false,
            voice_failed: false,
            phone: None,
            phone_failed: false,
            ui_ctx: None,
            sleep_from: None,
            portal: None,
            portal_gen: 0,
            series_catalog: HashMap::new(),
            series_info: HashMap::new(),
            series_miss: HashSet::new(),
            series_job: None,
            vod_info: HashMap::new(),
            wd_found: HashMap::new(),
            wd_tx: None,
            wd_rx: None,
            vod_job: None,
            ring: Default::default(),
            shown_screen: None,
            shown_view: 0,
            screen_since: 0.0,
            splash_at: None,
            boot_loaded: false,
            early_lib: false,
            update_checked: false,
            load_gen: 0,
            library_gen: 0,
            pending_ratings: Vec::new(),
            stream_now: None,
            stream_hist: std::collections::VecDeque::new(),
            stream_polled: 0.0,
            speed: None,
            reset_armed: None,
            update_stamp_pending: false,
            after_splash: load_problem.into_iter().collect(),
            splash_leave: None,
            update: crate::updater::Update::default(),
            s,
        };
        if let Ok(v) = std::env::var("LUMEN_SCREEN") {
            app.screen = match v.as_str() {
                "guide" => Screen::Guide,
                "movies" => Screen::Movies,
                "shows" => Screen::Shows,
                "search" => Screen::Search,
                "library" => Screen::Recordings,
                "settings" => Screen::Settings,
                _ => Screen::Tv,
            };
            if let Ok(q) = std::env::var("LUMEN_QUERY") {
                app.query = q;
            }
            if let Ok(n) = std::env::var("LUMEN_TAB") {
                app.settings_tab = n.parse().unwrap_or(0);
            }
        }
        // Test hook: screenshot with a playlist (M3U link or file) loaded.
        if let (true, Ok(loc)) = (screenshot, std::env::var("LUMEN_PLAYLIST")) {
            app.s.playlists.push(store::PlaylistSource {
                id: 1,
                name: "Test".into(),
                kind: store::SourceKind::M3u,
                location: loc,
                username: String::new(),
                password: String::new(),
                enabled: true,
                epg: std::env::var("LUMEN_EPG")
                    .map(|e| vec![e])
                    .unwrap_or_default(),
                catchup: store::CatchupType::Auto,
            });
        }
        // Screenshot hook: the connection test in a given state (idle, testing, done, slow).
        if let (true, Ok(state)) = (screenshot, std::env::var("LUMEN_SPEED")) {
            use crate::speedtest::{Outcome, Phase, SpeedTest};
            let mut s = SpeedTest::new(None);
            s.phase = match state.as_str() {
                "testing" => Phase::Testing {
                    elapsed: 6.0,
                    mbps: 38.4,
                },
                "done" => Phase::Done(Outcome {
                    mbps: 41.7,
                    provider: Some(Ok(120)),
                }),
                "slow" => Phase::Done(Outcome {
                    mbps: 11.2,
                    provider: Some(Err("connection timed out".into())),
                }),
                _ => Phase::Idle,
            };
            app.speed = Some(s);
        }
        // Recordings still marked "Recording" resume (or finish) in tick().
        app.sync_sets();
        app.reload(ctx);
        app
    }

    pub fn sync_sets(&mut self) {
        self.fav = self.s.favorites.iter().cloned().collect();
        self.hidden = self.s.hidden.iter().cloned().collect();
        self.blocked = self.s.blocked.iter().cloned().collect();
        self.version += 1;
    }

    pub fn reload(&mut self, ctx: &egui::Context) {
        self.pending_ratings.clear();
        self.vod_info.retain(|_, detail| detail.is_some());
        let real = self.s.playlists.iter().any(|p| p.enabled);
        self.loading = Some(if real {
            "Updating playlists…".into()
        } else {
            "Loading…".into()
        });
        loader::spawn(
            loader::Job {
                playlists: self.s.playlists.clone(),
                user_agent: self.s.settings.user_agent.clone(),
                epg_shift_min: self.s.settings.epg_offset_min,
                past_days: self.s.settings.past_days,
                generation: {
                    self.load_gen += 1;
                    self.load_gen
                },
                previous: self.lib.channels.clone(),
            },
            self.tx.clone(),
            ctx.clone(),
        );
    }

    pub fn toast(&mut self, text: impl Into<String>, now: f64) {
        // Long messages stay longer: about 4 s plus a second per 40 characters.
        let text = text.into();
        let until = now + 4.0 + (text.chars().count() as f64 / 40.0).min(6.0);
        self.toasts.push(Toast {
            text,
            until,
            action: None,
        });
    }

    pub fn mark(&mut self) {
        self.dirty = true;
    }

    // ---------- channel lists ----------

    pub fn cat_list(&mut self, cat: Cat) -> Vec<usize> {
        if let Some((c, v, l)) = &self.list_cache
            && *c == cat
            && *v == self.version
        {
            return l.clone();
        }
        let l = self.compute_list(cat);
        self.list_cache = Some((cat, self.version, l.clone()));
        l
    }

    pub fn guide_list(&mut self, cat: Cat) -> Vec<usize> {
        if let Some((c, v, l)) = &self.guide_cache
            && *c == cat
            && *v == self.version
        {
            return l.clone();
        }
        let l = self.compute_list(cat);
        self.guide_cache = Some((cat, self.version, l.clone()));
        l
    }

    fn compute_list(&self, cat: Cat) -> Vec<usize> {
        let lib = &self.lib;
        let hidden_groups: HashSet<&str> =
            self.s.hidden_groups.iter().map(String::as_str).collect();
        let visible = |i: &usize| {
            let c = &lib.channels[*i];
            !self.hidden.contains(&c.key) && !hidden_groups.contains(c.group.as_str())
        };
        // Favorites and the user's lists keep the order they were arranged in.
        let live_keys = |keys: &[String]| -> Vec<usize> {
            keys.iter()
                .filter_map(|k| lib.by_key.get(k).copied())
                .filter(|i| lib.channels[*i].kind == Kind::Live)
                .collect()
        };
        let mut v: Vec<usize> = match cat {
            Cat::All => lib.live.iter().copied().filter(visible).collect(),
            Cat::Favorites => live_keys(&self.s.favorites),
            Cat::List(l) => self
                .s
                .fav_lists
                .get(l)
                .map(|l| live_keys(&l.keys))
                .unwrap_or_default(),
            Cat::History => {
                return self
                    .s
                    .history
                    .iter()
                    .filter_map(|k| lib.by_key.get(k).copied())
                    .collect();
            }
            Cat::Group(g) => lib
                .groups
                .get(g)
                .map(|g| g.channels.iter().copied().filter(visible).collect())
                .unwrap_or_default(),
        };
        // store::SORTS: 0 by order in playlist, 1 by name, 2 by watch time.
        match self.s.settings.sort {
            1 => v.sort_by_cached_key(|i| lib.channels[*i].name.to_lowercase()),
            2 => {
                let w: HashMap<&str, u64> = self
                    .s
                    .watch_seconds
                    .iter()
                    .map(|(k, s)| (k.as_str(), *s))
                    .collect();
                v.sort_by_key(|i| {
                    std::cmp::Reverse(w.get(lib.channels[*i].key.as_str()).copied().unwrap_or(0))
                });
            }
            _ => {}
        }
        v
    }

    pub fn cat_name(&self, cat: Cat) -> String {
        match cat {
            Cat::All => "All channels".into(),
            Cat::Favorites => "Favorites".into(),
            Cat::List(l) => self
                .s
                .fav_lists
                .get(l)
                .map(|l| l.name.clone())
                .unwrap_or_default(),
            Cat::History => "Recent".into(),
            Cat::Group(g) => self
                .lib
                .groups
                .get(g)
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        }
    }

    pub fn toggle_fav(&mut self, i: usize, now: f64) {
        let key = self.lib.channels[i].key.clone();
        if self.fav.contains(&key) {
            self.s.favorites.retain(|k| k != &key);
            self.toast("Removed from Favorites", now);
        } else {
            self.s.favorites.push(key);
            self.toast("Added to Favorites", now);
        }
        self.sync_sets();
        self.mark();
    }

    pub fn toggle_in(list: &mut Vec<String>, key: &str) -> bool {
        if let Some(p) = list.iter().position(|k| k == key) {
            list.remove(p);
            false
        } else {
            list.push(key.to_string());
            true
        }
    }

    pub fn channel_locked(&self, i: usize) -> bool {
        let c = &self.lib.channels[i];
        !self.s.settings.pin.is_empty()
            && (self.blocked.contains(&c.key) || self.s.blocked_groups.contains(&c.group))
    }

    /// Whether the PIN must be entered again, following the "Don't require PIN after unlocking"
    /// rule of classes3.dex `ʽʾ.ʻˋ.ˎ` (p056.C2302.m5147): mode 0 always; 1-2 until unlocked;
    /// 3-6 when more than 10 min / 30 min / 1 h / 2 h passed since unlocking.
    pub fn pin_required(&self, now: f64) -> bool {
        let Some(at) = self.unlock_at else {
            return true;
        };
        match self.s.settings.pin_mode {
            0 => true,
            1 | 2 => false,
            m => {
                let limit = [600.0, 1800.0, 3600.0, 7200.0][(m - 3).min(3)];
                now - at > limit
            }
        }
    }

    pub fn is_blocked(&self, i: usize, now: f64) -> bool {
        self.channel_locked(i) && self.pin_required(now)
    }

    // ---------- playback ----------

    pub fn play(&mut self, i: usize, now: f64) {
        self.play_channel(i, now, false);
    }

    pub fn preview_or_watch(&mut self, i: usize, now: f64) {
        let already_previewing = self
            .playing
            .as_ref()
            .is_some_and(|p| p.mini && p.channel == Some(i));
        let preview = crate::video::AVAILABLE && self.s.settings.player == 0 && !already_previewing;
        self.play_channel(i, now, preview);
    }

    fn play_channel(&mut self, i: usize, now: f64, preview: bool) {
        if self.is_blocked(i, now) {
            let action = if preview {
                PinAction::Preview(i)
            } else {
                PinAction::Play(i)
            };
            self.pin = Some((action, String::new()));
            return;
        }
        // Mode 1: unlocking lasts until a channel that isn't blocked is watched.
        if self.s.settings.pin_mode == 1 && !self.channel_locked(i) {
            self.unlock_at = None;
        }
        self.play_unlocked(i, now, preview);
    }

    fn play_unlocked(&mut self, i: usize, now: f64, preview: bool) {
        let Some(c) = self.lib.channels.get(i).cloned() else {
            return;
        };
        // Already playing in the preview: go full screen on the same stream (no reconnect, which
        // matters with providers that allow one connection).
        let banner = self.banner_s();
        if let Some(p) = self
            .playing
            .as_mut()
            .filter(|p| p.mini && p.channel == Some(i))
        {
            p.mini = false;
            p.banner_until = now + banner;
            p.back_until = 0.0;
            return;
        }
        let live = c.kind == Kind::Live;
        let start = if live || self.skip_resume {
            0
        } else {
            self.progress_ms(&c.key)
        };
        let built_in = self.play_url_at(
            &c.url,
            &crate::model::watch_title(&c),
            c.user_agent.clone(),
            now,
            start,
        );
        if built_in && let Some(p) = self.playing.as_mut() {
            if live {
                p.channel = Some(i);
                p.resume_key.clear();
                p.mini = preview;
            } else {
                p.item = Some(i);
                p.resume_key = c.key;
            }
            // The channel key is stored after the player opens, so apply its offset again.
            self.apply_sync_offsets();
        }
        if live {
            self.note_channel(i);
        }
    }

    /// The part of the current screen being shown, beyond the screen itself.
    fn view_key(&self) -> u64 {
        match self.screen {
            Screen::Shows => u64::from(self.vod_sel.is_some()),
            Screen::Settings => self.settings_tab as u64,
            Screen::Recordings => self.lib_tab as u64,
            _ => 0,
        }
    }

    pub fn close_player(&mut self) {
        self.remember_progress(true);
        self.portal = None;
        crate::video::stop();
        self.playing = None;
        self.reset_stream_info();
    }

    pub(crate) fn reset_stream_info(&mut self) {
        self.stream_now = None;
        self.stream_hist.clear();
        self.stream_polled = f64::NEG_INFINITY;
    }

    /// Play again from the beginning and forget the saved position.
    pub fn play_from_start(&mut self, i: usize, now: f64) {
        self.skip_resume = true;
        self.play(i, now);
        self.skip_resume = false;
        if self.playing.is_some()
            && let Some(c) = self.lib.channels.get(i)
        {
            let key = c.key.clone();
            self.s.progress.retain(|p| p.key != key);
            self.mark();
        }
    }

    /// Saved resume point for a channel key or stream address, in milliseconds.
    pub fn progress_ms(&self, key: &str) -> i64 {
        self.s
            .progress
            .iter()
            .find(|p| p.key == key)
            .map(|p| p.pos_ms as i64)
            .unwrap_or(0)
    }

    /// Keep a film or episode position. Live streams (no duration) are left untouched.
    /// A resume seek that has not landed yet does not wipe the saved point.
    pub fn store_progress(
        &mut self,
        key: &str,
        title: &str,
        pos_ms: i64,
        dur_ms: i64,
        started: f64,
    ) {
        if key.is_empty() || dur_ms <= 0 {
            return;
        }
        let existing = self
            .s
            .progress
            .iter()
            .find(|p| p.key == key)
            .map(|p| p.pos_ms);
        let keep = store::kept_position(pos_ms, dur_ms);
        if keep.is_none()
            && let Some(old) = existing
            && pos_ms < store::PROGRESS_MIN_MS
            && old as i64 > pos_ms
            && self.frame_time - started < 8.0
        {
            return;
        }
        self.s.progress.retain(|p| p.key != key);
        if let Some(pos) = keep {
            self.s.progress.insert(
                0,
                store::WatchProgress {
                    key: key.to_string(),
                    title: title.to_string(),
                    pos_ms: pos,
                    dur_ms: dur_ms as u64,
                    at: self.now,
                },
            );
            self.s.progress.truncate(40);
        } else if pos_ms as f64 >= dur_ms as f64 * 0.95 {
            self.note_watched(key);
        }
        self.mark();
    }

    /// Continue a film, episode, catch-up stream or recording.
    pub fn play_resume(&mut self, key: &str, now: f64) {
        if let Some(&i) = self.lib.by_key.get(key) {
            self.play(i, now);
        } else if let Some(p) = self.s.progress.iter().find(|p| p.key == key).cloned() {
            self.play_url(&p.key, &p.title, None, now);
        }
    }

    pub fn play_url(&mut self, url: &str, title: &str, ua: Option<String>, now: f64) {
        let start = if self.skip_resume {
            0
        } else {
            self.progress_ms(url)
        };
        if !self.play_url_at(url, title, ua, now, start) {
            return;
        }
        if let Some(p) = self.playing.as_mut()
            && p.resume_key.is_empty()
        {
            p.resume_key = p.url.clone();
        }
        self.apply_sync_offsets();
    }

    fn play_url_at(
        &mut self,
        url: &str,
        title: &str,
        ua: Option<String>,
        now: f64,
        start_ms: i64,
    ) -> bool {
        if self.shot.is_some() {
            return false;
        }
        self.portal = None;
        self.reset_stream_info();
        let ua = ua.or_else(|| {
            (!self.s.settings.user_agent.is_empty()).then(|| self.s.settings.user_agent.clone())
        });
        let url = url.split("#vod").next().unwrap_or(url).to_string();
        // Settings → Player app 0 (default): the built-in player, hardware decoding, nothing else
        // to install. Another app is used only if chosen and actually installed on the TV.
        let choice = self.s.settings.player;
        if crate::stalker::is_stalker(&url) {
            let external = choice != 0 || !crate::video::AVAILABLE;
            self.start_stalker(0, &url, title, ua, now, start_ms, true, external, choice);
            if external && let Some(job) = self.portal.as_mut() {
                job.dismiss = true;
            }
            return !external;
        }
        if choice != 0 || !crate::video::AVAILABLE {
            match player::play(&url, title, ua.as_deref(), choice) {
                Ok(p) => {
                    self.close_player();
                    self.toast(format!("Opening {} in {}", title, p), now);
                    return false;
                }
                Err(e) if !crate::video::AVAILABLE => {
                    self.toasts.push(Toast {
                        text: e,
                        until: now + 8.0,
                        action: None,
                    });
                    return false;
                }
                Err(_) => {}
            }
        }
        self.open_built_in(&url, title, ua, now, start_ms, None);
        true
    }

    pub(crate) fn push_audio_prefs(&self) {
        let s = &self.s.settings;
        crate::video::configure(
            s.audio_decoder as i32,
            s.audio_passthrough,
            s.audio_offset_ms as i32,
            s.match_frame_rate,
        );
        self.apply_sync_offsets();
    }

    /// Key this pane is remembered under: the channel, or the address for catch-up and recordings.
    fn sync_key_for(&self, ci: Option<usize>, multi: bool, resume_key: &str, url: &str) -> String {
        if let Some(ci) = ci
            && let Some(k) = self.lib.channels.get(ci).map(|c| c.key.clone())
            && !k.is_empty()
        {
            return k;
        }
        if multi {
            return String::new();
        }
        if !resume_key.is_empty() {
            return resume_key.to_string();
        }
        url.to_string()
    }

    /// Offset in use on the picture that has the sound.
    pub(crate) fn audible_sync_ms(&self) -> i64 {
        let inputs = self.playing.as_ref().map(|p| {
            let slot = audible_slot(p);
            let (ci, multi, resume, url) = playback_sync_inputs(p, slot);
            (slot, ci, multi, resume, url)
        });
        let Some((_, ci, multi, resume, url)) = inputs else {
            return self.s.settings.audio_offset_ms;
        };
        let key = self.sync_key_for(ci, multi, &resume, &url);
        store::stream_sync_ms(
            &self.s.sync,
            (!key.is_empty()).then_some(key.as_str()),
            self.s.settings.audio_offset_ms,
        )
    }

    pub(crate) fn sound_sync_menu_label(&self) -> String {
        format!("Sound sync · {}", store::sync_label(self.audible_sync_ms()))
    }

    /// Line for the adjust card, while Sound sync is open.
    pub(crate) fn sync_card_line(&self) -> Option<String> {
        if !self.playing.as_ref().is_some_and(|p| p.syncing) {
            return None;
        }
        Some(self.sound_sync_menu_label())
    }

    /// Shown on the info banner when this stream has its own non-zero offset.
    pub(crate) fn own_sync_note(&self) -> Option<String> {
        let inputs = self.playing.as_ref().map(|p| {
            let (ci, multi, resume, url) = playback_sync_inputs(p, audible_slot(p));
            (ci, multi, resume, url)
        });
        let (ci, multi, resume, url) = inputs?;
        let key = self.sync_key_for(ci, multi, &resume, &url);
        let ms = self.s.sync.iter().find(|r| r.key == key)?.ms;
        (ms != 0).then(|| store::sync_label(ms))
    }

    /// Push each visible pane's offset. Muted panes keep their own, so they are right when focused.
    pub(crate) fn apply_sync_offsets(&self) {
        let jobs: Vec<(usize, Option<usize>, bool, String, String)> = {
            let Some(p) = self.playing.as_ref() else {
                return;
            };
            let n = if p.panes > 1 {
                (p.panes as usize).clamp(1, 4)
            } else {
                1
            };
            (0..n)
                .map(|slot| {
                    let (ci, multi, resume, url) = playback_sync_inputs(p, slot);
                    (slot, ci, multi, resume, url)
                })
                .collect()
        };
        let default_ms = self.s.settings.audio_offset_ms;
        for (slot, ci, multi, resume, url) in jobs {
            let key = self.sync_key_for(ci, multi, &resume, &url);
            let ms = store::stream_sync_ms(
                &self.s.sync,
                (!key.is_empty()).then_some(key.as_str()),
                default_ms,
            );
            crate::video::set_offset(slot, ms as i32);
        }
    }

    /// Left / Right while Sound sync is open. Writes an absolute offset for this stream.
    pub(crate) fn nudge_playing_sync(&mut self, delta: i64) {
        let inputs = self.playing.as_ref().map(|p| {
            let slot = audible_slot(p);
            let (ci, multi, resume, url) = playback_sync_inputs(p, slot);
            (slot, ci, multi, resume, url)
        });
        let Some((slot, ci, multi, resume, url)) = inputs else {
            return;
        };
        let key = self.sync_key_for(ci, multi, &resume, &url);
        if key.is_empty() {
            return;
        }
        let cur = store::stream_sync_ms(&self.s.sync, Some(&key), self.s.settings.audio_offset_ms);
        let ms = store::nudge_sync(cur, delta);
        store::remember_sync(&mut self.s.sync, &key, ms);
        self.dirty = true;
        crate::video::set_offset(slot, ms as i32);
    }

    /// Down while Sound sync is open: this stream follows Settings again.
    pub(crate) fn forget_playing_sync(&mut self, now: f64) {
        let inputs = self.playing.as_ref().map(|p| {
            let slot = audible_slot(p);
            let (ci, multi, resume, url) = playback_sync_inputs(p, slot);
            (slot, ci, multi, resume, url)
        });
        let Some((slot, ci, multi, resume, url)) = inputs else {
            return;
        };
        let key = self.sync_key_for(ci, multi, &resume, &url);
        if !key.is_empty() {
            store::forget_sync(&mut self.s.sync, &key);
            self.dirty = true;
        }
        let ms = self
            .s
            .settings
            .audio_offset_ms
            .clamp(-store::SYNC_LIMIT_MS, store::SYNC_LIMIT_MS);
        crate::video::set_offset(slot, ms as i32);
        self.toast("This stream uses the default sync", now);
    }

    fn open_built_in(
        &mut self,
        url: &str,
        title: &str,
        ua: Option<String>,
        now: f64,
        start_ms: i64,
        slot: Option<usize>,
    ) {
        self.release_extra_slots();
        self.push_audio_prefs();
        let slot = slot.unwrap_or(0);
        crate::video::open_slot(slot, url, ua.as_deref(), start_ms);
        if slot != 0 {
            return;
        }
        if self.s.settings.sleep_min > 0 && self.sleep_from.is_none() {
            self.sleep_from = Some(self.now);
        }
        self.playing = Some(Playback {
            title: title.to_string(),
            url: url.to_string(),
            ua,
            channel: None,
            item: None,
            resume_key: String::new(),
            started: now,
            banner_until: now + self.banner_s(),
            status: Default::default(),
            buffer_since: None,
            peek: None,
            panes: 1,
            pane: 0,
            pane_ch: vec![],
            link_wait: false,
            fail: None,
            syncing: false,
            back_until: 0.0,
            mini: false,
            list: None,
            list_until: 0.0,
        });
    }

    /// Ask the portal for a playable address, then open it in `slot` (0 is the main picture).
    /// `fresh` replaces the player. A pane change keeps the multi-view layout.
    #[allow(clippy::too_many_arguments)] // slot, portal request and start options, all needed
    fn start_stalker(
        &mut self,
        slot: usize,
        url: &str,
        title: &str,
        ua: Option<String>,
        now: f64,
        start_ms: i64,
        fresh: bool,
        external: bool,
        choice: usize,
    ) {
        self.portal_gen = self.portal_gen.wrapping_add(1);
        let generation = self.portal_gen;
        let (tx, rx) = std::sync::mpsc::channel();
        let playlists = self.s.playlists.clone();
        let agent = self.s.settings.user_agent.clone();
        let raw = url.to_string();
        let ctx = self.ui_ctx.clone();
        std::thread::spawn(move || {
            let r = crate::stalker::resolve(&playlists, &raw, &agent);
            let _ = tx.send(r);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.portal = Some(PortalLink {
            generation,
            rx,
            slot,
            title: title.to_string(),
            ua: ua.clone(),
            start_ms,
            external,
            choice,
            dismiss: false,
        });
        if !external && slot == 0 && (fresh || self.playing.is_none()) {
            self.release_extra_slots();
        }
        if external || slot != 0 {
            if external && fresh {
                self.toast(format!("Opening {title}…"), now);
            }
            return;
        }
        if fresh || self.playing.is_none() {
            self.playing = Some(Playback {
                title: title.to_string(),
                url: url.to_string(),
                ua,
                channel: None,
                item: None,
                resume_key: String::new(),
                started: now,
                banner_until: now + self.banner_s(),
                status: Default::default(),
                buffer_since: None,
                peek: None,
                panes: 1,
                pane: 0,
                pane_ch: vec![],
                link_wait: true,
                fail: None,
                syncing: false,
                back_until: 0.0,
                mini: false,
                list: None,
                list_until: 0.0,
            });
        } else if let Some(p) = self.playing.as_mut() {
            p.title = title.to_string();
            p.url = url.to_string();
            p.ua = ua;
            p.link_wait = true;
            p.fail = None;
            p.started = now;
        }
    }

    /// Ask the provider for episode titles and descriptions the playlist line does not carry.
    pub(crate) fn request_series(&mut self, playlist: u64, show: &str) {
        let key = (playlist, crate::model::norm(show));
        if key.1.is_empty()
            || self.series_info.contains_key(&key)
            || self.series_miss.contains(&key)
        {
            return;
        }
        if self.series_job.is_some() {
            return;
        }
        let Some(pl) = self.s.playlists.iter().find(|p| p.id == playlist).cloned() else {
            self.series_miss.insert(key);
            return;
        };
        let sample = self.lib.channels.iter().find(|c| {
            c.playlist == playlist
                && c.kind == Kind::Series
                && crate::model::norm(&crate::model::show_name(&c.name)) == key.1
        });
        let sample_url = sample.map(|c| c.url.clone()).unwrap_or_default();
        let group = sample.map(|c| c.group.clone()).unwrap_or_default();
        let Some(creds) = crate::xtream::creds(&pl, &sample_url) else {
            self.series_miss.insert(key);
            return;
        };
        let catalog = self.series_catalog.get(&playlist).cloned();
        let ua = if !self.s.settings.user_agent.is_empty() {
            self.s.settings.user_agent.clone()
        } else {
            sample
                .and_then(|c| c.user_agent.clone())
                .unwrap_or_default()
        };
        let show = show.to_string();
        let (tx, rx) = channel();
        let ctx = self.ui_ctx.clone();
        std::thread::spawn(move || {
            let out = crate::xtream::load_series(&creds, &ua, &show, &group, catalog);
            let _ = tx.send(out);
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.series_job = Some(SeriesJob { key, rx });
    }

    pub(crate) fn series_detail(
        &self,
        playlist: u64,
        show: &str,
    ) -> Option<&crate::xtream::SeriesDetail> {
        self.series_info.get(&(playlist, crate::model::norm(show)))
    }

    pub(crate) fn series_pending(&self, playlist: u64, show: &str) -> bool {
        self.series_job
            .as_ref()
            .is_some_and(|j| j.key == (playlist, crate::model::norm(show)))
    }

    fn poll_series(&mut self, now: f64) {
        let Some(job) = self.series_job.as_ref() else {
            return;
        };
        let ready = match job.rx.try_recv() {
            Ok(v) => Some(v),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(crate::xtream::LoadOut {
                catalog: None,
                detail: None,
                missing: false,
                error: Some("The lookup stopped.".into()),
            }),
        };
        let Some(ready) = ready else { return };
        let Some(job) = self.series_job.take() else {
            return;
        };
        if let Some(cat) = ready.catalog {
            self.series_catalog.insert(job.key.0, cat);
        }
        if let Some(detail) = ready.detail {
            self.apply_series(job.key.0, &job.key.1, &detail);
            self.series_info.insert(job.key, detail);
        } else {
            let known = self.show_has_titles(job.key.0, &job.key.1);
            self.series_miss.insert(job.key);
            if !ready.missing && !known && self.shot.is_none() {
                let why = ready
                    .error
                    .unwrap_or_else(|| "The provider did not answer.".into());
                self.toast(format!("Episode names could not be loaded. {why}"), now);
            }
        }
    }

    fn show_has_titles(&self, playlist: u64, show_key: &str) -> bool {
        self.lib.channels.iter().any(|c| {
            c.playlist == playlist
                && c.kind == Kind::Series
                && crate::model::norm(&crate::model::show_name(&c.name)) == show_key
                && crate::model::episode_title_known(&crate::model::best_episode_title(
                    &c.name,
                    &c.tvg_name,
                    &c.ep_title,
                ))
        })
    }

    fn reapply_series(&mut self) {
        let saved: Vec<_> = self
            .series_info
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for ((playlist, show), detail) in saved {
            self.apply_series(playlist, &show, &detail);
        }
    }

    fn same_stream_id(a: &str, b: &str) -> bool {
        let ta = a.trim_start_matches('0');
        let tb = b.trim_start_matches('0');
        a == b || (!ta.is_empty() && ta == tb)
    }

    fn apply_series(
        &mut self,
        playlist: u64,
        show_key: &str,
        detail: &crate::xtream::SeriesDetail,
    ) {
        for c in &mut self.lib.channels {
            if c.playlist != playlist || c.kind != Kind::Series {
                continue;
            }
            if crate::model::norm(&crate::model::show_name(&c.name)) != show_key {
                continue;
            }
            let sid = crate::xtream::stream_id(&c.url);
            let (mark, _) = crate::model::episode_label(&c.name);
            let ep = detail
                .episodes
                .iter()
                .find(|e| {
                    sid.as_ref()
                        .is_some_and(|id| Self::same_stream_id(id, &e.id))
                })
                .or_else(|| {
                    if mark.season == 0 || mark.episode == 0 {
                        None
                    } else {
                        detail
                            .episodes
                            .iter()
                            .find(|e| e.season == mark.season && e.episode == mark.episode)
                    }
                });
            let Some(ep) = ep else { continue };
            if !ep.title.is_empty() {
                c.ep_title = ep.title.clone();
            }
            if c.plot.is_empty() && !ep.plot.is_empty() {
                c.plot = ep.plot.clone();
            }
            if c.runtime_s == 0 && ep.runtime_s > 0 {
                c.runtime_s = ep.runtime_s;
            }
            if c.rating.is_empty() {
                if !ep.rating.is_empty() {
                    c.rating = ep.rating.clone();
                } else if !detail.rating.is_empty() {
                    c.rating = detail.rating.clone();
                }
            }
            if c.logo.is_none() {
                c.logo = ep.image.clone();
            }
        }
    }

    pub(crate) fn request_vod(&mut self, c: &crate::model::Channel) {
        if self.vod_job.is_some() || self.library_gen != self.load_gen {
            return;
        }
        let Some(id) = crate::xtream::stream_id(&c.url) else {
            return;
        };
        let key = (c.playlist, id);
        if self.vod_info.contains_key(&key) {
            return;
        }
        let Some(pl) = self.s.playlists.iter().find(|p| p.id == c.playlist) else {
            return;
        };
        let Some(creds) = crate::xtream::creds(pl, &c.url) else {
            return;
        };
        let ua = if self.s.settings.user_agent.is_empty() {
            c.user_agent.clone().unwrap_or_default()
        } else {
            self.s.settings.user_agent.clone()
        };
        let (tx, rx) = channel();
        let ctx = self.ui_ctx.clone();
        let id = key.1.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::xtream::load_vod(&creds, &ua, &id));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        self.vod_job = Some(VodJob {
            key,
            generation: self.load_gen,
            rx,
        });
    }

    pub(crate) fn film_detail(
        &self,
        c: &crate::model::Channel,
    ) -> Option<&crate::xtream::VodDetail> {
        let id = crate::xtream::stream_id(&c.url)?;
        self.vod_info.get(&(c.playlist, id))?.as_ref()
    }

    fn poll_vod(&mut self) {
        let Some(job) = self.vod_job.as_ref() else {
            return;
        };
        let detail = match job.rx.try_recv() {
            Ok(detail) => detail,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let Some(job) = self.vod_job.take() else {
            return;
        };
        if job.generation != self.load_gen {
            return;
        }
        if let Some(detail) = &detail {
            for &i in &self.lib.movies {
                let c = &mut self.lib.channels[i];
                if c.playlist == job.key.0
                    && crate::xtream::stream_id(&c.url).as_ref() == Some(&job.key.1)
                {
                    Self::apply_vod(c, detail);
                }
            }
        }
        self.vod_info.insert(job.key, detail);
    }

    /// Asks Wikidata for ratings of these grid items (channel indices) that have none yet.
    pub(crate) fn want_wikidata(&mut self, items: &[usize]) {
        if !self.s.settings.wikidata_ratings || items.is_empty() {
            return;
        }
        let mut batch = Vec::new();
        for &i in items {
            let Some(c) = self.lib.channels.get(i) else {
                continue;
            };
            if !c.rating.is_empty() {
                continue;
            }
            let (key, name) = match c.kind {
                Kind::Movie => (c.key.clone(), c.name.clone()),
                Kind::Series => {
                    let show = crate::screens::show_name(&c.name);
                    (format!("show:{show}"), show)
                }
                Kind::Live => continue,
            };
            if self.wd_found.contains_key(&key) {
                continue;
            }
            let want = crate::wikidata::title_year(&name);
            if want.title.is_empty() {
                continue;
            }
            self.wd_found.insert(key.clone(), None);
            batch.push((key, want));
        }
        if batch.is_empty() {
            return;
        }
        if self.wd_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<(String, crate::wikidata::Want)>>();
            let (rtx, rrx) = std::sync::mpsc::channel();
            let ctx = self.ui_ctx.clone();
            std::thread::spawn(move || {
                while let Ok(mut wants) = rx.recv() {
                    // Take everything queued meanwhile, then ask in batches.
                    while let Ok(more) = rx.try_recv() {
                        wants.extend(more);
                    }
                    for chunk in wants.chunks(crate::wikidata::BATCH) {
                        let list: Vec<_> = chunk.iter().map(|(_, w)| w.clone()).collect();
                        let Ok(found) = crate::wikidata::lookup(&list) else {
                            continue;
                        };
                        let out: Vec<_> = chunk.iter().map(|(k, _)| k.clone()).zip(found).collect();
                        if rtx.send(out).is_err() {
                            return;
                        }
                        if let Some(ctx) = &ctx {
                            ctx.request_repaint();
                        }
                    }
                }
            });
            self.wd_tx = Some(tx);
            self.wd_rx = Some(rrx);
        }
        if let Some(tx) = &self.wd_tx {
            let _ = tx.send(batch);
        }
    }

    /// Takes in ratings the Wikidata worker has found.
    fn poll_wikidata(&mut self) {
        let Some(rx) = &self.wd_rx else { return };
        let mut got = false;
        while let Ok(found) = rx.try_recv() {
            for (k, r) in found {
                got |= r.is_some();
                self.wd_found.insert(k, r);
            }
        }
        if got {
            self.reapply_wikidata();
        }
    }

    fn reapply_wikidata(&mut self) {
        if !self.wd_found.values().any(Option::is_some) {
            return;
        }
        for c in self.lib.channels.iter_mut().filter(|c| c.rating.is_empty()) {
            let key = match c.kind {
                Kind::Movie => c.key.clone(),
                Kind::Series => format!("show:{}", crate::screens::show_name(&c.name)),
                Kind::Live => continue,
            };
            if let Some(Some(r)) = self.wd_found.get(&key) {
                c.rating.clone_from(r);
            }
        }
    }

    fn reapply_vod(&mut self) {
        if self.vod_info.is_empty() {
            return;
        }
        for &i in &self.lib.movies {
            let c = &mut self.lib.channels[i];
            if let Some(id) = crate::xtream::stream_id(&c.url)
                && let Some(Some(detail)) = self.vod_info.get(&(c.playlist, id))
            {
                Self::apply_vod(c, detail);
            }
        }
    }

    fn apply_vod(c: &mut crate::model::Channel, detail: &crate::xtream::VodDetail) {
        if c.rating.is_empty() {
            c.rating.clone_from(&detail.rating);
        }
        if c.plot.is_empty() {
            c.plot.clone_from(&detail.plot);
        }
        if c.runtime_s == 0 {
            c.runtime_s = detail.runtime_s;
        }
    }

    fn apply_ratings(lib: &mut Library, updates: &[(usize, String)]) {
        for (i, rating) in updates {
            if let Some(c) = lib.channels.get_mut(*i).filter(|c| c.rating.is_empty()) {
                c.rating.clone_from(rating);
            }
        }
    }

    fn poll_portal(&mut self, now: f64) {
        let Some(job) = self.portal.as_ref() else {
            return;
        };
        if job.generation != self.portal_gen {
            return;
        }
        let ready = match job.rx.try_recv() {
            Ok(r) => Some(r),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Some(Err("The portal lookup stopped.".into()))
            }
        };
        let Some(ready) = ready else { return };
        let Some(job) = self.portal.take() else {
            return;
        };
        if job.generation != self.portal_gen {
            return;
        }
        match ready {
            Ok(url) => {
                if job.external {
                    match player::play(&url, &job.title, job.ua.as_deref(), job.choice) {
                        Ok(p) => {
                            if job.dismiss {
                                self.close_player();
                            }
                            self.toast(format!("Opening {} in {}", job.title, p), now);
                        }
                        Err(e) => self.toast(e, now),
                    }
                    return;
                }
                self.push_audio_prefs();
                crate::video::open_slot(job.slot, &url, job.ua.as_deref(), job.start_ms);
                self.apply_sync_offsets();
                if job.slot == 0
                    && let Some(p) = self.playing.as_mut()
                {
                    p.url = url;
                    p.link_wait = false;
                    p.fail = None;
                }
            }
            Err(e) => {
                if job.slot == 0
                    && let Some(p) = self.playing.as_mut()
                {
                    p.link_wait = false;
                    p.fail = Some(e.clone());
                }
                self.toast(e, now);
            }
        }
    }

    fn sleep_check(&mut self, now: f64) {
        if self.playing.is_none() {
            return;
        }
        let mode = self.s.settings.sleep_min;
        let due = match mode {
            0 => return,
            -1 => {
                let Some(ci) = self.playing.as_ref().and_then(|p| p.channel) else {
                    return;
                };
                let Some(pg) = self.lib.program_at(ci, self.now) else {
                    return;
                };
                pg.stop
            }
            n if n > 0 => {
                let from = *self.sleep_from.get_or_insert(self.now);
                from + n * 60
            }
            _ => return,
        };
        if self.now >= due {
            self.s.settings.sleep_min = 0;
            self.sleep_from = None;
            self.dirty = true;
            self.close_player();
            self.toast("Sleep timer", now);
        }
    }

    /// Text for the player banner while a sleep timer is running.
    pub(crate) fn sleep_label(&self) -> Option<String> {
        let left = match self.s.settings.sleep_min {
            0 => return None,
            -1 => {
                let ci = self.playing.as_ref()?.channel?;
                let pg = self.lib.program_at(ci, self.now)?;
                pg.stop.saturating_sub(self.now)
            }
            n if n > 0 => {
                let from = self.sleep_from.unwrap_or(self.now);
                (from + n * 60).saturating_sub(self.now)
            }
            _ => return None,
        };
        if self.s.settings.sleep_min == -1 {
            Some(format!(
                "Sleep · {} min left in this programme",
                (left / 60).max(1)
            ))
        } else if left >= 60 {
            Some(format!("Sleep in {} min", (left + 59) / 60))
        } else {
            Some(format!("Sleep in {left}s"))
        }
    }

    /// Restart the countdown after Settings → Player changes the sleep timer.
    pub(crate) fn arm_sleep(&mut self) {
        let m = self.s.settings.sleep_min;
        self.sleep_from = if m > 0 { Some(self.now) } else { None };
    }

    fn stream_ua(&self, channel_ua: Option<String>) -> Option<String> {
        channel_ua.or_else(|| {
            (!self.s.settings.user_agent.is_empty()).then(|| self.s.settings.user_agent.clone())
        })
    }

    fn release_extra_slots(&self) {
        for s in 1..4 {
            crate::video::stop_slot(s);
        }
        crate::video::set_volume(0, 1.0);
    }

    /// Remember a live channel the way a normal zap does.
    fn note_channel(&mut self, i: usize) {
        let Some(c) = self.lib.channels.get(i) else {
            return;
        };
        let key = c.key.clone();
        if !self.zap.contains(&i) {
            let list = self.cat_list(self.cat);
            self.zap = if list.contains(&i) {
                list
            } else {
                self.lib.live.clone()
            };
        }
        self.s.history.retain(|k| k != &key);
        self.s.history.insert(0, key.clone());
        self.s.history.truncate(self.s.settings.recent_count);
        self.s.last_channel = Some(key.clone());
        match self.s.watch_seconds.iter_mut().find(|(k, _)| k == &key) {
            Some(e) => e.1 += 1,
            None => self.s.watch_seconds.push((key, 1)),
        }
        self.version += 1;
        self.mark();
    }

    /// A channel the user hid, or one in a group they hid.
    pub(crate) fn hidden_channel(&self, c: &crate::model::Channel) -> bool {
        self.hidden.contains(&c.key) || self.s.hidden_groups.contains(&c.group)
    }

    /// Up / Down, the channel overlay, and multi-view use the same visible live channels.
    pub(crate) fn zap_list(&self, cur: usize) -> Vec<usize> {
        let list = if self.zap.contains(&cur) {
            &self.zap
        } else {
            &self.lib.live
        };
        list.iter()
            .copied()
            .filter(|&i| {
                self.lib
                    .channels
                    .get(i)
                    .is_some_and(|c| c.kind == Kind::Live && !self.hidden_channel(c))
            })
            .collect()
    }

    /// Change one pane without replacing the whole player. Slot 0 keeps the multi-view layout.
    pub(crate) fn retune_slot(&mut self, slot: usize, ci: usize, now: f64) {
        if self.lib.channels.get(ci).is_none() {
            return;
        }
        if self.is_blocked(ci, now) {
            if slot == 0 {
                self.set_panes(1, now);
                self.play(ci, now);
            } else {
                self.toast("Channel blocked", now);
            }
            return;
        }
        let c = self.lib.channels[ci].clone();
        if slot == 0 {
            self.reset_stream_info();
        }
        let ua = self.stream_ua(c.user_agent.clone());
        let stalker = crate::stalker::is_stalker(&c.url);
        if stalker {
            self.start_stalker(
                slot,
                &c.url,
                &c.name,
                ua.clone(),
                now,
                0,
                false,
                false,
                self.s.settings.player,
            );
        } else {
            self.push_audio_prefs();
            crate::video::open_slot(slot, &c.url, ua.as_deref(), 0);
        }
        let focus = self.playing.as_ref().map(|p| p.pane).unwrap_or(0);
        let until = now + self.banner_s();
        if let Some(p) = self.playing.as_mut() {
            while p.pane_ch.len() <= slot {
                p.pane_ch.push(ci);
            }
            p.pane_ch[slot] = ci;
            if slot == 0 {
                p.title = c.name.clone();
                p.url = c.url.clone();
                p.ua = ua;
                p.channel = Some(ci);
                p.item = None;
                p.resume_key.clear();
                p.link_wait = stalker;
                p.fail = None;
                p.peek = None;
                p.started = now;
                p.banner_until = until;
            }
        }
        if slot == 0 && c.kind == Kind::Live {
            self.note_channel(ci);
        }
        crate::video::set_volume(slot, if slot == focus { 1.0 } else { 0.0 });
        self.apply_sync_offsets();
    }

    /// 1 closes the extra pictures. 2 and 4 open live channels beside the one in focus.
    pub(crate) fn set_panes(&mut self, n: u8, now: f64) {
        if n <= 1 {
            let ci = self
                .playing
                .as_ref()
                .and_then(|p| p.pane_ch.first().copied());
            let name = ci.and_then(|i| self.lib.channels.get(i).map(|c| c.name.clone()));
            let until = now + self.banner_s();
            self.release_extra_slots();
            if let Some(p) = self.playing.as_mut() {
                if let Some(ci) = ci {
                    p.channel = Some(ci);
                    if let Some(name) = name {
                        p.title = name;
                    }
                }
                p.panes = 1;
                p.pane = 0;
                p.pane_ch.clear();
                p.banner_until = until;
            }
            self.apply_sync_offsets();
            return;
        }
        let cur = self
            .playing
            .as_ref()
            .and_then(|p| p.pane_ch.get(p.pane).copied().or(p.channel));
        let Some(cur) = cur else {
            self.toast("Multi-view is for live TV", now);
            return;
        };
        if self.lib.channels.get(cur).map(|c| c.kind) != Some(Kind::Live) {
            self.toast("Multi-view is for live TV", now);
            return;
        }
        let live: Vec<usize> = self
            .zap_list(cur)
            .into_iter()
            .filter(|&i| i == cur || !self.is_blocked(i, now))
            .collect();
        let count = if n >= 4 { 4 } else { 2 };
        if live.len() < count {
            self.toast(
                if count == 4 {
                    "Need four live channels for this layout"
                } else {
                    "Need two live channels for multi-view"
                },
                now,
            );
            return;
        }
        let pos = live.iter().position(|x| *x == cur).unwrap_or(0);
        let chs: Vec<usize> = (0..count).map(|k| live[(pos + k) % live.len()]).collect();
        for (slot, &ci) in chs.iter().enumerate() {
            let same = slot == 0
                && self
                    .playing
                    .as_ref()
                    .is_some_and(|p| p.channel == Some(ci) && p.fail.is_none() && !p.link_wait);
            if same {
                if let Some(p) = self.playing.as_mut() {
                    if p.pane_ch.len() <= slot {
                        p.pane_ch.resize(slot + 1, ci);
                    }
                    p.pane_ch[slot] = ci;
                }
            } else {
                self.retune_slot(slot, ci, now);
            }
        }
        for s in chs.len()..4 {
            crate::video::stop_slot(s);
        }
        let name = self.lib.channels.get(cur).map(|c| c.name.clone());
        let until = now + self.banner_s();
        if let Some(p) = self.playing.as_mut() {
            p.panes = chs.len() as u8;
            p.pane = 0;
            p.pane_ch = chs;
            p.channel = Some(cur);
            if let Some(name) = name {
                p.title = name;
            }
            p.banner_until = until;
        }
        for s in 0..count {
            crate::video::set_volume(s, if s == 0 { 1.0 } else { 0.0 });
        }
        self.apply_sync_offsets();
    }

    pub(crate) fn focus_pane(&mut self, pane: usize) {
        let n = self
            .playing
            .as_ref()
            .map(|p| p.panes.max(1) as usize)
            .unwrap_or(1);
        if n == 0 {
            return;
        }
        let pane = pane % n;
        if let Some(p) = self.playing.as_mut() {
            p.pane = pane;
        }
        for s in 0..n {
            crate::video::set_volume(s, if s == pane { 1.0 } else { 0.0 });
        }
        self.apply_sync_offsets();
    }

    /// Move the focused pane to another live channel, skipping ones already on screen.
    pub(crate) fn shift_pane(&mut self, d: i32, now: f64) {
        let Some(p) = self.playing.as_ref() else {
            return;
        };
        let slot = p.pane.min(3);
        let Some(cur) = p.pane_ch.get(slot).copied().or(p.channel) else {
            return;
        };
        let list = self.zap_list(cur);
        if list.is_empty() {
            return;
        }
        let occupied = p.pane_ch.clone();
        let pos = list.iter().position(|x| *x == cur).unwrap_or(0) as i32;
        let mut next = cur;
        for k in 1..=list.len() as i32 {
            let cand = list[(pos + d * k).rem_euclid(list.len() as i32) as usize];
            let used = occupied
                .iter()
                .enumerate()
                .any(|(i, c)| i != slot && *c == cand);
            if !used {
                next = cand;
                break;
            }
        }
        if next != cur {
            self.retune_slot(slot, next, now);
        }
    }

    /// OK in multi-view: the focused picture fills the screen.
    pub(crate) fn fullscreen_pane(&mut self, now: f64) {
        let Some(p) = self.playing.as_ref() else {
            return;
        };
        if p.panes <= 1 {
            return;
        }
        let pane = p.pane;
        let ci = p.pane_ch.get(pane).copied();
        if pane != 0
            && let Some(ci) = ci
        {
            self.retune_slot(0, ci, now);
        }
        self.set_panes(1, now);
    }

    pub(crate) fn toggle_later(&mut self, i: usize, now: f64) {
        let Some(c) = self.lib.channels.get(i) else {
            return;
        };
        if c.kind == Kind::Live {
            return;
        }
        let key = c.key.clone();
        let added = App::toggle_in(&mut self.s.watch_later, &key);
        self.dirty = true;
        self.toast(
            if added {
                "Saved to Watch later"
            } else {
                "Removed from Watch later"
            },
            now,
        );
    }

    /// Mark a film or episode watched, or clear that mark. Live TV is left alone.
    pub(crate) fn set_watched(&mut self, i: usize, on: bool, now: f64) {
        let Some(key) = self
            .lib
            .channels
            .get(i)
            .filter(|c| c.kind != Kind::Live)
            .map(|c| c.key.clone())
        else {
            return;
        };
        if on {
            self.note_watched(&key);
            self.toast("Marked as watched", now);
        } else {
            self.s.watched.retain(|k| k != &key);
            self.s.progress.retain(|p| p.key != key);
            self.toast("Marked as unwatched", now);
        }
        self.mark();
    }

    fn note_watched(&mut self, key: &str) {
        if !self.s.watched.contains(&key.to_string()) {
            self.s.watched.insert(0, key.to_string());
        }
        self.s.progress.retain(|p| p.key != key);
        self.s.watch_later.retain(|k| k != key);
    }

    /// Error card "another player app". A portal address is resolved first.
    pub(crate) fn open_in_other_app(&mut self, now: f64) {
        let Some(p) = self.playing.as_ref() else {
            return;
        };
        let (url, title, ua) = (p.url.clone(), p.title.clone(), p.ua.clone());
        if crate::stalker::is_stalker(&url) {
            self.start_stalker(0, &url, &title, ua, now, 0, false, true, 0);
            if let Some(job) = self.portal.as_mut() {
                job.dismiss = true;
            }
            self.toast(format!("Opening {title}…"), now);
            return;
        }
        match player::play(&url, &title, ua.as_deref(), 0) {
            Ok(app) => {
                self.close_player();
                self.toast(format!("Opening {title} in {app}"), now);
            }
            Err(_) => self.toast("No other player app is installed on this TV", now),
        }
    }

    pub fn remind(&mut self, ch: usize, start: i64, stop: i64, title: &str, now: f64) {
        let key = self.lib.channels[ch].key.clone();
        if let Some(p) = self
            .s
            .reminders
            .iter()
            .position(|r| r.channel_key == key && r.start == start)
        {
            self.s.reminders.remove(p);
            self.toast("Reminder removed", now);
        } else {
            self.s.reminders.push(Reminder {
                channel_key: key,
                channel_name: self.lib.channels[ch].name.clone(),
                title: title.to_string(),
                start,
                stop,
                fired: false,
            });
            self.toast("Reminder set", now);
        }
        self.mark();
    }

    pub fn has_reminder(&self, ch: usize, start: i64) -> bool {
        let key = &self.lib.channels[ch].key;
        self.s
            .reminders
            .iter()
            .any(|r| &r.channel_key == key && r.start == start)
    }

    /// Scheduled or running recording on channel `ch` that covers time `at`.
    pub fn recording_at(&self, ch: usize, at: i64) -> Option<u64> {
        let key = &self.lib.channels.get(ch)?.key;
        self.s
            .recordings
            .iter()
            .find(|r| {
                &r.channel_key == key
                    && matches!(r.state, RecState::Scheduled | RecState::Recording)
                    && at >= r.start
                    && at < r.stop
            })
            .map(|r| r.id)
    }

    /// Stop a running recording (the file is kept) or cancel a scheduled one.
    pub fn stop_recording(&mut self, id: u64, now: f64) {
        let Some(state) = self
            .s
            .recordings
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.state.clone())
        else {
            return;
        };
        if state == RecState::Recording {
            if let Some(h) = self.recs.get(&id) {
                h.stop.store(true, Ordering::Relaxed);
            }
            self.toast("Recording stopped", now);
        } else {
            self.s.recordings.retain(|r| r.id != id);
            self.toast("Recording cancelled", now);
        }
        self.mark();
    }

    /// Record button: starts/schedules a recording, or stops the one already covering `start`.
    pub fn schedule_recording(&mut self, ch: usize, start: i64, stop: i64, title: &str, now: f64) {
        if let Some(id) = self.recording_at(ch, start) {
            return self.stop_recording(id, now);
        }
        let c = &self.lib.channels[ch];
        let id = self.s.next_id.max(1);
        self.s.next_id = id + 1;
        let safe: String = format!("{} - {}", c.name, title)
            .chars()
            .map(|x| {
                if x.is_alphanumeric() || x == ' ' || x == '-' {
                    x
                } else {
                    '_'
                }
            })
            .collect();
        use chrono::TimeZone;
        let stamp = chrono::Local
            .timestamp_opt(start, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H.%M").to_string())
            .unwrap_or_default();
        let dir = std::path::Path::new(&self.s.settings.recordings_dir);
        let stem = format!("{stamp} {safe}");
        let mut path = dir.join(format!("{stem}.ts"));
        let mut suffix = id;
        // The recorder appends when resuming. Give each new recording its own file.
        while path.exists()
            || self
                .s
                .recordings
                .iter()
                .any(|r| std::path::Path::new(&r.file) == path)
        {
            path = dir.join(format!("{stem} ({suffix}).ts"));
            suffix += 1;
        }
        let url = c.url.clone();
        self.s.recordings.push(Recording {
            id,
            channel_key: c.key.clone(),
            channel_name: c.name.clone(),
            title: title.to_string(),
            url,
            start: start - self.s.settings.rec_before_min * 60,
            stop: stop + self.s.settings.rec_after_min * 60,
            file: path.to_string_lossy().into_owned(),
            state: RecState::Scheduled,
            bytes: 0,
        });
        let msg = if start <= self.now {
            "Recording is started till the program end"
        } else {
            "Recording is scheduled"
        };
        self.toast(msg, now);
        self.mark();
    }

    // ---------- per-frame background work ----------

    fn replace_library(&mut self, lib: Library, now: f64) {
        let old = &self.lib.channels;
        let remap = |i: usize| old.get(i).and_then(|c| lib.by_key.get(&c.key).copied());
        let indices_changed = old.iter().enumerate().any(|(i, _)| remap(i) != Some(i));
        if !indices_changed {
            self.lib = lib;
            return;
        }

        self.sel = self.sel.and_then(remap);
        self.guide_sel = self.guide_sel.and_then(|(i, at)| remap(i).map(|i| (i, at)));
        self.vod_sel = self.vod_sel.and_then(remap);
        self.zap = self.zap.iter().filter_map(|&i| remap(i)).collect();
        self.menu = None; // Menu actions are tied to the rows they were opened from.
        self.list_for = self.list_for.and_then(remap);
        self.pin = self.pin.take().and_then(|(action, code)| {
            let action = match action {
                PinAction::Play(i) => PinAction::Play(remap(i)?),
                PinAction::Preview(i) => PinAction::Preview(remap(i)?),
                PinAction::Unlock => PinAction::Unlock,
            };
            Some((action, code))
        });

        let mut close_live = false;
        let mut collapse_panes = false;
        if let Some(p) = self.playing.as_mut() {
            if let Some(i) = p.channel {
                p.channel = remap(i);
                close_live = p.channel.is_none();
                // Keep the main slot's identity through close_player so it can't save live progress.
                if close_live {
                    p.channel = Some(i);
                }
            }
            p.item = p.item.and_then(remap);
            p.peek = p.peek.and_then(remap);
            p.list = p.list.and_then(remap);
            if let Some(panes) = p
                .pane_ch
                .iter()
                .map(|&i| remap(i))
                .collect::<Option<Vec<_>>>()
            {
                p.pane_ch = panes;
            } else {
                p.pane_ch.clear();
                collapse_panes = true;
            }
        }
        self.lib = lib;
        if close_live {
            self.close_player();
        } else if collapse_panes {
            self.set_panes(1, now);
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let t = ctx.input(|i| i.time);
        self.ui_ctx = Some(ctx.clone());
        self.frame_time = t;
        self.now = chrono::Utc::now().timestamp();
        self.poll_portal(t);
        self.poll_series(t);
        self.poll_vod();
        self.poll_wikidata();
        self.sleep_check(t);
        self.update.poll(ctx);
        if self.shot.is_none()
            && let Some(s) = self.speed.as_mut()
        {
            s.poll(ctx);
        }
        self.launch_notices(ctx, t);
        while let Ok(m) = self.rx.try_recv() {
            match m {
                // A load replaced by a newer one (Restore, a playlist added from the phone, a
                // setting changed mid-load) must not overwrite the newer result.
                Msg::Status(g, _)
                | Msg::Done(g, ..)
                | Msg::Channels(g, _)
                | Msg::Ratings(g, ..)
                    if g != self.load_gen => {}
                Msg::Status(_, s) => self.loading = Some(s),
                Msg::Ratings(g, playlist, updates, catalog) => {
                    if let Some(cat) = catalog {
                        self.series_catalog.insert(playlist, cat);
                    }
                    if self.library_gen == g {
                        Self::apply_ratings(&mut self.lib, &updates);
                    }
                    if self.loading.is_some() {
                        self.pending_ratings.extend(updates);
                    }
                }
                // First load: open the app on the channels while the TV guide downloads. Later
                // reloads wait for Done so the guide on screen doesn't blank out meanwhile.
                Msg::Channels(g, lib) => {
                    if !self.boot_loaded {
                        self.lib = *lib;
                        self.library_gen = g;
                        Self::apply_ratings(&mut self.lib, &self.pending_ratings);
                        self.reapply_vod();
                        self.reapply_wikidata();
                        self.reapply_wikidata();
                        self.series_miss.clear();
                        self.reapply_series();
                        self.boot_loaded = true;
                        self.early_lib = true;
                        self.version += 1;
                        self.sel = self
                            .s
                            .last_channel
                            .as_ref()
                            .and_then(|k| self.lib.by_key.get(k).copied())
                            .or_else(|| self.lib.live.first().copied());
                        self.scroll_to_sel = true;
                    }
                }
                Msg::Done(g, mut lib, errors, guide_failed) => {
                    // A guide that failed to download keeps its programmes until it loads again.
                    if guide_failed {
                        lib.carry_guides(&mut self.lib);
                    }
                    self.replace_library(*lib, t);
                    self.library_gen = g;
                    Self::apply_ratings(&mut self.lib, &std::mem::take(&mut self.pending_ratings));
                    self.reapply_vod();
                    self.reapply_wikidata();
                    self.series_miss.clear();
                    self.reapply_series();
                    self.loading = None;
                    self.boot_loaded = true;
                    self.version += 1;
                    let n = self.lib.live.len();
                    if !errors.is_empty() {
                        for e in &errors {
                            self.toasts.push(Toast {
                                text: e.clone(),
                                until: t + 8.0,
                                action: None,
                            });
                        }
                    } else if !self.s.playlists.is_empty() && self.shot.is_none() {
                        self.toast(format!("{} channels ready", n), t);
                    }
                    self.errors = errors;
                    // After an early channel list the channels keep their order, so whatever is
                    // selected stays put; otherwise go to the last channel watched.
                    if !std::mem::take(&mut self.early_lib)
                        || self.sel.is_none_or(|i| i >= self.lib.channels.len())
                    {
                        self.sel = self
                            .s
                            .last_channel
                            .as_ref()
                            .and_then(|k| self.lib.by_key.get(k).copied())
                            .or_else(|| self.lib.live.first().copied());
                        self.scroll_to_sel = true;
                    }
                    // Screenshot hooks: open a series page, and seed Continue watching.
                    if self.shot.is_some()
                        && std::env::var("LUMEN_DETAIL").is_ok()
                        && let Some(&i) = self.lib.series.first()
                    {
                        self.screen = Screen::Shows;
                        self.vod_sel = Some(i);
                        self.nav.zone = crate::nav::Zone::VodDetail;
                    }
                    // Screenshot hook: the player on the first channel with stream info on
                    // (LUMEN_INFO=1 compact, 2 detailed).
                    if let (true, Ok(m)) = (self.shot.is_some(), std::env::var("LUMEN_INFO")) {
                        self.s.settings.stream_info = m.parse().unwrap_or(2).min(2);
                        if let Some(&i) = self.lib.live.first() {
                            let (url, name) = (
                                self.lib.channels[i].url.clone(),
                                self.lib.channels[i].name.clone(),
                            );
                            self.open_built_in(&url, &name, None, t, 0, None);
                            if let Some(p) = self.playing.as_mut() {
                                p.channel = Some(i);
                                // LUMEN_LIST=1: the channel list over the video. LUMEN_MINI=1: the Live TV preview.
                                if std::env::var("LUMEN_LIST").is_ok() {
                                    p.list = self.lib.live.get(3).copied();
                                    p.list_until = f64::MAX;
                                }
                                p.mini = std::env::var("LUMEN_MINI").is_ok();
                            }
                            self.sel = Some(i);
                        }
                    }
                    if self.shot.is_some() && std::env::var("LUMEN_PROGRESS").is_ok() {
                        for &i in self
                            .lib
                            .movies
                            .iter()
                            .take(1)
                            .chain(self.lib.series.iter().take(1))
                        {
                            let c = &self.lib.channels[i];
                            self.s.progress.push(store::WatchProgress {
                                key: c.key.clone(),
                                title: c.name.clone(),
                                pos_ms: 18 * 60 * 1000,
                                dur_ms: 90 * 60 * 1000,
                                at: self.now,
                            });
                        }
                    }
                }
            }
        }
        // Automatic playlist + guide update every "Update interval, hours" (0 = manually).
        if self.last_epg_update == 0.0 {
            self.last_epg_update = t;
        }
        let every = self.s.settings.epg_interval_h;
        if every > 0
            && self.loading.is_none()
            && self.shot.is_none()
            && t - self.last_epg_update > every as f64 * 3600.0
        {
            self.last_epg_update = t;
            self.reload(ctx);
        }
        // Reminders.
        let before = self.s.settings.remind_before_min * 60;
        let mut fired = vec![];
        for r in self.s.reminders.iter_mut() {
            if !r.fired && self.now >= r.start - before && self.now < r.stop {
                r.fired = true;
                fired.push((
                    format!(
                        "{} · {} starts {}",
                        r.channel_name,
                        r.title,
                        if self.now >= r.start {
                            "now".to_string()
                        } else {
                            format!("in {} min", (r.start - self.now + 59) / 60)
                        }
                    ),
                    r.channel_key.clone(),
                ));
            }
        }
        // "Popup timeout, sec": 0 (None) keeps the reminder until it is dismissed.
        // Shown as a pop-up the remote can answer (Watch now / Dismiss); a toast if one is already open.
        let popup = self.s.settings.reminder_popup_s;
        let until = if popup == 0 {
            f64::INFINITY
        } else {
            t + popup as f64
        };
        for (text, key) in fired {
            match self.lib.by_key.get(&key).copied() {
                Some(i) if self.menu.is_none() && self.osk.is_none() && self.pin.is_none() => {
                    self.open_menu(
                        &text,
                        vec![
                            ("Watch now".into(), crate::nav::MenuAct::Play(i)),
                            ("Dismiss".into(), crate::nav::MenuAct::Close),
                        ],
                    );
                    if let Some(m) = self.menu.as_mut() {
                        m.until = until;
                    }
                }
                _ => self.toasts.push(Toast {
                    text,
                    until,
                    action: Some(key),
                }),
            }
            self.mark();
        }
        if self.menu.as_ref().is_some_and(|m| t > m.until) {
            self.menu = None;
        }
        self.s.reminders.retain(|r| r.stop > self.now - 3600);
        // Recordings.
        let ua = self.s.settings.user_agent.clone();
        for r in self.s.recordings.iter_mut() {
            match r.state {
                RecState::Scheduled if self.now >= r.start && self.shot.is_none() => {
                    if self.now >= r.stop {
                        r.state = RecState::Failed("Missed".into());
                        continue;
                    }
                    let h = player::record(r.url.clone(), r.file.clone(), r.stop, ua.clone());
                    self.recs.insert(r.id, h);
                    r.state = RecState::Recording;
                    self.dirty = true;
                }
                // Still marked as recording after the app was closed: carry on into the same file
                // until the program ends.
                RecState::Recording if !self.recs.contains_key(&r.id) && self.shot.is_none() => {
                    if self.now < r.stop {
                        let h = player::record(r.url.clone(), r.file.clone(), r.stop, ua.clone());
                        self.recs.insert(r.id, h);
                    } else {
                        r.state = if r.bytes > 0 {
                            RecState::Done
                        } else {
                            RecState::Failed("Interrupted".into())
                        };
                        self.dirty = true;
                    }
                }
                RecState::Recording => {
                    if let Some(h) = self.recs.get(&r.id) {
                        r.bytes = h.bytes.load(Ordering::Relaxed);
                        if h.done.load(Ordering::Relaxed) {
                            let err = h.error.lock().unwrap().clone();
                            r.state = recording_finish(r.bytes, err);
                            self.recs.remove(&r.id);
                            self.dirty = true;
                        }
                    }
                }
                _ => {}
            }
        }
        self.toasts.retain(|x| x.until > t);
        if self.dirty && t - self.last_save > 1.5 && self.shot.is_none() {
            store::save_in_background(&self.s);
            self.dirty = false;
            self.last_save = t;
        }
        let want = (self.s.settings.theme, self.s.settings.font_size);
        if want != self.applied_style {
            self.t = theme::Ui::new(want.0, want.1);
            self.t.apply(ctx);
            self.applied_style = want;
        }
    }

    // ---------- frame ----------

    fn rail(&mut self, ui: &mut egui::Ui) {
        if self.t.aurora {
            return self.aurora_rail(ui);
        }
        let t = self.t;
        let full = ui.max_rect();
        let p = ui.painter().clone();
        p.rect_filled(full, CornerRadius::ZERO, t.panel);
        p.line_segment(
            [full.right_top(), full.right_bottom()],
            egui::Stroke::new(1.0, t.line),
        );
        // Brand mark.
        let logo = Rect::from_center_size(
            egui::pos2(full.center().x, full.top() + 36.0),
            vec2(38.0, 38.0),
        );
        crate::brand::mark(&p, logo);
        // Fit all seven items (and the clock, when there is room) on short TV screens.
        let clock_h = if self.s.settings.show_clock && full.height() >= 640.0 {
            60.0 + theme::SAFE_Y - 12.0
        } else {
            0.0
        };
        let step = ((full.height() - 76.0 - clock_h) / NAV.len() as f32).clamp(50.0, 64.0);
        let item_h = step - 6.0;
        let mut y = full.top() + 76.0;
        for (scr, ic, label) in NAV {
            let r = Rect::from_min_size(
                egui::pos2(full.left() + 8.0, y),
                vec2(full.width() - 16.0, item_h),
            );
            let resp = ui.interact(r, ui.scope_id().with(label), Sense::CLICK);
            let active = self.screen == scr;
            let k = NAV.iter().position(|n| n.0 == scr).unwrap_or(0);
            if self.nav.zone == Zone::Rail && self.nav.rail == k && self.nav.show_focus() {
                widgets::focus_ring(&p, r, 12.0, &t);
            }
            if active {
                p.rect_filled(r, CornerRadius::same(12), t.sel_strong);
                p.rect_filled(
                    Rect::from_min_size(
                        egui::pos2(r.left(), r.top() + 10.0),
                        vec2(3.0, (r.height() - 20.0).max(8.0)),
                    ),
                    CornerRadius::same(2),
                    t.p.accent_light,
                );
            } else if resp.hovered() {
                p.rect_filled(r, CornerRadius::same(12), t.hover);
            }
            let col = if active {
                Color32::WHITE
            } else if resp.hovered() {
                t.text
            } else {
                t.dim
            };
            widgets::icon(
                &p,
                egui::pos2(r.center().x, r.top() + item_h * 0.38),
                20.0,
                ic,
                col,
            );
            p.text(
                egui::pos2(r.center().x, r.bottom() - 12.0),
                Align2::CENTER_CENTER,
                label,
                t.font(10.5),
                col,
            );
            if resp.clicked() {
                self.go_screen(scr);
            }
            y += step;
        }
        if clock_h > 0.0 {
            p.text(
                egui::pos2(full.center().x, full.bottom() - theme::SAFE_Y - 28.0),
                Align2::CENTER_CENTER,
                hm(self.now),
                t.font(15.0),
                t.text,
            );
            use chrono::TimeZone;
            let d = chrono::Local
                .timestamp_opt(self.now, 0)
                .single()
                .map(|d| d.format("%a %d").to_string())
                .unwrap_or_default();
            p.text(
                egui::pos2(full.center().x, full.bottom() - theme::SAFE_Y - 8.0),
                Align2::CENTER_CENTER,
                d,
                t.font(12.5),
                t.faint,
            );
        }
    }

    fn overlays(&mut self, ctx: &egui::Context) {
        let t = self.t;
        let now = ctx.input(|i| i.time);
        // Toasts, top-right in the header strip (newest first) so they never cover the
        // buttons being pressed; each slides in and fades out.
        let screen = ctx.content_rect();
        let mut y = screen.top() + theme::SAFE_Y;
        // Over full-screen video the top right holds the clock and stream info, so toasts go
        // top left there instead of covering them (unless the channel list has the left side).
        let left_side =
            self.fullscreen() && self.playing.as_ref().is_some_and(|p| p.list.is_none());
        let mut act: Option<String> = None;
        let mut close: Option<usize> = None;
        let mut moving = false;
        let mut spots: Vec<Rect> = Vec::new();
        for (k, toast) in self.toasts.iter().enumerate().rev().take(3) {
            // Up to three lines at 15 pt, so an error is read in full rather than cut off.
            let w = 420.0;
            let g = widgets::fit_rows(
                &ctx.layer_painter(egui::LayerId::background()),
                &toast.text,
                t.font(15.0),
                t.text,
                w - 32.0,
                3,
            );
            let h = g.rect.height() + 28.0 + if toast.action.is_some() { 44.0 } else { 0.0 };
            let id = egui::Id::unique(("toast_born", &toast.text, toast.until.to_bits()));
            let born = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
            let shot = self.shot.is_some();
            let enter = if shot {
                1.0
            } else {
                ((now - born) / 0.22).clamp(0.0, 1.0) as f32
            };
            let leave = if shot {
                1.0
            } else {
                ((toast.until - now) / 0.25).clamp(0.0, 1.0) as f32
            };
            moving |= enter < 1.0 || leave < 1.0;
            let ease = 1.0 - (1.0 - enter).powi(3);
            let x = if left_side {
                screen.left() + theme::SAFE_X - (1.0 - ease) * 40.0
            } else {
                screen.right() - w - theme::SAFE_X + (1.0 - ease) * 40.0
            };
            let r = Rect::from_min_size(egui::pos2(x, y), vec2(w, h));
            spots.push(r);
            egui::Area::new(egui::Id::unique(("toast", k)))
                .fixed_pos(r.min)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.multiply_opacity(ease.min(leave));
                    let p = ui.painter();
                    p.rect_filled(
                        r.translate(vec2(0.0, 4.0)),
                        CornerRadius::same(theme::RADIUS_CARD),
                        alpha(Color32::BLACK, 90),
                    );
                    widgets::status_card(p, r, &t);
                    p.galley(r.min + vec2(16.0, 14.0), g.clone(), t.text);
                    if let Some(key) = &toast.action {
                        let watch = egui::Button::new(
                            egui::RichText::new("Watch").color(Color32::WHITE).strong(),
                        )
                        .fill(t.p.accent)
                        .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL));
                        let dismiss =
                            egui::Button::new(egui::RichText::new("Dismiss").color(t.text))
                                .fill(alpha(Color32::WHITE, 16))
                                .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL));
                        let br = Rect::from_min_size(
                            egui::pos2(r.left() + 16.0, r.bottom() - 42.0),
                            vec2(96.0, 30.0),
                        );
                        if ui.put(br, watch).clicked() {
                            act = Some(key.clone());
                            close = Some(k);
                        }
                        let br2 = Rect::from_min_size(
                            egui::pos2(r.left() + 120.0, r.bottom() - 42.0),
                            vec2(96.0, 30.0),
                        );
                        if ui.put(br2, dismiss).clicked() {
                            close = Some(k);
                        }
                    }
                });
            y += h + 10.0;
        }
        widgets::set_toast_spots(ctx, spots);
        if moving {
            ctx.request_repaint();
        } else if let Some(next) = self
            .toasts
            .iter()
            .map(|x| x.until)
            .fold(None, |a: Option<f64>, u| Some(a.map_or(u, |a| a.min(u))))
            && next.is_finite()
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                (next - now - 0.25).max(0.0),
            ));
        }
        if let Some(k) = close {
            self.toasts.remove(k);
        }
        if let Some(key) = act
            && let Some(i) = self.lib.by_key.get(&key).copied()
        {
            self.play(i, now);
        }
        // Connection test, PIN pad, options menu and on-screen keyboard (overlays.rs).
        self.speed_overlay(ctx);
        self.pin_overlay(ctx, now);
        self.menu_overlay(ctx, now);
        self.voice_poll(ctx);
        self.osk_overlay(ctx);
    }

    /// Check the typed PIN (also called automatically once 4 digits are in).
    pub fn pin_submit(&mut self, now: f64) {
        let Some((action, code)) = self.pin.take() else {
            return;
        };
        if now < self.pin_wait_until {
            self.pin = Some((action, String::new()));
            return;
        }
        if code == self.s.settings.pin {
            self.unlocked = true;
            self.unlock_at = Some(now);
            self.pin_fail = 0;
            match action {
                PinAction::Play(i) => self.play_unlocked(i, now, false),
                PinAction::Preview(i) => self.play_unlocked(i, now, true),
                PinAction::Unlock => self.toast(
                    format!(
                        "Unlocked · {}",
                        store::PIN_MODES[self.s.settings.pin_mode.min(6)]
                    ),
                    now,
                ),
            }
        } else {
            self.pin_fail += 1;
            if self.pin_fail >= store::PIN_TRIES {
                self.pin_fail = 0;
                self.pin_wait_until = now + store::PIN_LOCKOUT_S;
            }
            self.toast("PIN is wrong. Try again.", now);
            self.pin = Some((action, String::new()));
        }
    }
}

impl App {
    fn paint_store_art(&mut self, ui: &mut egui::Ui, kind: &str) {
        let win = ui.ctx().content_rect();
        let p = ui.painter();
        p.rect_filled(win, 0, Color32::from_rgb(10, 13, 34));
        if kind == "banner" {
            crate::brand::wordmark(p, win.center(), win.width() * 0.84);
        } else {
            crate::brand::mark(
                p,
                Rect::from_center_size(win.center(), egui::Vec2::splat(win.height() * 0.78)),
            );
        }
        self.loading = None;
    }

    /// Startup news, held until the splash has gone so it is not hidden or skipped by a key
    /// press: a damaged save file, and a newer release. GitHub is checked once per launch in
    /// the background; a newer version gets a pop-up the remote can answer, or a toast if a
    /// pop-up is already open. A version skipped from that pop-up is not announced again.
    fn launch_notices(&mut self, ctx: &egui::Context, t: f64) {
        if self.shot.is_some() {
            return;
        }
        // At most once a day, so the pop-up is not on every launch and GitHub is not asked
        // every time the TV wakes. "Later" therefore means "tomorrow".
        const DAY: i64 = 20 * 3600;
        if !self.update_checked {
            self.update_checked = true;
            let st = &self.s.settings;
            if st.check_updates_on_start
                && (self.now - st.last_update_check >= DAY || self.now < st.last_update_check)
            {
                self.update.check_in_background(ctx);
                self.update_stamp_pending = true;
            }
        }
        if self.update_stamp_pending && self.update.answered() {
            self.update_stamp_pending = false;
            self.s.settings.last_update_check = self.now;
            self.dirty = true;
        }
        if self.splash_blocks_input(t) {
            return;
        }
        for text in std::mem::take(&mut self.after_splash) {
            self.toasts.push(Toast {
                text,
                until: t + 15.0,
                action: None,
            });
        }
        let Some(version) = self.update.take_announcement() else {
            return;
        };
        if version == self.s.settings.skipped_update {
            return;
        }
        let bytes = self.update.offered_bytes();
        let size = if bytes == 0 {
            String::new()
        } else {
            format!(" · {:.0} MB", (bytes as f64 / 1_048_576.0).max(1.0))
        };
        let text = format!("Lumen TV {version} is available{size}");
        if self.menu.is_none() && self.osk.is_none() && self.pin.is_none() {
            let install = if crate::platform::installs_here() {
                "Update now"
            } else {
                "What's new"
            };
            self.open_menu(
                &text,
                vec![
                    (install.into(), crate::nav::MenuAct::InstallUpdate),
                    ("Later".into(), crate::nav::MenuAct::Close),
                    (
                        "Skip this version".into(),
                        crate::nav::MenuAct::SkipUpdate(version),
                    ),
                ],
            );
            // Start on Later, and ignore OK briefly: a press meant for the screen behind must not
            // start an update.
            if let Some(m) = self.menu.as_mut() {
                m.idx = 1;
                m.armed_at = t + 0.6;
            }
        } else {
            self.toasts.push(Toast {
                text: format!("{text} · Settings > General to update"),
                until: t + 10.0,
                action: None,
            });
        }
    }

    /// Advance the launch splash. It covers the window until the first playlist update
    /// has finished and the mark has had time to play, then fades out.
    fn splash_advance(&mut self, now: f64) -> Splash {
        if self.shot.is_some() {
            return Splash::Off;
        }
        let started = *self.splash_at.get_or_insert(now);
        let (phase, leave) = splash_phase(now, started, self.boot_loaded, self.splash_leave);
        self.splash_leave = leave;
        phase
    }

    fn splash_blocks_input(&self, now: f64) -> bool {
        if self.shot.is_some() {
            return false;
        }
        let Some(started) = self.splash_at else {
            return true;
        };
        !matches!(
            splash_phase(now, started, self.boot_loaded, self.splash_leave).0,
            Splash::Off
        )
    }

    fn paint_splash(&self, ui: &mut egui::Ui, now: f64, opacity: f32) {
        let started = self.splash_at.unwrap_or(now);
        let local = (now - started).max(0.0) as f32;
        let win = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("lumen_splash"));
        let mut painter = ui.ctx().layer_painter(layer).with_clip_rect(win);
        painter.multiply_opacity(opacity);
        let status = self
            .loading
            .as_deref()
            .filter(|_| self.s.playlists.iter().any(|pl| pl.enabled));
        crate::brand::splash(&painter, win, local, status, &self.t);
    }
}

/// How long the launch splash stays up after the playlists are ready, so the animation can finish.
const SPLASH_MIN_S: f64 = 0.9;
/// Fade into the app once the splash is done.
const SPLASH_FADE_S: f64 = 0.35;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Splash {
    /// Full-screen, input held.
    Cover,
    /// App visible underneath. The value is the splash's remaining opacity.
    Fade(f32),
    Off,
}

/// `leave` is when the fade began. The splash stays up while the first load is still running,
/// and for at least [`SPLASH_MIN_S`] after the app opened.
fn splash_phase(now: f64, started: f64, loaded: bool, leave: Option<f64>) -> (Splash, Option<f64>) {
    let elapsed = (now - started).max(0.0);
    let leave = match leave {
        Some(t) => Some(t),
        None if loaded && elapsed >= SPLASH_MIN_S => Some(now),
        None => None,
    };
    match leave {
        None => (Splash::Cover, None),
        Some(t) => {
            let k = ((now - t) / SPLASH_FADE_S).clamp(0.0, 1.0);
            if k >= 1.0 {
                (Splash::Off, Some(t))
            } else {
                (Splash::Fade((1.0 - k * k) as f32), Some(t))
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Full-window brand previews. The packaged artwork is generated by assets/brand/render.cjs.
        if let Ok(kind) = std::env::var("LUMEN_ART") {
            self.paint_store_art(ui, &kind);
        } else {
            self.tick(&ctx);
            self.art.pump();
            let now = ui.input(|i| i.time);
            let phase = self.splash_advance(now);
            if matches!(phase, Splash::Cover) {
                self.paint_splash(ui, now, 1.0);
            } else {
                if matches!(phase, Splash::Off) {
                    self.pick_poll(&ctx);
                    self.nav_step(&ctx);
                    self.page_wrap(&ctx);
                    self.phone_poll(&ctx);
                }
                let t = self.t;
                if self.fullscreen() {
                    // Watching: the video fills the screen; menus, PIN pad and messages still show on top.
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        self.player_screen(ui);
                        self.channel_overlay(ui);
                    });
                    if matches!(phase, Splash::Off) {
                        self.overlays(&ctx);
                        // Menus and the channel list over the video mark their focus with the ring too.
                        self.ring.paint(&ctx, &t);
                    }
                    self.nav.fire = None;
                } else {
                    self.preview_tick(&ctx, now);
                    if t.aurora {
                        crate::aurora::backdrop(ui.painter(), ui.max_rect());
                    }
                    egui::Panel::left("rail")
                        .exact_size(if t.aurora { 94.0 } else { 84.0 })
                        .resizable(false)
                        .show_separator_line(false)
                        .frame(egui::Frame::NONE.fill(if t.aurora {
                            Color32::TRANSPARENT
                        } else {
                            t.panel
                        }))
                        .show(ui, |ui| self.rail(ui));
                    egui::CentralPanel::no_frame().show(ui, |ui| {
                        let r = ui.max_rect();
                        if !t.aurora {
                            widgets::gradient(
                                ui.painter(),
                                r,
                                theme::mix(t.p.dark, t.base, 0.2),
                                t.base,
                                t.base,
                                theme::mix(t.base, Color32::BLACK, 0.3),
                            );
                        }
                        // Screen change: the new screen fades in and settles up into place (220 ms, ease-out).
                        let now = ui.input(|i| i.time);
                        let view = self.view_key();
                        if self.shown_screen != Some(self.screen) || self.shown_view != view {
                            self.shown_screen = Some(self.screen);
                            self.shown_view = view;
                            self.screen_since = now;
                        }
                        let k = ((now - self.screen_since) / 0.22).clamp(0.0, 1.0) as f32;
                        let ease = 1.0 - (1.0 - k).powi(3);
                        if k < 1.0 && self.shot.is_none() {
                            ui.ctx().request_repaint();
                        }
                        let ease = if self.shot.is_some() || !matches!(phase, Splash::Off) {
                            1.0
                        } else {
                            ease
                        };
                        let rise = if t.aurora { 8.0 } else { 14.0 };
                        let inner = r
                            .shrink2(vec2(24.0, 18.0))
                            .translate(vec2(0.0, (1.0 - ease) * rise));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                            ui.multiply_opacity(if t.aurora { 0.32 + 0.68 * ease } else { ease });
                            match self.screen {
                                Screen::Tv => self.tv(ui),
                                Screen::Guide => self.guide(ui),
                                Screen::Movies => self.vod(ui, Kind::Movie),
                                Screen::Shows => self.vod(ui, Kind::Series),
                                Screen::Search => self.search(ui),
                                Screen::Recordings => self.library(ui),
                                Screen::Settings => self.settings(ui),
                            }
                        });
                    });
                    if matches!(phase, Splash::Off) {
                        self.overlays(&ctx);
                        self.page_ring(&ctx);
                        let t = self.t;
                        self.ring.paint(&ctx, &t);
                    }
                    self.nav.fire = None;
                }
                if let Splash::Fade(opacity) = phase {
                    self.paint_splash(ui, now, opacity);
                }
            }
            if !matches!(phase, Splash::Off) {
                ctx.request_repaint();
            }
            // The colour grid publishes its id while Appearance is drawn. Anywhere else, forget it
            // so Left / Right go back to moving focus.
            if self.screen != Screen::Settings || self.settings_tab != 2 {
                self.nav.theme_focus = None;
                self.nav.theme_nudge = 0;
            }
        }

        // While loading, the spinner animates: draw every frame so it turns smoothly (at 10 fps it
        // visibly stepped). Otherwise keep the clock and progress bars moving without burning CPU.
        if self.loading.is_some() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        }

        if let Some(sh) = self.shot.as_mut() {
            ctx.request_repaint();
            sh.frames += 1;
            if sh.done.load(Ordering::Relaxed) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if sh.frames >= 120
                && !sh.requested
                && self.loading.is_none()
                && (!self.art.busy() || sh.frames >= 1200)
            {
                sh.requested = true;
                let path = sh.path.clone();
                let done = sh.done.clone();
                let c2 = ctx.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                    egui::ScreenshotCallback::new(move |img| {
                        let [w, h] = img.size;
                        let mut buf = Vec::with_capacity(w * h * 4);
                        for px in &img.pixels {
                            buf.extend_from_slice(&[px.r(), px.g(), px.b(), 255]);
                        }
                        if let Some(parent) = std::path::Path::new(&path).parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if let Err(e) = image::save_buffer(
                            &path,
                            &buf,
                            w as u32,
                            h as u32,
                            image::ColorType::Rgba8,
                        ) {
                            eprintln!("screenshot failed: {e}");
                        }
                        done.store(true, Ordering::Relaxed);
                        c2.request_repaint();
                    }),
                ));
            }
        }
    }

    /// The remote's keys are taken here, before egui sees them (see nav.rs).
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.shot.is_some() && std::env::var("LUMEN_KEYS").is_err() {
            return;
        }
        if self.splash_blocks_input(ctx.input(|i| i.time)) {
            self.nav.capture(raw, Capture::All, false, true, None);
            self.nav.pending.clear();
            return;
        }
        if self.osk.is_some() {
            self.osk_type(raw);
        }
        let mode = if self.osk.is_some()
            || self.menu.is_some()
            || self.pin.is_some()
            || self.speed.is_some()
        {
            Capture::All
        } else if ctx.text_edit_focused() {
            Capture::Typing
        } else if self.nav.zone == Zone::Page {
            Capture::BackOnly
        } else {
            Capture::All
        };
        let popup = egui::Popup::is_any_open(ctx);
        let focused = ctx.memory(|m| m.focused());
        self.nav
            .capture(raw, mode, popup, focused.is_none(), focused);
        if self.nav.page_step.is_some_and(|(_, _, f)| f == u8::MAX) {
            // A page arrow was just passed to egui: remember where focus was (see page_wrap).
            self.nav.page_step = self.nav.page_step.map(|(b, _, _)| (b, focused, 0));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.shot.is_none() {
            store::save(&self.s);
        }
        for h in self.recs.values() {
            h.stop.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod splash_tests {
    use super::{SPLASH_FADE_S, SPLASH_MIN_S, Splash, splash_phase};

    #[test]
    fn splash_stays_up_until_playlists_finish() {
        let (phase, leave) = splash_phase(5.0, 0.0, false, None);
        assert_eq!(phase, Splash::Cover);
        assert_eq!(leave, None);

        let (phase, leave) = splash_phase(SPLASH_MIN_S - 0.1, 0.0, true, None);
        assert_eq!(phase, Splash::Cover);
        assert_eq!(leave, None);

        let (phase, leave) = splash_phase(SPLASH_MIN_S, 0.0, true, None);
        assert!(matches!(phase, Splash::Fade(a) if a > 0.95));
        assert_eq!(leave, Some(SPLASH_MIN_S));

        let (phase, _) = splash_phase(SPLASH_MIN_S + 0.2, 0.0, true, Some(SPLASH_MIN_S));
        assert!(matches!(phase, Splash::Fade(a) if a < 1.0 && a > 0.0));

        let (phase, leave) =
            splash_phase(SPLASH_MIN_S + SPLASH_FADE_S, 0.0, true, Some(SPLASH_MIN_S));
        assert_eq!(phase, Splash::Off);
        assert_eq!(leave, Some(SPLASH_MIN_S));
    }
}

#[cfg(test)]
mod recording_tests {
    use crate::store::RecState;

    #[test]
    fn a_size_cap_stop_is_visible_even_when_the_file_has_video() {
        let msg = crate::player::record_cap_message(crate::player::RECORD_MAX);
        assert!(
            matches!(super::recording_finish(8 << 30, Some(msg.clone())), RecState::Failed(e) if e == msg)
        );
        assert!(matches!(
            super::recording_finish(0, Some("timeout".into())),
            RecState::Failed(_)
        ));
        assert!(matches!(
            super::recording_finish(0, None),
            RecState::Failed(_)
        ));
        assert!(matches!(super::recording_finish(100, None), RecState::Done));
    }
}

#[cfg(test)]
mod playback_tests {
    use super::{App, Cat, PinAction, PortalLink, Screen};
    use crate::nav::{Btn, Zone};
    use eframe::egui;

    fn live_app() -> (App, egui::Context) {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Some("unused.png".into()));
        app.lib.channels = crate::m3u::parse(
            "#EXTM3U\n#EXTINF:-1 group-title=\"News\",One\nhttp://a/1.ts\n#EXTINF:-1 group-title=\"Sports\",Two\nhttp://a/2.ts\n",
            1,
            0,
        ).channels;
        app.lib.finish();
        app.s.playlists.push(crate::store::PlaylistSource {
            id: 1,
            name: "Example".into(),
            kind: crate::store::SourceKind::M3u,
            location: "http://a/list.m3u".into(),
            username: String::new(),
            password: String::new(),
            enabled: true,
            epg: vec![],
            catchup: crate::store::CatchupType::Auto,
        });
        (app, ctx)
    }

    #[test]
    fn the_live_preview_schedules_the_video_surface_before_playback_starts() {
        let (mut app, ctx) = live_app();
        app.loading = None;
        app.open_built_in("http://a/1.ts", "One", None, 1.0, 0, None);
        let playback = app.playing.as_mut().unwrap();
        playback.channel = Some(0);
        playback.mini = true;
        playback.status.state = crate::video::State::Loading;
        app.nav.zone = Zone::Channels;

        for (selected, has_frame) in [(0, false), (1, false), (0, true)] {
            app.sel = Some(selected);
            let status = &mut app.playing.as_mut().unwrap().status;
            status.has_frame = has_frame;
            if has_frame {
                status.state = crate::video::State::Playing;
                status.width = 1920;
                status.height = 1080;
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 540.0),
                )),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.tv(ui));
            });
            let surfaces: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Callback(callback) => Some(callback.rect),
                    _ => None,
                })
                .collect();
            let connecting = output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Connecting…")
            });
            output.drop_without_applying_deltas();
            assert_eq!(surfaces.len(), 1);
            assert_eq!(surfaces[0].width() < 460.0, selected == 0);
            assert_eq!(connecting, selected == 0 && !has_frame);
        }
        app.preview_or_watch(0, 5.0);
        assert!(app.fullscreen());
        assert_eq!(app.playing.as_ref().unwrap().started, 1.0);
    }

    #[test]
    fn back_from_fullscreen_reveals_the_tuned_channel_then_stops_the_preview() {
        let (mut app, ctx) = live_app();
        app.cat = Cat::Group(0);
        app.s.settings.show_all_cat = true;
        app.open_built_in("http://a/2.ts", "Two", None, 1.0, 0, None);
        app.playing.as_mut().unwrap().channel = Some(1);

        app.player_btn(Btn::Back, 2.0);
        assert_eq!(app.cat, Cat::All);
        assert_eq!(app.sel, Some(1));
        assert_eq!(app.nav.zone, Zone::Channels);
        assert!(app.playing.as_ref().unwrap().mini);

        app.nav.pending.push(Btn::Back);
        app.nav_step(&ctx);
        assert!(app.playing.is_none());
        assert_eq!(app.screen, Screen::Tv);
        assert!(
            !app.toasts
                .iter()
                .any(|t| t.text == "Press Back again to exit")
        );
    }

    #[test]
    fn a_pin_prompt_preserves_the_requested_preview() {
        let (mut app, _) = live_app();
        app.s.settings.pin = "4321".into();
        app.s.blocked.push(app.lib.channels[0].key.clone());
        app.sync_sets();

        app.play_channel(0, 1.0, true);
        assert!(matches!(app.pin, Some((PinAction::Preview(0), _))));
        app.pin.as_mut().unwrap().1 = "0000".into();
        app.pin_submit(2.0);
        assert!(matches!(app.pin, Some((PinAction::Preview(0), _))));
    }

    #[test]
    fn closing_playback_discards_an_inflight_portal_result() {
        let (mut app, _) = live_app();
        let (tx, rx) = std::sync::mpsc::channel();
        app.portal = Some(PortalLink {
            generation: 0,
            rx,
            slot: 0,
            title: "One".into(),
            ua: None,
            start_ms: 0,
            external: false,
            choice: 0,
            dismiss: false,
        });
        app.close_player();
        assert!(tx.send(Ok("http://a/1.ts".into())).is_err());
    }

    #[test]
    fn zapping_filters_hidden_channels_from_the_cached_order_and_fallback() {
        let (mut app, _) = live_app();
        app.s.hidden_groups.push("Sports".into());
        assert_eq!(app.zap_list(0), [0]);
        app.zap = vec![0, 1, 200];
        assert_eq!(app.zap_list(0), [0]);
    }

    #[test]
    fn a_guide_update_bumps_the_version_the_search_cache_keys_on() {
        let (mut app, ctx) = live_app();
        let mut lib = super::Library {
            channels: app.lib.channels.clone(),
            ..Default::default()
        };
        let start = chrono::Utc::now().timestamp() + 3600;
        lib.schedules.push(vec![crate::model::Program {
            start,
            stop: start + 1800,
            title: "Late News".into(),
            desc: String::new(),
            category: String::new(),
            icon: None,
        }]);
        lib.channels[0].sched = Some(0);
        lib.finish();

        let needle = crate::search::Needle::new("late news");
        assert!(app.search_hits(&needle).progs.is_empty());
        let before = app.version;
        let gen_ = app.load_gen;
        app.tx
            .send(crate::loader::Msg::Done(gen_, Box::new(lib), vec![], false))
            .unwrap();
        app.tick(&ctx);
        assert!(app.version > before);
        assert_eq!(app.search_hits(&needle).progs, [(0, 0)]);
    }

    #[test]
    fn a_playlist_refresh_keeps_playback_and_the_pin_prompt_on_the_same_channels() {
        let (mut app, _) = live_app();
        app.open_built_in("http://a/2.ts", "Two", None, 1.0, 0, None);
        let playback = app.playing.as_mut().unwrap();
        playback.channel = Some(1);
        playback.list = Some(0);
        app.pin = Some((PinAction::Preview(0), String::new()));
        app.zap = vec![0, 1];

        let mut reordered = super::Library {
            channels: app.lib.channels.iter().rev().cloned().collect(),
            ..Default::default()
        };
        reordered.finish();
        app.replace_library(reordered, 2.0);
        let playback = app.playing.as_ref().unwrap();
        assert_eq!(playback.channel, Some(0));
        assert_eq!(playback.list, Some(1));
        assert_eq!(app.zap, [1, 0]);
        assert!(matches!(app.pin, Some((PinAction::Preview(1), _))));

        let mut removed = super::Library {
            channels: vec![app.lib.channels[1].clone()],
            ..Default::default()
        };
        removed.finish();
        app.replace_library(removed, 3.0);
        assert!(app.playing.is_none());
        assert!(matches!(app.pin, Some((PinAction::Preview(0), _))));
    }

    #[test]
    fn main_screens_draw_at_tv_size_with_a_loaded_playlist() {
        let (mut app, ctx) = live_app();
        app.query = "Two".into();
        for (screen, heading) in [
            (Screen::Tv, "Live TV"),
            (Screen::Guide, "TV Guide"),
            (Screen::Movies, "Movies"),
            (Screen::Shows, "TV Shows"),
            (Screen::Search, "Search"),
            (Screen::Recordings, "Library"),
            (Screen::Settings, "Settings"),
        ] {
            app.go_screen(screen);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 540.0),
                )),
                ..Default::default()
            };
            let output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| match screen {
                    Screen::Tv => app.tv(ui),
                    Screen::Guide => app.guide(ui),
                    Screen::Movies => app.vod(ui, crate::model::Kind::Movie),
                    Screen::Shows => app.vod(ui, crate::model::Kind::Series),
                    Screen::Search => app.search(ui),
                    Screen::Recordings => app.library(ui),
                    Screen::Settings => app.settings(ui),
                });
            });
            let drew_heading = output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == heading)
            });
            output.drop_without_applying_deltas();
            assert!(drew_heading, "{screen:?} did not draw its heading");
        }
    }

    #[test]
    fn film_details_and_poster_rating_fit_above_the_buttons() {
        let (mut app, ctx) = live_app();
        let mut movie = crate::m3u::parse(
            "#EXTM3U\n#EXTINF:-1 group-title=\"Movies\",Quiet Fields\nhttp://a/movie/u/p/9.mp4\n",
            1,
            0,
        )
        .channels
        .pop()
        .unwrap();
        let detail = crate::xtream::VodDetail {
            rating: "7.4".into(),
            year: "2021".into(),
            genre: "Drama".into(),
            director: "Pat Lee".into(),
            cast: "Jo Bell, Kim Doe".into(),
            plot: "They cross the valley. ".repeat(150),
            ..Default::default()
        };
        App::apply_vod(&mut movie, &detail);
        app.vod_info.insert((1, "9".into()), Some(detail));
        app.lib.channels.push(movie);
        app.lib.finish();
        app.go_screen(Screen::Movies);
        app.vod_sel = app.lib.movies.first().copied();
        app.nav.zone = Zone::VodDetail;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 420.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| app.vod(ui, crate::model::Kind::Movie));
        });
        let shapes = std::mem::take(&mut output.shapes);
        output.drop_without_applying_deltas();
        let find_text = |prefix: &str| {
            shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text().starts_with(prefix) => {
                        Some((text, shape.clip_rect))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {prefix}"))
        };
        let button = find_text("Play").0.visual_bounding_rect();
        // The star is an icon drawn in the room left before the score: the font has no "★".
        for prefix in ["     7.4", "Director", "Cast", "They cross"] {
            let (text, clip) = find_text(prefix);
            assert!(
                clip.contains_rect(text.visual_bounding_rect()),
                "{prefix} was clipped"
            );
            assert!(
                clip.bottom() <= button.top(),
                "{prefix} overlaps the action row"
            );
        }
        assert!(
            find_text("     7.4")
                .0
                .galley
                .text()
                .contains("2021   ·   Drama")
        );
        assert!(find_text("They cross").0.galley.elided);
        assert_eq!(find_text("7.4").0.galley.text(), "7.4");
    }

    #[test]
    fn next_episode_follows_season_order() {
        let (mut app, _) = live_app();
        let text = "#EXTM3U\n\
            #EXTINF:-1 group-title=\"Series\",Night Shift S02 E01\nhttp://a/series/u/p/21.mp4\n\
            #EXTINF:-1 group-title=\"Series\",Night Shift S01 E02\nhttp://a/series/u/p/12.mp4\n\
            #EXTINF:-1 group-title=\"Series\",Night Shift S01 E01\nhttp://a/series/u/p/11.mp4\n\
            #EXTINF:-1 group-title=\"Series\",Other Show S01 E01\nhttp://a/series/u/p/91.mp4\n";
        app.lib.channels = crate::m3u::parse(text, 1, 0).channels;
        app.lib.finish();
        let find = |app: &App, n: &str| app.lib.channels.iter().position(|c| c.name == n).unwrap();
        let (e11, e12, e21) = (
            find(&app, "Night Shift S01 E01"),
            find(&app, "Night Shift S01 E02"),
            find(&app, "Night Shift S02 E01"),
        );
        assert_eq!(app.next_episode(e11), Some(e12));
        assert_eq!(app.next_episode(e12), Some(e21));
        assert_eq!(
            app.next_episode(e21),
            None,
            "the last episode has nothing after it"
        );
        assert_eq!(app.next_episode(find(&app, "Other Show S01 E01")), None);
    }

    #[test]
    fn starting_a_new_recording_does_not_append_to_a_finished_one() {
        let (mut app, _) = live_app();
        app.s.settings.recordings_dir = "/tmp/lumen-recording-test".into();
        app.schedule_recording(0, 1_800_000_000, 1_800_003_600, "News", 1.0);
        app.s.recordings[0].state = crate::store::RecState::Done;
        app.schedule_recording(0, 1_800_000_000, 1_800_003_600, "News", 2.0);
        assert_ne!(app.s.recordings[0].file, app.s.recordings[1].file);
    }
}
