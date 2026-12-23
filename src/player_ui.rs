//! The built-in player's screen and remote keys (the video itself is drawn by video.rs).
//!
//! Remote while watching:
//! * Live TV: Up / Down = previous / next channel in the list it was picked from (wraps round);
//!   OK = open the channel list; hold OK = channel options; Play/Pause pauses; Left / Right jump
//!   10 s when the provider's stream allows it; Back = return to the Live TV preview when available.
//! * Films, episodes, catch-up, recordings: OK or Play/Pause = pause / play; Left / Right = jump
//!   back / forward 10 s; hold OK = player options; Back = close.
//! * Multi-view: Left / Right choose a picture, Up / Down change that channel, OK fills the
//!   screen with it, Back returns to one picture.
//! * Sound sync (Hold OK → Sound sync): Left / Right move this stream's sound, Down uses the
//!   default again, OK or Back leaves the adjustment. Those keys do nothing else until then.
//! * If a stream fails: OK = try again; Right = open it in another player app on the TV.

use crate::app::{App, Screen, hm};
use crate::nav::Btn;
use crate::theme::alpha;
use crate::video::{self, State};
use crate::widgets;
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Stroke, pos2, vec2};

/// Info banner time before the person picks one in Settings → Player → Panels timeout (the
/// original's default lives in its encrypted settings code; its choices are `store::PANEL_TIMEOUTS`).
pub const BANNER_S: f64 = 5.0;
/// Jump for Left / Right on films and recordings.
pub const SEEK_MS: i32 = 10_000;
/// Seconds a first Back press waits for the second one that stops the stream.
const BACK_AGAIN_S: f64 = 3.0;
const BACK_ASK: &str = "Press Back again to stop watching";
/// Seconds the channel list over the video stays open without a key press.
const LIST_IDLE_S: f64 = 15.0;
/// Left / Right in that list move this many channels.
const LIST_PAGE: i32 = 8;
/// A stall shorter than this is ridden out by the player's cushion, so the spinner stays hidden.
const BUFFER_SPINNER_S: f64 = 0.45;

/// "Up next" appears this long before an episode ends.
const UP_NEXT_MS: i64 = 15_000;
/// Countdown when an episode ends without the card having shown (unknown length).
const UP_NEXT_AT_END_S: f64 = 8.0;
/// Episodes played back to back by the countdown before asking "Still watching?".
const STILL_WATCHING_AFTER: u32 = 3;

/// The "Up next" card over an episode near its end.
pub struct UpNext {
    /// Episode playing, and the one after it.
    from: usize,
    next: usize,
    /// When the card appeared (None until then), and when the next episode starts by itself.
    shown_at: Option<f64>,
    deadline: Option<f64>,
    /// 0 = Play now / Continue, 1 = Cancel / Stop.
    focus: usize,
    /// Cancelled (Back or Cancel): stays away for this episode.
    dismissed: bool,
    /// Ask "Still watching?" instead of counting down.
    still: bool,
    /// Last frame's time, to hold the countdown while paused.
    last: f64,
}

fn clock(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn toggle(state: State) {
    match state {
        State::Paused | State::Ended => video::resume(),
        _ => video::pause(),
    }
}

impl App {
    /// Seconds the info banner stays up after starting, zapping or a key press.
    pub fn banner_s(&self) -> f64 {
        match self.s.settings.panel_timeout_s {
            s if s > 0 => s as f64,
            _ => BANNER_S,
        }
    }

    /// The player fills the screen (something is playing and it isn't the Live TV preview).
    pub fn fullscreen(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| !p.mini)
    }

    /// Full screen → the Live TV list, with the channel still playing in the preview.
    fn to_preview(&mut self) {
        let Some(p) = self.playing.as_mut() else {
            return;
        };
        p.mini = true;
        p.peek = None;
        p.syncing = false;
        let ch = p.channel;
        self.toasts.retain(|t| t.text != BACK_ASK);
        if let Some(ci) = ch {
            self.select_live_channel(ci);
        }
    }

    /// Keep the preview's status current (the full-screen player does this in player_screen).
    pub fn preview_tick(&mut self, ctx: &egui::Context, now: f64) {
        let Some(p) = self.playing.as_mut().filter(|p| p.mini) else {
            return;
        };
        let st = video::status();
        if st.state == State::Background {
            video::restart_at(0);
        }
        if st.state == State::Loading || st.buffering {
            p.buffer_since.get_or_insert(now);
        } else {
            p.buffer_since = None;
        }
        p.status = st;
        ctx.request_repaint();
    }

    /// Write the current film or episode position. Live TV is skipped. `force` is used when leaving.
    pub fn remember_progress(&mut self, force: bool) {
        let Some(p) = self.playing.as_ref() else {
            return;
        };
        if p.channel.is_some() || p.resume_key.is_empty() {
            return;
        }
        let st = if force { video::status() } else { p.status };
        if !force {
            if self.now - self.progress_tick < 5 {
                return;
            }
            if !matches!(st.state, State::Playing | State::Paused | State::Ended) {
                return;
            }
        }
        self.progress_tick = self.now;
        let (key, title, started) = (p.resume_key.clone(), p.title.clone(), p.started);
        self.store_progress(&key, &title, st.pos_ms, st.dur_ms, started);
    }

    /// Up / Down: turn on the previous / next channel, or (Settings → Player → Up / Down buttons)
    /// only show its info panel so OK turns it on, as the original's actions 11 / 12 do.
    fn zap(&mut self, d: i32, now: f64) {
        let Some(p) = self.playing.as_ref() else {
            return;
        };
        let Some(cur) = p.peek.or(p.channel) else {
            return;
        };
        let list = self.zap_list(cur);
        if list.is_empty() {
            return;
        }
        let pos = list.iter().position(|x| *x == cur).unwrap_or(0) as i32;
        let next = list[(pos + d).rem_euclid(list.len() as i32) as usize];
        self.sel = Some(next);
        self.scroll_to_sel = true;
        if self.s.settings.up_down == 1 {
            let watching = p.channel;
            if let Some(p) = self.playing.as_mut() {
                p.peek = (Some(next) != watching).then_some(next);
            }
            return;
        }
        // Blocked channels ask for the PIN first; the current one keeps playing meanwhile.
        self.play(next, now);
    }

    /// Channel list over the video, opened with OK on a live channel: each channel with what is
    /// on now, and at the bottom what's on now and next on the highlighted one.
    pub fn channel_overlay(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|i| i.time);
        let t = self.t;
        let Some(p) = self.playing.as_mut() else {
            return;
        };
        let Some(hi) = p.list else { return };
        if now > p.list_until || video::in_pip() {
            p.list = None;
            return;
        }
        let watching = p.channel;
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(
                (p.list_until - now).clamp(0.05, LIST_IDLE_S),
            ));
        let list = self.zap_list(watching.unwrap_or(hi));
        if list.is_empty() {
            return;
        }
        let r = ui.max_rect();
        let painter = ui.painter().clone();
        let w = (r.width() * 0.42).clamp(380.0, 560.0);
        let shade = Rect::from_min_max(
            r.min,
            pos2((r.left() + w + 160.0).min(r.right()), r.bottom()),
        );
        let dark = alpha(if t.aurora { t.base } else { Color32::BLACK }, 235);
        let clear = alpha(Color32::BLACK, 0);
        painter.rect_filled(
            Rect::from_min_max(r.min, pos2(r.left() + w, r.bottom())),
            CornerRadius::ZERO,
            dark,
        );
        widgets::gradient(
            &painter,
            Rect::from_min_max(pos2(r.left() + w, r.top()), shade.max),
            dark,
            clear,
            dark,
            clear,
        );
        let left = r.left() + crate::theme::SAFE_X;
        let right = r.left() + w - 12.0;
        let top = r.top() + crate::theme::SAFE_Y;
        painter.text(
            pos2(left, top),
            Align2::LEFT_TOP,
            "Channels",
            t.font(20.0),
            t.text,
        );
        painter.text(
            pos2(right, top + 4.0),
            Align2::RIGHT_TOP,
            hm(self.now),
            t.font(15.0),
            t.dim,
        );
        // Now / next for the highlighted channel along the bottom.
        let foot_h = 118.0;
        let foot = Rect::from_min_max(
            pos2(left, r.bottom() - crate::theme::SAFE_Y - foot_h),
            pos2(right, r.bottom() - crate::theme::SAFE_Y),
        );
        let rows = Rect::from_min_max(pos2(left - 8.0, top + 40.0), pos2(right, foot.top() - 12.0));
        let row_h = 54.0;
        let visible = ((rows.height() / row_h).floor() as usize).max(1);
        let pos = list.iter().position(|x| *x == hi).unwrap_or(0);
        let start = pos
            .saturating_sub(visible / 2)
            .min(list.len().saturating_sub(visible));
        for (k, &ci) in list.iter().enumerate().skip(start).take(visible) {
            let Some(c) = self.lib.channels.get(ci) else {
                continue;
            };
            let row = Rect::from_min_size(
                pos2(rows.left(), rows.top() + (k - start) as f32 * row_h),
                vec2(rows.width(), row_h - 4.0),
            );
            if ci == hi {
                painter.rect_filled(row, CornerRadius::same(8), alpha(t.p.accent, 90));
                widgets::focus_ring(&painter, row, 8.0, &t);
            }
            let mut x = row.left() + 10.0;
            if self.s.settings.show_numbers {
                painter.text(
                    pos2(x, row.center().y),
                    Align2::LEFT_CENTER,
                    c.number.to_string(),
                    t.font(13.0),
                    t.dim,
                );
                x += 44.0;
            }
            let lr = Rect::from_min_size(pos2(x, row.center().y - 17.0), vec2(52.0, 34.0));
            t.logo(
                &painter,
                lr,
                self.art.get(c.logo.as_deref()),
                c.hue,
                &crate::model::initials(&c.name),
                13.0,
                6,
            );
            x = lr.right() + 12.0;
            let tw = row.right() - x - 30.0;
            let name = widgets::fit(&painter, &c.name, t.font(15.0), t.text, tw);
            let on = self
                .lib
                .program_at(ci, self.now)
                .map(|pg| pg.title.clone())
                .unwrap_or_default();
            if on.is_empty() {
                painter.galley(pos2(x, row.center().y - name.size().y / 2.0), name, t.text);
            } else {
                painter.galley(pos2(x, row.center().y - name.size().y), name, t.text);
                let g = widgets::fit(&painter, &on, t.font(12.5), t.dim, tw);
                painter.galley(pos2(x, row.center().y + 1.0), g, t.dim);
            }
            if Some(ci) == watching {
                painter.circle_filled(
                    pos2(row.right() - 16.0, row.center().y),
                    5.0,
                    t.p.accent_light,
                );
            }
        }
        let progs = self.lib.upcoming(hi, self.now, 2);
        let mut y = foot.top();
        match progs.first() {
            Some(pg) if pg.start <= self.now => {
                let g = widgets::fit(
                    &painter,
                    &format!("Now  ·  {}–{}  {}", hm(pg.start), hm(pg.stop), pg.title),
                    t.font(15.0),
                    t.text,
                    foot.width(),
                );
                painter.galley(pos2(foot.left(), y), g, t.text);
                y += 24.0;
                let bar = Rect::from_min_size(pos2(foot.left(), y), vec2(foot.width(), 4.0));
                widgets::progress(
                    &painter,
                    bar,
                    (self.now - pg.start) as f32 / (pg.stop - pg.start).max(1) as f32,
                    &t,
                );
                y += 14.0;
                if let Some(nx) = progs.get(1) {
                    let g = widgets::fit(
                        &painter,
                        &format!("Next  ·  {}  {}", hm(nx.start), nx.title),
                        t.font(14.0),
                        t.dim,
                        foot.width(),
                    );
                    painter.galley(pos2(foot.left(), y), g, t.dim);
                }
            }
            Some(nx) => {
                let g = widgets::fit(
                    &painter,
                    &format!("Next  ·  {}  {}", hm(nx.start), nx.title),
                    t.font(14.0),
                    t.dim,
                    foot.width(),
                );
                painter.galley(pos2(foot.left(), y), g, t.dim);
            }
            None => {
                painter.text(
                    pos2(foot.left(), y),
                    Align2::LEFT_TOP,
                    "No guide information",
                    t.font(14.0),
                    t.dim,
                );
            }
        }
        widgets::hints(
            &painter,
            pos2(foot.left(), foot.bottom() - 10.0),
            egui::Align::Min,
            "OK  watch     Left / Right  page     Back  close",
            &t,
        );
    }

    /// OK on a channel shown by Up / Down in "show info" mode.
    fn take_peek(&mut self, now: f64) -> bool {
        match self.playing.as_mut().and_then(|p| p.peek.take()) {
            Some(ci) => {
                self.play(ci, now);
                true
            }
            None => false,
        }
    }

    /// Read the engine's stream info once a second while the panel is on.
    fn poll_stream_info(&mut self, now: f64) {
        if now - self.stream_polled < 1.0 {
            return;
        }
        self.stream_polled = now;
        let info = if self.shot.is_some() && std::env::var("LUMEN_INFO").is_ok() {
            // Build screenshots: fixed numbers and a made-up minute of bitrate.
            for k in 0..crate::stream_info::HISTORY as u64 {
                crate::stream_info::push_sample(&mut self.stream_hist, 5200 + (k * 37 % 11) * 180);
            }
            Some(crate::stream_info::sample())
        } else {
            crate::stream_info::Info::parse(&video::stream_info(0))
        };
        if let Some(i) = &info {
            if self.shot.is_none() {
                crate::stream_info::push_sample(&mut self.stream_hist, i.kbps);
            }
        }
        self.stream_now = info;
    }

    /// Remote keys while the player is on screen.
    pub fn player_btn(&mut self, b: Btn, now: f64) {
        let banner = self.banner_s();
        let Some(p) = self.playing.as_ref() else {
            return;
        };
        let panes = p.panes;
        let live = p.channel.is_some();
        let peek = p.peek.is_some();
        let fail = p.fail.is_some();
        let link_wait = p.link_wait;
        let st = p.status;
        let seekable = st.dur_ms > 0;
        let channel = p.channel;
        let syncing = p.syncing;
        if let Some(p) = self.playing.as_mut() {
            p.banner_until = now + banner;
        }
        if syncing {
            match b {
                Btn::Left => self.nudge_playing_sync(-crate::store::SYNC_STEP_MS),
                Btn::Right => self.nudge_playing_sync(crate::store::SYNC_STEP_MS),
                Btn::Down => self.forget_playing_sync(now),
                Btn::Ok | Btn::Back => {
                    if let Some(p) = self.playing.as_mut() {
                        p.syncing = false;
                    }
                }
                _ => {}
            }
            return;
        }
        // Someone is at the remote: the run of unattended episodes starts again.
        self.auto_run = 0;
        if panes <= 1
            && self
                .up_next
                .as_ref()
                .is_some_and(|u| u.shown_at.is_some() && !u.dismissed)
        {
            let (focus, still) = self
                .up_next
                .as_ref()
                .map(|u| (u.focus, u.still))
                .unwrap_or((0, false));
            match b {
                Btn::Left | Btn::Right => {
                    if let Some(u) = self.up_next.as_mut() {
                        u.focus = 1 - u.focus.min(1);
                    }
                    return;
                }
                Btn::Ok if focus == 0 => {
                    self.play_next_episode(false, now);
                    return;
                }
                Btn::Ok if still => {
                    self.close_player();
                    return;
                }
                Btn::Ok | Btn::Back => {
                    if let Some(u) = self.up_next.as_mut() {
                        u.dismissed = true;
                    }
                    return;
                }
                _ => {}
            }
        }
        if panes > 1 {
            match b {
                Btn::Left | Btn::Right => {
                    let n = panes.max(1) as usize;
                    let pane = self
                        .playing
                        .as_ref()
                        .map(|p| {
                            if b == Btn::Left {
                                (p.pane + n - 1) % n
                            } else {
                                (p.pane + 1) % n
                            }
                        })
                        .unwrap_or(0);
                    self.focus_pane(pane);
                }
                Btn::Up => self.shift_pane(-1, now),
                Btn::Down => self.shift_pane(1, now),
                Btn::Ok => self.fullscreen_pane(now),
                Btn::Back => self.set_panes(1, now),
                Btn::LongOk => {
                    let ci = self
                        .playing
                        .as_ref()
                        .and_then(|p| p.pane_ch.get(p.pane).copied().or(p.channel));
                    if let Some(ci) = ci {
                        self.channel_menu(ci);
                    }
                }
                _ => {}
            }
            return;
        }
        let list_open = self.playing.as_mut().and_then(|p| {
            if now >= p.list_until {
                p.list = None;
            }
            p.list
        });
        if let Some(hi) = list_open {
            let list = self.zap_list(channel.unwrap_or(hi));
            let n = list.len().max(1) as i32;
            let pos = list.iter().position(|x| *x == hi).unwrap_or(0) as i32;
            let step = |d: i32| list.get((pos + d).rem_euclid(n) as usize).copied();
            let mut close = false;
            let mut to = None;
            match b {
                Btn::Up => to = step(-1),
                Btn::Down => to = step(1),
                Btn::Left => to = step(-LIST_PAGE),
                Btn::Right => to = step(LIST_PAGE),
                Btn::Ok => {
                    close = true;
                    if Some(hi) != channel {
                        self.play(hi, now);
                    }
                }
                Btn::LongOk => self.channel_menu(hi),
                Btn::Back => close = true,
                _ => {}
            }
            if let Some(p) = self.playing.as_mut() {
                if close {
                    p.list = None;
                } else {
                    if let Some(ci) = to {
                        p.list = Some(ci);
                    }
                    p.list_until = now + LIST_IDLE_S;
                }
            }
            return;
        }
        if peek {
            match b {
                Btn::Ok => {
                    self.take_peek(now);
                }
                Btn::Back => {
                    if let Some(p) = self.playing.as_mut() {
                        p.peek = None;
                    }
                }
                Btn::Up => self.zap(-1, now),
                Btn::Down => self.zap(1, now),
                _ => {}
            }
            return;
        }
        if fail || link_wait {
            match b {
                Btn::Ok if fail => {
                    if let Some(ci) = channel {
                        self.retune_slot(0, ci, now);
                    } else if let Some(p) = self.playing.as_ref() {
                        let (url, title, ua) = (p.url.clone(), p.title.clone(), p.ua.clone());
                        self.play_url(&url, &title, ua, now);
                    }
                }
                Btn::Right if fail => self.open_in_other_app(now),
                Btn::Up if live => self.zap(-1, now),
                Btn::Down if live => self.zap(1, now),
                Btn::Back => self.close_player(),
                _ => {}
            }
            return;
        }
        if st.state == State::Error {
            match b {
                Btn::Ok => {
                    self.reset_stream_info();
                    video::restart();
                }
                Btn::Right => self.open_in_other_app(now),
                Btn::Up if live => self.zap(-1, now),
                Btn::Down if live => self.zap(1, now),
                Btn::Back => self.close_player(),
                _ => {}
            }
            return;
        }
        match b {
            // Stream info stays on through Back and channel changes; only its menu entry turns it off.
            // A live channel from the Live TV list goes back to the list, still playing in the
            // preview, so a stray Back costs nothing.
            Btn::Back if live && panes <= 1 && self.screen == Screen::Tv => self.to_preview(),
            // Anything else: a stray Back shouldn't end the show. The first press asks, a second stops.
            Btn::Back => {
                const ASK: &str = BACK_ASK;
                let armed = self.playing.as_ref().is_some_and(|p| now < p.back_until);
                self.toasts.retain(|t| t.text != ASK);
                if armed {
                    self.close_player();
                } else {
                    if let Some(p) = self.playing.as_mut() {
                        p.back_until = now + BACK_AGAIN_S;
                    }
                    self.toasts.push(crate::app::Toast {
                        text: ASK.into(),
                        until: now + BACK_AGAIN_S,
                        action: None,
                    });
                }
            }
            Btn::Up if live => self.zap(-1, now),
            Btn::Down if live => self.zap(1, now),
            Btn::LongOk if live => {
                if let Some(ci) = channel {
                    self.channel_menu(ci);
                }
            }
            Btn::LongOk => self.player_menu(),
            Btn::PlayPause => toggle(st.state),
            Btn::Ok if !live => toggle(st.state),
            Btn::Ok => {
                if let Some(p) = self.playing.as_mut() {
                    p.list = channel;
                    p.list_until = now + LIST_IDLE_S;
                    p.banner_until = now;
                }
            }
            Btn::Left if seekable => video::seek_by(-SEEK_MS),
            Btn::Right if seekable => video::seek_by(SEEK_MS),
            _ => {}
        }
    }

    /// The episode after `cur` in the same show (season by season, specials last).
    pub(crate) fn next_episode(&self, cur: usize) -> Option<usize> {
        let c = self.lib.channels.get(cur)?;
        if c.kind != crate::model::Kind::Series {
            return None;
        }
        let show = crate::screens::show_name(&c.name);
        let eps: Vec<usize> = self
            .lib
            .series
            .iter()
            .copied()
            .filter(|&i| {
                let o = &self.lib.channels[i];
                o.playlist == c.playlist && crate::screens::show_name(&o.name) == show
            })
            .collect();
        let order: Vec<usize> = self
            .series_seasons(&eps)
            .into_iter()
            .flat_map(|(_, e)| e)
            .collect();
        let pos = order.iter().position(|&i| i == cur)?;
        order.get(pos + 1).copied()
    }

    /// Start the next episode from the card. `auto` when the countdown ran out.
    fn play_next_episode(&mut self, auto: bool, now: f64) {
        let Some(next) = self.up_next.as_ref().map(|u| u.next) else {
            return;
        };
        self.auto_run = if auto { self.auto_run + 1 } else { 0 };
        self.up_next = None;
        self.play(next, now);
    }

    /// Show, count down and draw the "Up next" card while an episode plays full screen.
    fn up_next_frame(&mut self, ctx: &egui::Context, r: Rect, st: video::Status, now: f64) {
        let cur = self
            .playing
            .as_ref()
            .filter(|p| p.channel.is_none() && p.panes <= 1 && !p.mini && p.fail.is_none())
            .and_then(|p| p.item);
        let Some(cur) = cur else {
            self.up_next = None;
            return;
        };
        if self.up_next.as_ref().map(|u| u.from) != Some(cur) {
            self.up_next = self.next_episode(cur).map(|next| UpNext {
                from: cur,
                next,
                shown_at: None,
                deadline: None,
                focus: 0,
                dismissed: false,
                still: false,
                last: now,
            });
        }
        let auto = self.s.settings.autoplay_next;
        let still_due = self.auto_run >= STILL_WATCHING_AFTER;
        let Some(u) = self.up_next.as_mut() else {
            return;
        };
        let dt = (now - u.last).max(0.0);
        u.last = now;
        if u.dismissed || video::in_pip() {
            return;
        }
        let remain = st.dur_ms - st.pos_ms;
        let ended = st.state == State::Ended;
        let near = st.dur_ms > 120_000
            && remain <= UP_NEXT_MS
            && matches!(st.state, State::Playing | State::Paused);
        if u.shown_at.is_none() && (near || ended) {
            u.shown_at = Some(now);
            u.still = still_due;
            if auto && !still_due {
                let wait = if ended {
                    UP_NEXT_AT_END_S
                } else {
                    (remain as f64 / 1000.0).clamp(5.0, UP_NEXT_MS as f64 / 1000.0)
                };
                u.deadline = Some(now + wait);
            }
        }
        let Some(shown_at) = u.shown_at else { return };
        // A pause holds the countdown.
        if st.state == State::Paused {
            if let Some(d) = u.deadline.as_mut() {
                *d += dt;
            }
        }
        // Seeking back out of the last seconds puts the card away again.
        if !near && !ended {
            u.shown_at = None;
            u.deadline = None;
            return;
        }
        if u.deadline.is_some_and(|d| now >= d) {
            self.play_next_episode(true, now);
            return;
        }
        ctx.request_repaint();
        let (next, focus, still, deadline) = (u.next, u.focus, u.still, u.deadline);
        let t = self.t;
        let Some(c) = self.lib.channels.get(next) else {
            return;
        };
        let (mark, ep_title) = crate::model::episode_label(&c.name);
        let k = ((now - shown_at) / 0.25).clamp(0.0, 1.0) as f32;
        let ease = 1.0 - (1.0 - k).powi(3);
        let w = 460.0;
        let h = 172.0;
        let card = Rect::from_min_size(
            pos2(
                r.right() - crate::theme::SAFE_X - w + (1.0 - ease) * 30.0,
                r.bottom() - crate::theme::SAFE_Y - 210.0 - h,
            ),
            vec2(w, h),
        );
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("up_next"),
        ));
        let fade = |c: Color32| c.gamma_multiply(ease);
        p.rect_filled(
            card.translate(vec2(0.0, 6.0)),
            CornerRadius::same(crate::theme::RADIUS_CARD),
            fade(alpha(Color32::BLACK, 110)),
        );
        p.rect_filled(
            card,
            CornerRadius::same(crate::theme::RADIUS_CARD),
            fade(alpha(crate::theme::mix(t.base, Color32::BLACK, 0.35), 240)),
        );
        p.rect_stroke(
            card,
            CornerRadius::same(crate::theme::RADIUS_CARD),
            Stroke::new(1.0, fade(t.line)),
            egui::StrokeKind::Inside,
        );
        let x = card.left() + 20.0;
        let inner_w = w - 40.0;
        let head = if still { "STILL WATCHING?" } else { "UP NEXT" };
        p.text(
            pos2(x, card.top() + 16.0),
            Align2::LEFT_TOP,
            head,
            t.font_medium(12.5),
            fade(t.p.accent_light),
        );
        let ep = match (mark.season, mark.episode) {
            (s, e) if s > 0 && e > 0 => format!("S{s} E{e}"),
            (_, e) if e > 0 => format!("Episode {e}"),
            _ => String::new(),
        };
        let line = match (ep.is_empty(), ep_title.trim().is_empty()) {
            (false, false) => format!("{ep}  ·  {}", ep_title.trim()),
            (false, true) => ep,
            _ => crate::model::watch_title(c),
        };
        let g = widgets::fit(&p, &line, t.font_medium(19.0), fade(t.text), inner_w);
        p.galley(pos2(x, card.top() + 38.0), g, fade(t.text));
        let sub = match (still, deadline) {
            (true, _) => "You've watched a few episodes in a row.".to_string(),
            (false, Some(d)) => format!("Playing in {} s", (d - now).ceil().max(0.0) as i64),
            (false, None) => crate::screens::show_name(&c.name),
        };
        let g = widgets::fit(&p, &sub, t.font(14.5), fade(t.dim), inner_w);
        p.galley(pos2(x, card.top() + 68.0), g, fade(t.dim));
        // Buttons.
        let labels = if still {
            ["Continue watching", "Stop"]
        } else {
            ["Play now", "Cancel"]
        };
        let mut bx = x;
        let by = card.bottom() - 20.0 - 40.0;
        for (i, label) in labels.iter().enumerate() {
            let icon = if i == 0 {
                widgets::Icon::Play
            } else if still {
                widgets::Icon::Stop
            } else {
                widgets::Icon::Close
            };
            let g = p.layout_no_wrap(label.to_string(), t.font_medium(15.0), Color32::WHITE);
            let bw = g.size().x + 22.0 + 14.0 + 8.0;
            let br = Rect::from_min_size(pos2(bx, by), vec2(bw, 40.0));
            let on = focus == i;
            let fill = if on {
                t.p.accent
            } else {
                alpha(Color32::WHITE, 22)
            };
            p.rect_filled(
                br,
                CornerRadius::same(crate::theme::RADIUS_CONTROL),
                fade(fill),
            );
            let col = if on { Color32::WHITE } else { t.text };
            t.icon(
                &p,
                pos2(br.left() + 11.0 + 7.0, br.center().y),
                14.0,
                icon,
                fade(col),
            );
            p.galley(
                pos2(
                    br.left() + 11.0 + 14.0 + 8.0,
                    br.center().y - g.size().y / 2.0,
                ),
                g,
                fade(col),
            );
            if on {
                widgets::focus_ring(&p, br, crate::theme::RADIUS_CONTROL as f32, &t);
            }
            bx = br.right() + 10.0;
        }
        // Countdown bar along the bottom edge.
        if let Some(d) = deadline {
            let total = (d - shown_at).max(0.1);
            let f = (((now - shown_at) / total) as f32).clamp(0.0, 1.0);
            let bar = Rect::from_min_size(
                pos2(card.left() + 14.0, card.bottom() - 6.0),
                vec2((w - 28.0) * f, 3.0),
            );
            p.rect_filled(bar, CornerRadius::same(2), fade(t.p.accent_light));
        }
    }

    /// Full-screen player: video, loading / error states and the info banner.
    pub fn player_screen(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let r = ui.max_rect();
        ui.painter()
            .rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
        let mut st = video::status();
        // Build screenshots of the playing state (no video on the preview): LUMEN_OSD=1.
        if self.shot.is_some() && std::env::var("LUMEN_OSD").is_ok() {
            st = video::Status {
                state: State::Playing,
                width: 1920,
                height: 1080,
                has_frame: true,
                ..Default::default()
            };
        }
        if st.state == State::Background {
            // Home sent the app away and stopped the picture. Save the place, then carry on.
            if let Some(p) = self.playing.as_ref() {
                if p.channel.is_none() && !p.resume_key.is_empty() {
                    let (key, title, started) = (p.resume_key.clone(), p.title.clone(), p.started);
                    self.store_progress(&key, &title, st.pos_ms, st.dur_ms, started);
                }
            }
            let start = self
                .playing
                .as_ref()
                .map(|p| {
                    if p.channel.is_some() {
                        0
                    } else {
                        self.progress_ms(&p.resume_key)
                    }
                })
                .unwrap_or(0);
            video::restart_at(start);
        }
        if let Some(p) = self.playing.as_mut() {
            if st.state == State::Loading || st.buffering {
                if p.buffer_since.is_none() {
                    p.buffer_since = Some(now);
                }
            } else {
                p.buffer_since = None;
            }
            p.status = st;
        }
        let buffer_since = self.playing.as_ref().and_then(|p| p.buffer_since);
        if st.state != State::Background {
            self.remember_progress(false);
        }
        // New frames arrive all the time: draw at the screen's rate while video is up.
        ui.ctx().request_repaint();
        let sync_line = self.sync_card_line();
        let own_note = if sync_line.is_none() {
            self.own_sync_note()
        } else {
            None
        };
        let panes = self.playing.as_ref().map(|p| p.panes).unwrap_or(1);
        if panes > 1 {
            self.paint_panes(ui, r, now);
            if let Some(line) = &sync_line {
                paint_sync_card(ui.painter(), r, t, line);
            }
            return;
        }
        let link_wait = self.playing.as_ref().is_some_and(|p| p.link_wait);
        let fail = self.playing.as_ref().and_then(|p| p.fail.clone());
        let info_mode = self.s.settings.stream_info;
        if info_mode > 0 && st.state == State::Loading && !st.has_frame && self.stream_now.is_some()
        {
            self.reset_stream_info();
        }
        if info_mode > 0 && st.state != State::Loading {
            self.poll_stream_info(now);
        }
        self.up_next_frame(ui.ctx(), r, st, now);
        let Some(p) = self.playing.as_mut() else {
            return;
        };
        if fail.is_none() && !link_wait && st.needs_surface() && video::AVAILABLE {
            ui.painter().add(video::callback(video::fit_mode(
                r,
                st.width,
                st.height,
                self.s.settings.picture_size,
            )));
        }

        // Subtitles: bottom centre, above the banner when it is up.
        let in_pip = video::in_pip();
        let subs = if in_pip {
            String::new()
        } else {
            video::subtitles(0)
        };
        let title = p.title.clone();
        if now >= p.banner_until {
            // The info panel for another channel closes with the panel timeout; nothing changes.
            p.peek = None;
        }
        let peek = p.peek;
        let channel = peek.or(p.channel);
        let banner = peek.is_some()
            || now < p.banner_until
            || matches!(st.state, State::Loading | State::Paused | State::Ended);
        let painter = ui.painter().clone();
        if !subs.is_empty() {
            let lift = if banner && p.list.is_none() {
                210.0
            } else {
                0.0
            };
            paint_subtitles(&painter, r, &subs, lift);
        }
        if !in_pip {
            let error_up = fail.is_some() || st.state == State::Error;
            crate::stream_info::paint(
                &painter,
                r,
                &t,
                info_mode,
                self.stream_now.as_ref(),
                &self.stream_hist,
                st,
                error_up,
            );
        }

        // Connecting, a portal lookup, or a stall that has already lasted long enough to be worth showing.
        let stalled = st.buffering && buffer_since.is_some_and(|t| now - t >= BUFFER_SPINNER_S);
        if fail.is_none()
            && st.state != State::Error
            && (link_wait || st.state == State::Loading || stalled)
        {
            let c = r.center();
            ui.put(
                Rect::from_center_size(c, vec2(56.0, 56.0)),
                egui::Spinner::new().size(52.0).color(t.p.accent_light),
            );
            if link_wait || st.state == State::Loading {
                let line = if link_wait {
                    format!("Opening {title}…")
                } else if st.retries > 0 {
                    format!("Reconnecting to {title}… (try {} of 6)", st.retries)
                } else {
                    format!("Connecting to {title}…")
                };
                painter.text(
                    c + vec2(0.0, 52.0),
                    Align2::CENTER_TOP,
                    line,
                    t.font(16.0),
                    t.text,
                );
            }
        }
        if let Some(msg) = fail {
            paint_error_card(&painter, r, &t, &title, &msg, channel.is_some());
            if let Some(line) = &sync_line {
                paint_sync_card(&painter, r, t, line);
            }
            return;
        }
        // Paused: two bars in the middle.
        if st.state == State::Paused {
            let c = r.center();
            painter.circle_filled(c, 44.0, alpha(Color32::BLACK, 150));
            for dx in [-11.0, 11.0] {
                painter.rect_filled(
                    Rect::from_center_size(c + vec2(dx, 0.0), vec2(10.0, 34.0)),
                    CornerRadius::same(2),
                    Color32::WHITE,
                );
            }
        }
        // Error card.
        if st.state == State::Error && peek.is_none() {
            let msg = if video::AVAILABLE {
                st.error_text()
            } else {
                "Video plays on the TV.".to_string()
            };
            paint_error_card(&painter, r, &t, &title, &msg, channel.is_some());
            if let Some(line) = &sync_line {
                paint_sync_card(&painter, r, t, line);
            }
            return;
        }
        if let Some(line) = &sync_line {
            paint_sync_card(&painter, r, t, line);
            return;
        }
        if video::in_pip() || !banner || p.list.is_some() {
            return;
        }
        if now < p.banner_until {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(
                    (p.banner_until - now).max(0.05),
                ));
        }
        // Info banner along the bottom over a long, soft fade (40% of the height), and the clock
        // in the top-right corner over its own fade.
        let h = 170.0;
        let band = Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * 0.4), r.max);
        widgets::gradient(
            &painter,
            band,
            alpha(Color32::BLACK, 0),
            alpha(Color32::BLACK, 0),
            alpha(Color32::BLACK, 217),
            alpha(Color32::BLACK, 217),
        );
        let topband = Rect::from_min_max(r.min, pos2(r.right(), r.top() + 110.0));
        widgets::gradient(
            &painter,
            topband,
            alpha(Color32::BLACK, 150),
            alpha(Color32::BLACK, 150),
            alpha(Color32::BLACK, 0),
            alpha(Color32::BLACK, 0),
        );
        let left = r.left() + crate::theme::SAFE_X;
        let right = r.right() - crate::theme::SAFE_X;
        // Hints sit above the title-safe edge (crate::theme::SAFE_Y); the banner moves up to make room.
        let top = r.bottom() - h - 10.0;
        if t.aurora {
            let banner = Rect::from_min_max(
                pos2(left - 18.0, top - 16.0),
                pos2(right + 18.0, r.bottom() - 16.0),
            );
            painter.rect_filled(banner, 22, alpha(t.base, 190));
            crate::aurora::glass(&painter, banner, 22);
        }
        if !t.aurora || self.s.settings.show_clock {
            painter.text(
                pos2(right, r.top() + crate::theme::SAFE_Y),
                Align2::RIGHT_TOP,
                hm(self.now),
                t.font(26.0),
                t.text,
            );
        }
        match channel {
            Some(ci) => {
                let c = &self.lib.channels[ci];
                let lr = Rect::from_min_size(pos2(left, top + 4.0), vec2(88.0, 60.0));
                t.logo(
                    &painter,
                    lr,
                    self.art.get(c.logo.as_deref()),
                    c.hue,
                    &crate::model::initials(&c.name),
                    22.0,
                    10,
                );
                let x = lr.right() + 18.0;
                let g = widgets::fit(
                    &painter,
                    &format!("{}  {}", c.number, c.name),
                    t.font(26.0),
                    t.text,
                    right - x,
                );
                painter.galley(pos2(x, top - 2.0), g, t.text);
                match self.lib.program_at(ci, self.now) {
                    Some(pg) => {
                        let g = widgets::fit(&painter, &pg.title, t.font(20.0), t.text, right - x);
                        painter.galley(pos2(x, top + 36.0), g, t.text);
                        // Progress across the text column, start and end time under its ends.
                        let bar = Rect::from_min_size(pos2(x, top + 72.0), vec2(right - x, 5.0));
                        widgets::progress(
                            &painter,
                            bar,
                            (self.now - pg.start) as f32 / (pg.stop - pg.start).max(1) as f32,
                            &t,
                        );
                        painter.text(
                            pos2(bar.left(), bar.bottom() + 6.0),
                            Align2::LEFT_TOP,
                            hm(pg.start),
                            t.font(13.0),
                            t.dim,
                        );
                        painter.text(
                            pos2(bar.right(), bar.bottom() + 6.0),
                            Align2::RIGHT_TOP,
                            hm(pg.stop),
                            t.font(13.0),
                            t.dim,
                        );
                        if let Some(nx) = self.lib.upcoming(ci, self.now, 2).get(1) {
                            let g = widgets::fit(
                                &painter,
                                &format!("Next  {}  {}", hm(nx.start), nx.title),
                                t.font(15.0),
                                t.dim,
                                right - x - 120.0,
                            );
                            painter.galley(pos2(x + 60.0, bar.bottom() + 6.0), g, t.dim);
                        }
                    }
                    None => {
                        painter.text(
                            pos2(x, top + 36.0),
                            Align2::LEFT_TOP,
                            "No programme information",
                            t.font(17.0),
                            t.dim,
                        );
                    }
                }
                let hint = if peek.is_some() {
                    "OK  turn on this channel     Up / Down  more channels     Back  keep watching"
                } else {
                    if self.screen == Screen::Tv {
                        "OK  channels     Up / Down  change channel     Hold OK  options     Back  channel list"
                    } else {
                        "OK  channels     Up / Down  change channel     Hold OK  options     Back  close"
                    }
                };
                widgets::hints(
                    &painter,
                    pos2(left, r.bottom() - crate::theme::SAFE_Y - 10.0),
                    egui::Align::Min,
                    hint,
                    &t,
                );
            }
            None => {
                let g = widgets::fit(&painter, &title, t.font(26.0), t.text, right - left - 120.0);
                painter.galley(pos2(left, top + 20.0), g, t.text);
                if st.dur_ms > 0 {
                    let bar = Rect::from_min_size(pos2(left, top + 52.0), vec2(right - left, 6.0));
                    widgets::progress(&painter, bar, st.pos_ms as f32 / st.dur_ms as f32, &t);
                    painter.text(
                        pos2(left, top + 72.0),
                        Align2::LEFT_TOP,
                        clock(st.pos_ms),
                        t.font(14.0),
                        t.text,
                    );
                    painter.text(
                        pos2(right, top + 72.0),
                        Align2::RIGHT_TOP,
                        format!("-{}", clock(st.dur_ms - st.pos_ms)),
                        t.font(14.0),
                        t.dim,
                    );
                }
                widgets::hints(
                    &painter,
                    pos2(left, r.bottom() - crate::theme::SAFE_Y - 10.0),
                    egui::Align::Min,
                    "OK  pause / play     Left / Right  jump 10 s     Hold OK  options     Back  save your place and close",
                    &t,
                );
            }
        }
        if let Some(label) = self.sleep_label() {
            painter.text(
                pos2(right, r.bottom() - crate::theme::SAFE_Y - 10.0),
                Align2::RIGHT_CENTER,
                label,
                t.font(14.0),
                t.p.accent_light,
            );
        }
        if let Some(note) = &own_note {
            painter.text(
                pos2(right, r.bottom() - 42.0),
                Align2::RIGHT_CENTER,
                format!("Sound sync · {note}"),
                t.font(12.5),
                t.p.accent_light,
            );
        }
    }

    /// Two or four live pictures. One pane failing leaves the others up.
    fn paint_panes(&mut self, ui: &mut egui::Ui, area: Rect, _now: f64) {
        let t = self.t;
        let (n, focus) = self
            .playing
            .as_ref()
            .map(|p| (p.panes.max(1) as usize, p.pane))
            .unwrap_or((1, 0));
        let n = n.min(4);
        let chs: Vec<Option<usize>> = self
            .playing
            .as_ref()
            .map(|p| (0..n).map(|i| p.pane_ch.get(i).copied()).collect())
            .unwrap_or_default();
        let link_wait = self.playing.as_ref().is_some_and(|p| p.link_wait);
        let infos: Vec<_> = chs
            .iter()
            .map(|ci| {
                ci.and_then(|ci| {
                    self.lib.channels.get(ci).map(|c| {
                        (
                            c.name.clone(),
                            c.number,
                            c.hue,
                            c.logo.clone(),
                            crate::model::initials(&c.name),
                            self.art.get(c.logo.as_deref()),
                        )
                    })
                })
            })
            .collect();
        let gap = 8.0;
        let cols = if n <= 2 { n.max(1) } else { 2 };
        let rows = if n <= 2 { 1 } else { 2 };
        let hint_h = 28.0;
        let w = (area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
        let h = (area.height() - hint_h - gap * (rows as f32 - 1.0)) / rows as f32;
        let painter = ui.painter().clone();
        for i in 0..n {
            let cell = Rect::from_min_size(
                pos2(
                    area.left() + (i % cols) as f32 * (w + gap),
                    area.top() + (i / cols) as f32 * (h + gap),
                ),
                vec2(w, h),
            );
            painter.rect_filled(cell, CornerRadius::ZERO, Color32::BLACK);
            let st = video::status_slot(i);
            let show_video = video::AVAILABLE && st.needs_surface();
            if let Some((_, _, hue, _, initials, pic)) = infos.get(i).and_then(|x| x.as_ref()) {
                if !show_video {
                    let poster = Rect::from_center_size(
                        cell.center(),
                        vec2(cell.height() * 0.42, cell.height() * 0.62).min(cell.size() * 0.7),
                    );
                    t.poster(&painter, poster, pic.clone(), *hue, initials, 22.0, 10);
                }
            }
            if show_video {
                ui.painter().add(video::callback_slot(
                    i,
                    video::fit(cell.shrink(4.0), st.width, st.height),
                ));
            }
            let waiting = st.state == State::Loading || (i == 0 && link_wait);
            if waiting {
                ui.put(
                    Rect::from_center_size(cell.center(), vec2(36.0, 36.0)),
                    egui::Spinner::new().size(32.0).color(t.p.accent_light),
                );
            }
            if st.state == State::Error {
                painter.text(
                    cell.center(),
                    Align2::CENTER_CENTER,
                    "Can't play",
                    t.font(16.0),
                    t.text,
                );
            }
            if let Some((name, number, _, _, _, _)) = infos.get(i).and_then(|x| x.as_ref()) {
                let band = Rect::from_min_max(pos2(cell.left(), cell.bottom() - 36.0), cell.max);
                painter.rect_filled(band, CornerRadius::ZERO, alpha(Color32::BLACK, 160));
                painter.text(
                    band.min + vec2(12.0, 8.0),
                    Align2::LEFT_TOP,
                    format!("{number}  {name}"),
                    t.font(15.0),
                    t.text,
                );
            }
            let col = if i == focus {
                t.p.accent_light
            } else {
                alpha(Color32::WHITE, 50)
            };
            painter.rect_stroke(
                cell,
                CornerRadius::ZERO,
                Stroke::new(if i == focus { 3.0 } else { 1.0 }, col),
                egui::StrokeKind::Inside,
            );
        }
        let hint = "Left / Right  choose a picture     Up / Down  change channel     OK  full screen     Back  one picture";
        widgets::hints(
            &painter,
            pos2(
                area.left() + crate::theme::SAFE_X,
                area.bottom() - crate::theme::SAFE_Y - 6.0,
            ),
            egui::Align::Min,
            hint,
            &t,
        );
        if let Some(label) = self.sleep_label() {
            painter.text(
                pos2(area.right() - 16.0, area.bottom() - 14.0),
                Align2::RIGHT_CENTER,
                label,
                t.font(12.5),
                t.p.accent_light,
            );
        }
    }
}

/// Card over the picture while Hold OK → Sound sync is open.
fn paint_sync_card(painter: &egui::Painter, area: Rect, t: crate::theme::Ui, line: &str) {
    let card = Rect::from_center_size(
        pos2(area.center().x, area.bottom() - 78.0),
        vec2(780.0, 92.0),
    );
    widgets::status_card(painter, card, &t);
    painter.text(
        pos2(card.center().x, card.top() + 28.0),
        Align2::CENTER_CENTER,
        line,
        t.font(20.0),
        t.text,
    );
    widgets::hints(
        painter,
        pos2(card.center().x, card.top() + 62.0),
        egui::Align::Center,
        "Left  sound sooner     Right  sound later     Down  use the default     OK  done",
        &t,
    );
}

/// "Can't play …": why, and what each key does. Used for a failed portal lookup and a
/// playback error alike.
fn paint_error_card(
    painter: &egui::Painter,
    area: Rect,
    t: &crate::theme::Ui,
    title: &str,
    msg: &str,
    live: bool,
) {
    let card = Rect::from_center_size(area.center(), vec2(600.0, 180.0));
    widgets::status_card(painter, card, t);
    let g = widgets::fit(
        painter,
        &format!("Can't play {title}"),
        t.font(20.0),
        t.text,
        card.width() - 48.0,
    );
    painter.galley(card.min + vec2(24.0, 22.0), g, t.text);
    let g = widgets::fit_rows(painter, msg, t.font(15.0), t.dim, card.width() - 48.0, 3);
    painter.galley(card.min + vec2(24.0, 58.0), g, t.dim);
    let hint = if live {
        "OK  try again     Up / Down  other channels     Right  other app     Back  close"
    } else {
        "OK  try again     Right  other app     Back  close"
    };
    widgets::hints(
        painter,
        pos2(card.left() + 24.0, card.bottom() - 28.0),
        egui::Align::Min,
        hint,
        t,
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_text() {
        assert_eq!(super::clock(65_000), "1:05");
        assert_eq!(super::clock(3_725_000), "1:02:05");
        let r = crate::video::fit(
            eframe::egui::Rect::from_min_size(
                eframe::egui::pos2(0.0, 0.0),
                eframe::egui::vec2(960.0, 540.0),
            ),
            720,
            576,
        );
        assert!((r.width() - 675.0).abs() < 1.0 && (r.height() - 540.0).abs() < 0.1);
    }
}

/// Subtitle lines, centred near the bottom on a dark box so they read over any picture.
/// `lift` moves them up above the info banner.
fn paint_subtitles(painter: &egui::Painter, r: Rect, text: &str, lift: f32) {
    let size = (r.height() * 0.05).clamp(20.0, 44.0);
    let mut job = egui::text::LayoutJob::simple(
        text.to_string(),
        egui::FontId::proportional(size),
        Color32::WHITE,
        r.width() * 0.8,
    );
    job.halign = egui::Align::Center;
    let g = painter.layout_job(job);
    let pos = pos2(
        r.center().x,
        r.bottom() - crate::theme::SAFE_Y - 24.0 - lift - g.size().y,
    );
    let bg = g.rect.translate(pos.to_vec2()).expand2(vec2(14.0, 6.0));
    painter.rect_filled(bg, CornerRadius::same(6), alpha(Color32::BLACK, 170));
    painter.galley(pos, g, Color32::WHITE);
}
