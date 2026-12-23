//! Remote control. The TV remote (D-pad, OK, Back) moves an explicit focus through "zones"
//! (navigation rail, groups, channel list, guide grid, poster grid, …).
//!
//! Key rules read from the original (classes3.dex, see MECHANICS.md "Remote control"):
//! * OK = keycodes 23 (DPAD_CENTER) / 66 (ENTER), D-pad = 19-22 (`C2210.m5011` / `m5012`).
//! * OK acts when the key is *released* (`C2210.m5019`: `getAction() == 1`), so holding OK can
//!   open the options menu instead (Android long-press timeout, 500 ms).
//! * Holding Back leaves the app (`AbstractActivityC2281.onKeyLongPress`, keycode 4).
//! * Held Up/Down keep moving through lists (`AbstractC2928.m5554`, `getRepeatCount() > 0`).
//! * Menu (82) / Settings (176) open options on key release (`ViewOnKeyListenerC2341`).
//! * Digit keys (7-16) type a channel number on Live TV or while watching; it tunes after a
//!   short pause, on OK, or at the fourth digit (see `NumEntry`).

use crate::app::{App, Cat, Moving, NAV, Screen};
use crate::model::Kind;
use eframe::egui::{self, Event, Key, RawInput};

/// Android's default long-press timeout (ViewConfiguration), used for OK and Back.
pub const LONG_PRESS_S: f64 = 0.5;
/// Second Back on Live TV within this time leaves the app.
pub const BACK_TWICE_S: f64 = 2.5;
/// Two Back presses this close together leave from any screen (a double tap).
pub const DOUBLE_TAP_S: f64 = 0.6;

/// A typed channel number tunes after this long without another digit.
pub const NUM_WAIT_S: f64 = 1.5;
/// ... or straight away at this many digits.
pub const NUM_MAX_DIGITS: u8 = 4;

/// Channel number being typed with the remote's digit keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumEntry {
    pub value: u32,
    pub digits: u8,
    /// When the last digit was pressed.
    pub last: f64,
}

impl NumEntry {
    /// Add a digit to the number being typed (or start a new one).
    pub fn push(prev: Option<NumEntry>, d: u8, now: f64) -> NumEntry {
        let p = prev.unwrap_or(NumEntry {
            value: 0,
            digits: 0,
            last: now,
        });
        // Saturating, so a burst of digits can never overflow (the caller also tunes at the cap).
        NumEntry {
            value: p
                .value
                .saturating_mul(10)
                .saturating_add(u32::from(d.min(9))),
            digits: p.digits.saturating_add(1),
            last: now,
        }
    }

    /// Ready to tune: enough digits, or the pause after the last one has passed.
    pub fn due(&self, now: f64) -> bool {
        self.digits >= NUM_MAX_DIGITS || now - self.last >= NUM_WAIT_S
    }
}

/// First live channel with this number that is not hidden.
fn channel_by_number(
    lib: &crate::model::Library,
    hidden: &std::collections::HashSet<String>,
    hidden_groups: &[String],
    n: u32,
) -> Option<usize> {
    lib.live.iter().copied().find(|&i| {
        let c = &lib.channels[i];
        c.number == n && !hidden.contains(&c.key) && !hidden_groups.contains(&c.group)
    })
}

/// What a Back press does once overlays (the player, keyboard, menus) are closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitStep {
    /// Leave the app.
    Leave,
    /// On Live TV, first press: stay and ask for another Back.
    Ask,
    /// Somewhere else, and not a double tap: walk one step toward Live TV.
    /// The returned time is when this press happened, so the next one can be a double tap.
    Pass,
}

/// `at_home` is Live TV with nothing open in front of it. `last_back` is the previous Back.
/// Two presses in the same moment count (a double tap queues both before the clock moves).
pub fn exit_step(at_home: bool, last_back: f64, now: f64) -> (ExitStep, f64) {
    let gap = now - last_back;
    if gap < DOUBLE_TAP_S || (at_home && gap < BACK_TWICE_S) {
        (ExitStep::Leave, f64::NEG_INFINITY)
    } else if at_home {
        (ExitStep::Ask, now)
    } else {
        (ExitStep::Pass, now)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn {
    Up,
    Down,
    Left,
    Right,
    Ok,
    LongOk,
    Back,
    LongBack,
    PlayPause,
    /// A digit key on the remote (0-9).
    Digit(u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Zone {
    Rail,
    Groups,
    Channels,
    Actions,
    UpNext,
    GuideCats,
    GuideGrid,
    VodCats,
    VodGrid,
    /// Continue watching, the row above the posters.
    VodResume,
    VodDetail,
    SearchBox,
    SearchTitles,
    SearchChannels,
    SearchPrograms,
    Tabs,
    /// Library / Settings content: egui's own focus moves between buttons, lists and switches.
    Page,
}

/// Which string the on-screen keyboard is editing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OskTarget {
    Query,
    VodQuery,
    PlName,
    PlLoc,
    XtUser,
    XtPass,
    PlEpg,
    EpgAdd,
    PinNew,
    UserAgent,
    RecDir,
    ListName,
}

pub struct Osk {
    pub target: OskTarget,
    pub title: String,
    pub text: String,
    pub password: bool,
    pub row: usize,
    pub key: usize,
    pub upper: bool,
}

/// On-screen keyboard rows: (label, width in tenths of a row).
pub fn osk_rows(upper: bool) -> Vec<Vec<(&'static str, u8)>> {
    osk_rows_for(upper, false)
}

/// Does the keyboard for this target get a Mic key? Only the search box, and only on a TV
/// that has a speech screen.
pub fn osk_mic(target: OskTarget) -> bool {
    target == OskTarget::Query && crate::platform::voice_available()
}

/// The rows, with a Mic key on the last row when `mic` is set (ABC and Mic take one unit each).
pub fn osk_rows_for(upper: bool, mic: bool) -> Vec<Vec<(&'static str, u8)>> {
    let one = |s: &'static str| (s, 1u8);
    let mut rows = vec![
        if upper {
            ["!", "@", "#", "$", "%", "^", "*", "(", ")", "+"]
        } else {
            ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]
        }
        .map(one)
        .to_vec(),
        if upper {
            ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"]
        } else {
            ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"]
        }
        .map(one)
        .to_vec(),
        if upper {
            ["A", "S", "D", "F", "G", "H", "J", "K", "L", ";"]
        } else {
            ["a", "s", "d", "f", "g", "h", "j", "k", "l", ":"]
        }
        .map(one)
        .to_vec(),
        if upper {
            ["Z", "X", "C", "V", "B", "N", "M", ",", "|", "~"]
        } else {
            ["z", "x", "c", "v", "b", "n", "m", ".", "/", "-"]
        }
        .map(one)
        .to_vec(),
        vec![
            ("http://", 2),
            ("https://", 2),
            (".m3u", 2),
            ("?", 1),
            ("=", 1),
            ("&", 1),
            ("_", 1),
        ],
        vec![
            ("ABC", 2),
            ("Space", 2),
            ("Delete", 2),
            ("Clear", 2),
            ("Done", 2),
        ],
    ];
    if mic && let Some(last) = rows.last_mut() {
        *last = vec![
            ("ABC", 1),
            ("Mic", 1),
            ("Space", 2),
            ("Delete", 2),
            ("Clear", 2),
            ("Done", 2),
        ];
    }
    rows
}

#[derive(Clone, Debug)]
pub enum MenuAct {
    Play(usize),
    Fav(usize),
    Hide(usize),
    Block(usize),
    BlockGroup(String),
    RecordNow(usize),
    Record(usize, i64, i64, String),
    Remind(usize, i64, i64, String),
    FromStart(usize, i64, i64),
    CatchUp(usize, i64),
    OpenGuide(usize),
    MyList(usize),
    /// A settings picker (see `choice`): option `usize` for picker `Id`.
    Pick(egui::Id, usize),
    /// Just close the pop-up (reminder "Dismiss").
    Close,
    /// Supported audio track, or -1 to let the player choose.
    SelectAudio(i32),
    SleepMin(i64),
    SetPanes(u8),
    Pip,
    WatchLater(usize),
    /// Mark a film or episode watched, or clear it when it already is.
    Watched(usize),
    AudioList,
    /// Subtitle track, or -1 for none.
    SelectSubtitle(i32),
    SubtitleList,
    /// Picture size: index into `video::PICTURE_SIZES`.
    SetPicture(usize),
    PictureList,
    SleepList,
    OffsetList,
    MultiList,
    /// Open Settings → General and start downloading the update.
    InstallUpdate,
    /// Don't announce this version at launch again.
    SkipUpdate(String),
    /// Stream info while watching: Off → Compact → Detailed → Off.
    StreamInfo,
    /// Move the selected group or list (groups column) with Up / Down.
    MoveCat,
    /// Move the selected channel inside Favorites or a list.
    MoveChannel,
    HideGroup(String),
    /// "Add to list…" for a channel.
    ListsFor(usize),
    /// Put the channel in list `.0`, or take it out.
    ToggleInList(usize, usize),
    /// Make a list (with this channel in it).
    NewList(Option<usize>),
    RenameList(usize),
    DeleteListAsk(usize),
    DeleteList(usize),
}

#[derive(Clone)]
struct PickReq {
    id: egui::Id,
    title: String,
    labels: Vec<String>,
    cur: usize,
}

fn pick_req_id() -> egui::Id {
    egui::Id::unique("pick_request")
}

/// A settings value picker for the remote: a button showing the current value; OK opens the
/// options list (the same pop-up as long-press OK) with the current value in focus.
/// Returns the newly chosen index.
pub fn choice(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    cur: usize,
    labels: &[&str],
) -> Option<usize> {
    let id = ui.scope_id().with(("choice", salt));
    let cur = cur.min(labels.len().saturating_sub(1));
    let text = format!("{}        ", labels.get(cur).copied().unwrap_or(""));
    let r = ui.add(egui::Button::new(text).min_size(egui::vec2(150.0, crate::theme::CONTROL_H)));
    // Down-pointing chevron on the right.
    let c = egui::pos2(r.rect.right() - 16.0, r.rect.center().y);
    let col = ui.visuals().text_color();
    ui.painter().line_segment(
        [c + egui::vec2(-4.5, -2.0), c + egui::vec2(0.0, 2.5)],
        egui::Stroke::new(1.6, col),
    );
    ui.painter().line_segment(
        [c + egui::vec2(0.0, 2.5), c + egui::vec2(4.5, -2.0)],
        egui::Stroke::new(1.6, col),
    );
    if r.clicked() {
        let req = PickReq {
            id,
            title: title.to_string(),
            labels: labels.iter().map(|s| s.to_string()).collect(),
            cur,
        };
        ui.ctx()
            .data_mut(|d| d.insert_temp(pick_req_id(), Some(req)));
    }
    ui.ctx()
        .data_mut(|d| d.remove_temp::<usize>(id.with("picked")))
        .filter(|i| *i != cur && *i < labels.len())
}

pub struct Menu {
    pub title: String,
    pub items: Vec<(String, MenuAct)>,
    pub idx: usize,
    /// Closes by itself at this time (reminder pop-ups; "Popup timeout, sec").
    pub until: f64,
    /// Item drawn with a tick (a picker's current value).
    pub check: Option<usize>,
    /// OK does nothing before this time (egui seconds), so a press meant for the screen
    /// underneath cannot choose an item of a pop-up that has just appeared.
    pub armed_at: f64,
}

pub struct Nav {
    pub zone: Zone,
    pub rail: usize,
    /// Position inside small zones (detail buttons, up next, search results…).
    pub idx: usize,
    pub vod_focus: usize,
    pub vod_cols: usize,
    pub vod_vis: std::ops::Range<usize>,
    pub guide_span: i64,
    pub guide_vis: std::ops::Range<usize>,
    pub guide_scroll: bool,
    pub list_scroll: bool,
    pub list_vis: std::ops::Range<usize>,
    /// Remote in use (always true: focus rings are always shown).
    pub active: bool,
    pub pending: Vec<Btn>,
    /// OK pressed on a drawn button: (zone, index) for the screen code to act on.
    pub fire: Option<(Zone, usize)>,
    pub seed_page: bool,
    pub page_last: Option<egui::Id>,
    /// Arrow just given to egui on a page: (button, focus before it, frames waited).
    pub page_step: Option<(Btn, Option<egui::Id>, u8)>,
    /// The page's last focusable item, when plain text follows it. Focusing it scrolls to the
    /// very bottom so that text can be read. Pages set it each frame.
    pub page_tail: Option<egui::Id>,
    /// Colour grid on Settings → Appearance. Left / Right change the theme while this is focused.
    pub theme_focus: Option<egui::Id>,
    /// -1 or +1 queued for that grid. Zero if this frame's arrows were not for it.
    pub theme_nudge: i8,
    /// The keyboard was closed with Done on a page: focus moves on to the next item.
    pub osk_advance: bool,
    /// Where the current Library / Settings tabs are drawn.
    pub tabs_rect: egui::Rect,
    pub had_overlay: bool,
    /// A settings picker's chosen option, handed to the picker next frame.
    pub picked: Option<(egui::Id, usize)>,
    pub pin_key: usize,
    pub counts: [usize; 4],
    /// Search columns: films and shows, channels, programmes.
    pub search_n: [usize; 3],
    /// Done on the search keyboard: move to the first result once they are counted.
    pub search_focus: bool,
    /// Series page: index of the first episode (buttons sit in front of it). 0 on a film page.
    pub detail_from: usize,
    /// Seasons on the open series page.
    pub seasons: usize,
    /// Continue watching row: focused card, and how many cards were drawn last frame.
    pub resume_i: usize,
    pub resume_n: usize,
    ok_down: Option<f64>,
    ok_long: bool,
    back_down: Option<f64>,
    back_long: bool,
    pub last_back: f64,
    time: f64,
}

impl Default for Nav {
    fn default() -> Self {
        Nav {
            zone: Zone::Channels,
            rail: NAV.iter().position(|n| n.0 == Screen::Tv).unwrap_or(0),
            idx: 0,
            vod_focus: 0,
            vod_cols: 1,
            vod_vis: 0..0,
            guide_span: 3 * 3600,
            guide_vis: 0..0,
            guide_scroll: false,
            list_scroll: false,
            list_vis: 0..0,
            active: true,
            pending: vec![],
            fire: None,
            seed_page: false,
            page_last: None,
            page_step: None,
            page_tail: None,
            theme_focus: None,
            theme_nudge: 0,
            tabs_rect: egui::Rect::NOTHING,
            osk_advance: false,
            had_overlay: false,
            picked: None,
            pin_key: 0,
            counts: [0; 4],
            search_n: [0; 3],
            search_focus: false,
            detail_from: 0,
            seasons: 0,
            resume_i: 0,
            resume_n: 0,
            ok_down: None,
            ok_long: false,
            back_down: None,
            back_long: false,
            last_back: f64::NEG_INFINITY,
            time: 0.0,
        }
    }
}

/// How much of the remote's input the app takes before egui sees it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// Everything (our zones, menus, keyboard, PIN pad).
    All,
    /// Library / Settings content: egui moves focus and clicks; only Back is ours.
    BackOnly,
    /// A text box is being typed in: hands off, except Back closes the keyboard.
    Typing,
}

impl Nav {
    /// The focus ring is always shown: the remote is the only way to move around.
    pub fn show_focus(&self) -> bool {
        true
    }

    /// Take the remote's keys out of egui's input and queue them as buttons.
    pub fn capture(
        &mut self,
        raw: &mut RawInput,
        mode: Capture,
        popup_open: bool,
        nothing_focused: bool,
        focused: Option<egui::Id>,
    ) {
        if let Some(t) = raw.time {
            self.time = t;
        }
        let now = self.time;
        let mut out = Vec::with_capacity(raw.events.len());
        for ev in raw.events.drain(..) {
            match &ev {
                Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } if !modifiers.command && !modifiers.ctrl && !modifiers.alt => {
                    let back_key = matches!(key, Key::BrowserBack | Key::Escape)
                        || (*key == Key::Backspace && mode != Capture::Typing);
                    if back_key {
                        if mode == Capture::Typing || (mode == Capture::BackOnly && popup_open) {
                            // Let egui close the text box / popup.
                            out.push(Event::Key {
                                key: Key::Escape,
                                physical_key: None,
                                pressed: *pressed,
                                repeat: *repeat,
                                modifiers: *modifiers,
                            });
                            continue;
                        }
                        self.active = true;
                        if *pressed && !*repeat && self.back_down.is_none() {
                            self.back_down = Some(now);
                            self.back_long = false;
                        } else if *pressed {
                            // Held key: Android sends repeats (with FLAG_LONG_PRESS) while it is down.
                            if self.back_down.is_some() && !self.back_long {
                                self.back_long = true;
                                self.pending.push(Btn::LongBack);
                            }
                        } else if !*pressed && self.back_down.take().is_some() && !self.back_long {
                            self.pending.push(Btn::Back);
                        }
                        continue;
                    }
                    if mode == Capture::Typing {
                        out.push(ev);
                        continue;
                    }
                    let dir = match key {
                        Key::ArrowUp => Some(Btn::Up),
                        Key::ArrowDown => Some(Btn::Down),
                        Key::ArrowLeft => Some(Btn::Left),
                        Key::ArrowRight => Some(Btn::Right),
                        _ => None,
                    };
                    if mode == Capture::BackOnly {
                        // egui moves focus itself; if nothing has focus, the first arrow seeds it.
                        if dir.is_some() && nothing_focused && *pressed {
                            self.active = true;
                            // Empty page (nothing to land on): Up / Left lead back to the tabs.
                            if matches!(dir, Some(Btn::Up | Btn::Left)) {
                                self.pending.push(Btn::Back);
                            } else {
                                self.seed_page = true;
                            }
                            continue;
                        }
                        if dir.is_some() || *key == Key::Enter {
                            self.active = true;
                        }
                        // The colour grid is one stop. Left / Right must not reach egui: its spatial
                        // move runs before the grid can lock the keys, so the first Left jumps to the
                        // settings tabs (they sit to the left of the swatches). Up / Down still move on.
                        if focused.is_some()
                            && focused == self.theme_focus
                            && matches!(key, Key::ArrowLeft | Key::ArrowRight)
                        {
                            if *pressed {
                                self.theme_nudge = if *key == Key::ArrowRight { 1 } else { -1 };
                            }
                            continue;
                        }
                        // Arrows move focus to the nearest item in that direction (egui's own
                        // spatial focus), which stops at the edges instead of wrapping around;
                        // page_wrap handles leaving the page at its top / left edge.
                        if matches!(key, Key::ArrowDown | Key::ArrowUp | Key::ArrowLeft)
                            && !popup_open
                            && *pressed
                        {
                            self.page_step = dir.map(|b| (b, None, u8::MAX));
                        }
                        // Up/Down step through the page in reading order (egui's spatial move
                        // skips the wide text fields to the right of their labels); page_wrap
                        // stops it wrapping round at either end.
                        if matches!(key, Key::ArrowDown | Key::ArrowUp) && !popup_open {
                            let mut m = *modifiers;
                            m.shift = *key == Key::ArrowUp;
                            out.push(Event::Key {
                                key: Key::Tab,
                                physical_key: None,
                                pressed: *pressed,
                                repeat: *repeat,
                                modifiers: m,
                            });
                            continue;
                        }
                        out.push(ev);
                        continue;
                    }
                    if let Some(b) = dir {
                        self.active = true;
                        if *pressed {
                            self.pending.push(b);
                        }
                        continue;
                    }
                    match key {
                        Key::Enter | Key::Space => {
                            self.active = true;
                            if *pressed && !*repeat && self.ok_down.is_none() {
                                self.ok_down = Some(now);
                                self.ok_long = false;
                            } else if *pressed {
                                if self.ok_down.is_some() && !self.ok_long {
                                    self.ok_long = true;
                                    self.pending.push(Btn::LongOk);
                                }
                            } else if !*pressed && self.ok_down.take().is_some() && !self.ok_long {
                                self.pending.push(Btn::Ok);
                            }
                        }
                        Key::MediaPlayPause => {
                            if *pressed {
                                self.pending.push(Btn::PlayPause);
                            }
                        }
                        Key::Num0
                        | Key::Num1
                        | Key::Num2
                        | Key::Num3
                        | Key::Num4
                        | Key::Num5
                        | Key::Num6
                        | Key::Num7
                        | Key::Num8
                        | Key::Num9 => {
                            if *pressed && !*repeat {
                                self.active = true;
                                // Key names are "0" to "9".
                                let d = key
                                    .name()
                                    .bytes()
                                    .last()
                                    .map_or(0, |b| b.saturating_sub(b'0'));
                                self.pending.push(Btn::Digit(d));
                            }
                        }
                        _ => out.push(ev),
                    }
                }
                _ => out.push(ev),
            }
        }
        raw.events = out;
    }

    /// Long presses: fire once the key has been held for `LONG_PRESS_S`.
    pub fn poll(&mut self, now: f64, ctx: &egui::Context) {
        // A release that never arrived (app switched away while held): forget the press.
        if self.ok_down.is_some_and(|t| now - t > 8.0) {
            self.ok_down = None;
        }
        if self.back_down.is_some_and(|t| now - t > 8.0) {
            self.back_down = None;
        }
        if let Some(t) = self.ok_down {
            if !self.ok_long && now - t >= LONG_PRESS_S {
                self.ok_long = true;
                self.pending.push(Btn::LongOk);
            }
            ctx.request_repaint();
        }
        if let Some(t) = self.back_down {
            if !self.back_long && now - t >= LONG_PRESS_S {
                self.back_long = true;
                self.pending.push(Btn::LongBack);
            }
            ctx.request_repaint();
        }
    }
}

/// Scroll offset that brings row `pos` into view, given the rows drawn last frame.
pub fn follow_offset(
    pos: usize,
    step: f32,
    vis: &std::ops::Range<usize>,
    view_h: f32,
) -> Option<f32> {
    if vis.is_empty() || pos + 2 < vis.start || pos > vis.end + 1 {
        return Some((pos as f32 * step - view_h / 2.0 + step / 2.0).max(0.0));
    }
    if pos <= vis.start {
        Some((pos as f32 * step).max(0.0))
    } else if pos + 1 >= vis.end {
        Some(((pos + 1) as f32 * step - view_h).max(0.0))
    } else {
        None
    }
}

fn search_col(z: Zone) -> usize {
    match z {
        Zone::SearchTitles => 0,
        Zone::SearchChannels => 1,
        _ => 2,
    }
}

fn step(i: usize, n: usize, d: i32) -> usize {
    if n == 0 {
        return 0;
    }
    (i as i64 + d as i64).clamp(0, n as i64 - 1) as usize
}

impl App {
    /// The zone a screen starts in when entered from the rail.
    pub fn entry_zone(&self, s: Screen) -> Zone {
        match s {
            Screen::Tv => Zone::Channels,
            Screen::Guide => Zone::GuideGrid,
            Screen::Movies | Screen::Shows => Zone::VodGrid,
            Screen::Search => Zone::SearchBox,
            Screen::Recordings | Screen::Settings => Zone::Tabs,
        }
    }

    pub fn go_screen(&mut self, s: Screen) {
        if self.moving.is_some() {
            self.end_move();
        }
        if s != Screen::Tv && self.playing.as_ref().is_some_and(|p| p.mini) {
            self.close_player();
        }
        self.screen = s;
        self.nav.rail = NAV.iter().position(|n| n.0 == s).unwrap_or(0);
        self.nav.zone = self.entry_zone(s);
        self.nav.idx = 0;
        if s == Screen::Tv {
            let list = self.cat_list(self.cat);
            if self.sel.is_none_or(|x| !list.contains(&x)) {
                self.sel = list.first().copied();
            }
            if list.is_empty() {
                self.nav.zone = Zone::Groups;
            }
            self.scroll_to_sel = true;
        }
    }

    fn focus_rail(&mut self) {
        self.nav.rail = NAV.iter().position(|n| n.0 == self.screen).unwrap_or(0);
        self.nav.zone = Zone::Rail;
    }

    /// Bring the tuned channel into view, even when it came from outside the current group.
    pub(crate) fn select_live_channel(&mut self, ci: usize) {
        if !self.cat_list(self.cat).contains(&ci) {
            self.cat = if self.s.settings.show_all_cat {
                Cat::All
            } else {
                self.lib
                    .groups
                    .iter()
                    .position(|g| g.channels.contains(&ci))
                    .map_or(Cat::All, Cat::Group)
            };
            self.pending_offset = None;
        }
        self.sel = Some(ci);
        self.scroll_to_sel = true;
        self.nav.zone = Zone::Channels;
    }

    /// Live TV with the list, the groups, or the rail in front. Nothing else is open.
    fn on_tv_home(&self) -> bool {
        self.screen == Screen::Tv
            && matches!(self.nav.zone, Zone::Rail | Zone::Groups | Zone::Channels)
    }

    /// Remember this Back and show the hint. A second press inside the window leaves.
    fn arm_exit(&mut self, now: f64) {
        self.nav.last_back = now;
        let text = "Press Back again to exit";
        if let Some(t) = self.toasts.iter_mut().find(|t| t.text == text) {
            t.until = now + BACK_TWICE_S;
        } else {
            self.toasts.push(crate::app::Toast {
                text: text.into(),
                until: now + BACK_TWICE_S,
                action: None,
            });
        }
    }

    /// Group order on the TV screen (same as drawn).
    pub fn tv_cats(&self) -> Vec<Cat> {
        let mut v = vec![];
        if self.s.settings.show_all_cat {
            v.push(Cat::All);
        }
        if self.s.settings.show_favorites_cat {
            v.push(Cat::Favorites);
        }
        v.extend((0..self.s.fav_lists.len()).map(Cat::List));
        v.push(Cat::History);
        v.extend(self.shown_groups().into_iter().map(Cat::Group));
        v
    }

    pub fn guide_cats(&self) -> Vec<Cat> {
        let mut v = vec![Cat::All, Cat::Favorites];
        v.extend((0..self.s.fav_lists.len()).map(Cat::List));
        v.push(Cat::History);
        v.extend(self.shown_groups().into_iter().map(Cat::Group));
        v
    }

    /// Playlist groups to show, in the order chosen with Move. Hidden groups are left out;
    /// groups never moved keep their playlist order after the moved ones.
    pub fn shown_groups(&self) -> Vec<usize> {
        let groups = &self.lib.groups;
        let rank: std::collections::HashMap<&str, usize> = self
            .s
            .group_order
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let mut v: Vec<usize> = (0..groups.len())
            .filter(|g| !self.s.hidden_groups.contains(&groups[*g].name))
            .collect();
        v.sort_by_key(|g| {
            rank.get(groups[*g].name.as_str())
                .copied()
                .unwrap_or(usize::MAX)
        });
        v
    }

    /// How many channels a category shows in the groups column.
    pub fn cat_count(&self, cat: Cat) -> usize {
        let present = |keys: &[String]| {
            keys.iter()
                .filter(|k| self.lib.by_key.contains_key(*k))
                .count()
        };
        match cat {
            Cat::All => self.lib.live.len(),
            Cat::Favorites => present(&self.s.favorites),
            Cat::List(l) => self
                .s
                .fav_lists
                .get(l)
                .map(|l| present(&l.keys))
                .unwrap_or(0),
            Cat::History => self.s.history.len(),
            Cat::Group(g) => self
                .lib
                .groups
                .get(g)
                .map(|g| g.channels.len())
                .unwrap_or(0),
        }
    }

    // ---------------- lists, hiding and moving

    const MOVE_HINT: &'static str = "Moving · Up / Down to move · OK when done";

    fn start_move(&mut self, m: Moving, now: f64) {
        self.moving = Some(m);
        self.toasts.retain(|t| t.text != Self::MOVE_HINT);
        self.toasts.push(crate::app::Toast {
            text: Self::MOVE_HINT.into(),
            until: now + 3600.0,
            action: None,
        });
    }

    fn end_move(&mut self) {
        self.moving = None;
        self.toasts.retain(|t| t.text != Self::MOVE_HINT);
        self.dirty = true;
    }

    /// Move the selected group or list one place up (-1) or down (+1).
    fn move_cat(&mut self, d: i32) {
        match self.cat {
            Cat::List(l) => {
                let to = l as i32 + d;
                if to >= 0 && (to as usize) < self.s.fav_lists.len() {
                    self.s.fav_lists.swap(l, to as usize);
                    self.cat = Cat::List(to as usize);
                }
            }
            Cat::Group(g) => {
                let mut names: Vec<String> = self
                    .shown_groups()
                    .into_iter()
                    .map(|i| self.lib.groups[i].name.clone())
                    .collect();
                let Some(pos) = names.iter().position(|n| *n == self.lib.groups[g].name) else {
                    return;
                };
                let to = pos as i32 + d;
                if to >= 0 && (to as usize) < names.len() {
                    names.swap(pos, to as usize);
                    self.s.group_order = names;
                }
            }
            _ => {}
        }
        self.version += 1;
        self.scroll_to_sel = true;
    }

    /// Move the selected channel one place up or down inside Favorites or a list.
    fn move_channel(&mut self, d: i32) {
        let list = self.cat_list(self.cat);
        let Some(sel) = self.sel else { return };
        let Some(pos) = list.iter().position(|x| *x == sel) else {
            return;
        };
        let to = pos as i32 + d;
        if to < 0 || to as usize >= list.len() {
            return;
        }
        let (a, b) = (
            self.lib.channels[sel].key.clone(),
            self.lib.channels[list[to as usize]].key.clone(),
        );
        let keys = match self.cat {
            Cat::Favorites => &mut self.s.favorites,
            Cat::List(l) => match self.s.fav_lists.get_mut(l) {
                Some(l) => &mut l.keys,
                None => return,
            },
            _ => return,
        };
        if let (Some(i), Some(j)) = (
            keys.iter().position(|k| *k == a),
            keys.iter().position(|k| *k == b),
        ) {
            keys.swap(i, j);
        }
        self.version += 1;
        self.scroll_to_sel = true;
    }

    /// The keyboard named a list: rename it, or make it (with the channel it was made from).
    fn list_named(&mut self) {
        let typed = self.forms.list_name.trim().to_string();
        let now = self.frame_time;
        if let Some(l) = self.rename_list.take() {
            if let (Some(list), false) = (self.s.fav_lists.get_mut(l), typed.is_empty()) {
                list.name = typed;
                self.toast("List renamed", now);
            }
        } else {
            let name = if typed.is_empty() {
                format!("List {}", self.s.fav_lists.len() + 2)
            } else {
                typed
            };
            let keys = self
                .list_for
                .take()
                .and_then(|ci| self.lib.channels.get(ci))
                .map(|c| vec![c.key.clone()])
                .unwrap_or_default();
            let msg = if keys.is_empty() {
                format!("Made “{name}”")
            } else {
                format!("Added to “{name}”")
            };
            self.s.fav_lists.push(crate::store::FavList { name, keys });
            self.toast(msg, now);
        }
        self.version += 1;
        self.dirty = true;
    }

    /// Hold OK on a group or list in the groups column.
    fn cat_menu(&mut self) {
        match self.cat {
            Cat::Group(g) => {
                let name = self.lib.groups[g].name.clone();
                let bl = self.s.blocked_groups.contains(&name);
                self.open_menu(
                    &name.clone(),
                    vec![
                        ("Move".into(), MenuAct::MoveCat),
                        ("Hide group".into(), MenuAct::HideGroup(name.clone())),
                        (
                            if bl { "Unblock group" } else { "Block group" }.into(),
                            MenuAct::BlockGroup(name),
                        ),
                    ],
                );
            }
            Cat::List(l) => {
                let name = self.s.fav_lists[l].name.clone();
                self.open_menu(
                    &name,
                    vec![
                        ("Move".into(), MenuAct::MoveCat),
                        ("Rename list".into(), MenuAct::RenameList(l)),
                        ("Delete list".into(), MenuAct::DeleteListAsk(l)),
                        ("New list".into(), MenuAct::NewList(None)),
                    ],
                );
            }
            Cat::Favorites | Cat::All | Cat::History => {
                self.open_menu("Lists", vec![("New list".into(), MenuAct::NewList(None))])
            }
        }
    }

    /// Hold OK → "Add to list…" on a channel: tick lists on and off, or make a new one.
    fn lists_menu(&mut self, ci: usize) {
        let key = self.lib.channels[ci].key.clone();
        let mut items: Vec<(String, MenuAct)> = self
            .s
            .fav_lists
            .iter()
            .enumerate()
            .map(|(l, list)| {
                (
                    format!(
                        "{}{}",
                        list.name,
                        if list.keys.contains(&key) {
                            "  · added"
                        } else {
                            ""
                        }
                    ),
                    MenuAct::ToggleInList(l, ci),
                )
            })
            .collect();
        items.push(("New list…".into(), MenuAct::NewList(Some(ci))));
        let title = self.lib.channels[ci].name.clone();
        self.open_menu(&title, items);
    }

    /// Handle queued remote buttons. Runs once per frame before drawing.
    /// Settings pickers: open the options list a picker asked for, and hand back the choice.
    pub fn pick_poll(&mut self, ctx: &egui::Context) {
        if let Some((id, i)) = self.nav.picked.take() {
            ctx.data_mut(|d| d.insert_temp(id.with("picked"), i));
            self.dirty = true;
        }
        if let Some(req) = ctx
            .data_mut(|d| d.remove_temp::<Option<PickReq>>(pick_req_id()))
            .flatten()
        {
            let items = req
                .labels
                .iter()
                .enumerate()
                .map(|(i, l)| (l.clone(), MenuAct::Pick(req.id, i)))
                .collect();
            self.menu = Some(Menu {
                title: req.title,
                items,
                idx: req.cur,
                until: f64::INFINITY,
                check: Some(req.cur),
                armed_at: 0.0,
            });
        }
    }

    pub fn nav_step(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.nav.poll(now, ctx);
        let btns: Vec<Btn> = std::mem::take(&mut self.nav.pending);
        for b in btns {
            // A keyboard, menu or PIN pad in front drops a half-typed number.
            self.num_drop_behind_overlay();
            if b == Btn::LongBack {
                crate::platform::leave_app();
                continue;
            }
            if let Btn::Digit(d) = b {
                if self.osk.is_none()
                    && self.menu.is_none()
                    && self.pin.is_none()
                    && self.numbers_allowed()
                {
                    let e = NumEntry::push(self.num_entry, d, now);
                    self.num_entry = Some(e);
                    if e.digits >= NUM_MAX_DIGITS {
                        // Tune at the cap right here, so a burst of digits in one frame cannot
                        // run past it. Any further digit starts a new number.
                        self.num_commit(now);
                    } else {
                        self.toasts
                            .retain(|t| !t.text.starts_with("Go to channel "));
                        self.toasts.push(crate::app::Toast {
                            text: format!("Go to channel {}", e.value),
                            until: now + NUM_WAIT_S + 0.5,
                            action: None,
                        });
                    }
                }
                continue;
            }
            // While a number is being typed, OK tunes it now and Back drops it.
            if self.num_entry.is_some() && matches!(b, Btn::Ok | Btn::Back) {
                if b == Btn::Ok {
                    self.num_commit(now);
                } else {
                    self.num_entry = None;
                    self.toasts
                        .retain(|t| !t.text.starts_with("Go to channel "));
                }
                continue;
            }
            if self.osk.is_some() {
                self.osk_btn(b);
                continue;
            }
            if self.menu.is_some() {
                self.menu_btn(b, now);
                continue;
            }
            if self.pin.is_some() {
                self.pin_btn(b, now);
                continue;
            }
            if self.speed.is_some() {
                self.speed_btn(b);
                continue;
            }
            if self.fullscreen() {
                self.player_btn(b, now);
                continue;
            }
            self.zone_btn(b, now, ctx);
        }
        self.num_drop_behind_overlay();
        match self.num_entry {
            Some(e) if e.due(now) => self.num_commit(now),
            Some(e) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                (e.last + NUM_WAIT_S - now).max(0.0),
            )),
            None => {}
        }
    }

    /// Digit keys type a channel number on Live TV, and while watching a live channel full screen.
    fn numbers_allowed(&self) -> bool {
        match self.playing.as_ref() {
            Some(p) if !p.mini => p.channel.is_some() && p.panes <= 1,
            Some(_) => self.screen == Screen::Tv,
            None => self.screen == Screen::Tv && !self.s.playlists.is_empty(),
        }
    }

    /// Forget a half-typed channel number when an overlay (keyboard, menu, PIN pad) is open.
    fn num_drop_behind_overlay(&mut self) {
        if self.num_entry.is_some()
            && (self.osk.is_some() || self.menu.is_some() || self.pin.is_some())
        {
            self.num_entry = None;
            self.toasts
                .retain(|t| !t.text.starts_with("Go to channel "));
        }
    }

    /// Tune the typed channel number, or say there is no such channel.
    fn num_commit(&mut self, now: f64) {
        let Some(e) = self.num_entry.take() else {
            return;
        };
        self.toasts
            .retain(|t| !t.text.starts_with("Go to channel "));
        match channel_by_number(&self.lib, &self.hidden, &self.s.hidden_groups, e.value) {
            Some(ci) => {
                self.sel = Some(ci);
                self.scroll_to_sel = true;
                // In the Live TV list a typed number plays in the preview, like OK does.
                if self.screen == Screen::Tv && !self.fullscreen() {
                    self.select_live_channel(ci);
                    self.preview_or_watch(ci, now);
                } else {
                    self.play(ci, now);
                }
            }
            None => self.toast(format!("No channel {}", e.value), now),
        }
    }

    fn zone_btn(&mut self, b: Btn, now: f64, ctx: &egui::Context) {
        use Btn::*;
        let z = self.nav.zone;
        // Play/Pause plays whatever channel is in focus.
        if b == PlayPause {
            let target = match z {
                Zone::GuideGrid => self.guide_sel.map(|g| g.0),
                Zone::VodGrid | Zone::VodDetail => self.vod_sel,
                Zone::VodResume => {
                    let kind = if self.screen == Screen::Movies {
                        Kind::Movie
                    } else {
                        Kind::Series
                    };
                    let rows = self.continue_for(kind);
                    if let Some(p) = rows.get(self.nav.resume_i.min(rows.len().saturating_sub(1))) {
                        self.play_resume(&p.key, now);
                    }
                    return;
                }
                _ => self.sel,
            };
            if let Some(i) = target {
                self.play(i, now);
            }
            return;
        }
        // A double tap leaves from any screen. On Live TV a slower second press does too.
        // Left still moves between the rail, groups and the channel list.
        if b == Back {
            if self.moving.is_none()
                && self.on_tv_home()
                && self.playing.as_ref().is_some_and(|p| p.mini)
            {
                self.close_player();
                self.nav.last_back = f64::NEG_INFINITY;
                self.toasts.retain(|t| t.text != "Press Back again to exit");
                return;
            }
            match exit_step(self.on_tv_home(), self.nav.last_back, now) {
                (ExitStep::Leave, last) => {
                    self.nav.last_back = last;
                    crate::platform::leave_app();
                    return;
                }
                (ExitStep::Ask, last) => {
                    self.nav.last_back = last;
                    self.arm_exit(now);
                    return;
                }
                (ExitStep::Pass, last) => self.nav.last_back = last,
            }
        }
        // Welcome screen (no playlist yet): one button. Back is handled above.
        if self.screen == Screen::Tv
            && self.s.playlists.is_empty()
            && matches!(z, Zone::Groups | Zone::Channels)
        {
            match b {
                Ok => self.open_add_playlist(),
                Left => self.focus_rail(),
                _ => {}
            }
            return;
        }
        match z {
            Zone::Rail => match b {
                Up | Down => {
                    self.nav.rail = step(self.nav.rail, NAV.len(), if b == Up { -1 } else { 1 })
                }
                Ok | Right => self.go_screen(NAV[self.nav.rail].0),
                // Any other section: Back returns to Live TV and counts as the first press.
                Back => {
                    self.go_screen(Screen::Tv);
                    self.focus_rail();
                    self.arm_exit(now);
                }
                _ => {}
            },
            // ---------------- TV
            Zone::Groups if self.moving == Some(Moving::Cat) => match b {
                Up => self.move_cat(-1),
                Down => self.move_cat(1),
                Ok | Back | LongOk => self.end_move(),
                _ => {}
            },
            Zone::Groups => {
                let cats = self.tv_cats();
                let pos = cats.iter().position(|c| *c == self.cat).unwrap_or(0);
                match b {
                    Up | Down => {
                        if let Some(c) =
                            cats.get(step(pos, cats.len(), if b == Up { -1 } else { 1 }))
                        {
                            self.cat = *c;
                            self.scroll_to_sel = true;
                        }
                    }
                    Ok | Right => {
                        let list = self.cat_list(self.cat);
                        if !list.is_empty() {
                            if self.sel.is_none_or(|s| !list.contains(&s)) {
                                self.sel = Some(list[0]);
                            }
                            self.scroll_to_sel = true;
                            self.nav.zone = Zone::Channels;
                        }
                    }
                    LongOk => self.cat_menu(),
                    Left | Back => self.focus_rail(),
                    _ => {}
                }
            }
            Zone::Channels if self.moving == Some(Moving::Channel) => match b {
                Up => self.move_channel(-1),
                Down => self.move_channel(1),
                Ok | Back | LongOk => self.end_move(),
                _ => {}
            },
            Zone::Channels => {
                let list = self.cat_list(self.cat);
                let pos = self.sel.and_then(|s| list.iter().position(|x| *x == s));
                match b {
                    Up | Down => {
                        if !list.is_empty() {
                            let np = match pos {
                                None => 0,
                                Some(p) => step(p, list.len(), if b == Up { -1 } else { 1 }),
                            };
                            self.sel = Some(list[np]);
                            self.scroll_to_sel = true;
                        }
                    }
                    // First OK plays the channel in the preview; OK again on it goes full screen.
                    Ok => {
                        if let Some(s) = self.sel {
                            self.preview_or_watch(s, now);
                        }
                    }
                    LongOk => {
                        if let Some(s) = self.sel {
                            self.channel_menu(s);
                        }
                    }
                    Left | Back => self.nav.zone = Zone::Groups,
                    Right if self.sel.is_some() => {
                        self.nav.zone = Zone::Actions;
                        self.nav.idx = 0;
                    }
                    _ => {}
                }
            }
            Zone::Actions => {
                let n = self.nav.counts[0].max(1);
                match b {
                    Left if self.nav.idx == 0 => self.nav.zone = Zone::Channels,
                    Left | Right => {
                        self.nav.idx = step(self.nav.idx, n, if b == Left { -1 } else { 1 })
                    }
                    Down if self.nav.counts[1] > 0 => {
                        self.nav.zone = Zone::UpNext;
                        self.nav.idx = 0;
                    }
                    Ok => self.nav.fire = Some((Zone::Actions, self.nav.idx)),
                    LongOk => {
                        if let Some(ci) = self.sel {
                            self.channel_menu(ci);
                        }
                    }
                    Back | Up => self.nav.zone = Zone::Channels,
                    _ => {}
                }
            }
            Zone::UpNext => match b {
                Up if self.nav.idx == 0 => self.nav.zone = Zone::Actions,
                Up | Down => {
                    self.nav.idx = step(
                        self.nav.idx,
                        self.nav.counts[1],
                        if b == Up { -1 } else { 1 },
                    )
                }
                Ok => self.nav.fire = Some((Zone::UpNext, self.nav.idx)),
                LongOk => {
                    if let Some(ci) = self.sel {
                        let st = self
                            .lib
                            .upcoming(ci, self.now, 6)
                            .into_iter()
                            .nth(self.nav.idx + 1)
                            .map(|p| p.start);
                        if let Some(st) = st {
                            self.programme_menu(ci, st);
                        }
                    }
                }
                Left | Back => {
                    self.nav.zone = Zone::Actions;
                    self.nav.idx = 0;
                }
                _ => {}
            },
            // ---------------- Guide
            Zone::GuideCats => {
                let cats = self.guide_cats();
                let pos = cats.iter().position(|c| *c == self.guide_cat).unwrap_or(0);
                // idx 0 = category chips; 1..=4 = Earlier, Now, Later, Next day buttons.
                let on_btn = self.nav.idx > 0;
                match b {
                    Right if !on_btn && pos + 1 == cats.len() => self.nav.idx = 1,
                    Right if on_btn => self.nav.idx = (self.nav.idx + 1).min(4),
                    Left if on_btn => self.nav.idx -= 1,
                    Left | Right => {
                        self.guide_cat =
                            cats[step(pos, cats.len(), if b == Left { -1 } else { 1 })];
                        self.guide_sel = None;
                    }
                    Ok if on_btn => self.nav.fire = Some((Zone::GuideCats, self.nav.idx)),
                    Down | Ok => {
                        self.nav.idx = 0;
                        self.nav.zone = Zone::GuideGrid;
                        self.guide_focus_first();
                    }
                    Back | Up => self.focus_rail(),
                    _ => {}
                }
            }
            Zone::GuideGrid => match b {
                Up => {
                    let list = self.guide_list(self.guide_cat);
                    let at_top = self
                        .guide_sel
                        .is_none_or(|(ci, _)| list.first() == Some(&ci));
                    if at_top {
                        self.nav.zone = Zone::GuideCats;
                        self.nav.idx = 0;
                    } else {
                        self.guide_move(-1, 0);
                    }
                }
                Down => self.guide_move(1, 0),
                Left => self.guide_move(0, -1),
                Right => self.guide_move(0, 1),
                Ok => {
                    if let Some((ci, st)) = self.guide_sel {
                        self.guide_activate(ci, st, now);
                    }
                }
                LongOk => {
                    if let Some((ci, st)) = self.guide_sel {
                        self.programme_menu(ci, st);
                    }
                }
                Back => self.focus_rail(),
                _ => {}
            },
            // ---------------- Movies & shows
            Zone::VodCats => {
                let kind = if self.screen == Screen::Movies {
                    Kind::Movie
                } else {
                    Kind::Series
                };
                let n = if kind == Kind::Movie {
                    self.lib.movie_groups.len()
                } else {
                    self.lib.series_groups.len()
                };
                let pos = self.vod_cat.map_or(0, |g| g + 1);
                match b {
                    Up | Down => {
                        let np = step(pos, n + 1, if b == Up { -1 } else { 1 });
                        self.vod_cat = if np == 0 { None } else { Some(np - 1) };
                        self.nav.vod_focus = 0;
                    }
                    Ok | Right => {
                        self.nav.zone = Zone::VodGrid;
                        self.nav.vod_focus = 0;
                    }
                    Left | Back => self.focus_rail(),
                    _ => {}
                }
            }
            Zone::VodGrid => {
                let n = self.nav.counts[2];
                let cols = self.nav.vod_cols.max(1);
                let f = self.nav.vod_focus.min(n.saturating_sub(1));
                match b {
                    Left if f.is_multiple_of(cols) => self.nav.zone = Zone::VodCats,
                    Left => self.nav.vod_focus = f - 1,
                    Right => self.nav.vod_focus = step(f, n, 1),
                    Up if f < cols => {
                        if self.nav.resume_n > 0 {
                            self.nav.zone = Zone::VodResume;
                            self.nav.resume_i = self.nav.resume_i.min(self.nav.resume_n - 1);
                        }
                    }
                    Up => self.nav.vod_focus = f - cols,
                    Down if f + cols < n => self.nav.vod_focus = f + cols,
                    Down => {}
                    Ok => self.nav.fire = Some((Zone::VodGrid, f)),
                    LongOk => self.nav.fire = Some((Zone::VodGrid, usize::MAX - f)),
                    Back => {
                        if self.vod_sel.is_some() {
                            self.vod_sel = None;
                        } else {
                            self.nav.zone = Zone::VodCats;
                        }
                    }
                    _ => {}
                }
                self.nav.list_scroll = true;
            }
            Zone::VodResume => {
                let n = self.nav.resume_n;
                if n == 0 {
                    self.nav.zone = Zone::VodGrid;
                } else {
                    let i = self.nav.resume_i.min(n - 1);
                    match b {
                        Left if i == 0 => self.nav.zone = Zone::VodCats,
                        Left => self.nav.resume_i = i - 1,
                        Right => self.nav.resume_i = step(i, n, 1),
                        Down => self.nav.zone = Zone::VodGrid,
                        Ok => self.nav.fire = Some((Zone::VodResume, i)),
                        Back => self.nav.zone = Zone::VodGrid,
                        _ => {}
                    }
                }
            }
            Zone::VodDetail => {
                let n = self.nav.counts[3].max(1);
                let from = self.nav.detail_from;
                let series = self.screen == Screen::Shows && from > 0;
                if series {
                    match b {
                        Left if self.nav.idx > 0 && self.nav.idx < from => self.nav.idx -= 1,
                        Right if self.nav.idx + 1 < from => self.nav.idx += 1,
                        Left if self.nav.idx >= from && self.vod_season > 0 => {
                            self.vod_season -= 1;
                            self.nav.idx = from;
                        }
                        Right if self.nav.idx >= from && self.vod_season + 1 < self.nav.seasons => {
                            self.vod_season += 1;
                            self.nav.idx = from;
                        }
                        Up if self.nav.idx > from => self.nav.idx -= 1,
                        Up if self.nav.idx == from => self.nav.idx = 0,
                        Down if self.nav.idx + 1 < from => self.nav.idx += 1,
                        Down if self.nav.idx < from && n > from => self.nav.idx = from,
                        Down if self.nav.idx >= from && self.nav.idx + 1 < n => self.nav.idx += 1,
                        Ok => self.nav.fire = Some((Zone::VodDetail, self.nav.idx)),
                        LongOk => {
                            if let Some(ci) = self.vod_row.or(self.vod_sel) {
                                self.vod_item_menu(ci);
                            }
                        }
                        Back => {
                            self.vod_sel = None;
                            self.nav.zone = Zone::VodGrid;
                        }
                        _ => {}
                    }
                    self.nav.list_scroll = true;
                } else {
                    match b {
                        Up | Left => self.nav.idx = step(self.nav.idx, n, -1),
                        Down | Right => self.nav.idx = step(self.nav.idx, n, 1),
                        Ok => self.nav.fire = Some((Zone::VodDetail, self.nav.idx)),
                        LongOk => {
                            if let Some(ci) = self.vod_row.or(self.vod_sel) {
                                self.vod_item_menu(ci);
                            }
                        }
                        Back => {
                            self.vod_sel = None;
                            self.nav.zone = Zone::VodGrid;
                        }
                        _ => {}
                    }
                }
            }
            // ---------------- Search
            Zone::SearchBox => match b {
                Ok => self.open_osk(OskTarget::Query),
                Down => {
                    self.nav.idx = 0;
                    if self.nav.search_n[0] > 0 {
                        self.nav.zone = Zone::SearchTitles;
                    } else if self.nav.search_n[1] > 0 {
                        self.nav.zone = Zone::SearchChannels;
                    } else if self.nav.search_n[2] > 0 {
                        self.nav.zone = Zone::SearchPrograms;
                    }
                }
                Left | Back => self.focus_rail(),
                _ => {}
            },
            Zone::SearchTitles | Zone::SearchChannels | Zone::SearchPrograms => {
                let col = match z {
                    Zone::SearchTitles => 0,
                    Zone::SearchChannels => 1,
                    _ => 2,
                };
                let n = self.nav.search_n[col];
                let cols = [
                    Zone::SearchTitles,
                    Zone::SearchChannels,
                    Zone::SearchPrograms,
                ];
                let prev = cols[..col]
                    .iter()
                    .rev()
                    .find(|c| self.nav.search_n[search_col(**c)] > 0)
                    .copied();
                let next = cols[col + 1..]
                    .iter()
                    .find(|c| self.nav.search_n[search_col(**c)] > 0)
                    .copied();
                match b {
                    Up if self.nav.idx == 0 => self.nav.zone = Zone::SearchBox,
                    Up | Down => self.nav.idx = step(self.nav.idx, n, if b == Up { -1 } else { 1 }),
                    Right => {
                        if let Some(nz) = next {
                            self.nav.zone = nz;
                            self.nav.idx = 0;
                        }
                    }
                    Left => match prev {
                        Some(nz) => {
                            self.nav.zone = nz;
                            self.nav.idx = 0;
                        }
                        None => self.focus_rail(),
                    },
                    Ok => self.nav.fire = Some((z, self.nav.idx)),
                    LongOk => self.nav.fire = Some((z, usize::MAX - self.nav.idx)),
                    Back => self.nav.zone = Zone::SearchBox,
                    _ => {}
                }
                self.nav.list_scroll = true;
            }
            // ---------------- Library / Settings
            Zone::Tabs => {
                let (n, vertical) = if self.screen == Screen::Settings {
                    (crate::pages::SETTINGS_TABS.len(), true)
                } else {
                    (crate::pages::LIB_TABS, false)
                };
                let cur = if self.screen == Screen::Settings {
                    &mut self.settings_tab
                } else {
                    &mut self.lib_tab
                };
                let (prev, next, enter) = if vertical {
                    (Up, Down, Right)
                } else {
                    (Left, Right, Down)
                };
                if b == prev || b == next {
                    *cur = step(*cur, n, if b == prev { -1 } else { 1 });
                } else if b == Ok || b == enter {
                    self.nav.zone = Zone::Page;
                    self.nav.seed_page = true;
                    self.nav.page_last = None;
                    ctx.memory_mut(|m| m.surrender_focus(m.focused().unwrap_or(egui::Id::NULL)));
                } else if b == Back || (vertical && b == Left) || (!vertical && b == Up) {
                    self.focus_rail();
                }
            }
            Zone::Page => {
                if b == Back {
                    self.nav.zone = Zone::Tabs;
                    if let Some(id) = ctx.memory(|m| m.focused()) {
                        ctx.memory_mut(|m| m.surrender_focus(id));
                    }
                }
            }
        }
    }

    fn guide_focus_first(&mut self) {
        let list = self.guide_list(self.guide_cat);
        if let Some(&first) = list.first() {
            // Keep the focused programme if it is still on screen (the toolbar's Earlier / Later /
            // Next day move the time window); otherwise land on what is showing in the window.
            let (t0, t1) = (self.guide_t0, self.guide_t0 + self.nav.guide_span.max(3600));
            let anchor = if self.now >= t0 && self.now < t1 {
                self.now
            } else {
                t0 + 60
            };
            let ci = self
                .guide_sel
                .map(|(c, _)| c)
                .filter(|c| list.contains(c))
                .unwrap_or(first);
            let on_screen = self
                .guide_sel
                .filter(|(c, _)| *c == ci)
                .is_some_and(|(_, st)| {
                    self.lib
                        .schedule(ci)
                        .iter()
                        .any(|p| p.start == st && p.stop > t0 && p.start < t1)
                });
            if !on_screen {
                let st = self
                    .lib
                    .program_at(ci, anchor)
                    .map(|p| p.start)
                    .unwrap_or(i64::MIN);
                self.guide_sel = Some((ci, st));
            }
        }
        self.nav.guide_scroll = true;
    }

    /// Move the guide focus by channels (rows) or programmes (columns), keeping it on screen.
    pub fn guide_move(&mut self, dch: i32, dpg: i32) {
        let list = self.guide_list(self.guide_cat);
        if list.is_empty() {
            return;
        }
        let (ci, start) = self
            .guide_sel
            .filter(|(c, _)| list.contains(c))
            .unwrap_or((list[0], i64::MIN));
        let anchor = if start == i64::MIN {
            self.guide_t0.max(self.now.min(self.guide_t0 + 3600))
        } else {
            start.max(self.guide_t0)
        };
        if dch != 0 {
            let pos = list.iter().position(|x| *x == ci).unwrap_or(0);
            let nci = list[step(pos, list.len(), dch)];
            let st = self
                .lib
                .program_at(nci, anchor)
                .map(|p| p.start)
                .unwrap_or(i64::MIN);
            self.guide_sel = Some((nci, st));
            self.nav.guide_scroll = true;
            return;
        }
        let sched = self.lib.schedule(ci);
        if sched.is_empty() {
            self.guide_t0 += 1800 * dpg as i64;
            return;
        }
        let k = sched
            .iter()
            .position(|p| p.start == start)
            .unwrap_or_else(|| {
                sched
                    .partition_point(|p| p.stop <= anchor)
                    .min(sched.len() - 1)
            });
        let nk = step(k, sched.len(), dpg);
        let pg = &sched[nk];
        self.guide_sel = Some((ci, pg.start));
        let span = self.nav.guide_span.max(3600);
        let floor = |t: i64| t - t.rem_euclid(1800);
        if pg.start < self.guide_t0 && pg.stop <= self.guide_t0 + 900 {
            self.guide_t0 = floor(pg.start);
        } else if pg.start >= self.guide_t0 + span - 1800 {
            self.guide_t0 = floor(pg.start) - 1800;
        }
    }

    // ---------------- options menu (long OK)

    pub fn open_menu(&mut self, title: &str, items: Vec<(String, MenuAct)>) {
        if !items.is_empty() {
            self.menu = Some(Menu {
                title: title.to_string(),
                items,
                idx: 0,
                until: f64::INFINITY,
                check: None,
                armed_at: 0.0,
            });
        }
    }

    pub fn channel_menu(&mut self, ci: usize) {
        let c = &self.lib.channels[ci];
        let fav = self.fav.contains(&c.key);
        let bl = self.blocked.contains(&c.key);
        let mut items = vec![
            ("Watch".to_string(), MenuAct::Play(ci)),
            (
                if fav {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                }
                .to_string(),
                MenuAct::Fav(ci),
            ),
            ("Add to list…".to_string(), MenuAct::ListsFor(ci)),
            (
                "TV guide for this channel".to_string(),
                MenuAct::OpenGuide(ci),
            ),
            (
                if self.recording_at(ci, self.now).is_some() {
                    "Stop recording"
                } else {
                    "Record current program"
                }
                .to_string(),
                MenuAct::RecordNow(ci),
            ),
        ];
        if c.catchup.is_some()
            && let Some(pg) = self.lib.program_at(ci, self.now)
        {
            items.insert(
                1,
                (
                    "Watch from start".to_string(),
                    MenuAct::FromStart(ci, pg.start, pg.stop),
                ),
            );
        }
        // In Favorites or a list on Live TV, channels can be put in order.
        if self.screen == Screen::Tv
            && self.nav.zone == Zone::Channels
            && !self.fullscreen()
            && matches!(self.cat, Cat::Favorites | Cat::List(_))
        {
            items.insert(1, ("Move".to_string(), MenuAct::MoveChannel));
        }
        items.push((
            if bl {
                "Unblock channel"
            } else {
                "Block channel"
            }
            .to_string(),
            MenuAct::Block(ci),
        ));
        items.push(("Hide channel".to_string(), MenuAct::Hide(ci)));
        let watching = self
            .playing
            .as_ref()
            .is_some_and(|p| !p.mini && (p.channel == Some(ci) || p.pane_ch.contains(&ci)));
        if watching {
            items.push(("Sleep timer".into(), MenuAct::SleepList));
            items.push(("Audio track".into(), MenuAct::AudioList));
            items.push(("Subtitles".into(), MenuAct::SubtitleList));
            items.push((self.picture_menu_label(), MenuAct::PictureList));
            items.push((self.sound_sync_menu_label(), MenuAct::OffsetList));
            items.push(("Picture-in-picture".into(), MenuAct::Pip));
            items.push((self.stream_info_menu_label(), MenuAct::StreamInfo));
            if c.kind == Kind::Live {
                items.push(("Multi-view".into(), MenuAct::MultiList));
            }
        }
        if c.kind != Kind::Live {
            let on = self.s.watch_later.contains(&c.key);
            items.push((
                if on {
                    "Remove from Watch later"
                } else {
                    "Watch later"
                }
                .into(),
                MenuAct::WatchLater(ci),
            ));
            let seen = self.s.watched.contains(&c.key);
            items.push((
                if seen {
                    "Mark as unwatched"
                } else {
                    "Mark as watched"
                }
                .into(),
                MenuAct::Watched(ci),
            ));
        }
        let title = c.name.clone();
        self.open_menu(&title, items);
    }

    /// Hold OK on a movie or episode.
    pub fn vod_item_menu(&mut self, ci: usize) {
        let Some(kind) = self.lib.channels.get(ci).map(|c| c.kind) else {
            return;
        };
        if kind == Kind::Live {
            self.channel_menu(ci);
            return;
        }
        let c = &self.lib.channels[ci];
        let inlist = self.s.my_list.contains(&c.key);
        let later = self.s.watch_later.contains(&c.key);
        let seen = self.s.watched.contains(&c.key);
        let name = c.name.clone();
        self.open_menu(
            &name,
            vec![
                ("Play".into(), MenuAct::Play(ci)),
                (
                    if inlist {
                        "Remove from My list"
                    } else {
                        "Add to My list"
                    }
                    .into(),
                    MenuAct::MyList(ci),
                ),
                (
                    if later {
                        "Remove from Watch later"
                    } else {
                        "Watch later"
                    }
                    .into(),
                    MenuAct::WatchLater(ci),
                ),
                (
                    if seen {
                        "Mark as unwatched"
                    } else {
                        "Mark as watched"
                    }
                    .into(),
                    MenuAct::Watched(ci),
                ),
            ],
        );
    }

    /// "Stream info: Off" — the item names the current setting; OK moves to the next.
    fn stream_info_menu_label(&self) -> String {
        format!(
            "Stream info: {}",
            crate::stream_info::MODES[(self.s.settings.stream_info as usize).min(2)]
        )
    }

    /// Hold OK while a film or episode is playing.
    pub fn player_menu(&mut self) {
        let mut items = vec![
            ("Sleep timer".into(), MenuAct::SleepList),
            ("Audio track".into(), MenuAct::AudioList),
            ("Subtitles".into(), MenuAct::SubtitleList),
            (self.picture_menu_label(), MenuAct::PictureList),
            (self.sound_sync_menu_label(), MenuAct::OffsetList),
            ("Picture-in-picture".into(), MenuAct::Pip),
            (self.stream_info_menu_label(), MenuAct::StreamInfo),
        ];
        if self.playing.as_ref().and_then(|p| p.channel).is_some() {
            items.push(("Multi-view".into(), MenuAct::MultiList));
        }
        if let Some(ci) = self.playing.as_ref().and_then(|p| p.item)
            && self
                .lib
                .channels
                .get(ci)
                .is_some_and(|c| c.kind != Kind::Live)
        {
            let on = self.s.watch_later.contains(&self.lib.channels[ci].key);
            items.push((
                if on {
                    "Remove from Watch later"
                } else {
                    "Watch later"
                }
                .into(),
                MenuAct::WatchLater(ci),
            ));
            let seen = self.s.watched.contains(&self.lib.channels[ci].key);
            items.push((
                if seen {
                    "Mark as unwatched"
                } else {
                    "Mark as watched"
                }
                .into(),
                MenuAct::Watched(ci),
            ));
        }
        self.open_menu("Player", items);
    }

    fn open_checked(&mut self, title: &str, items: Vec<(String, MenuAct)>, cur: usize) {
        if items.is_empty() {
            return;
        }
        let cur = cur.min(items.len() - 1);
        self.menu = Some(Menu {
            title: title.to_string(),
            items,
            idx: cur,
            until: f64::INFINITY,
            check: Some(cur),
            armed_at: 0.0,
        });
    }

    fn audio_menu(&mut self) {
        let slot = self.playing.as_ref().map(|p| p.pane).unwrap_or(0);
        let tracks = crate::video::audio_tracks(slot);
        let mut items = vec![("Auto".into(), MenuAct::SelectAudio(-1))];
        let mut cur = 0usize;
        for (i, (on, label)) in tracks.iter().enumerate() {
            if *on {
                cur = i + 1;
            }
            items.push((label.clone(), MenuAct::SelectAudio(i as i32)));
        }
        self.open_checked("Audio track", items, cur);
    }

    fn subtitle_menu(&mut self) {
        let slot = self.playing.as_ref().map(|p| p.pane).unwrap_or(0);
        let tracks = crate::video::text_tracks(slot);
        if tracks.is_empty() {
            self.toast("This channel has no subtitles", self.frame_time);
            return;
        }
        let mut items = vec![("Off".into(), MenuAct::SelectSubtitle(-1))];
        let mut cur = 0usize;
        for (i, (on, label)) in tracks.iter().enumerate() {
            if *on {
                cur = i + 1;
            }
            items.push((label.clone(), MenuAct::SelectSubtitle(i as i32)));
        }
        self.open_checked("Subtitles", items, cur);
    }

    fn picture_menu(&mut self) {
        let items = crate::video::PICTURE_SIZES
            .iter()
            .enumerate()
            .map(|(i, n)| (n.to_string(), MenuAct::SetPicture(i)))
            .collect();
        let cur = self
            .s
            .settings
            .picture_size
            .min(crate::video::PICTURE_SIZES.len() - 1);
        self.open_checked("Picture size", items, cur);
    }

    /// "Picture size: Fit" — names the current setting.
    fn picture_menu_label(&self) -> String {
        format!(
            "Picture size: {}",
            crate::video::PICTURE_SIZES[self
                .s
                .settings
                .picture_size
                .min(crate::video::PICTURE_SIZES.len() - 1)]
        )
    }

    fn sleep_menu(&mut self) {
        let cur_v = self.s.settings.sleep_min;
        let items = crate::store::SLEEP_MINUTES
            .iter()
            .map(|m| (crate::store::sleep_name(*m), MenuAct::SleepMin(*m)))
            .collect();
        let cur = crate::store::SLEEP_MINUTES
            .iter()
            .position(|m| *m == cur_v)
            .unwrap_or(0);
        self.open_checked("Sleep timer", items, cur);
    }

    fn multi_menu(&mut self) {
        let panes = self.playing.as_ref().map(|p| p.panes).unwrap_or(1);
        let items = vec![
            ("Off".into(), MenuAct::SetPanes(1)),
            ("2 channels".into(), MenuAct::SetPanes(2)),
            ("4 channels".into(), MenuAct::SetPanes(4)),
        ];
        let cur = match panes {
            2 => 1,
            4 => 2,
            _ => 0,
        };
        self.open_checked("Multi-view", items, cur);
    }

    pub fn programme_menu(&mut self, ci: usize, start: i64) {
        let c = self.lib.channels[ci].clone();
        let Some(pg) = self
            .lib
            .schedule(ci)
            .iter()
            .find(|p| p.start == start)
            .cloned()
        else {
            return self.channel_menu(ci);
        };
        let mut items = vec![];
        if pg.stop <= self.now {
            if c.catchup.is_some() {
                items.push((
                    "Watch (catch-up)".to_string(),
                    MenuAct::CatchUp(ci, pg.start),
                ));
            }
        } else if pg.start > self.now {
            let on = self.has_reminder(ci, pg.start);
            items.push((
                if on { "Delete reminder" } else { "Remind me" }.to_string(),
                MenuAct::Remind(ci, pg.start, pg.stop, pg.title.clone()),
            ));
            let rec = self.recording_at(ci, pg.start).is_some();
            items.push((
                if rec { "Cancel recording" } else { "Record" }.to_string(),
                MenuAct::Record(ci, pg.start, pg.stop, pg.title.clone()),
            ));
        } else {
            items.push(("Watch".to_string(), MenuAct::Play(ci)));
            if c.catchup.is_some() {
                items.push((
                    "Watch from start".to_string(),
                    MenuAct::FromStart(ci, pg.start, pg.stop),
                ));
            }
            let rec = self.recording_at(ci, self.now).is_some();
            items.push((
                if rec { "Stop recording" } else { "Record" }.to_string(),
                MenuAct::Record(ci, self.now, pg.stop, pg.title.clone()),
            ));
        }
        let fav = self.fav.contains(&c.key);
        items.push((
            if fav {
                "Remove channel from Favorites"
            } else {
                "Add channel to Favorites"
            }
            .to_string(),
            MenuAct::Fav(ci),
        ));
        self.open_menu(&pg.title, items);
    }

    fn menu_btn(&mut self, b: Btn, now: f64) {
        let Some(m) = self.menu.as_mut() else { return };
        match b {
            Btn::Up | Btn::Down => {
                m.idx = step(m.idx, m.items.len(), if b == Btn::Up { -1 } else { 1 })
            }
            Btn::Ok if now < m.armed_at => {}
            Btn::Ok => {
                let act = m.items[m.idx].1.clone();
                self.menu = None;
                self.run_menu(act, now);
            }
            Btn::Back | Btn::LongOk | Btn::Left => self.menu = None,
            _ => {}
        }
    }

    pub fn run_menu(&mut self, act: MenuAct, now: f64) {
        match act {
            MenuAct::Play(i) => self.play(i, now),
            MenuAct::Fav(i) => self.toggle_fav(i, now),
            MenuAct::Hide(i) => {
                let k = self.lib.channels[i].key.clone();
                App::toggle_in(&mut self.s.hidden, &k);
                self.sync_sets();
                self.dirty = true;
                self.toast(
                    "Channel hidden · Settings > Parental controls to show it again",
                    now,
                );
            }
            MenuAct::Block(i) => {
                let k = self.lib.channels[i].key.clone();
                let on = App::toggle_in(&mut self.s.blocked, &k);
                self.sync_sets();
                self.dirty = true;
                self.toast(
                    if on {
                        "Channel blocked"
                    } else {
                        "Channel unblocked"
                    },
                    now,
                );
            }
            MenuAct::MoveCat => self.start_move(Moving::Cat, now),
            MenuAct::MoveChannel => self.start_move(Moving::Channel, now),
            MenuAct::HideGroup(g) => {
                if !self.s.hidden_groups.contains(&g) {
                    self.s.hidden_groups.push(g.clone());
                }
                self.cat = if self.s.settings.show_all_cat {
                    Cat::All
                } else {
                    Cat::History
                };
                self.version += 1;
                self.dirty = true;
                self.toast(
                    format!("“{g}” hidden · Settings > General shows it again"),
                    now,
                );
            }
            MenuAct::ListsFor(ci) => self.lists_menu(ci),
            MenuAct::ToggleInList(l, ci) => {
                let key = self.lib.channels[ci].key.clone();
                if let Some(list) = self.s.fav_lists.get_mut(l) {
                    let msg = if list.keys.contains(&key) {
                        list.keys.retain(|k| *k != key);
                        format!("Removed from “{}”", list.name)
                    } else {
                        list.keys.push(key);
                        format!("Added to “{}”", list.name)
                    };
                    self.version += 1;
                    self.dirty = true;
                    self.toast(msg, now);
                }
            }
            MenuAct::NewList(ci) => {
                self.list_for = ci;
                self.rename_list = None;
                self.forms.list_name = format!("List {}", self.s.fav_lists.len() + 2);
                self.open_osk(OskTarget::ListName);
            }
            MenuAct::RenameList(l) => {
                if let Some(list) = self.s.fav_lists.get(l) {
                    self.forms.list_name = list.name.clone();
                    self.rename_list = Some(l);
                    self.list_for = None;
                    self.open_osk(OskTarget::ListName);
                }
            }
            MenuAct::DeleteListAsk(l) => {
                if let Some(list) = self.s.fav_lists.get(l) {
                    let title = format!("Delete “{}”?", list.name);
                    self.open_menu(
                        &title,
                        vec![
                            ("Delete".into(), MenuAct::DeleteList(l)),
                            ("Cancel".into(), MenuAct::Close),
                        ],
                    );
                }
            }
            MenuAct::DeleteList(l) => {
                if l < self.s.fav_lists.len() {
                    let name = self.s.fav_lists.remove(l).name;
                    for c in [&mut self.cat, &mut self.guide_cat] {
                        if let Cat::List(k) = *c {
                            *c = if k == l {
                                Cat::Favorites
                            } else if k > l {
                                Cat::List(k - 1)
                            } else {
                                *c
                            };
                        }
                    }
                    self.version += 1;
                    self.dirty = true;
                    self.toast(format!("Deleted “{name}”"), now);
                }
            }
            MenuAct::BlockGroup(g) => {
                let on = App::toggle_in(&mut self.s.blocked_groups, &g);
                self.dirty = true;
                self.toast(
                    if on {
                        "Group blocked"
                    } else {
                        "Group unblocked"
                    },
                    now,
                );
            }
            MenuAct::RecordNow(i) => {
                let (stop, title) = self
                    .lib
                    .program_at(i, self.now)
                    .map(|p| (p.stop, p.title.clone()))
                    .unwrap_or((self.now + 3600, self.lib.channels[i].name.clone()));
                self.schedule_recording(i, self.now, stop, &title, now);
            }
            MenuAct::Record(i, s, e, t) => self.schedule_recording(i, s, e, &t, now),
            MenuAct::Remind(i, s, e, t) => self.remind(i, s, e, &t, now),
            MenuAct::FromStart(i, s, e) => {
                let c = self.lib.channels[i].clone();
                match crate::m3u::catchup_url(&c, s, e, self.now) {
                    Some(u) => self.play_url(&u, &c.name, c.user_agent.clone(), now),
                    None => self.toast("No catch-up available", now),
                }
            }
            MenuAct::CatchUp(i, s) => self.guide_activate(i, s, now),
            MenuAct::OpenGuide(i) => {
                self.go_screen(Screen::Guide);
                self.guide_cat = Cat::All;
                let st = self
                    .lib
                    .program_at(i, self.now)
                    .map(|p| p.start)
                    .unwrap_or(i64::MIN);
                self.guide_sel = Some((i, st));
                self.guide_t0 = self.now - self.now.rem_euclid(1800);
                self.nav.guide_scroll = true;
            }
            MenuAct::Pick(id, i) => self.nav.picked = Some((id, i)),
            MenuAct::Close => {}
            MenuAct::StreamInfo => {
                let m = (self.s.settings.stream_info + 1) % crate::stream_info::MODES.len() as u8;
                self.s.settings.stream_info = m;
                self.reset_stream_info();
                self.dirty = true;
                self.toast(
                    format!("Stream info: {}", crate::stream_info::MODES[m as usize]),
                    now,
                );
            }
            MenuAct::SkipUpdate(v) => {
                self.s.settings.skipped_update = v;
                self.dirty = true;
                self.toast("Skipped · Settings > General still has it", now);
            }
            MenuAct::InstallUpdate => {
                self.go_screen(Screen::Settings);
                self.settings_tab = 0; // General
                self.nav.zone = Zone::Page;
                self.nav.seed_page = true;
                self.nav.page_last = None;
                if let Some(ctx) = self
                    .ui_ctx
                    .clone()
                    .filter(|_| crate::platform::installs_here())
                {
                    self.update.download(&ctx);
                }
            }
            MenuAct::MyList(i) => {
                let k = self.lib.channels[i].key.clone();
                let added = App::toggle_in(&mut self.s.my_list, &k);
                self.dirty = true;
                self.toast(
                    if added {
                        "Added to My list"
                    } else {
                        "Removed from My list"
                    },
                    now,
                );
            }
            MenuAct::SelectAudio(i) => {
                let slot = self.playing.as_ref().map(|p| p.pane).unwrap_or(0);
                crate::video::select_audio(slot, i);
                self.toast(
                    if i < 0 {
                        "Audio track · Auto"
                    } else {
                        "Audio track changed"
                    },
                    now,
                );
            }
            MenuAct::SleepMin(m) => {
                self.s.settings.sleep_min = m;
                self.arm_sleep();
                self.dirty = true;
                self.toast(
                    format!("Sleep timer · {}", crate::store::sleep_name(m)),
                    now,
                );
            }
            MenuAct::SetPanes(n) => self.set_panes(n, now),
            MenuAct::Pip => {
                if self.playing.as_ref().is_some_and(|p| p.panes > 1) {
                    self.fullscreen_pane(now);
                }
                if !crate::video::enter_pip() {
                    self.toast("Picture-in-picture isn't available on this TV", now);
                }
            }
            MenuAct::WatchLater(i) => self.toggle_later(i, now),
            MenuAct::Watched(i) => {
                let on = self
                    .lib
                    .channels
                    .get(i)
                    .is_some_and(|c| self.s.watched.contains(&c.key));
                self.set_watched(i, !on, now);
            }
            MenuAct::AudioList => self.audio_menu(),
            MenuAct::SubtitleList => self.subtitle_menu(),
            MenuAct::PictureList => self.picture_menu(),
            MenuAct::SelectSubtitle(i) => {
                let slot = self.playing.as_ref().map(|p| p.pane).unwrap_or(0);
                crate::video::select_text(slot, i);
                self.toast(
                    if i < 0 {
                        "Subtitles off"
                    } else {
                        "Subtitles on"
                    },
                    now,
                );
            }
            MenuAct::SetPicture(i) => {
                self.s.settings.picture_size = i;
                self.dirty = true;
                self.toast(
                    format!(
                        "Picture size: {}",
                        crate::video::PICTURE_SIZES[i.min(crate::video::PICTURE_SIZES.len() - 1)]
                    ),
                    now,
                );
            }
            MenuAct::SleepList => self.sleep_menu(),
            MenuAct::OffsetList => {
                if let Some(p) = self.playing.as_mut() {
                    p.syncing = true;
                }
            }
            MenuAct::MultiList => self.multi_menu(),
        }
    }

    // ---------------- PIN pad (remote has no number keys)

    /// Pad layout: 1 2 3 / 4 5 6 / 7 8 9 / Cancel 0 Delete.
    pub const PIN_PAD: [&'static str; 12] = [
        "1", "2", "3", "4", "5", "6", "7", "8", "9", "Cancel", "0", "Delete",
    ];

    fn pin_btn(&mut self, b: Btn, now: f64) {
        let k = self.nav.pin_key;
        match b {
            Btn::Left if !k.is_multiple_of(3) => self.nav.pin_key -= 1,
            Btn::Right if k % 3 < 2 => self.nav.pin_key += 1,
            Btn::Up if k >= 3 => self.nav.pin_key -= 3,
            Btn::Down if k < 9 => self.nav.pin_key += 3,
            Btn::Ok => self.pin_press(App::PIN_PAD[k], now),
            Btn::Back => self.pin = None,
            _ => {}
        }
    }

    pub fn pin_press(&mut self, key: &str, now: f64) {
        match key {
            "Cancel" => self.pin = None,
            "Delete" => {
                if let Some((_, code)) = self.pin.as_mut() {
                    code.pop();
                }
            }
            d => {
                if let Some((_, code)) = self.pin.as_mut()
                    && code.len() < crate::store::PIN_DIGITS
                {
                    code.push_str(d);
                }
                // The original checks the PIN as soon as 4 digits are in (C2345.m5231).
                if self
                    .pin
                    .as_ref()
                    .is_some_and(|(_, c)| c.len() == crate::store::PIN_DIGITS)
                {
                    self.pin_submit(now);
                }
            }
        }
    }

    // ---------------- on-screen keyboard

    pub fn osk_value(&mut self, t: OskTarget) -> &mut String {
        let f = &mut self.forms;
        let st = &mut self.s.settings;
        match t {
            OskTarget::Query => &mut self.query,
            OskTarget::VodQuery => &mut self.vod_query,
            OskTarget::PlName => &mut f.pl_name,
            OskTarget::PlLoc => &mut f.pl_loc,
            OskTarget::XtUser => &mut f.xt_user,
            OskTarget::XtPass => &mut f.xt_pass,
            OskTarget::PlEpg => &mut f.pl_epg,
            OskTarget::EpgAdd => &mut f.epg_add,
            OskTarget::PinNew => &mut f.pin_new,
            OskTarget::UserAgent => &mut st.user_agent,
            OskTarget::RecDir => &mut st.recordings_dir,
            OskTarget::ListName => &mut f.list_name,
        }
    }

    pub fn open_osk(&mut self, target: OskTarget) {
        let (title, password) = match target {
            OskTarget::Query => ("Search channels, films, shows and programs", false),
            OskTarget::VodQuery => ("Search titles", false),
            OskTarget::PlName => ("Playlist name", false),
            OskTarget::PlLoc => ("Playlist URL", false),
            OskTarget::XtUser => ("Username", false),
            OskTarget::XtPass => ("Password", true),
            OskTarget::PlEpg => ("EPG URL", false),
            OskTarget::EpgAdd => ("EPG URL", false),
            OskTarget::PinNew => ("New PIN (4 digits)", true),
            OskTarget::UserAgent => ("User-Agent", false),
            OskTarget::RecDir => ("Recordings folder", false),
            OskTarget::ListName => ("List name", false),
        };
        let text = self.osk_value(target).clone();
        // A PIN starts on the number row; everything else on the letters.
        let row = if target == OskTarget::PinNew { 0 } else { 1 };
        self.osk = Some(Osk {
            target,
            title: title.into(),
            text,
            password,
            row,
            key: 0,
            upper: false,
        });
    }

    fn osk_btn(&mut self, b: Btn) {
        let Some(o) = self.osk.as_mut() else { return };
        let rows = osk_rows_for(o.upper, osk_mic(o.target));
        let centre = |row: &[(&str, u8)], k: usize| -> u32 {
            row[..k].iter().map(|x| x.1 as u32).sum::<u32>() * 2 + row[k].1 as u32
        };
        match b {
            Btn::Left => {
                o.key = if o.key == 0 {
                    rows[o.row].len() - 1
                } else {
                    o.key - 1
                }
            }
            Btn::Right => o.key = (o.key + 1) % rows[o.row].len(),
            Btn::Up | Btn::Down => {
                let c = centre(&rows[o.row], o.key);
                let nr = if b == Btn::Up {
                    o.row.checked_sub(1)
                } else {
                    (o.row + 1 < rows.len()).then_some(o.row + 1)
                };
                if let Some(nr) = nr {
                    let r = &rows[nr];
                    o.key = (0..r.len())
                        .min_by_key(|&k| (centre(r, k) as i32 - c as i32).abs())
                        .unwrap_or(0);
                    o.row = nr;
                }
            }
            Btn::Ok => {
                let label = rows[o.row][o.key].0;
                self.osk_press(label);
            }
            Btn::Back => self.osk = None,
            _ => {}
        }
    }

    pub fn osk_press(&mut self, label: &str) {
        let Some(o) = self.osk.as_mut() else { return };
        // PINs: digits only, at most 4.
        let pin = o.target == OskTarget::PinNew;
        if pin
            && !matches!(label, "Delete" | "Clear" | "Done")
            && !(label.len() == 1
                && label.chars().all(|c| c.is_ascii_digit())
                && o.text.chars().count() < 4)
        {
            return;
        }
        match label {
            "ABC" => o.upper = !o.upper,
            "Space" => o.text.push(' '),
            "Delete" => {
                o.text.pop();
            }
            "Clear" => o.text.clear(),
            "Mic" => {
                // Only the search box has this key. Anywhere else it never types its name.
                if o.target == OskTarget::Query {
                    self.voice_start();
                }
            }
            "Done" => {
                let (t, text) = (o.target, o.text.clone());
                self.osk = None;
                self.nav.osk_advance = self.nav.zone == Zone::Page;
                *self.osk_value(t) = text;
                self.osk_done(t);
            }
            s => o.text.push_str(s),
        }
    }

    /// After the keyboard's Done: land on the first search result once this frame has counted them.
    fn osk_done(&mut self, t: OskTarget) {
        if t == OskTarget::Query && !self.query.trim().is_empty() {
            self.nav.search_focus = true;
        }
        if t == OskTarget::ListName {
            self.list_named();
        }
        self.dirty = true;
    }

    // ---------------- Library / Settings pages (egui's own focus)

    /// Call just before a page's first widget: puts focus back where it was (or on the first widget).
    pub fn page_seed(&mut self, ui: &mut egui::Ui) {
        let ov = self.osk.is_some() || self.menu.is_some() || self.pin.is_some();
        let closed = self.nav.had_overlay && !ov && self.nav.zone == Zone::Page;
        self.nav.had_overlay = ov;
        let focused = ui.memory(|m| m.focused());
        if closed {
            // Pop-up closed: back to the item that opened it.
            self.nav.seed_page = true;
        } else if self.nav.zone == Zone::Page
            && !ov
            && self.nav.page_last.is_some()
            && self.nav.page_step.is_none()
            && focused.is_none()
        {
            // The focused item went away (deleted / removed): land on the first item still there.
            self.nav.page_last = None;
            self.nav.seed_page = true;
        } else if self.nav.osk_advance && !ov && focused.is_some() && focused == self.nav.page_last
        {
            // Keyboard closed with Done: move on to the next item (e.g. name → address → Add).
            self.nav.osk_advance = false;
            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Next));
            return;
        }
        if self.nav.zone != Zone::Page || !self.nav.seed_page || ov {
            return;
        }
        self.nav.seed_page = false;
        match self.nav.page_last {
            Some(id) => ui.memory_mut(|m| m.request_focus(id)),
            None => ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Next)),
        }
    }

    /// Call at the end of a page's scroll area: keeps the focused widget on screen.
    pub fn page_follow(&mut self, ui: &mut egui::Ui) {
        // Wait while page_wrap decides whether a move wrapped around (no scroll jump).
        if self.nav.zone != Zone::Page || self.nav.page_step.is_some() {
            return;
        }
        let Some(id) = ui.memory(|m| m.focused()) else {
            return;
        };
        if self.nav.page_last == Some(id) {
            return;
        }
        self.nav.page_last = Some(id);
        let Some(r) = ui.ctx().read_response(id) else {
            return;
        };
        let clip = ui.clip_rect();
        // Everything above the focused item fits on one screen (e.g. the QR card above the first
        // button): scroll right back to the top so it is visible again.
        let content_top = ui.min_rect().top();
        if self.nav.page_tail == Some(id) {
            let bottom = ui.min_rect().bottom();
            ui.scroll_to_rect(
                egui::Rect::from_min_max(
                    egui::pos2(r.rect.left(), bottom - 1.0),
                    egui::pos2(r.rect.right(), bottom),
                ),
                Some(egui::Align::Max),
            );
        } else if r.rect.bottom() - content_top < clip.height() - 16.0 {
            ui.scroll_to_rect(
                egui::Rect::from_min_max(egui::pos2(r.rect.left(), content_top), r.rect.max),
                Some(egui::Align::Min),
            );
        } else if !clip.shrink2(egui::vec2(0.0, 8.0)).contains_rect(r.rect) {
            ui.scroll_to_rect(r.rect.expand(24.0), None);
        }
    }

    /// Pages use egui's own focus order, which wraps from the last item to the first. On a TV that
    /// feels broken, so: Down on the last item stays put, Up on the first item goes back up to the
    /// tabs (Library) or stays (Settings), and Left on the leftmost item goes to the Settings tabs.
    pub fn page_wrap(&mut self, ctx: &egui::Context) {
        let Some((b, prev, frames)) = self.nav.page_step else {
            return;
        };
        if frames == u8::MAX {
            return;
        }
        if self.nav.zone != Zone::Page
            || self.osk.is_some()
            || self.menu.is_some()
            || self.pin.is_some()
            || egui::Popup::is_any_open(ctx)
        {
            self.nav.page_step = None;
            return;
        }
        let cur = ctx.memory(|m| m.focused());
        if (cur == prev || cur.is_none()) && frames < 8 {
            // egui moves focus during the frame that sees the key; give it that frame.
            self.nav.page_step = Some((b, prev, frames + 1));
            ctx.request_repaint();
            return;
        }
        self.nav.page_step = None;
        let Some(p) = prev else { return };
        let Some(pr) = ctx.read_response(p).map(|r| r.rect) else {
            return;
        };
        let to = cur
            .filter(|c| *c != p)
            .and_then(|c| ctx.read_response(c))
            .map(|r| r.rect);
        let settings = self.screen == Screen::Settings;
        let leave = |s: &mut Self| {
            s.nav.zone = Zone::Tabs;
            s.nav.page_last = None;
            ctx.memory_mut(|m| m.surrender_focus(m.focused().unwrap_or(egui::Id::NULL)));
        };
        // Focus moved onto the tabs themselves: switch to tab mode (ring on the current tab).
        if to.is_some_and(|r| self.nav.tabs_rect.contains(r.center())) {
            leave(self);
            return ctx.request_repaint();
        }
        match b {
            Btn::Up if cur == Some(p) || to.is_some_and(|r| r.top() > pr.top() + 4.0) => {
                if settings {
                    ctx.memory_mut(|m| m.request_focus(p));
                } else {
                    leave(self);
                }
            }
            Btn::Down if to.is_some_and(|r| r.top() < pr.top() - 4.0) => {
                ctx.memory_mut(|m| m.request_focus(p))
            }
            Btn::Left if settings && cur == Some(p) => leave(self),
            _ => {}
        }
        ctx.request_repaint();
    }

    /// Ring around the widget egui has focused while the remote is on a page.
    pub fn page_ring(&mut self, ctx: &egui::Context) {
        if self.nav.zone != Zone::Page
            || !self.nav.show_focus()
            || self.osk.is_some()
            || self.menu.is_some()
            || self.pin.is_some()
        {
            return;
        }
        let Some(id) = ctx.memory(|m| m.focused()) else {
            return;
        };
        // The palette paints its own ring on the current swatch, not the outer grid.
        if self.nav.theme_focus == Some(id) {
            return;
        }
        let Some(r) = ctx.read_response(id) else {
            return;
        };
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("page_ring"),
        ));
        if r.interact_rect.height() > 2.0 {
            crate::widgets::focus_ring(
                &p.with_clip_rect(r.interact_rect.expand(8.0)),
                r.rect,
                6.0,
                &self.t,
            );
        }
    }
}

/// A text box that works with the remote: a button that opens the on-screen keyboard (returns
/// the target to open).
pub fn field(
    ui: &mut egui::Ui,
    value: &str,
    hint: &str,
    width: f32,
    password: bool,
    target: OskTarget,
    t: &crate::theme::Ui,
) -> Option<OskTarget> {
    let width = width.min(ui.available_width());
    let (r, resp) = ui.allocate_exact_size(
        egui::vec2(width, crate::theme::CONTROL_H),
        egui::Sense::click(),
    );
    let p = ui.painter();
    let fill = if resp.has_focus() {
        t.sel_strong
    } else {
        crate::theme::mix(t.base, egui::Color32::BLACK, 0.25)
    };
    let rad = egui::CornerRadius::same(crate::theme::RADIUS_CONTROL);
    p.rect_filled(r, rad, fill);
    p.rect_stroke(
        r,
        rad,
        egui::Stroke::new(1.0, t.line),
        egui::StrokeKind::Inside,
    );
    let (text, col) = if value.is_empty() {
        (hint.to_string(), t.faint)
    } else if password {
        ("•".repeat(value.chars().count()), t.text)
    } else {
        (value.to_string(), t.text)
    };
    let g = crate::widgets::fit(p, &text, t.font(14.0), col, r.width() - 20.0);
    p.galley(
        egui::pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0),
        g,
        col,
    );
    resp.clicked().then_some(target)
}

#[cfg(test)]
mod tests {
    use super::{
        BACK_TWICE_S, Btn, Capture, DOUBLE_TAP_S, ExitStep, NUM_WAIT_S, Nav, NumEntry, OskTarget,
        channel_by_number, exit_step, osk_rows, osk_rows_for,
    };
    use crate::app::{App, PinAction};
    use eframe::egui::{self, Event, Key};

    fn press(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn raw_press(key: Key) -> egui::RawInput {
        egui::RawInput {
            events: vec![press(key)],
            ..Default::default()
        }
    }

    /// Settings tabs on the left, colour grid on the right. Returns (tab id, palette id).
    fn draw_palette(ui: &mut egui::Ui) -> (egui::Id, egui::Id) {
        let tab_r = egui::Rect::from_min_size(egui::pos2(16.0, 80.0), egui::vec2(160.0, 40.0));
        let pal_r = egui::Rect::from_min_size(egui::pos2(280.0, 40.0), egui::vec2(560.0, 180.0));
        let tab = ui.interact(
            tab_r,
            ui.scope_id().with("settings-tab"),
            egui::Sense::click(),
        );
        let pal = ui.interact(
            pal_r,
            ui.scope_id().with("theme-palette"),
            egui::Sense::click(),
        );
        if ui.memory(|m| m.focused()).is_none() {
            pal.request_focus();
        }
        (tab.id, pal.id)
    }

    fn frame(ctx: &egui::Context, events: Vec<Event>, time: f64) -> (egui::Id, egui::Id) {
        let mut ids = (egui::Id::NULL, egui::Id::NULL);
        ctx.run_ui(input(events, time), |ui| ids = draw_palette(ui))
            .drop_without_applying_deltas();
        ids
    }

    fn input(events: Vec<Event>, time: f64) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 540.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        }
    }

    #[test]
    fn appearance_selects_saves_and_leaves_aurora_by_remote() {
        use crate::{app::Screen, nav::Zone, store::Saved, theme};
        use eframe::App as _;
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Some("unused.png".into()));
        app.screen = Screen::Settings;
        app.settings_tab = 2;
        app.nav.zone = Zone::Page;
        app.nav.seed_page = true;
        let mut frame = eframe::Frame::_new_kittest();
        let mut time = 0.0;
        let mut render = |app: &mut App, key: Option<Key>| {
            time += 0.05;
            let mut raw = input(key.map(press).into_iter().collect(), time);
            let focused = ctx.memory(|m| m.focused());
            app.nav.capture(
                &mut raw,
                Capture::BackOnly,
                false,
                focused.is_none(),
                focused,
            );
            ctx.run_ui(raw, |ui| app.ui(ui, &mut frame))
                .drop_without_applying_deltas();
        };
        for _ in 0..4 {
            render(&mut app, None);
        }
        assert_eq!(app.s.settings.theme, theme::DEFAULT_THEME);
        assert!(app.t.aurora);
        render(&mut app, Some(Key::ArrowLeft));
        assert_eq!(app.t.p.name, "Yellow");
        render(&mut app, Some(Key::ArrowRight));
        render(&mut app, None);
        assert!(app.t.aurora && app.dirty);
        assert_eq!(ctx.memory(|m| m.focused()), app.nav.theme_focus);
        let saved: Saved = serde_json::from_slice(&serde_json::to_vec(&app.s).unwrap()).unwrap();
        assert!(theme::Ui::new(saved.settings.theme, saved.settings.font_size).aurora);
        render(&mut app, Some(Key::ArrowLeft));
        assert!(!app.t.aurora);
        assert_eq!(app.t.p.name, "Yellow");
    }

    #[test]
    fn left_on_the_palette_changes_colour_instead_of_leaving() {
        let ctx = egui::Context::default();
        let (_, pal) = frame(&ctx, vec![], 0.0);
        assert_eq!(ctx.memory(|m| m.focused()), Some(pal));

        // What the bug did: egui sees Left and walks onto the tabs, which sit to the left.
        let mut leaked = input(vec![press(Key::ArrowLeft)], 0.1);
        let mut open = Nav::default();
        open.capture(&mut leaked, Capture::BackOnly, false, false, Some(pal));
        assert!(leaked.events.iter().any(|e| matches!(
            e,
            Event::Key {
                key: Key::ArrowLeft,
                pressed: true,
                ..
            }
        )));
        assert!(open.page_step.is_some());
        let mut tab = egui::Id::NULL;
        ctx.run_ui(leaked, |ui| tab = draw_palette(ui).0)
            .drop_without_applying_deltas();
        assert_eq!(ctx.memory(|m| m.focused()), Some(tab));

        // The fix: Left and Right never reach egui, so focus stays on the grid. The last
        // press in the frame is the step (Right here). A following Left steps back, and a
        // Left at the first colour is still eaten.
        let ctx = egui::Context::default();
        let (_, pal) = frame(&ctx, vec![], 0.0);
        let mut kept = input(vec![press(Key::ArrowLeft), press(Key::ArrowRight)], 0.1);
        let mut nav = Nav {
            theme_focus: Some(pal),
            ..Nav::default()
        };
        nav.capture(&mut kept, Capture::BackOnly, false, false, Some(pal));
        assert!(kept.events.is_empty());
        assert_eq!(nav.theme_nudge, 1);
        assert!(nav.page_step.is_none());
        ctx.run_ui(kept, |ui| {
            draw_palette(ui);
        })
        .drop_without_applying_deltas();
        assert_eq!(ctx.memory(|m| m.focused()), Some(pal));

        let mut back = raw_press(Key::ArrowLeft);
        nav.capture(&mut back, Capture::BackOnly, false, false, Some(pal));
        assert!(back.events.is_empty());
        assert_eq!(nav.theme_nudge, -1);
        assert!(nav.page_step.is_none());

        // First and last colour still consume the key, so the highlight stays put.
        nav.theme_focus = Some(pal);
        let mut stuck = raw_press(Key::ArrowLeft);
        nav.capture(&mut stuck, Capture::BackOnly, false, false, Some(pal));
        assert!(stuck.events.is_empty());
        assert_eq!(nav.theme_nudge, -1);
    }

    #[test]
    fn up_on_the_palette_still_moves_to_the_next_setting() {
        let mut nav = Nav::default();
        let pal = egui::Id::NULL.with("palette");
        nav.theme_focus = Some(pal);
        let mut raw = raw_press(Key::ArrowUp);
        nav.capture(&mut raw, Capture::BackOnly, false, false, Some(pal));
        assert_eq!(nav.theme_nudge, 0);
        assert!(matches!(nav.page_step, Some((super::Btn::Up, _, _))));
        assert!(
            raw.events
                .iter()
                .any(|e| matches!(e, Event::Key { key: Key::Tab, .. }))
        );
    }

    #[test]
    fn left_elsewhere_on_a_page_still_moves_focus() {
        let mut nav = Nav {
            theme_focus: Some(egui::Id::NULL.with("palette")),
            ..Nav::default()
        };
        let mut raw = raw_press(Key::ArrowLeft);
        nav.capture(
            &mut raw,
            Capture::BackOnly,
            false,
            false,
            Some(egui::Id::NULL.with("font-size")),
        );
        assert_eq!(nav.theme_nudge, 0);
        assert!(raw.events.iter().any(|e| matches!(
            e,
            Event::Key {
                key: Key::ArrowLeft,
                ..
            }
        )));
    }

    #[test]
    fn double_back_on_live_tv_leaves() {
        let (step, last) = exit_step(true, f64::NEG_INFINITY, 10.0);
        assert_eq!((step, last), (ExitStep::Ask, 10.0));
        // A double tap can land both presses in one frame, so the clock does not move.
        let (step, last) = exit_step(true, last, 10.0);
        assert_eq!((step, last), (ExitStep::Leave, f64::NEG_INFINITY));
        assert_eq!(
            exit_step(true, 10.0, 10.0 + BACK_TWICE_S - 0.01).0,
            ExitStep::Leave
        );
        assert_eq!(exit_step(true, 10.0, 10.0 + BACK_TWICE_S).0, ExitStep::Ask);
    }

    #[test]
    fn double_tap_leaves_from_any_screen() {
        let (step, last) = exit_step(false, f64::NEG_INFINITY, 10.0);
        assert_eq!((step, last), (ExitStep::Pass, 10.0));
        assert_eq!(
            exit_step(false, last, 10.0 + DOUBLE_TAP_S - 0.01).0,
            ExitStep::Leave
        );
        // A slower second press still walks back a step.
        let (step, last) = exit_step(false, 10.0, 11.0);
        assert_eq!((step, last), (ExitStep::Pass, 11.0));
    }

    #[test]
    fn digit_keys_become_digit_buttons() {
        let mut nav = Nav::default();
        let mut raw = egui::RawInput {
            events: vec![press(Key::Num1), press(Key::Num0), press(Key::Num9)],
            ..Default::default()
        };
        nav.capture(&mut raw, Capture::All, false, true, None);
        assert_eq!(
            nav.pending,
            vec![Btn::Digit(1), Btn::Digit(0), Btn::Digit(9)]
        );
        assert!(raw.events.is_empty());
        // Typing in a text box: digits go to the text box.
        let mut nav = Nav::default();
        let mut raw = raw_press(Key::Num5);
        nav.capture(&mut raw, Capture::Typing, false, false, None);
        assert!(nav.pending.is_empty());
        assert_eq!(raw.events.len(), 1);
    }

    #[test]
    fn typed_number_tunes_after_a_pause_or_four_digits() {
        let e = NumEntry::push(None, 1, 10.0);
        let e = NumEntry::push(Some(e), 0, 10.5);
        assert_eq!((e.value, e.digits), (10, 2));
        assert!(!e.due(10.5 + NUM_WAIT_S - 0.1));
        assert!(e.due(10.5 + NUM_WAIT_S));
        let e = [2, 0, 2, 6]
            .iter()
            .fold(None, |e, d| Some(NumEntry::push(e, *d, 1.0)))
            .unwrap();
        assert_eq!(e.value, 2026);
        assert!(e.due(1.0));
    }

    #[test]
    fn number_finds_the_visible_channel() {
        let text = "#EXTM3U\n#EXTINF:-1,One\nhttp://a/1.ts\n#EXTINF:-1 tvg-chno=\"7\",Seven\nhttp://a/7.ts\n#EXTINF:-1 tvg-chno=\"7\",Other seven\nhttp://b/7.ts\n";
        let mut lib = crate::model::Library {
            channels: crate::m3u::parse(text, 1, 0).channels,
            ..Default::default()
        };
        lib.finish();
        let mut hidden = std::collections::HashSet::new();
        assert_eq!(
            channel_by_number(&lib, &hidden, &[], 1).map(|i| lib.channels[i].name.as_str()),
            Some("One")
        );
        assert_eq!(
            channel_by_number(&lib, &hidden, &[], 7).map(|i| lib.channels[i].name.as_str()),
            Some("Seven")
        );
        hidden.insert(lib.channels[1].key.clone());
        assert_eq!(
            channel_by_number(&lib, &hidden, &[], 7).map(|i| lib.channels[i].name.as_str()),
            Some("Other seven")
        );
        assert_eq!(channel_by_number(&lib, &hidden, &[], 99), None);
    }

    #[test]
    fn a_burst_of_digits_cannot_overflow() {
        // Direct pushes far past the cap saturate instead of wrapping or panicking.
        let e = (0..40)
            .fold(None, |e, _| Some(NumEntry::push(e, 9, 1.0)))
            .unwrap();
        assert_eq!(e.value, u32::MAX);
        assert_eq!(e.digits, 40);
        let e = (0..300)
            .fold(None, |e, _| Some(NumEntry::push(e, 9, 1.0)))
            .unwrap();
        assert_eq!(e.digits, 255);
    }

    /// An app with live channels numbered 1234 (locked behind a PIN) and 12 (free).
    fn app_with_numbers() -> (App, egui::Context) {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Some("unused.png".into()));
        let text = "#EXTM3U\n#EXTINF:-1 tvg-chno=\"12\",Free\nhttp://a/12.ts\n#EXTINF:-1 tvg-chno=\"1234\",Locked\nhttp://a/1234.ts\n";
        app.lib.channels = crate::m3u::parse(text, 1, 0).channels;
        app.lib.finish();
        app.s.playlists.push(crate::store::PlaylistSource {
            id: 1,
            name: "T".into(),
            kind: crate::store::SourceKind::M3u,
            location: "http://a/l.m3u".into(),
            username: String::new(),
            password: String::new(),
            enabled: true,
            epg: vec![],
            catchup: crate::store::CatchupType::Auto,
        });
        app.s.settings.pin = "4321".into();
        app.s.blocked.push(app.lib.channels[1].key.clone());
        app.sync_sets();
        (app, ctx)
    }

    /// Five live channels in groups A, A, B, C, C.
    fn app_with_groups() -> (App, egui::Context) {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Some("unused.png".into()));
        let mut text = String::from("#EXTM3U\n");
        for (i, g) in ["A", "A", "B", "C", "C"].iter().enumerate() {
            text.push_str(&format!(
                "#EXTINF:-1 group-title=\"{g}\",Ch{i}\nhttp://a/{i}.ts\n"
            ));
        }
        app.lib.channels = crate::m3u::parse(&text, 1, 0).channels;
        app.lib.finish();
        app.sync_sets();
        (app, ctx)
    }

    fn group_names(app: &App) -> Vec<String> {
        app.shown_groups()
            .into_iter()
            .map(|g| app.lib.groups[g].name.clone())
            .collect()
    }

    #[test]
    fn moving_a_group_reorders_and_hiding_drops_it_and_its_channels() {
        let (mut app, _ctx) = app_with_groups();
        assert_eq!(group_names(&app), ["A", "B", "C"]);
        let c = app.lib.groups.iter().position(|g| g.name == "C").unwrap();
        app.cat = crate::app::Cat::Group(c);
        app.move_cat(-1);
        assert_eq!(group_names(&app), ["A", "C", "B"]);
        app.move_cat(-1);
        app.move_cat(-1); // already first: stays
        assert_eq!(group_names(&app), ["C", "A", "B"]);
        app.s.hidden_groups.push("A".into());
        app.version += 1;
        assert_eq!(group_names(&app), ["C", "B"]);
        assert_eq!(app.cat_list(crate::app::Cat::All).len(), 3);
    }

    #[test]
    fn lists_keep_their_order_and_channels_move_inside_them() {
        let (mut app, _ctx) = app_with_groups();
        app.list_for = Some(3);
        app.forms.list_name = "  Sport ".into();
        app.list_named();
        assert_eq!(app.s.fav_lists[0].name, "Sport");
        for ci in [0, 4] {
            let key = app.lib.channels[ci].key.clone();
            app.s.fav_lists[0].keys.push(key);
        }
        let list = crate::app::Cat::List(0);
        app.version += 1;
        assert_eq!(app.cat_list(list), [3, 0, 4]);
        app.cat = list;
        app.sel = Some(4);
        app.move_channel(-1);
        assert_eq!(app.cat_list(list), [3, 4, 0]);
        app.rename_list = Some(0);
        app.forms.list_name = String::new(); // an empty name leaves it alone
        app.list_named();
        assert_eq!(app.s.fav_lists[0].name, "Sport");
    }

    #[test]
    fn typing_a_locked_channel_number_opens_the_pin_pad() {
        let (mut app, ctx) = app_with_numbers();
        for d in [1, 2, 3, 4] {
            app.nav.pending.push(Btn::Digit(d));
        }
        app.nav_step(&ctx);
        assert!(app.num_entry.is_none());
        assert!(matches!(app.pin, Some((PinAction::Play(1), _))));
        assert!(app.playing.is_none());
    }

    #[test]
    fn typing_a_channel_number_reveals_its_row_and_skips_hidden_groups() {
        let (mut app, _) = app_with_groups();
        let one = app.lib.channels[0].number;
        let three = app.lib.channels[2].number;
        app.s.settings.show_all_cat = true;
        app.cat = crate::app::Cat::Group(0);
        app.nav.zone = super::Zone::Groups;
        app.s.hidden_groups.push("B".into());
        app.num_entry = Some(NumEntry {
            value: three,
            digits: 1,
            last: 0.0,
        });
        app.num_commit(1.0);
        assert!(app.sel.is_none());
        app.cat = crate::app::Cat::Group(2);
        app.num_entry = Some(NumEntry {
            value: one,
            digits: 1,
            last: 1.0,
        });
        app.num_commit(2.0);
        assert_eq!(app.cat, crate::app::Cat::All);
        assert_eq!(app.sel, Some(0));
        assert_eq!(app.nav.zone, super::Zone::Channels);
        assert!(app.scroll_to_sel);
    }

    #[test]
    fn ten_digits_in_one_frame_tune_at_the_cap_and_start_over() {
        let (mut app, ctx) = app_with_numbers();
        for d in [1, 2, 3, 4, 9, 9, 9, 9, 9, 9] {
            app.nav.pending.push(Btn::Digit(d));
        }
        app.nav_step(&ctx);
        // 1234 tuned (PIN pad, it is locked); the PIN pad then swallows the rest.
        assert!(matches!(app.pin, Some((PinAction::Play(1), _))));
        assert!(app.num_entry.is_none());
    }

    #[test]
    fn an_overlay_drops_a_half_typed_number() {
        let (mut app, ctx) = app_with_numbers();
        app.nav.pending.push(Btn::Digit(1));
        app.nav_step(&ctx);
        assert!(app.num_entry.is_some());
        app.pin = Some((PinAction::Play(0), String::new()));
        app.nav_step(&ctx);
        assert!(app.num_entry.is_none());
        assert!(
            !app.toasts
                .iter()
                .any(|t| t.text.starts_with("Go to channel "))
        );
    }

    #[test]
    fn the_keyboard_clear_key_empties_the_text_and_fits_the_last_row() {
        let (mut app, _) = app_with_numbers();
        app.query = "old".into();
        app.open_osk(OskTarget::Query);
        app.osk_press("a");
        assert_eq!(app.osk.as_ref().unwrap().text, "olda");
        app.osk_press("Clear");
        assert_eq!(app.osk.as_ref().unwrap().text, "");
        app.osk_press("Done");
        assert!(app.query.is_empty());

        // Every row is the same width (ten units), so nothing runs off the keyboard.
        for upper in [false, true] {
            for row in osk_rows(upper) {
                let units: u32 = row.iter().map(|k| k.1 as u32).sum();
                assert_eq!(units, 10, "{row:?}");
            }
        }
        assert!(
            osk_rows(false)
                .last()
                .unwrap()
                .iter()
                .any(|k| k.0 == "Clear")
        );
    }

    #[test]
    fn the_mic_key_fits_the_last_row_and_leaves_the_other_keys_alone() {
        for upper in [false, true] {
            // Without Mic the keyboard is exactly as before.
            assert_eq!(osk_rows_for(upper, false), osk_rows(upper));
            let with = osk_rows_for(upper, true);
            let without = osk_rows(upper);
            assert_eq!(with.len(), without.len());
            assert_eq!(with[..with.len() - 1], without[..without.len() - 1]);
            for row in &with {
                assert_eq!(row.iter().map(|k| k.1 as u32).sum::<u32>(), 10, "{row:?}");
            }
            let labels: Vec<&str> = with.last().unwrap().iter().map(|k| k.0).collect();
            assert_eq!(labels, ["ABC", "Mic", "Space", "Delete", "Clear", "Done"]);
        }
        // This test host has no speech screen, so no keyboard shows the key.
        assert!(!super::osk_mic(OskTarget::Query));
        assert!(!super::osk_mic(OskTarget::PlLoc));
        assert!(osk_rows(false).iter().flatten().all(|k| k.0 != "Mic"));
    }

    #[test]
    fn the_mic_key_never_types_its_name_and_needs_a_speech_screen() {
        let (mut app, _) = app_with_numbers();
        app.open_osk(OskTarget::PlLoc);
        app.osk_press("Mic");
        assert_eq!(app.osk.as_ref().unwrap().text, "");
        assert!(!app.voice_pending);
        app.osk = None;
        app.open_osk(OskTarget::Query);
        app.osk_press("Mic");
        assert_eq!(app.osk.as_ref().unwrap().text, "");
        // Nothing to open here, so the search box stays as it was and the app says so.
        assert!(!app.voice_pending);
        assert!(app.voice_failed);
    }

    #[test]
    fn clear_works_on_the_pin_pad_keyboard_too() {
        let (mut app, _) = app_with_numbers();
        app.open_osk(OskTarget::PinNew);
        app.osk_press("1");
        app.osk_press("2");
        app.osk_press("Clear");
        assert_eq!(app.osk.as_ref().unwrap().text, "");
    }
}
