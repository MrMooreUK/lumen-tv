//! Library (recordings, reminders, my list) and Settings.

use crate::app::{App, Toast, day_label, hm};
use crate::nav::{OskTarget, Zone, choice, field};
use crate::player::PLAYERS;
use crate::screens::{accent_button, card, section_label, soft_button};
use crate::store::{PlaylistSource, RecState, SourceKind};
use crate::theme::{self, THEMES, alpha};
use crate::widgets::{self, Icon};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2,
};

pub const SETTINGS_TABS: [&str; 7] = [
    "General",
    "Playlists",
    "Appearance",
    "TV guide",
    "Player",
    "Recordings & reminders",
    "Parental controls",
];
pub const LIB_TABS: usize = 5;
use crate::store::{
    AUDIO_DECODERS, AUDIO_OFFSETS, CATCHUP_TYPES, CatchupType, EPG_INTERVALS, PANEL_TIMEOUTS,
    PAST_DAYS, PIN_DIGITS, PIN_MODES, POPUP_TIMEOUTS, REC_OFFSETS, RECENT_COUNTS, REMIND_BEFORE,
    SLEEP_MINUTES, SORTS, UP_DOWN_ACTIONS, offset_name, sleep_name,
};

/// Picker over one of the original's fixed option lists (store.rs), labels via `name`.
fn pick_i64(
    ui: &mut egui::Ui,
    title: &str,
    v: &mut i64,
    opts: &[i64],
    name: impl Fn(i64) -> String,
) -> bool {
    let labels: Vec<String> = opts.iter().map(|o| name(*o)).collect();
    let refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    let cur = opts.iter().position(|o| o == v).unwrap_or(0);
    match choice(ui, title, title, cur, &refs) {
        Some(i) => {
            *v = opts[i];
            true
        }
        None => false,
    }
}

fn tabs(ui: &mut egui::Ui, t: &theme::Ui, sel: &mut usize, names: &[&str], ring: bool) {
    ui.horizontal(|ui| {
        for (i, n) in names.iter().enumerate() {
            let on = *sel == i;
            let b =
                egui::Button::new(RichText::new(*n).color(if on { Color32::WHITE } else { t.dim }))
                    .fill(if on {
                        t.sel_strong
                    } else {
                        alpha(Color32::WHITE, 10)
                    })
                    .corner_radius(CornerRadius::same((theme::CONTROL_H / 2.0) as u8))
                    .min_size(vec2(0.0, theme::CONTROL_H));
            let r = ui.add(b);
            if ring && on {
                widgets::focus_ring(ui.painter(), r.rect, theme::CONTROL_H / 2.0, t);
            }
            if r.clicked() {
                *sel = i;
            }
        }
    });
}

fn remain_pages(pos: u64, dur: u64) -> String {
    let left = dur.saturating_sub(pos) / 1000;
    if left >= 3600 {
        format!("{}h {:02}m left", left / 3600, left / 60 % 60)
    } else {
        format!("{}m left", (left / 60).max(1))
    }
}

fn mb(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / (1u64 << 30) as f64)
    } else {
        format!("{:.1} MB", b as f64 / (1u64 << 20) as f64)
    }
}

impl App {
    pub fn library(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let area = ui.max_rect();
        let body = self.header(
            ui,
            area,
            "Library",
            "Continue watching, recordings, reminders and your lists",
        );
        let bar = Rect::from_min_size(body.min, vec2(body.width(), theme::CONTROL_H + 4.0));
        self.nav.tabs_rect = bar;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
            let later_n = if self.loading.is_some() {
                self.s.watch_later.len()
            } else {
                self.s
                    .watch_later
                    .iter()
                    .filter(|k| self.lib.by_key.contains_key(*k))
                    .count()
            };
            let names = [
                format!("Continue ({})", self.s.progress.len()),
                format!("Recordings ({})", self.s.recordings.len()),
                format!("Reminders ({})", self.s.reminders.len()),
                format!(
                    "My list ({})",
                    if self.loading.is_some() {
                        self.s.my_list.len()
                    } else {
                        self.s
                            .my_list
                            .iter()
                            .filter(|k| self.lib.by_key.contains_key(*k))
                            .count()
                    }
                ),
                format!("Later ({later_n})"),
            ];
            let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            let ring = self.nav.zone == Zone::Tabs && self.nav.show_focus();
            tabs(ui, &t, &mut self.lib_tab, &refs, ring);
        });
        let r = Rect::from_min_max(pos2(body.left(), bar.bottom() + 14.0), body.max);
        let p = ui.painter().clone();
        card(&p, r, &t);
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(16.0)), |ui| {
            let out = egui::ScrollArea::vertical()
                .id_salt(("lib", self.lib_tab))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    widgets::rail_gutter(ui);
                    self.page_seed(ui);
                    match self.lib_tab {
                        0 => self.continue_list(ui, now),
                        1 => self.recordings_list(ui, now),
                        2 => self.reminders_list(ui, now),
                        3 => self.my_list(ui, now),
                        _ => self.watch_later(ui, now),
                    }
                    self.page_follow(ui);
                });
            widgets::scroll_rail(
                ui.painter(),
                out.inner_rect,
                out.content_size.y,
                out.state.clamped_offset().y,
                &t,
                None,
            );
        });
    }

    fn continue_list(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.t;
        let rows: Vec<_> = self
            .s
            .progress
            .iter()
            .filter(|p| {
                self.lib.by_key.contains_key(&p.key)
                    || p.key.contains("://")
                    || p.key.starts_with('/')
                    || p.key.starts_with("file:")
            })
            .cloned()
            .collect();
        if rows.is_empty() {
            self.empty(
                ui,
                Icon::History,
                "Nothing to continue",
                "Pause a film or an episode and leave. It will be waiting here.",
            );
            return;
        }
        let mut play: Option<String> = None;
        let mut drop_key: Option<String> = None;
        for item in &rows {
            let (_, r) = widgets::row(ui, 78.0, false, &t);
            let p = ui.painter();
            let ci = self.lib.by_key.get(&item.key).copied();
            let (hue, logo, label, kind) = match ci {
                Some(i) => {
                    let c = &self.lib.channels[i];
                    let kind = match c.kind {
                        crate::model::Kind::Movie => "Film",
                        crate::model::Kind::Series => "Episode",
                        crate::model::Kind::Live => "Catch-up",
                    };
                    (c.hue, c.logo.clone(), crate::model::initials(&c.name), kind)
                }
                None => (0.58, None, crate::model::initials(&item.title), "Recording"),
            };
            let pr = Rect::from_min_size(r.min + vec2(10.0, 8.0), vec2(42.0, 62.0));
            t.poster(p, pr, self.art.get(logo.as_deref()), hue, &label, 13.0, 8);
            let g = widgets::fit(p, &item.title, t.font(16.0), t.text, r.width() - 320.0);
            p.galley(r.min + vec2(64.0, 12.0), g, t.text);
            let sub = format!("{kind}  ·  {}", remain_pages(item.pos_ms, item.dur_ms));
            p.text(
                r.min + vec2(64.0, 38.0),
                Align2::LEFT_TOP,
                sub,
                t.font(12.5),
                t.dim,
            );
            widgets::progress(
                p,
                Rect::from_min_size(
                    r.min + vec2(64.0, 60.0),
                    vec2((r.width() - 340.0).max(80.0), 5.0),
                ),
                item.pos_ms as f32 / item.dur_ms.max(1) as f32,
                &t,
            );
            let br = Rect::from_min_max(
                pos2(r.right() - 240.0, r.top() + 14.0),
                pos2(r.right() - 8.0, r.bottom() - 14.0),
            );
            let key = item.key.clone();
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(br)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if accent_button(ui, &t, "Play").clicked() {
                        play = Some(key.clone());
                    }
                    if soft_button(ui, &t, "Remove").clicked() {
                        drop_key = Some(key);
                    }
                },
            );
        }
        if let Some(k) = drop_key {
            self.s.progress.retain(|p| p.key != k);
            self.mark();
            self.toast("Removed from Continue watching", now);
        }
        if let Some(k) = play {
            self.play_resume(&k, now);
        }
    }

    fn empty(&self, ui: &mut egui::Ui, icon: Icon, title: &str, hint: &str) {
        crate::screens::empty_state(ui, &self.t, icon, title, hint);
    }

    pub(crate) fn can_play_recording(state: &RecState, bytes: u64) -> bool {
        matches!(state, RecState::Done) || (bytes > 0 && matches!(state, RecState::Failed(_)))
    }

    fn recordings_list(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.t;
        if self.s.recordings.is_empty() {
            self.empty(
                ui,
                Icon::Record,
                "No recordings",
                "Use Record on a channel or in the TV guide.",
            );
            return;
        }
        let mut remove: Option<u64> = None;
        let mut stop: Option<u64> = None;
        let mut play: Option<(String, String)> = None;
        let recs = self.s.recordings.clone();
        for rec in recs.iter().rev() {
            let (_, r) = widgets::row(ui, 64.0, false, &t);
            let p = ui.painter();
            let col = match &rec.state {
                RecState::Recording => Color32::from_rgb(229, 57, 53),
                RecState::Done => t.p.accent,
                RecState::Scheduled => t.p.accent_light,
                _ => t.faint,
            };
            t.icon(
                p,
                pos2(r.left() + 22.0, r.center().y),
                18.0,
                Icon::Record,
                col,
            );
            let g = widgets::fit(p, &rec.title, t.font(15.0), t.text, r.width() - 420.0);
            p.galley(r.min + vec2(48.0, 12.0), g, t.text);
            let sub = format!(
                "{}  ·  {} {} – {}",
                rec.channel_name,
                day_label(rec.start, self.now),
                hm(rec.start),
                hm(rec.stop)
            );
            p.text(
                r.min + vec2(48.0, 36.0),
                Align2::LEFT_TOP,
                sub,
                t.font(12.0),
                t.dim,
            );
            let (label, chip) = match &rec.state {
                RecState::Scheduled => ("Scheduled".to_string(), t.sel_strong),
                RecState::Recording => (
                    format!("Recording · {}", mb(rec.bytes)),
                    Color32::from_rgb(160, 40, 38),
                ),
                RecState::Done => (format!("Done · {}", mb(rec.bytes)), t.sel),
                RecState::Failed(e) => (
                    format!("Failed: {}", e.chars().take(40).collect::<String>()),
                    alpha(Color32::WHITE, 20),
                ),
                RecState::Cancelled => ("Cancelled".to_string(), alpha(Color32::WHITE, 20)),
            };
            widgets::chip(
                p,
                pos2(r.right() - 400.0, r.center().y - 10.0),
                &label,
                chip,
                Color32::WHITE,
                &t,
            );
            let br = Rect::from_min_max(
                pos2(r.right() - 250.0, r.top() + 12.0),
                pos2(r.right() - 8.0, r.bottom() - 12.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(br)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| match rec.state {
                    RecState::Recording => {
                        if soft_button(ui, &t, "Stop").clicked() {
                            stop = Some(rec.id);
                        }
                    }
                    RecState::Scheduled => {
                        if soft_button(ui, &t, "Cancel").clicked() {
                            remove = Some(rec.id);
                        }
                    }
                    RecState::Done | RecState::Failed(_)
                        if Self::can_play_recording(&rec.state, rec.bytes) =>
                    {
                        if accent_button(ui, &t, "Play").clicked() {
                            play = Some((rec.file.clone(), rec.title.clone()));
                        }
                        if soft_button(ui, &t, "Delete").clicked() {
                            remove = Some(rec.id);
                        }
                    }
                    _ => {
                        if soft_button(ui, &t, "Delete").clicked() {
                            remove = Some(rec.id);
                        }
                    }
                },
            );
        }
        if let Some(id) = stop {
            self.stop_recording(id, now);
        }
        if let Some(id) = remove {
            if let Some(r) = self.s.recordings.iter().find(|r| r.id == id) {
                let _ = std::fs::remove_file(&r.file);
            }
            self.s.recordings.retain(|r| r.id != id);
            self.dirty = true;
        }
        if let Some((f, ti)) = play {
            if self.phone.is_none() {
                self.phone = crate::phone::PhoneLink::start(ui.ctx());
            }
            match self.phone.as_ref().map(|l| l.file_url(&f)) {
                Some(u) => self.play_url(&u, &ti, None, now),
                None => self.toast("Could not open the recording", now),
            }
        }
    }

    fn reminders_list(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.t;
        if self.s.reminders.is_empty() {
            self.empty(
                ui,
                Icon::Bell,
                "No reminders",
                "Choose the bell next to an upcoming programme to be reminded when it starts.",
            );
            return;
        }
        let mut del: Option<usize> = None;
        let mut watch: Option<String> = None;
        let mut list: Vec<(usize, _)> = self.s.reminders.iter().cloned().enumerate().collect();
        list.sort_by_key(|(_, r)| r.start);
        for (k, rem) in list {
            let (_, r) = widgets::row(ui, 58.0, false, &t);
            let p = ui.painter();
            t.icon(
                p,
                pos2(r.left() + 22.0, r.center().y),
                16.0,
                Icon::Bell,
                t.p.accent_light,
            );
            p.text(
                r.min + vec2(48.0, 10.0),
                Align2::LEFT_TOP,
                &rem.title,
                t.font(15.0),
                t.text,
            );
            p.text(
                r.min + vec2(48.0, 33.0),
                Align2::LEFT_TOP,
                format!(
                    "{}  ·  {} {}",
                    rem.channel_name,
                    day_label(rem.start, self.now),
                    hm(rem.start)
                ),
                t.font(12.0),
                t.dim,
            );
            let br = Rect::from_min_max(
                pos2(r.right() - 240.0, r.top() + 10.0),
                pos2(r.right() - 8.0, r.bottom() - 10.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(br)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if rem.start <= self.now && accent_button(ui, &t, "Watch").clicked() {
                        watch = Some(rem.channel_key.clone());
                    }
                    if soft_button(ui, &t, "Delete").clicked() {
                        del = Some(k);
                    }
                },
            );
        }
        if let Some(k) = del {
            self.s.reminders.remove(k);
            self.dirty = true;
            self.toast("Reminder is deleted", now);
        }
        if let Some(key) = watch {
            if let Some(i) = self.lib.by_key.get(&key).copied() {
                self.play(i, now);
            }
        }
    }

    fn my_list(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.t;
        let items: Vec<usize> = self
            .s
            .my_list
            .iter()
            .filter_map(|k| self.lib.by_key.get(k).copied())
            .collect();
        if items.is_empty() {
            self.empty(
                ui,
                Icon::List,
                "Your list is empty",
                "Hold OK on a film or a show, then choose Add to My list.",
            );
            return;
        }
        let mut play = None;
        let mut rm = None;
        for ci in items {
            let c = &self.lib.channels[ci];
            let (resp, r) = widgets::row(ui, 64.0, false, &t);
            let p = ui.painter();
            t.poster(
                p,
                Rect::from_min_size(r.min + vec2(8.0, 6.0), vec2(35.0, 52.0)),
                self.art.get(c.logo.as_deref()),
                c.hue,
                &crate::model::initials(&c.name),
                12.0,
                6,
            );
            let g = widgets::fit(p, &c.name, t.font(15.0), t.text, r.width() - 320.0);
            p.galley(r.min + vec2(58.0, 14.0), g, t.text);
            p.text(
                r.min + vec2(58.0, 36.0),
                Align2::LEFT_TOP,
                format!(
                    "{} · {}",
                    if c.kind == crate::model::Kind::Movie {
                        "Movie"
                    } else {
                        "TV show"
                    },
                    c.group
                ),
                t.font(12.0),
                t.dim,
            );
            let key = c.key.clone();
            let br = Rect::from_min_max(
                pos2(r.right() - 240.0, r.top() + 12.0),
                pos2(r.right() - 8.0, r.bottom() - 12.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(br)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if accent_button(ui, &t, "Play").clicked() {
                        play = Some(ci);
                    }
                    if soft_button(ui, &t, "Remove").clicked() {
                        rm = Some(key.clone());
                    }
                },
            );
            if resp.double_clicked() {
                play = Some(ci);
            }
        }
        if let Some(i) = play {
            self.play(i, now);
        }
        if let Some(k) = rm {
            self.s.my_list.retain(|x| x != &k);
            self.dirty = true;
        }
    }

    fn watch_later(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.t;
        let items: Vec<usize> = self
            .s
            .watch_later
            .iter()
            .filter_map(|k| self.lib.by_key.get(k).copied())
            .collect();
        if items.is_empty() {
            self.empty(
                ui,
                Icon::List,
                "Nothing saved for later",
                "Hold OK on a film or an episode, then choose Watch later.",
            );
            return;
        }
        let mut play = None;
        let mut rm = None;
        for ci in items {
            let c = &self.lib.channels[ci];
            let (resp, r) = widgets::row(ui, 64.0, false, &t);
            let p = ui.painter();
            t.poster(
                p,
                Rect::from_min_size(r.min + vec2(8.0, 6.0), vec2(35.0, 52.0)),
                self.art.get(c.logo.as_deref()),
                c.hue,
                &crate::model::initials(&c.name),
                12.0,
                6,
            );
            let g = widgets::fit(p, &c.name, t.font(15.0), t.text, r.width() - 320.0);
            p.galley(r.min + vec2(58.0, 14.0), g, t.text);
            p.text(
                r.min + vec2(58.0, 36.0),
                Align2::LEFT_TOP,
                format!(
                    "{} · {}",
                    if c.kind == crate::model::Kind::Movie {
                        "Movie"
                    } else {
                        "TV show"
                    },
                    c.group
                ),
                t.font(12.0),
                t.dim,
            );
            let key = c.key.clone();
            let br = Rect::from_min_max(
                pos2(r.right() - 240.0, r.top() + 12.0),
                pos2(r.right() - 8.0, r.bottom() - 12.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(br)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    if accent_button(ui, &t, "Play").clicked() {
                        play = Some(ci);
                    }
                    if soft_button(ui, &t, "Remove").clicked() {
                        rm = Some(key.clone());
                    }
                },
            );
            if resp.double_clicked() {
                play = Some(ci);
            }
        }
        if let Some(i) = play {
            self.play(i, now);
        }
        if let Some(k) = rm {
            self.s.watch_later.retain(|x| x != &k);
            self.dirty = true;
        }
    }

    // ------------------------------------------------------------------ Settings

    pub fn settings(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let area = ui.max_rect();
        let body = self.header(ui, area, "Settings", "");
        let compact = body.width() < 1000.0;
        let nav = Rect::from_min_size(
            body.min,
            vec2(
                if t.aurora {
                    232.0
                } else if compact {
                    200.0
                } else {
                    240.0
                },
                body.height(),
            ),
        );
        let content = Rect::from_min_max(pos2(nav.right() + 16.0, body.top()), body.max);
        let p = ui.painter().clone();
        card(&p, nav, &t);
        card(&p, content, &t);
        let ring = self.nav.zone == Zone::Tabs && self.nav.show_focus();
        self.nav.tabs_rect = nav;
        let row_h = if t.aurora {
            47.0
        } else if body.height() < 480.0 {
            36.0
        } else {
            40.0
        };
        ui.scope_builder(egui::UiBuilder::new().max_rect(nav.shrink(10.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, n) in SETTINGS_TABS.iter().enumerate() {
                let (resp, r) = widgets::row_mark(
                    ui,
                    row_h,
                    widgets::Mark::of(self.settings_tab == i, self.nav.zone == Zone::Tabs),
                    &t,
                );
                let mut left = r.left() + 14.0;
                if t.aurora {
                    let (icon, rgb) = [
                        (Icon::Settings, [119, 129, 152]),
                        (Icon::List, [24, 131, 255]),
                        (Icon::Tv, [142, 81, 235]),
                        (Icon::Guide, [12, 171, 149]),
                        (Icon::Play, [247, 83, 82]),
                        (Icon::Bell, [240, 139, 24]),
                        (Icon::Lock, [66, 107, 226]),
                    ][i];
                    let plate =
                        Rect::from_center_size(pos2(left + 10.0, r.center().y), vec2(26.0, 26.0));
                    let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    ui.painter().rect_filled(plate, 7, color);
                    t.icon(ui.painter(), plate.center(), 16.0, icon, Color32::WHITE);
                    left += 34.0;
                }
                let g = widgets::fit(
                    ui.painter(),
                    n,
                    t.font(13.5),
                    t.text,
                    r.right() - left - 6.0,
                );
                ui.painter()
                    .galley(pos2(left, r.center().y - g.size().y / 2.0), g, t.text);
                if ring && self.settings_tab == i {
                    widgets::focus_ring(ui.painter(), r, 8.0, &t);
                }
                if resp.clicked() {
                    self.settings_tab = i;
                    self.nav.zone = Zone::Tabs;
                }
            }
            if ui.available_height() > 50.0 {
                let y = nav.bottom() - 34.0;
                let left = nav.left() + 20.0;
                let right = nav.right() - 20.0;
                let p = ui.painter();
                p.line_segment(
                    [pos2(left, y - 23.0), pos2(right, y - 23.0)],
                    Stroke::new(1.0, t.line),
                );
                crate::brand::wordmark(p, pos2(left + 52.0, y), 104.0);
                p.text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    crate::updater::version_name(),
                    egui::FontId::proportional(13.0),
                    t.dim,
                );
            }
        });
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(content.shrink2(vec2(if compact { 16.0 } else { 24.0 }, 18.0))),
            |ui| {
                let out = egui::ScrollArea::vertical()
                    .id_salt(("set", self.settings_tab))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        widgets::rail_gutter(ui);
                        ui.heading(SETTINGS_TABS[self.settings_tab]);
                        ui.add_space(10.0);
                        self.page_seed(ui);
                        self.nav.page_tail = None;
                        match self.settings_tab {
                            0 => self.set_general(ui),
                            1 => self.set_playlists(ui),
                            2 => self.set_appearance(ui),
                            3 => self.set_guide(ui),
                            4 => self.set_player(ui),
                            5 => self.set_recordings(ui),
                            _ => self.set_parental(ui),
                        }
                        self.page_follow(ui);
                    });
                widgets::scroll_rail(
                    ui.painter(),
                    out.inner_rect,
                    out.content_size.y,
                    out.state.clamped_offset().y,
                    &t,
                    None,
                );
            },
        );
    }

    /// "Add from your phone": QR code for the phone link (phone.rs), started the first time it shows.
    pub(crate) fn phone_link_ready(&mut self, ctx: &egui::Context) -> bool {
        if self.phone.is_none() && !self.phone_failed {
            self.phone = crate::phone::PhoneLink::start(ctx);
            self.phone_failed = self.phone.is_none();
        }
        self.phone.as_ref().is_some_and(|link| link.url.is_some())
    }

    pub fn phone_card(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        self.phone_link_ready(ui.ctx());
        egui::Frame::NONE.fill(alpha(t.p.accent, 26)).stroke(Stroke::new(1.0, alpha(t.p.accent_light, 60))).corner_radius(CornerRadius::same(14)).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some((link, url)) = self.phone.as_ref().and_then(|l| Some((l, l.url.clone()?))) else {
                ui.label(RichText::new("Add from your phone").size(16.0).strong());
                ui.label(RichText::new("Connect the TV to your home Wi-Fi to add playlists from your phone.").color(t.dim));
                return;
            };
            ui.horizontal(|ui| {
                let n = link.qr.len() as f32 + 8.0; // 4-module quiet zone each side
                let side = 150.0;
                let m = side / n;
                let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(8), Color32::WHITE);
                for (y, row) in link.qr.iter().enumerate() {
                    for (x, on) in row.iter().enumerate() {
                        if *on {
                            let mr = Rect::from_min_size(pos2(r.left() + (x as f32 + 4.0) * m, r.top() + (y as f32 + 4.0) * m), vec2(m + 0.3, m + 0.3));
                            p.rect_filled(mr, CornerRadius::ZERO, Color32::BLACK);
                        }
                    }
                }
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.label(RichText::new("Add from your phone").size(17.0).strong());
                    ui.add_space(2.0);
                    ui.label(RichText::new("Scan the code with your phone, enter your playlist details and tap “Add to TV”.").color(t.dim));
                    ui.add_space(6.0);
                    ui.label(RichText::new(format!("Or open {url} on a device on the same Wi-Fi.")).color(t.faint).size(13.0));
                });
            });
        });
    }

    fn set_playlists(&mut self, ui: &mut egui::Ui) {
        let mut ask = None;
        let t = self.t;
        let now = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();
        let mut reload = false;
        let mut del: Option<u64> = None;
        if self.s.playlists.is_empty() {
            ui.label(
                RichText::new("No playlists yet. Add one below, or from your phone.").color(t.dim),
            );
            ui.add_space(8.0);
        }
        self.phone_card(ui);
        ui.add_space(10.0);
        for pl in self.s.playlists.iter_mut() {
            egui::Frame::NONE
                .fill(alpha(Color32::WHITE, 8))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(14.0)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&pl.name).size(16.0).strong());
                        ui.label(
                            RichText::new(match pl.kind {
                                SourceKind::Xtream => "Xtream Codes",
                                SourceKind::Stalker => "Stalker portal",
                                SourceKind::M3u => "M3U playlist",
                            })
                            .color(t.faint),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Remote order: Enabled first, then Delete (which asks for a second OK).
                            if widgets::switch(ui, &mut pl.enabled, "Enabled", &t).changed() {
                                reload = true;
                            }
                            ui.add_space(8.0);
                            let arm_id = egui::Id::unique(("confirm_playlist_delete", pl.id));
                            let armed_at = ui
                                .ctx()
                                .data(|d| d.get_temp::<f64>(arm_id))
                                .unwrap_or(-100.0);
                            let armed = now - armed_at < 5.0;
                            let r = if armed {
                                ui.add(
                                    egui::Button::new(
                                        RichText::new("Press OK again to delete")
                                            .color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(160, 40, 38)),
                                )
                            } else {
                                crate::screens::soft_button(ui, &t, "Delete")
                            };
                            if r.clicked() {
                                if armed {
                                    del = Some(pl.id);
                                    ui.ctx().data_mut(|d| d.insert_temp(arm_id, -100.0f64));
                                } else {
                                    ui.ctx().data_mut(|d| d.insert_temp(arm_id, now));
                                }
                            } else if armed && !r.has_focus() {
                                // Moving away cancels.
                                ui.ctx().data_mut(|d| d.insert_temp(arm_id, -100.0f64));
                            }
                            if armed {
                                ui.ctx()
                                    .request_repaint_after(std::time::Duration::from_millis(500));
                            }
                        });
                    });
                    ui.label(RichText::new(&pl.location).color(t.dim).size(13.0));
                    if pl.kind == SourceKind::Stalker && !pl.username.is_empty() {
                        ui.label(
                            RichText::new(format!("MAC {}", pl.username))
                                .color(t.faint)
                                .size(13.0),
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("TV guide:").color(t.faint).size(13.0));
                        let n = pl.epg_urls().len();
                        ui.label(
                            RichText::new(if n == 0 {
                                "from playlist header (if any)".to_string()
                            } else {
                                if n == 1 {
                                    "1 source".to_string()
                                } else {
                                    format!("{n} sources")
                                }
                            })
                            .color(t.faint)
                            .size(13.0),
                        );
                        ui.add_space(16.0);
                        ui.label(RichText::new("Catch-up type:").color(t.faint).size(13.0));
                        let cur = CATCHUP_TYPES
                            .iter()
                            .position(|x| x.0 == pl.catchup)
                            .unwrap_or(0);
                        let names: Vec<&str> = CATCHUP_TYPES.iter().map(|x| x.1).collect();
                        if let Some(i) = choice(ui, ("cu", pl.id), "Catch-up type", cur, &names) {
                            pl.catchup = CATCHUP_TYPES[i].0;
                            reload = true;
                        }
                    });
                });
            ui.add_space(6.0);
        }
        if let Some(id) = del {
            self.s.playlists.retain(|p| p.id != id);
            reload = true;
        }
        ui.horizontal(|ui| {
            if !self.s.playlists.is_empty()
                && accent_button(ui, &t, "Update all playlists").clicked()
            {
                reload = true;
            }
        });
        ui.add_space(14.0);
        section_label(ui, &t, "Add playlist");
        egui::Frame::NONE
            .fill(alpha(Color32::WHITE, 8))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let f = &mut self.forms;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut f.pl_kind, 0, "M3U playlist");
                    ui.selectable_value(&mut f.pl_kind, 1, "Xtream Codes");
                    ui.selectable_value(&mut f.pl_kind, 2, "Stalker portal");
                });
                ui.add_space(6.0);
                egui::Grid::new("addpl")
                    .num_columns(2)
                    .spacing(vec2(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.label("Playlist name");
                        ask = ask.or(field(
                            ui,
                            &mut f.pl_name,
                            "My provider",
                            420.0,
                            false,
                            OskTarget::PlName,
                            &t,
                        ));
                        ui.end_row();
                        if f.pl_kind == 0 {
                            ui.label("Playlist URL or file");
                            ask = ask.or(field(
                                ui,
                                &mut f.pl_loc,
                                "https://…/playlist.m3u",
                                420.0,
                                false,
                                OskTarget::PlLoc,
                                &t,
                            ));
                            ui.end_row();
                        } else if f.pl_kind == 2 {
                            ui.label("Portal address");
                            ask = ask.or(field(
                                ui,
                                &mut f.pl_loc,
                                "http://server/stalker_portal/c/",
                                420.0,
                                false,
                                OskTarget::PlLoc,
                                &t,
                            ));
                            ui.end_row();
                            ui.label("MAC address");
                            ask = ask.or(field(
                                ui,
                                &mut f.xt_user,
                                "00:1A:79:00:00:00",
                                420.0,
                                false,
                                OskTarget::XtUser,
                                &t,
                            ));
                            ui.end_row();
                        } else {
                            ui.label("Server address");
                            ask = ask.or(field(
                                ui,
                                &mut f.pl_loc,
                                "http://server:port",
                                420.0,
                                false,
                                OskTarget::PlLoc,
                                &t,
                            ));
                            ui.end_row();
                            ui.label("Username");
                            ask = ask.or(field(
                                ui,
                                &mut f.xt_user,
                                "",
                                420.0,
                                false,
                                OskTarget::XtUser,
                                &t,
                            ));
                            ui.end_row();
                            ui.label("Password");
                            ask = ask.or(field(
                                ui,
                                &mut f.xt_pass,
                                "",
                                420.0,
                                true,
                                OskTarget::XtPass,
                                &t,
                            ));
                            ui.end_row();
                        }
                        ui.label("EPG URL (optional)");
                        ask = ask.or(field(
                            ui,
                            &mut f.pl_epg,
                            "XMLTV, .xml or .xml.gz",
                            420.0,
                            false,
                            OskTarget::PlEpg,
                            &t,
                        ));
                        ui.end_row();
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if accent_button(ui, &t, "Add playlist").clicked() {
                        let f = &mut self.forms;
                        if f.pl_loc.trim().is_empty() {
                            self.toasts.push(Toast {
                                text: "Enter the playlist URL or file first".into(),
                                until: now + 4.0,
                                action: None,
                            });
                        } else if f.pl_kind == 2
                            && crate::stalker::normalize_mac(f.xt_user.trim()).is_none()
                        {
                            self.toasts.push(Toast {
                                text: "Enter the portal MAC address (12 hex digits)".into(),
                                until: now + 4.0,
                                action: None,
                            });
                        } else {
                            let id = self.s.next_id.max(1);
                            self.s.next_id = id + 1;
                            let kind = match f.pl_kind {
                                1 => SourceKind::Xtream,
                                2 => SourceKind::Stalker,
                                _ => SourceKind::M3u,
                            };
                            let username = if kind == SourceKind::Stalker {
                                crate::stalker::normalize_mac(f.xt_user.trim()).unwrap_or_default()
                            } else {
                                f.xt_user.trim().to_string()
                            };
                            let password = if kind == SourceKind::Stalker {
                                String::new()
                            } else {
                                f.xt_pass.trim().to_string()
                            };
                            let name = if f.pl_name.trim().is_empty() {
                                format!("Playlist {}", self.s.playlists.len() + 1)
                            } else {
                                f.pl_name.trim().to_string()
                            };
                            self.s.playlists.push(PlaylistSource {
                                id,
                                name,
                                kind,
                                location: f.pl_loc.trim().to_string(),
                                username,
                                password,
                                enabled: true,
                                epg: f
                                    .pl_epg
                                    .split(',')
                                    .map(|s| s.trim().to_string())
                                    .filter(|s| !s.is_empty())
                                    .collect(),
                                catchup: CatchupType::Auto,
                            });
                            *f = Default::default();
                            reload = true;
                            self.toasts.push(Toast {
                                text: "Playlist added — processing…".into(),
                                until: now + 4.0,
                                action: None,
                            });
                        }
                    }
                });
            });
        if reload {
            self.dirty = true;
            self.reload(&ctx);
        }
        if let Some(k) = ask {
            self.open_osk(k);
        }
    }

    fn set_guide(&mut self, ui: &mut egui::Ui) {
        let mut ask = None;
        let t = self.t;
        let ctx = ui.ctx().clone();
        let mut reload = false;
        ui.label(
            RichText::new("XMLTV format is only supported. Gzip (.gz) files are fine.")
                .color(t.dim),
        );
        ui.add_space(8.0);
        if self.s.playlists.is_empty() {
            ui.label(
                RichText::new("Add a playlist first — EPG sources are assigned per playlist.")
                    .color(t.faint),
            );
        }
        let mut rm: Option<(usize, usize)> = None;
        for (pi, pl) in self.s.playlists.iter().enumerate() {
            section_label(ui, &t, &pl.name);
            for (ei, u) in pl.epg.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(u).color(t.dim).size(13.0));
                    if ui.small_button("Remove").clicked() {
                        rm = Some((pi, ei));
                    }
                });
            }
            if pl.kind == SourceKind::Xtream {
                ui.label(
                    RichText::new("+ provider guide (xmltv.php)")
                        .color(t.faint)
                        .size(13.0),
                );
            }
            ui.add_space(6.0);
        }
        if let Some((pi, ei)) = rm {
            self.s.playlists[pi].epg.remove(ei);
            reload = true;
        }
        if !self.s.playlists.is_empty() {
            ui.horizontal(|ui| {
                ask = ask.or(field(
                    ui,
                    &mut self.forms.epg_add,
                    "Add EPG URL to first enabled playlist",
                    420.0,
                    false,
                    OskTarget::EpgAdd,
                    &t,
                ));
                if ui.button("Add source").clicked() && !self.forms.epg_add.trim().is_empty() {
                    let u = self.forms.epg_add.trim().to_string();
                    if let Some(pl) = self.s.playlists.iter_mut().find(|p| p.enabled) {
                        if !pl.epg.contains(&u) {
                            pl.epg.push(u);
                        }
                    }
                    self.forms.epg_add.clear();
                    reload = true;
                }
            });
        }
        ui.add_space(14.0);
        let st = &mut self.s.settings;
        let before = (
            st.epg_offset_min,
            st.past_days,
            st.epg_interval_h,
            st.dim_past,
        );
        egui::Grid::new("epgset")
            .num_columns(2)
            .spacing(vec2(16.0, 12.0))
            .show(ui, |ui| {
                ui.label("EPG time offset, h:min");
                let h = st.epg_offset_min;
                ui.horizontal(|ui| {
                    if ui.button("-").clicked() {
                        st.epg_offset_min -= 30;
                    }
                    ui.label(
                        RichText::new(format!(
                            "{}{}:{:02}",
                            if h < 0 { "−" } else { "+" },
                            h.abs() / 60,
                            h.abs() % 60
                        ))
                        .monospace(),
                    );
                    if ui.button("+").clicked() {
                        st.epg_offset_min += 30;
                    }
                });
                ui.end_row();
                ui.label("Past days to keep EPG");
                let pd: Vec<i64> = PAST_DAYS.collect();
                st.past_days = st.past_days.clamp(*PAST_DAYS.start(), *PAST_DAYS.end());
                pick_i64(ui, "Past days to keep EPG", &mut st.past_days, &pd, |d| {
                    d.to_string()
                });
                ui.end_row();
                ui.label("Update interval");
                pick_i64(
                    ui,
                    "Update interval",
                    &mut st.epg_interval_h,
                    &EPG_INTERVALS,
                    |h| {
                        if h == 0 {
                            "Manually".into()
                        } else {
                            format!("{} h", h)
                        }
                    },
                );
                ui.end_row();
                ui.label("Dim past programs");
                widgets::switch(ui, &mut st.dim_past, "", &t);
                ui.end_row();
            });
        if before
            != (
                st.epg_offset_min,
                st.past_days,
                st.epg_interval_h,
                st.dim_past,
            )
        {
            self.dirty = true;
        }
        ui.add_space(12.0);
        if accent_button(ui, &t, "Update EPG").clicked() {
            reload = true;
        }
        if reload {
            self.dirty = true;
            self.reload(&ctx);
        }
        if let Some(k) = ask {
            self.open_osk(k);
        }
    }

    fn set_appearance(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        section_label(ui, &t, "Theme  ·  Left / Right to change");
        // One remote stop for the whole palette: Left / Right step through the colours,
        // Up / Down move on to the next setting. The input hook eats Left / Right while this
        // widget is focused (egui would otherwise move focus on the first press).
        let n = THEMES.len();
        let (cols, sw, sh, gap) = theme::theme_grid(n, ui.available_width());
        let rows = n.div_ceil(cols);
        let size = vec2(
            cols as f32 * (sw + gap) - gap,
            rows as f32 * (sh + gap) - gap,
        );
        let (grid, resp) = ui.allocate_exact_size(size, Sense::click());
        self.nav.theme_focus = Some(resp.id);
        let cur = if self.s.settings.theme < n {
            self.s.settings.theme
        } else {
            theme::DEFAULT_THEME
        };
        let nudge = std::mem::take(&mut self.nav.theme_nudge);
        let mut pick = theme::step_theme(cur, n, nudge);
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
        }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                if let Some(i) = theme::theme_at(pos, n, grid.min, cols, sw, sh, gap) {
                    pick = Some(i);
                }
            }
        }
        let shown = pick.unwrap_or(cur);
        let p = ui.painter();
        for (i, th) in THEMES.iter().enumerate() {
            let r = theme::theme_cell(i, grid.min, cols, sw, sh, gap);
            if i == theme::AURORA {
                widgets::gradient_rounded(
                    p,
                    r,
                    10.0,
                    Color32::from_rgb(50, 151, 211),
                    th.light,
                    th.dark,
                    th.bg,
                );
                crate::brand::mark(
                    p,
                    Rect::from_center_size(r.right_top() + vec2(-17.0, 17.0), vec2(20.0, 20.0)),
                );
            } else {
                widgets::gradient_rounded(
                    p,
                    r,
                    theme::RADIUS_CONTROL as f32,
                    th.light,
                    th.bg,
                    th.bg,
                    th.dark,
                );
                p.circle_filled(r.right_top() + vec2(-16.0, 16.0), 7.0, th.accent);
            }
            p.text(
                r.left_bottom() + vec2(10.0, -9.0),
                Align2::LEFT_BOTTOM,
                th.name,
                egui::FontId::proportional((13.0 * t.scale).min(14.0)),
                Color32::WHITE,
            );
            if i == shown {
                if resp.has_focus() && self.nav.zone == Zone::Page {
                    widgets::focus_ring(p, r, 10.0, &t);
                } else {
                    p.rect_stroke(
                        r,
                        CornerRadius::same(theme::RADIUS_CONTROL),
                        Stroke::new(2.0, Color32::WHITE),
                        StrokeKind::Inside,
                    );
                }
                let check = r.left_top() + vec2(15.0, 15.0);
                p.circle_filled(check, 9.0, Color32::WHITE);
                t.icon(p, check, 12.0, Icon::Check, th.dark);
            }
        }
        if let Some(i) = pick {
            self.s.settings.theme = i;
            self.dirty = true;
            self.t = theme::Ui::new(i, self.s.settings.font_size);
            self.t.apply(ui.ctx());
            self.applied_style = (i, self.s.settings.font_size);
        }
        ui.add_space(14.0);
        let st = &mut self.s.settings;
        let before = (
            st.font_size,
            st.show_numbers,
            st.show_clock,
            st.show_progress,
            st.show_all_cat,
            st.show_favorites_cat,
            st.sort,
        );
        // Keep the size choices independent of the longest switch label in the grid.
        ui.horizontal_wrapped(|ui| {
            ui.label("Font size");
            for (i, n) in theme::FONT_NAMES.iter().enumerate() {
                ui.selectable_value(&mut st.font_size, i, *n);
            }
        });
        egui::Grid::new("app")
            .num_columns(2)
            .spacing(vec2(16.0, 12.0))
            .show(ui, |ui| {
                ui.label("Channel order");
                st.sort = st.sort.min(SORTS.len() - 1);
                if let Some(i) = choice(ui, "sort", "Channels sorting", st.sort, &SORTS) {
                    st.sort = i;
                }
                ui.end_row();
                ui.label("Show channel numbers");
                widgets::switch(ui, &mut st.show_numbers, "", &t);
                ui.end_row();
                ui.label("Show clock");
                widgets::switch(ui, &mut st.show_clock, "", &t);
                ui.end_row();
                ui.label("Show program progress");
                widgets::switch(ui, &mut st.show_progress, "", &t);
                ui.end_row();
                ui.label("Show \"All channels\" category");
                widgets::switch(ui, &mut st.show_all_cat, "", &t);
                ui.end_row();
                ui.label("Show \"Favorites\" category");
                widgets::switch(ui, &mut st.show_favorites_cat, "", &t);
                ui.end_row();
            });
        let after = (
            st.font_size,
            st.show_numbers,
            st.show_clock,
            st.show_progress,
            st.show_all_cat,
            st.show_favorites_cat,
            st.sort,
        );
        if before != after {
            self.dirty = true;
            self.version += 1;
        }
    }

    fn set_player(&mut self, ui: &mut egui::Ui) {
        let mut ask = None;
        let t = self.t;
        ui.label(
            RichText::new("The built-in player decodes with the TV's own hardware video chip, so channels start fast and nothing else needs installing. You can instead hand streams to Just Player, MX Player or VLC if one is installed.")
                .color(t.dim),
        );
        ui.add_space(10.0);
        let before = {
            let st = &self.s.settings;
            (
                st.player,
                st.user_agent.clone(),
                st.panel_timeout_s,
                st.up_down,
                st.sleep_min,
                st.audio_offset_ms,
                st.audio_decoder,
                st.audio_passthrough,
                st.match_frame_rate,
            )
        };
        let mut autoplay_changed = false;
        egui::Grid::new("pl")
            .num_columns(2)
            .spacing(vec2(16.0, 12.0))
            .show(ui, |ui| {
                let st = &mut self.s.settings;
                ui.label("Player app");
                if let Some(i) = choice(ui, "player", "Player app", st.player, &PLAYERS) {
                    st.player = i;
                }
                ui.end_row();
                ui.label("User-Agent");
                ask = ask.or(field(
                    ui,
                    &mut st.user_agent,
                    "Default",
                    380.0,
                    false,
                    OskTarget::UserAgent,
                    &t,
                ));
                ui.end_row();
                ui.label("Panels timeout");
                pick_i64(
                    ui,
                    "Panels timeout",
                    &mut st.panel_timeout_s,
                    &PANEL_TIMEOUTS,
                    |s| format!("{} sec", s),
                );
                ui.end_row();
                ui.label("Up / Down buttons");
                if let Some(i) = choice(
                    ui,
                    "updown",
                    "Up / Down buttons",
                    st.up_down,
                    &UP_DOWN_ACTIONS,
                ) {
                    st.up_down = i;
                }
                ui.end_row();
                ui.label("Sleep timer");
                pick_i64(
                    ui,
                    "Sleep timer",
                    &mut st.sleep_min,
                    &SLEEP_MINUTES,
                    sleep_name,
                );
                ui.end_row();
                ui.label("Audio decoder");
                st.audio_decoder = st.audio_decoder.min(AUDIO_DECODERS.len() - 1);
                if let Some(i) = choice(
                    ui,
                    "adec",
                    "Audio decoder",
                    st.audio_decoder,
                    &AUDIO_DECODERS,
                ) {
                    st.audio_decoder = i;
                }
                ui.end_row();
                ui.label("Audio passthrough");
                widgets::switch(ui, &mut st.audio_passthrough, "", &t);
                ui.end_row();
                ui.label("Default sound sync");
                pick_i64(
                    ui,
                    "Default sound sync",
                    &mut st.audio_offset_ms,
                    &AUDIO_OFFSETS,
                    offset_name,
                );
                ui.end_row();
                ui.label("Match frame rate");
                widgets::switch(ui, &mut st.match_frame_rate, "", &t);
                ui.end_row();
                ui.label("Auto-play next episode");
                if widgets::switch(ui, &mut st.autoplay_next, "", &t).changed() {
                    autoplay_changed = true;
                }
                ui.end_row();
                ui.label("Ratings from Wikidata");
                if widgets::switch(ui, &mut st.wikidata_ratings, "", &t).changed() {
                    autoplay_changed = true;
                }
                ui.end_row();
            });
        ui.label(RichText::new("Ratings from Wikidata looks up film and show titles your provider has no rating for on wikidata.org (free, no account).").color(t.faint).size(13.0));
        ui.label(RichText::new("Match frame rate switches the TV to the channel's own rate (often 50 Hz) while you watch, so motion is smooth instead of juddering. Some TVs go black for a second when it switches.").color(t.faint).size(13.0));
        let after = {
            let st = &self.s.settings;
            (
                st.player,
                st.user_agent.clone(),
                st.panel_timeout_s,
                st.up_down,
                st.sleep_min,
                st.audio_offset_ms,
                st.audio_decoder,
                st.audio_passthrough,
                st.match_frame_rate,
            )
        };
        if autoplay_changed {
            self.dirty = true;
        }
        if before != after {
            self.dirty = true;
            if before.4 != after.4 {
                self.arm_sleep();
            }
            if before.5 != after.5
                || before.6 != after.6
                || before.7 != after.7
                || before.8 != after.8
            {
                self.push_audio_prefs();
            }
            if (before.6 != after.6 || before.7 != after.7) && self.playing.is_some() {
                crate::video::restart();
            }
        }
        ui.add_space(16.0);
        section_label(ui, &t, "Connection");
        ui.label(RichText::new("Checks your internet speed and how fast your TV provider answers. About 10 seconds.").color(t.dim).size(13.0));
        ui.add_space(6.0);
        if soft_button(ui, &t, "Test connection").clicked() {
            self.open_speed_test();
        }
        if let Some(k) = ask {
            self.open_osk(k);
        }
    }

    fn set_recordings(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let mut ask = None;
        let st = &mut self.s.settings;
        let before = serde_json::to_string(st).unwrap_or_default();
        egui::Grid::new("rec")
            .num_columns(2)
            .spacing(vec2(16.0, 12.0))
            .show(ui, |ui| {
                ui.label("Recordings folder");
                ask = ask.or(field(
                    ui,
                    &mut st.recordings_dir,
                    "",
                    380.0,
                    false,
                    OskTarget::RecDir,
                    &t,
                ));
                ui.end_row();
                let min = |m: i64| format!("{} min", m);
                ui.label("Start recording before program start");
                pick_i64(
                    ui,
                    "Start recording before program start",
                    &mut st.rec_before_min,
                    &REC_OFFSETS,
                    min,
                );
                ui.end_row();
                ui.label("Stop recording after program end");
                pick_i64(
                    ui,
                    "Stop recording after program end",
                    &mut st.rec_after_min,
                    &REC_OFFSETS,
                    min,
                );
                ui.end_row();
                ui.label("Remind before program start");
                pick_i64(
                    ui,
                    "Remind before program start",
                    &mut st.remind_before_min,
                    &REMIND_BEFORE,
                    min,
                );
                ui.end_row();
                ui.label("Reminder popup timeout");
                pick_i64(
                    ui,
                    "Reminder popup timeout",
                    &mut st.reminder_popup_s,
                    &POPUP_TIMEOUTS,
                    |s| {
                        if s == 0 {
                            "None".into()
                        } else {
                            format!("{} sec", s)
                        }
                    },
                );
                ui.end_row();
            });
        if before != serde_json::to_string(st).unwrap_or_default() {
            self.dirty = true;
        }
        if let Some(k) = ask {
            self.open_osk(k);
        }
    }

    fn set_parental(&mut self, ui: &mut egui::Ui) {
        let mut ask = None;
        let t = self.t;
        let now = ui.input(|i| i.time);
        if self.s.settings.pin.is_empty() {
            ui.label(RichText::new("To set parental controls, create PIN").color(t.dim));
        } else {
            ui.label(
                RichText::new(if self.unlocked {
                    "PIN is set · unlocked for this session"
                } else {
                    "PIN is set · blocked channels need the PIN"
                })
                .color(t.dim),
            );
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ask = ask.or(field(
                ui,
                &mut self.forms.pin_new,
                "New PIN (4 digits)",
                180.0,
                true,
                OskTarget::PinNew,
                &t,
            ));
            if ui
                .button(if self.s.settings.pin.is_empty() {
                    "Create PIN"
                } else {
                    "Change PIN"
                })
                .clicked()
            {
                let p = self.forms.pin_new.trim().to_string();
                if p.len() == PIN_DIGITS && p.chars().all(|c| c.is_ascii_digit()) {
                    self.s.settings.pin = p;
                    self.unlocked = false;
                    self.forms.pin_new.clear();
                    self.dirty = true;
                    self.toast("PIN saved", now);
                } else {
                    self.toast("PIN should be 4 digits", now);
                }
            }
            if !self.s.settings.pin.is_empty() {
                if self.unlocked {
                    if ui.button("Lock now").clicked() {
                        self.unlocked = false;
                        self.unlock_at = None;
                    }
                } else if ui.button("Unlock").clicked() {
                    self.pin = Some((crate::app::PinAction::Unlock, String::new()));
                }
            }
        });
        if !self.s.settings.pin.is_empty() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Don't require PIN after unlocking");
                let st = &mut self.s.settings;
                st.pin_mode = st.pin_mode.min(PIN_MODES.len() - 1);
                if let Some(i) = choice(
                    ui,
                    "pinmode",
                    "Don't require PIN after unlocking",
                    st.pin_mode,
                    &PIN_MODES,
                ) {
                    st.pin_mode = i;
                    self.dirty = true;
                }
            });
        }
        ui.add_space(12.0);
        section_label(ui, &t, "Blocked groups");
        if self.s.blocked_groups.is_empty() {
            ui.label(
                RichText::new("None — hold OK on a group on the TV screen to block it.")
                    .color(t.faint),
            );
        }
        let mut ug = None;
        for g in &self.s.blocked_groups {
            ui.horizontal(|ui| {
                ui.label(g);
                if ui.small_button("Unblock").clicked() {
                    ug = Some(g.clone());
                }
            });
        }
        if let Some(g) = ug {
            self.s.blocked_groups.retain(|x| x != &g);
            self.dirty = true;
        }
        ui.add_space(8.0);
        section_label(ui, &t, "Blocked channels");
        if self.s.blocked.is_empty() {
            ui.label(RichText::new("None — hold OK on a channel to block it.").color(t.faint));
        }
        let mut uc = None;
        for k in &self.s.blocked {
            let name = self
                .lib
                .by_key
                .get(k)
                .map(|i| self.lib.channels[*i].name.clone())
                .unwrap_or_else(|| k.clone());
            ui.horizontal(|ui| {
                ui.label(name);
                if ui.small_button("Unblock").clicked() {
                    uc = Some(k.clone());
                }
            });
        }
        if let Some(k) = uc {
            self.s.blocked.retain(|x| x != &k);
            self.sync_sets();
            self.dirty = true;
        }
        ui.add_space(8.0);
        section_label(ui, &t, "Hidden channels");
        let mut uh = None;
        if self.s.hidden.is_empty() {
            ui.label(RichText::new("None").color(t.faint));
        }
        for k in &self.s.hidden {
            let name = self
                .lib
                .by_key
                .get(k)
                .map(|i| self.lib.channels[*i].name.clone())
                .unwrap_or_else(|| k.clone());
            ui.horizontal(|ui| {
                ui.label(name);
                if ui.small_button("Show").clicked() {
                    uh = Some(k.clone());
                }
            });
        }
        if let Some(k) = uh {
            self.s.hidden.retain(|x| x != &k);
            self.sync_sets();
            self.dirty = true;
        }
        if let Some(k) = ask {
            self.open_osk(k);
        }
    }

    fn set_general(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        self.update_section(ui);
        ui.add_space(16.0);
        let st = &mut self.s.settings;
        egui::Grid::new("gen")
            .num_columns(2)
            .spacing(vec2(16.0, 12.0))
            .show(ui, |ui| {
                ui.label("Recent channel count");
                let mut rc = st.recent_count as i64;
                if pick_i64(ui, "Recent channel count", &mut rc, &RECENT_COUNTS, |n| {
                    n.to_string()
                }) {
                    st.recent_count = rc as usize;
                    self.dirty = true;
                }
                ui.end_row();
            });
        ui.add_space(12.0);
        section_label(ui, &t, "Hidden");
        let (ng, nc) = (self.s.hidden_groups.len(), self.s.hidden.len());
        if ng == 0 && nc == 0 {
            ui.label(
                RichText::new("Nothing hidden. Hold OK on a group or channel to hide it.")
                    .color(t.faint)
                    .size(13.0),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                if ng > 0 && soft_button(ui, &t, &format!("Show hidden groups ({ng})")).clicked() {
                    self.s.hidden_groups.clear();
                    self.version += 1;
                    self.dirty = true;
                    self.toast("Hidden groups shown again", now);
                }
                if nc > 0 && soft_button(ui, &t, &format!("Show hidden channels ({nc})")).clicked()
                {
                    self.s.hidden.clear();
                    self.sync_sets();
                    self.dirty = true;
                    self.toast("Hidden channels shown again", now);
                }
            });
        }
        ui.add_space(12.0);
        // Resets erase things that can't be got back: each needs a second press within 4 s.
        const RESETS: [(&str, &str); 5] = [
            ("Clear recent channels", "History cleared"),
            ("Reset watch time", "Watch time reset"),
            ("Clear continue watching", "Continue watching cleared"),
            ("Clear watched", "Watched marks cleared"),
            ("Clear sound sync", "Sound sync cleared"),
        ];
        section_label(ui, &t, "Reset");
        if self.reset_armed.is_some_and(|(_, until)| now > until) {
            self.reset_armed = None;
        }
        let mut done = None;
        ui.horizontal_wrapped(|ui| {
            for (i, (label, _)) in RESETS.iter().enumerate() {
                let armed = self.reset_armed.is_some_and(|(k, _)| k == i);
                let text = if armed { "Press again to clear" } else { label };
                if soft_button(ui, &t, text).clicked() {
                    if armed {
                        done = Some(i);
                    } else {
                        self.reset_armed = Some((i, now + 4.0));
                    }
                }
            }
        });
        if let Some(i) = done {
            self.reset_armed = None;
            match i {
                0 => {
                    self.s.history.clear();
                    self.version += 1;
                }
                1 => {
                    self.s.watch_seconds.clear();
                    self.version += 1;
                }
                2 => self.s.progress.clear(),
                3 => self.s.watched.clear(),
                _ => {
                    self.s.sync.clear();
                    self.push_audio_prefs();
                }
            }
            self.dirty = true;
            self.toast(RESETS[i].1, now);
        }
        ui.add_space(16.0);
        section_label(ui, &t, "Backup");
        ui.label(
            RichText::new(format!(
                "Your data is stored in {}",
                crate::store::dir().display()
            ))
            .color(t.faint)
            .size(13.0),
        );
        let tail = ui.horizontal(|ui| {
            let backup = soft_button(ui, &t, "Backup data");
            if backup.clicked() {
                let dest = crate::platform::backup_file();
                match serde_json::to_vec_pretty(&self.s).map(|b| std::fs::write(&dest, b)) {
                    Ok(Ok(())) => self.toast(format!("Backup created: {}", dest.display()), now),
                    _ => self.toast("Failed to create backup", now),
                }
            }
            let restore = soft_button(ui, &t, "Restore data");
            if restore.clicked() {
                let src = crate::platform::backup_file();
                match std::fs::read(&src)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<crate::store::Saved>(&b).ok())
                {
                    Some(s) => {
                        // A backup from an older version still uses the old channel keys.
                        self.s = crate::store::migrate(s);
                        self.sync_sets();
                        self.dirty = true;
                        let ctx = ui.ctx().clone();
                        self.reload(&ctx);
                        self.toast("Data restored successfully", now);
                    }
                    None => self.toast(
                        "Put “Lumen TV backup.json” in the app's folder on the TV to restore",
                        now,
                    ),
                }
            }
            [backup, restore]
                .into_iter()
                .find(|b| b.has_focus())
                .map(|b| b.id)
        });
        // Nothing below Backup can take focus: show the Remote control list when it's reached.
        self.nav.page_tail = tail.inner;
        ui.add_space(16.0);
        section_label(ui, &t, "Remote control");
        for (k, d) in [
            ("Arrows", "Move around"),
            ("OK", "Watch / choose"),
            ("Hold OK", "Options: favorite, record, remind, block…"),
            ("Back", "Go back one step"),
            ("Hold Back", "Leave the app"),
        ] {
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width().min(520.0), 30.0), Sense::hover());
            widgets::hints(
                ui.painter(),
                pos2(r.left(), r.center().y),
                egui::Align::Min,
                &format!("{k}  {d}"),
                &t,
            );
        }
        let _ = Rect::NOTHING;
    }

    /// Settings → General. Checks the public GitHub releases and, on the TV, installs the APK.
    fn update_section(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        section_label(ui, &t, "Updates");
        ui.label(
            RichText::new(format!("Lumen TV {}", crate::updater::version_name())).color(t.text),
        );
        ui.label(
            RichText::new("Downloads the latest version from this project's GitHub releases.")
                .color(t.faint)
                .size(13.0),
        );
        ui.add_space(6.0);
        if widgets::switch(
            ui,
            &mut self.s.settings.check_updates_on_start,
            "Check when Lumen TV starts (once a day)",
            &t,
        )
        .changed()
        {
            self.dirty = true;
        }
        ui.add_space(8.0);
        let status = self.update.status.clone();
        match status {
            crate::updater::Status::Checking => {
                ui.label(RichText::new("Checking GitHub…").color(t.dim));
                ui.ctx().request_repaint();
            }
            crate::updater::Status::Current => {
                ui.label(RichText::new("You're on the latest version.").color(t.dim));
                if soft_button(ui, &t, "Check again").clicked() {
                    self.update.check(ui.ctx());
                }
            }
            crate::updater::Status::Available {
                version,
                bytes,
                notes,
                ..
            } => {
                let size = if bytes == 0 {
                    String::new()
                } else {
                    format!(" ({:.1} MB)", bytes as f64 / 1_048_576.0)
                };
                ui.label(
                    RichText::new(format!("Version {version} is available{size}."))
                        .color(t.p.accent_light),
                );
                if !notes.is_empty() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("What's new")
                            .color(t.text)
                            .strong()
                            .size(13.0),
                    );
                    ui.label(RichText::new(notes).color(t.dim).size(13.0));
                    ui.add_space(6.0);
                }
                if crate::platform::installs_here() {
                    if accent_button(ui, &t, "Download and install").clicked() {
                        self.update.download(ui.ctx());
                    }
                } else {
                    ui.label(RichText::new("On the TV, Download and install saves it and Android asks you to confirm.").color(t.dim).size(13.0));
                }
            }
            crate::updater::Status::Downloading { got, total, .. } => {
                let frac = if total == 0 {
                    0.0
                } else {
                    (got as f32 / total as f32).clamp(0.0, 1.0)
                };
                let (bar, _) = ui.allocate_exact_size(
                    vec2(ui.available_width().min(360.0), 6.0),
                    Sense::hover(),
                );
                widgets::progress(ui.painter(), bar, frac, &t);
                ui.label(
                    RichText::new(format!(
                        "Downloading {:.1} MB / {:.1} MB",
                        got as f64 / 1_048_576.0,
                        total as f64 / 1_048_576.0
                    ))
                    .color(t.dim)
                    .size(13.0),
                );
                ui.ctx().request_repaint();
            }
            crate::updater::Status::Installing => {
                ui.label(
                    RichText::new("Confirm the install on the TV to finish.")
                        .color(t.p.accent_light),
                );
            }
            crate::updater::Status::Installed => {
                ui.label(
                    RichText::new(
                        "Update installed. Open Lumen TV again if the TV does not reopen it.",
                    )
                    .color(t.p.accent_light),
                );
            }
            crate::updater::Status::Failed(msg) => {
                ui.label(RichText::new(msg).color(Color32::from_rgb(255, 179, 171)));
                if soft_button(ui, &t, "Try again").clicked() {
                    self.update.check(ui.ctx());
                }
            }
            crate::updater::Status::Idle => {
                if accent_button(ui, &t, "Check for updates").clicked() {
                    self.update.check(ui.ctx());
                }
            }
        }
    }
}

#[cfg(test)]
mod recording_ui_tests {
    use super::App;
    use crate::store::RecState;

    #[test]
    fn a_failed_recording_with_video_can_still_be_played() {
        assert!(App::can_play_recording(&RecState::Done, 100));
        assert!(App::can_play_recording(
            &RecState::Failed("Stopped at 8 GB; the file can be played".into()),
            8 << 30
        ));
        assert!(!App::can_play_recording(
            &RecState::Failed("The channel sent no video".into()),
            0
        ));
        assert!(!App::can_play_recording(&RecState::Scheduled, 0));
        assert!(!App::can_play_recording(&RecState::Cancelled, 10));
    }
}
