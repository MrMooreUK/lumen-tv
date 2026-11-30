//! The built-in player's screen and remote keys (the video itself is drawn by video.rs).
//!
//! Remote while watching:
//! * Live TV: Up / Down = previous / next channel in the list it was picked from (wraps round);
//!   OK = show the info banner; hold OK = channel options; Play/Pause pauses; Left / Right jump
//!   10 s when the provider's stream allows it; Back = close.
//! * Films, episodes, catch-up, recordings: OK or Play/Pause = pause / play; Left / Right = jump
//!   back / forward 10 s; Back = close.
//! * If a stream fails: OK = try again; Right = open it in another player app on the TV.

use crate::app::{hm, App};
use crate::nav::Btn;
use crate::theme::alpha;
use crate::video::{self, State};
use crate::widgets;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, Rect, Stroke};

/// Info banner time before the person picks one in Settings → Player → Panels timeout (the
/// original's default lives in its encrypted settings code; its choices are `store::PANEL_TIMEOUTS`).
pub const BANNER_S: f64 = 5.0;
/// Jump for Left / Right on films and recordings.
pub const SEEK_MS: i32 = 10_000;
/// A stall shorter than this is ridden out by the player's cushion, so the spinner stays hidden.
const BUFFER_SPINNER_S: f64 = 0.45;

fn clock(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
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

    pub fn close_player(&mut self) {
        // Pause and Back, or Back on its own: keep the place in a film or episode.
        self.remember_progress(true);
        video::stop();
        self.playing = None;
    }

    /// Write the current film or episode position. Live TV is skipped. `force` is used when leaving.
    pub fn remember_progress(&mut self, force: bool) {
        let Some(p) = self.playing.as_ref() else { return };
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
        let Some(p) = self.playing.as_ref() else { return };
        let Some(cur) = p.peek.or(p.channel) else { return };
        let list = if self.zap.contains(&cur) { self.zap.clone() } else { self.lib.live.clone() };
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

    /// Remote keys while the player is on screen.
    pub fn player_btn(&mut self, b: Btn, now: f64) {
        let banner = self.banner_s();
        let Some(p) = self.playing.as_mut() else { return };
        let st = p.status;
        // A channel from the TV list zaps with Up / Down even if its stream reports a length
        // (some providers send live TV as long HLS playlists); any seekable stream can pause / jump.
        let live = p.channel.is_some();
        let seekable = st.dur_ms > 0;
        p.banner_until = now + banner;
        if p.peek.is_some() {
            match b {
                Btn::Ok => {
                    self.take_peek(now);
                }
                Btn::Back => p.peek = None,
                Btn::Up => self.zap(-1, now),
                Btn::Down => self.zap(1, now),
                _ => {}
            }
            return;
        }
        if st.state == State::Error {
            match b {
                Btn::Ok => video::restart(),
                Btn::Right => {
                    let (url, title, ua) = (p.url.clone(), p.title.clone(), p.ua.clone());
                    match crate::player::play(&url, &title, ua.as_deref(), 0) {
                        Ok(app) => {
                            self.close_player();
                            self.toast(format!("Opening {title} in {app}"), now);
                        }
                        Err(_) => self.toast("No other player app is installed on this TV", now),
                    }
                }
                Btn::Up if live => self.zap(-1, now),
                Btn::Down if live => self.zap(1, now),
                Btn::Back => self.close_player(),
                _ => {}
            }
            return;
        }
        match b {
            Btn::Back => self.close_player(),
            Btn::Up if live => self.zap(-1, now),
            Btn::Down if live => self.zap(1, now),
            Btn::LongOk if live => {
                if let Some(ci) = p.channel {
                    self.channel_menu(ci);
                }
            }
            Btn::PlayPause => toggle(st.state),
            Btn::Ok if !live => toggle(st.state),
            Btn::Left if seekable => video::seek_by(-SEEK_MS),
            Btn::Right if seekable => video::seek_by(SEEK_MS),
            _ => {}
        }
    }

    /// Full-screen player: video, loading / error states and the info banner.
    pub fn player_screen(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let r = ui.max_rect();
        ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
        let st = video::status();
        if st.state == State::Background {
            // Home sent the app away and stopped the picture. Save the place, then carry on.
            if let Some(p) = self.playing.as_ref() {
                if p.channel.is_none() && !p.resume_key.is_empty() {
                    let (key, title, started) = (p.resume_key.clone(), p.title.clone(), p.started);
                    self.store_progress(&key, &title, st.pos_ms, st.dur_ms, started);
                }
            }
            let start = self.playing.as_ref().map(|p| if p.channel.is_some() { 0 } else { self.progress_ms(&p.resume_key) }).unwrap_or(0);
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
        let Some(p) = self.playing.as_mut() else { return };
        if matches!(st.state, State::Loading | State::Playing | State::Paused | State::Ended | State::Background) && video::AVAILABLE {
            ui.painter().add(video::callback(video::fit(r, st.width, st.height)));
        }
        // New frames arrive all the time: draw at the screen's rate while video is up.
        ui.ctx().request_repaint();

        let title = p.title.clone();
        if now >= p.banner_until {
            // The info panel for another channel closes with the panel timeout; nothing changes.
            p.peek = None;
        }
        let peek = p.peek;
        let channel = peek.or(p.channel);
        let banner = peek.is_some() || now < p.banner_until || matches!(st.state, State::Loading | State::Paused | State::Ended);
        let painter = ui.painter().clone();

        // Connecting, or a stall that has already lasted long enough to be worth showing.
        let stalled = st.buffering && buffer_since.is_some_and(|t| now - t >= BUFFER_SPINNER_S);
        if st.state != State::Error && (st.state == State::Loading || stalled) {
            let c = r.center();
            ui.put(Rect::from_center_size(c, vec2(56.0, 56.0)), egui::Spinner::new().size(52.0).color(t.p.accent_light));
            if st.state == State::Loading {
                painter.text(c + vec2(0.0, 52.0), Align2::CENTER_TOP, format!("Connecting to {title}…"), t.font(16.0), Color32::from_gray(220));
            }
        }
        // Paused: two bars in the middle.
        if st.state == State::Paused {
            let c = r.center();
            painter.circle_filled(c, 44.0, alpha(Color32::BLACK, 150));
            for dx in [-11.0, 11.0] {
                painter.rect_filled(Rect::from_center_size(c + vec2(dx, 0.0), vec2(10.0, 34.0)), CornerRadius::same(2), Color32::WHITE);
            }
        }
        // Error card.
        if st.state == State::Error && peek.is_none() {
            let card = Rect::from_center_size(r.center(), vec2(560.0, 170.0));
            painter.rect_filled(card, CornerRadius::same(16), alpha(t.panel, 240));
            painter.rect_stroke(card, CornerRadius::same(16), Stroke::new(1.0, t.line), egui::StrokeKind::Inside);
            painter.text(card.min + vec2(24.0, 22.0), Align2::LEFT_TOP, format!("Can't play {title}"), t.font(19.0), Color32::WHITE);
            let msg = if video::AVAILABLE { st.error_text() } else { "Video plays on the TV.".to_string() };
            let g = widgets::fit_rows(&painter, &msg, t.font(14.0), t.dim, card.width() - 48.0, 3);
            painter.galley(card.min + vec2(24.0, 56.0), g, t.dim);
            let hint = if channel.is_some() { "OK  try again     Up / Down  other channels     Right  another player app     Back  close" } else { "OK  try again     Right  another player app     Back  close" };
            painter.text(pos2(card.left() + 24.0, card.bottom() - 22.0), Align2::LEFT_CENTER, hint, t.font(12.5), t.p.accent_light);
            return;
        }
        if !banner {
            return;
        }
        if now < p.banner_until {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((p.banner_until - now).max(0.05)));
        }
        // Info banner along the bottom over a dark fade.
        let h = 150.0;
        let band = Rect::from_min_max(pos2(r.left(), r.bottom() - h - 40.0), r.max);
        widgets::gradient(&painter, band, alpha(Color32::BLACK, 0), alpha(Color32::BLACK, 0), alpha(Color32::BLACK, 225), alpha(Color32::BLACK, 225));
        let left = r.left() + 48.0;
        let right = r.right() - 48.0;
        let top = r.bottom() - h;
        painter.text(pos2(right, top + 4.0), Align2::RIGHT_TOP, hm(self.now), t.font(24.0), Color32::WHITE);
        match channel {
            Some(ci) => {
                let c = &self.lib.channels[ci];
                let lr = Rect::from_min_size(pos2(left, top + 4.0), vec2(88.0, 60.0));
                widgets::logo(&painter, lr, self.art.get(c.logo.as_deref()), c.hue, &crate::model::initials(&c.name), 22.0, 10);
                let x = lr.right() + 18.0;
                painter.text(pos2(x, top), Align2::LEFT_TOP, format!("{}  {}", c.number, c.name), t.font(22.0), Color32::WHITE);
                match self.lib.program_at(ci, self.now) {
                    Some(pg) => {
                        let g = widgets::fit(&painter, &pg.title, t.font(17.0), Color32::from_gray(225), right - x - 120.0);
                        painter.galley(pos2(x, top + 32.0), g, Color32::from_gray(225));
                        let bar = Rect::from_min_size(pos2(x, top + 64.0), vec2((right - x).min(520.0), 5.0));
                        widgets::progress(&painter, bar, (self.now - pg.start) as f32 / (pg.stop - pg.start).max(1) as f32, &t);
                        painter.text(pos2(bar.right() + 12.0, bar.center().y), Align2::LEFT_CENTER, format!("{} – {}", hm(pg.start), hm(pg.stop)), t.font(13.0), Color32::from_gray(190));
                        if let Some(nx) = self.lib.upcoming(ci, self.now, 2).get(1) {
                            let g = widgets::fit(&painter, &format!("Next  {}  {}", hm(nx.start), nx.title), t.font(14.0), Color32::from_gray(170), right - x);
                            painter.galley(pos2(x, top + 80.0), g, Color32::from_gray(170));
                        }
                    }
                    None => {
                        painter.text(pos2(x, top + 32.0), Align2::LEFT_TOP, "No programme information", t.font(16.0), Color32::from_gray(190));
                    }
                }
                let hint = if peek.is_some() { "OK  turn on this channel     Up / Down  more channels     Back  keep watching" } else { "Up / Down  change channel     Hold OK  options     Back  close" };
                painter.text(pos2(left, r.bottom() - 22.0), Align2::LEFT_CENTER, hint, t.font(12.5), if peek.is_some() { t.p.accent_light } else { Color32::from_gray(150) });
            }
            None => {
                let g = widgets::fit(&painter, &title, t.font(22.0), Color32::WHITE, right - left - 120.0);
                painter.galley(pos2(left, top), g, Color32::WHITE);
                if st.dur_ms > 0 {
                    let bar = Rect::from_min_size(pos2(left, top + 52.0), vec2(right - left, 6.0));
                    widgets::progress(&painter, bar, st.pos_ms as f32 / st.dur_ms as f32, &t);
                    painter.text(pos2(left, top + 72.0), Align2::LEFT_TOP, clock(st.pos_ms), t.font(14.0), Color32::from_gray(210));
                    painter.text(pos2(right, top + 72.0), Align2::RIGHT_TOP, format!("-{}", clock(st.dur_ms - st.pos_ms)), t.font(14.0), Color32::from_gray(170));
                }
                painter.text(pos2(left, r.bottom() - 22.0), Align2::LEFT_CENTER, "OK  pause / play     Left / Right  jump 10 s     Back  save your place and close", t.font(12.5), Color32::from_gray(150));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_text() {
        assert_eq!(super::clock(65_000), "1:05");
        assert_eq!(super::clock(3_725_000), "1:02:05");
        let r = crate::video::fit(eframe::egui::Rect::from_min_size(eframe::egui::pos2(0.0, 0.0), eframe::egui::vec2(960.0, 540.0)), 720, 576);
        assert!((r.width() - 675.0).abs() < 1.0 && (r.height() - 540.0).abs() < 0.1);
    }
}
