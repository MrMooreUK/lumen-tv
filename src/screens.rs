//! Live TV, TV guide, movies & shows, search screens.

use crate::app::{App, Cat, Screen, SearchTitle, day_label, hm};
use crate::m3u;
use crate::model::{Kind, initials};
use crate::nav::Zone;
use crate::theme::{self, INFO_CHANNEL_TEXT, INFO_DESC_TEXT, INFO_TITLE_TEXT, alpha};
use crate::widgets::{self, Icon};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2,
};
use std::rc::Rc;

// MECHANICS.md "TV guide geometry". Row height, logo, text and time-line sizes come from
// theme::GUIDE_LOOK (TvGuideAppearance per font level, p056.C2310.m5150).
pub const GUIDE_CHANNEL_W: f32 = 270.0; // dimen 0x7f070057
pub const GUIDE_NUMBER_SIZE: f32 = 24.0; // layout res/2egdl6ep.xml
pub const GUIDE_NUMBER_MIN_W: f32 = 30.0; // layout res/2egdl6ep.xml
pub const GUIDE_DIVIDER: f32 = 1.0; // dimen 0x7f070099
pub const GUIDE_HALF_HOUR_W: f32 = 230.0; // estimated (guide grid code is encrypted)

/// Guide toolbar, remote order. Index 0 is the category chips. Drawn right to left so
/// index 1 sits on the left of the cluster and Right walks toward Later.
pub const GUIDE_TIME: [(usize, &str); 4] = [
    (1, "‹ Earlier"),
    (2, "Now"),
    (3, "Later ›"),
    (4, "Next day ›"),
];

/// Movies / TV Shows categories panel: open, and folded while browsing the posters.
const CATS_W: f32 = 210.0;
const CATS_SLIM_W: f32 = 44.0;

pub fn card(p: &egui::Painter, r: Rect, t: &theme::Ui) {
    if t.aurora {
        return crate::aurora::glass(p, r, 20);
    }
    let rad = CornerRadius::same(theme::RADIUS_CARD);
    p.rect_filled(r, rad, alpha(t.card, 200));
    p.rect_stroke(r, rad, Stroke::new(1.0, t.line), StrokeKind::Inside);
}

/// The main action of a screen. At rest it is a tinted outline; it fills with the accent only
/// while it has focus (or the pointer), so it never competes with the row the remote is on.
pub fn accent_button(ui: &mut egui::Ui, t: &theme::Ui, text: &str) -> egui::Response {
    accent_button_focus(ui, t, text, false)
}

/// `accent_button` for screens whose focus is kept by the app (`focused`) rather than egui.
pub fn accent_button_focus(
    ui: &mut egui::Ui,
    t: &theme::Ui,
    text: &str,
    focused: bool,
) -> egui::Response {
    // Tinted fill only at rest: an accent outline read as a second focus ring.
    icon_button(
        ui,
        t,
        text,
        focused,
        alpha(t.p.accent, 48),
        Stroke::NONE,
        vec2(96.0, theme::CONTROL_H),
        t.p.accent_light,
        Some(t.p.accent),
    )
}

pub fn soft_button(ui: &mut egui::Ui, t: &theme::Ui, text: &str) -> egui::Response {
    icon_button(
        ui,
        t,
        text,
        false,
        alpha(Color32::WHITE, 16),
        Stroke::new(1.0, t.line),
        vec2(0.0, theme::CONTROL_H),
        t.text,
        None,
    )
}

/// A button with the label's icon (`widgets::button_icon`) before the text. With `lit_fill`, it
/// fills with that colour and turns white while focused or under the pointer.
#[allow(clippy::too_many_arguments)]
fn icon_button(
    ui: &mut egui::Ui,
    t: &theme::Ui,
    text: &str,
    focused: bool,
    fill: Color32,
    stroke: Stroke,
    min: egui::Vec2,
    col: Color32,
    lit_fill: Option<Color32>,
) -> egui::Response {
    let font = if lit_fill.is_some() {
        t.font_medium(15.0)
    } else {
        t.font(15.0)
    };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, col);
    let icon = widgets::button_icon(text);
    let (icon_id, text_id) = (egui::IdSalt::new("btn-icon"), egui::IdSalt::new("btn-text"));
    let text_atom = egui::Atom::custom(text_id, galley.size());
    let button = match icon {
        Some(_) => egui::Button::new((
            egui::Atom::custom(icon_id, vec2(widgets::BUTTON_ICON, widgets::BUTTON_ICON)),
            text_atom,
        )),
        None => egui::Button::new(text_atom),
    };
    // Slightly tighter sides than a plain button, so the icon doesn't push a row of three onto two lines.
    // Set on this ui and put back (a child scope would stop a wrapping row from moving the
    // button to the next line).
    let pad = ui.spacing().button_padding.x;
    if icon.is_some() {
        ui.spacing_mut().button_padding.x = 10.0;
    }
    // egui reserves a minimum width without stretching the frame to it, which left a gap after
    // short buttons; with an icon the button is wide enough anyway.
    let min = if icon.is_some() {
        vec2(0.0, min.y)
    } else {
        min
    };
    let radius = CornerRadius::same(if t.aurora { 18 } else { theme::RADIUS_CONTROL });
    let out = button
        .fill(fill)
        .stroke(stroke)
        .corner_radius(radius)
        .min_size(min)
        .gap(widgets::BUTTON_ICON_GAP)
        .atom_ui(ui);
    ui.spacing_mut().button_padding.x = pad;
    let r = out.response.clone();
    let lit = lit_fill.is_some() && (focused || r.has_focus() || r.hovered());
    let p = ui.painter();
    let col = if t.aurora && lit_fill.is_some() {
        let k = ui
            .ctx()
            .animate_bool_with_time(r.id.with("press"), lit, 0.13);
        p.rect_filled(
            r.rect,
            radius,
            theme::mix(Color32::from_rgb(47, 104, 215), Color32::WHITE, k),
        );
        theme::mix(Color32::WHITE, crate::aurora::INK, k)
    } else if let (true, Some(f)) = (lit, lit_fill) {
        p.rect_filled(r.rect, radius, f);
        Color32::WHITE
    } else {
        col
    };
    if let (Some(ic), Some(ir)) = (icon, out.rect(icon_id)) {
        t.icon(p, ir.center(), widgets::BUTTON_ICON, ic, col);
    }
    if let Some(tr) = out.rect(text_id) {
        p.galley_with_override_text_color(tr.min, galley, col);
    }
    r
}

pub fn section_label(ui: &mut egui::Ui, t: &theme::Ui, text: &str) {
    if t.aurora {
        ui.label(RichText::new(text).font(t.font_medium(15.0)).color(t.dim));
        return;
    }
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.0 * t.scale)
            .color(t.faint)
            .strong(),
    );
}

/// Centred explanation. No button: the next step lives on another screen.
pub fn empty_state(ui: &mut egui::Ui, t: &theme::Ui, icon: Icon, title: &str, hint: &str) {
    ui.add_space(36.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
        if t.aurora {
            crate::aurora::glass(ui.painter(), r, 14);
        }
        t.icon(
            ui.painter(),
            r.center(),
            28.0,
            icon,
            if t.aurora { t.p.accent_light } else { t.dim },
        );
        ui.add_space(theme::SPACE_XS);
        ui.label(RichText::new(title).size(17.0 * t.scale).color(t.text));
        ui.add_space(4.0);
        ui.label(RichText::new(hint).color(t.dim));
    });
}

impl App {
    /// Screen title, then the meta line under it. Returns the body rect below both.
    pub fn header(&self, ui: &mut egui::Ui, area: Rect, title: &str, sub: &str) -> Rect {
        let t = self.t;
        let p = ui.painter();
        if t.aurora && self.loading.is_none() {
            let font = egui::FontId::new(31.0 * t.scale.min(1.2), theme::bold());
            let y = area.top() + 23.0;
            let title = p.text(
                pos2(area.left() + 2.0, y),
                Align2::LEFT_CENTER,
                title,
                font,
                t.text,
            );
            let mut right = area.right() - 6.0;
            if self.s.settings.show_clock {
                let time = p.text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    hm(self.now),
                    t.font(17.0),
                    t.text,
                );
                right = time.left() - 20.0;
            }
            if !sub.is_empty() && right > title.right() + 40.0 {
                let g = widgets::fit(p, sub, t.font(13.0), t.dim, right - title.right() - 18.0);
                p.galley(
                    pos2(title.right() + 16.0, title.bottom() - g.size().y - 4.0),
                    g,
                    t.dim,
                );
            }
            return Rect::from_min_max(area.min + vec2(0.0, 56.0), area.max);
        }
        let reserve = if self.loading.is_some() { 220.0 } else { 0.0 };
        let title_w = (area.width() - reserve - 8.0).max(40.0);
        let g = widgets::fit(p, title, t.font(26.0), t.text, title_w);
        p.galley(area.left_top() + vec2(2.0, 0.0), g.clone(), t.text);
        let mut bottom = area.top() + g.size().y;
        if !sub.is_empty() {
            let sub_w = (area.width() - 8.0).max(40.0);
            let gs = widgets::fit(p, sub, t.font(13.0), t.dim, sub_w);
            p.galley(pos2(area.left() + 2.0, bottom + 4.0), gs.clone(), t.dim);
            bottom += 4.0 + gs.size().y;
        }
        if let Some(l) = &self.loading {
            let g = p.layout_no_wrap(l.clone(), t.font(12.0), t.text);
            let w = g.size().x + 40.0;
            let r = Rect::from_min_size(pos2(area.right() - w, area.top() + 2.0), vec2(w, 28.0));
            p.rect_filled(r, CornerRadius::same(theme::RADIUS_CONTROL), t.sel);
            let tt = ui.input(|i| i.time) as f32;
            let c = pos2(r.left() + 16.0, r.center().y);
            for k in 0..3 {
                let a = tt * 5.0 + k as f32 * 2.1;
                p.circle_filled(c + vec2(a.cos(), a.sin()) * 5.0, 1.8, t.p.accent_light);
            }
            p.galley(
                pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0),
                g,
                t.text,
            );
        }
        Rect::from_min_max(pos2(area.left(), bottom + theme::SPACE_SM), area.max)
    }

    // ------------------------------------------------------------------ TV

    pub fn tv(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let area = ui.max_rect();
        let list = self.cat_list(self.cat);
        if self.s.playlists.is_empty() {
            return self.welcome(ui);
        }
        let np = self.s.playlists.iter().filter(|p| p.enabled).count();
        let sub = format!(
            "{} channel{} · {} playlist{}",
            self.lib.live.len(),
            if self.lib.live.len() == 1 { "" } else { "s" },
            np,
            if np == 1 { "" } else { "s" }
        );
        let body = self.header(ui, area, "Live TV", &sub);
        let ring = self.nav.show_focus();
        let z = self.nav.zone;
        // On a TV-sized screen (960 points wide) three columns are too tight: while choosing a
        // group the details hide; while choosing a channel the groups hide.
        let compact = body.width() < (if t.aurora { 1080.0 } else { 1000.0 }) && ring;
        let (show_groups, show_detail) = if compact {
            (
                z == Zone::Groups || z == Zone::Rail,
                z != Zone::Groups && z != Zone::Rail,
            )
        } else {
            (true, true)
        };
        let gw = if show_groups { 230.0 } else { 0.0 };
        let dw = if show_detail {
            (body.width() * 0.34).clamp(
                if t.aurora {
                    346.0
                } else if compact {
                    310.0
                } else {
                    330.0
                },
                460.0,
            )
        } else {
            0.0
        };
        let gr = Rect::from_min_size(body.min, vec2(gw, body.height()));
        let dr = Rect::from_min_max(pos2(body.right() - dw, body.top()), body.max);
        let lr = Rect::from_min_max(
            pos2(
                if show_groups {
                    gr.right() + 16.0
                } else {
                    body.left()
                },
                body.top(),
            ),
            pos2(
                if show_detail {
                    dr.left() - 16.0
                } else {
                    body.right()
                },
                body.bottom(),
            ),
        );
        let p = ui.painter().clone();
        if show_groups {
            card(&p, gr, &t);
        }
        card(&p, lr, &t);
        if show_detail {
            card(&p, dr, &t);
        }

        // Groups.
        let moving_cat = self.moving == Some(crate::app::Moving::Cat);
        let cats: Vec<(Cat, String, usize, Option<Icon>)> = self
            .tv_cats()
            .into_iter()
            .map(|c| {
                let icon = match c {
                    Cat::All => Some(Icon::Tv),
                    Cat::Favorites | Cat::List(_) => Some(Icon::Star),
                    Cat::History => Some(Icon::History),
                    Cat::Group(_) => None,
                };
                (c, self.cat_name(c), self.cat_count(c), icon)
            })
            .collect();
        if show_groups {
            ui.scope_builder(egui::UiBuilder::new().max_rect(gr.shrink(10.0)), |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    section_label(ui, &t, "Groups");
                });
                let out = egui::ScrollArea::vertical()
                    .id_salt("groups")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        widgets::rail_gutter(ui);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (cat, name, n, ic) in &cats {
                            let sel = self.cat == *cat;
                            let (resp, r) = widgets::row_mark(
                                ui,
                                t.look.group_row_h + 2.0,
                                widgets::Mark::of(sel, z == Zone::Groups),
                                &t,
                            );
                            let p = ui.painter();
                            let mut x = r.left() + 12.0;
                            if let Some(ic) = ic {
                                t.icon(
                                    p,
                                    pos2(x + 7.0, r.center().y),
                                    14.0,
                                    *ic,
                                    if sel { t.p.accent_light } else { t.dim },
                                );
                                x += 24.0;
                            }
                            let cnt = n.to_string();
                            let cg = p.layout_no_wrap(cnt, t.font(11.5), t.faint);
                            let g = widgets::fit(
                                p,
                                name,
                                egui::FontId::proportional(t.look.group_text - 2.0),
                                if sel { Color32::WHITE } else { t.text },
                                r.right() - x - cg.size().x - 20.0,
                            );
                            p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, t.text);
                            p.galley(
                                pos2(
                                    r.right() - 10.0 - cg.size().x,
                                    r.center().y - cg.size().y / 2.0,
                                ),
                                cg,
                                t.faint,
                            );
                            if sel && moving_cat {
                                // Being moved: a bright outline and arrows.
                                p.rect_stroke(
                                    r,
                                    CornerRadius::same(8),
                                    Stroke::new(2.5, t.p.accent_light),
                                    StrokeKind::Inside,
                                );
                                widgets::move_arrows(
                                    p,
                                    pos2(r.right() - 16.0, r.center().y),
                                    t.p.accent_light,
                                );
                            } else if sel && ring && z == Zone::Groups {
                                widgets::focus_ring(p, r, 8.0, &t);
                                if !ui.clip_rect().contains_rect(r) {
                                    ui.scroll_to_rect(r, None);
                                }
                            }
                            if resp.clicked() {
                                self.cat = *cat;
                                self.scroll_to_sel = true;
                                self.nav.zone = Zone::Groups;
                            }
                        }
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

        // Channel list.
        let row_h = if t.aurora {
            61.0 + (t.scale - 1.0).max(0.0) * 37.0
        } else {
            66.0
        };
        let sel_pos = self.sel.and_then(|s| list.iter().position(|x| *x == s));
        let mut play: Option<usize> = None;
        let ts = self.now;
        ui.scope_builder(egui::UiBuilder::new().max_rect(lr.shrink(10.0)), |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                section_label(
                    ui,
                    &t,
                    &format!("{} · {}", self.cat_name(self.cat), list.len()),
                );
            });
            if list.is_empty() {
                let (head, hint) = empty_list_text(
                    self.cat,
                    self.loading.as_deref(),
                    &self.errors,
                    self.lib.live.is_empty(),
                );
                let icon = if self.cat == Cat::Favorites {
                    Icon::Star
                } else {
                    Icon::Tv
                };
                empty_state(ui, &t, icon, &head, &hint);
                return;
            }
            ui.spacing_mut().item_spacing.y = 2.0;
            let mut sa = egui::ScrollArea::vertical()
                .id_salt(("chlist", self.cat))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false]);
            if let Some(o) = self.pending_offset.take() {
                sa = sa.vertical_scroll_offset(o);
            }
            let out = sa.show_rows(ui, row_h, list.len(), |ui, range| {
                widgets::rail_gutter(ui);
                for idx in range.clone() {
                    let ci = list[idx];
                    let selected = self.sel == Some(ci);
                    let (resp, r) = widgets::row_mark(
                        ui,
                        row_h,
                        widgets::Mark::of(selected, z == Zone::Channels),
                        &t,
                    );
                    if selected && self.scroll_to_sel {
                        ui.scroll_to_rect(r, None);
                        self.scroll_to_sel = false;
                    }
                    let c = &self.lib.channels[ci];
                    let p = ui.painter();
                    let mut x = r.left() + 10.0;
                    if self.s.settings.show_numbers {
                        p.text(
                            pos2(x + 30.0, r.center().y),
                            Align2::RIGHT_CENTER,
                            c.number.to_string(),
                            t.font(15.0),
                            t.faint,
                        );
                        x += 42.0;
                    }
                    // Channel row as the original's list row, classes3.dex C3342: logo = guide logo × 1.1,
                    // name = channel text, programme = programme-title text, times = description text.
                    let (lw, lh) = (
                        (t.look.logo_w as f64 * 1.1).round() as f32,
                        (t.look.logo_h as f64 * 1.1).round() as f32,
                    );
                    let lr = Rect::from_min_size(pos2(x, r.center().y - lh / 2.0), vec2(lw, lh));
                    t.logo(
                        p,
                        lr,
                        self.art.get(c.logo.as_deref()),
                        c.hue,
                        &initials(&c.name),
                        15.0,
                        9,
                    );
                    x += lw + 14.0;
                    let right_w = if t.aurora {
                        96.0 * t.scale.max(1.0)
                    } else {
                        92.0
                    };
                    let badge_space = if t.aurora {
                        18.0 * (usize::from(self.fav.contains(&c.key))
                            + usize::from(
                                self.blocked.contains(&c.key)
                                    || self.s.blocked_groups.contains(&c.group),
                            )) as f32
                    } else {
                        0.0
                    };
                    let tw = r.right() - x - right_w - 10.0 - badge_space;
                    let prog = self.lib.program_at(ci, ts);
                    let name_col = if selected { Color32::WHITE } else { t.text };
                    let font = if t.aurora {
                        t.font_medium(15.0)
                    } else {
                        egui::FontId::proportional(t.look.channel_text + 1.0)
                    };
                    let g = widgets::fit(p, &c.name, font, name_col, tw);
                    p.galley(
                        pos2(x, r.top() + if t.aurora { 10.0 } else { 12.0 }),
                        g,
                        name_col,
                    );
                    let ptitle = prog.map(|p| p.title.as_str()).unwrap_or("No information");
                    let g2 = widgets::fit(
                        p,
                        ptitle,
                        egui::FontId::proportional(t.look.program_title_text - 2.0),
                        t.dim,
                        tw,
                    );
                    p.galley(
                        pos2(x, r.top() + row_h - if t.aurora { 30.0 } else { 32.0 }),
                        g2,
                        t.dim,
                    );
                    let rx = r.right() - right_w;
                    if let Some(pr) = prog {
                        p.text(
                            pos2(r.right() - 12.0, r.top() + 20.0),
                            Align2::RIGHT_CENTER,
                            format!("{} – {}", hm(pr.start), hm(pr.stop)),
                            egui::FontId::proportional(t.look.program_desc_text - 1.0),
                            t.faint,
                        );
                        if self.s.settings.show_progress {
                            let f = (ts - pr.start) as f32 / (pr.stop - pr.start).max(1) as f32;
                            widgets::progress(
                                p,
                                Rect::from_min_size(
                                    pos2(rx + 6.0, r.top() + 38.0),
                                    vec2(right_w - 18.0, 4.0),
                                ),
                                f,
                                &t,
                            );
                        }
                    }
                    let mut bx = rx - 4.0;
                    if self.fav.contains(&c.key) {
                        t.icon(
                            p,
                            pos2(bx - 6.0, r.top() + 20.0),
                            12.0,
                            Icon::Star,
                            t.p.accent_light,
                        );
                        bx -= 18.0;
                    }
                    if self.blocked.contains(&c.key) || self.s.blocked_groups.contains(&c.group) {
                        t.icon(p, pos2(bx - 6.0, r.top() + 20.0), 11.0, Icon::Lock, t.faint);
                    }
                    if selected && self.moving == Some(crate::app::Moving::Channel) {
                        p.rect_stroke(
                            r,
                            CornerRadius::same(8),
                            Stroke::new(2.5, t.p.accent_light),
                            StrokeKind::Inside,
                        );
                        widgets::move_arrows(
                            p,
                            pos2(r.right() - 18.0, r.center().y),
                            t.p.accent_light,
                        );
                    } else if selected && ring && z == Zone::Channels {
                        widgets::focus_ring(p, r, 8.0, &t);
                    }
                    if resp.clicked() {
                        if self.sel == Some(ci) {
                            play = Some(ci);
                        }
                        self.sel = Some(ci);
                        self.nav.zone = Zone::Channels;
                    }
                }
                range
            });
            // Selected row is outside the drawn range: jump there next frame.
            if self.scroll_to_sel {
                if let Some(pos) = sel_pos {
                    if !out.inner.contains(&pos) {
                        let step = row_h + 2.0;
                        self.pending_offset =
                            Some((pos as f32 * step - out.inner_rect.height() / 2.0).max(0.0));
                        ui.ctx().request_repaint();
                    } else {
                        self.scroll_to_sel = false;
                    }
                } else {
                    self.scroll_to_sel = false;
                }
            }
            let place = (z == Zone::Channels)
                .then(|| sel_pos.map(|p| format!("{} of {}", p + 1, list.len())))
                .flatten();
            widgets::scroll_rail(
                ui.painter(),
                out.inner_rect,
                out.content_size.y,
                out.state.clamped_offset().y,
                &t,
                place.as_deref(),
            );
        });
        if let Some(i) = play {
            self.sel = Some(i);
            self.preview_or_watch(i, now);
        }
        // While browsing other channels or groups, keep consuming the active preview's frames
        // even when its picture is off-screen. This also lets a pending preview open.
        if self.playing.as_ref().is_some_and(|p| {
            p.mini
                && (!show_detail || p.channel != self.sel)
                && p.fail.is_none()
                && !p.link_wait
                && p.status.needs_surface()
        }) {
            p.add(crate::video::drain_callback(body));
        }
        // Detail panel.
        if show_detail {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(dr.shrink(if compact { 12.0 } else { 16.0 })),
                |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(dr.shrink(2.0)));
                    self.detail(ui)
                },
            );
        }
    }

    /// First launch (no playlist yet): add one from the phone (QR code) or with the remote.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let area = ui.max_rect();
        let w = area.width().min(760.0);
        let height = if self.phone_link_ready(ui.ctx()) {
            400.0
        } else {
            300.0
        };
        let h = (height + (t.scale - 1.0).max(0.0) * 130.0).min(area.height() - 20.0);
        let card_r = Rect::from_center_size(area.center(), vec2(w, h));
        card(ui.painter(), card_r, &t);
        let ring = self.nav.show_focus() && matches!(self.nav.zone, Zone::Groups | Zone::Channels);
        ui.scope_builder(egui::UiBuilder::new().max_rect(card_r.shrink2(vec2(32.0, 26.0))), |ui| {
            let (brand, _) = ui.allocate_exact_size(vec2(194.0, 40.0), Sense::hover());
            crate::brand::wordmark(ui.painter(), brand.center(), brand.width());
            ui.label(RichText::new("Add your provider’s playlist to get started. Lumen TV doesn’t include channels.").color(t.dim));
            ui.add_space(16.0);
            self.phone_card(ui);
            ui.add_space(16.0);
            let r = accent_button(ui, &t, "Add with the remote instead");
            if ring {
                widgets::focus_ring(ui.painter(), r.rect, if t.aurora { 18.0 } else { 10.0 }, &t);
            }
            if r.clicked() {
                self.open_add_playlist();
            }
        });
    }

    /// Settings → Playlists, ready to type with the remote.
    pub fn open_add_playlist(&mut self) {
        self.go_screen(Screen::Settings);
        self.settings_tab = 1; // Playlists
        self.nav.zone = Zone::Page;
        self.nav.seed_page = true;
        self.nav.page_last = None;
    }

    fn detail(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let Some(ci) = self.sel.filter(|i| *i < self.lib.channels.len()) else {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("Select a channel").color(t.dim)));
            return;
        };
        let c = self.lib.channels[ci].clone();
        let w = ui.available_width();
        // On a 1080p TV (960 x 540 points) a full 16:9 preview leaves no room for "Up next".
        let short = ui.available_height() < 520.0;
        let ph = (w * 9.0 / 16.0).min((ui.available_height() * 0.30).max(110.0));
        let (pr, resp) = ui.allocate_exact_size(vec2(w, ph), Sense::click());
        let p = ui.painter().clone();
        let a = theme::hue_color(c.hue, 0.5, 0.5);
        let b = theme::hue_color(c.hue + 0.1, 0.6, 0.16);
        widgets::gradient_rounded(
            &p,
            pr,
            14.0,
            a,
            theme::mix(a, b, 0.6),
            theme::mix(a, b, 0.5),
            b,
        );
        // Bottom scrim for the caption, then a centred channel logo.
        widgets::gradient_rounded(
            &p,
            Rect::from_min_max(pos2(pr.left(), pr.center().y), pr.max),
            14.0,
            alpha(Color32::BLACK, 0),
            alpha(Color32::BLACK, 0),
            alpha(Color32::BLACK, 150),
            alpha(Color32::BLACK, 150),
        );
        // This channel playing in the preview: the picture replaces the logo.
        let preview = self
            .playing
            .as_ref()
            .filter(|p| p.mini && p.channel == Some(ci))
            .map(|p| (p.status, p.buffer_since, p.fail.clone(), p.link_wait));
        let hov = resp.hovered();
        if let Some((st, since, fail, link_wait)) = preview {
            p.rect_filled(pr, CornerRadius::same(14), Color32::BLACK);
            // The callback opens a pending stream. Schedule it even before the first frame.
            if fail.is_none() && !link_wait && st.needs_surface() {
                p.add(crate::video::callback(crate::video::fit(
                    pr, st.width, st.height,
                )));
            }
            let note = if let Some(f) = fail {
                Some(f)
            } else if st.state == crate::video::State::Error {
                Some(st.error_text())
            } else if st.state == crate::video::State::Ended {
                Some("Stream ended".into())
            } else if st.retries > 0 && !st.has_frame {
                Some(format!("Reconnecting… (try {})", st.retries))
            } else if link_wait || st.state == crate::video::State::Loading {
                Some("Connecting…".into())
            } else if !st.has_frame {
                Some("Waiting for picture…".into())
            } else if since.is_some_and(|s| now - s > 0.6) {
                Some("Buffering…".into())
            } else {
                None
            };
            if let Some(n) = note {
                let g =
                    widgets::fit_rows(&p, &n, t.font(14.0), Color32::WHITE, pr.width() - 40.0, 3);
                p.galley(pr.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            let hint = if self.nav.zone == Zone::Channels {
                "OK  Full screen"
            } else {
                "Full screen"
            };
            let hw = p
                .layout_no_wrap(hint.to_string(), t.font(10.5), Color32::WHITE)
                .size()
                .x
                + 12.0;
            widgets::chip(
                &p,
                pos2(pr.right() - 12.0 - hw, pr.top() + 12.0),
                hint,
                alpha(Color32::BLACK, 150),
                Color32::WHITE,
                &t,
            );
        } else {
            if t.aurora {
                crate::aurora::ribbons(&p, pr, c.hue);
            }
            let logo_w = if t.aurora {
                (ph * 0.66).min(w * 0.3)
            } else {
                w * 0.3
            };
            let logo = Rect::from_center_size(
                pr.center() - vec2(0.0, 14.0),
                vec2(logo_w, logo_w * 2.0 / 3.0),
            );
            p.rect_filled(
                logo.translate(vec2(0.0, 6.0)),
                CornerRadius::same(14),
                alpha(Color32::BLACK, 60),
            );
            t.logo(
                &p,
                logo,
                self.art.get(c.logo.as_deref()),
                c.hue + 0.02,
                &initials(&c.name),
                30.0,
                14,
            );
            let pc = pos2(
                pr.right() - 40.0,
                if t.aurora {
                    pr.center().y - 4.0
                } else {
                    pr.bottom() - 40.0
                },
            );
            p.circle_filled(
                pc,
                if hov { 25.0 } else { 22.0 },
                if hov {
                    t.p.accent
                } else {
                    alpha(Color32::WHITE, 40)
                },
            );
            t.icon(&p, pc + vec2(2.0, 0.0), 20.0, Icon::Play, Color32::WHITE);
        }
        widgets::chip(
            &p,
            pr.left_top() + vec2(12.0, 12.0),
            "LIVE",
            Color32::from_rgb(229, 57, 53),
            Color32::WHITE,
            &t,
        );
        if c.catchup.is_some() {
            widgets::chip(
                &p,
                pr.left_top() + vec2(62.0, 12.0),
                "CATCH-UP",
                alpha(Color32::BLACK, 120),
                Color32::WHITE,
                &t,
            );
        }
        let caption = format!("{}  {}", c.number, c.name);
        if t.aurora {
            let g = widgets::fit(&p, &caption, t.font_medium(15.0), Color32::WHITE, w - 32.0);
            p.galley(
                pos2(pr.left() + 16.0, pr.bottom() - g.size().y - 10.0),
                g,
                Color32::WHITE,
            );
        } else {
            p.text(
                pos2(pr.left() + 16.0, pr.bottom() - 16.0),
                Align2::LEFT_BOTTOM,
                caption,
                egui::FontId::proportional(INFO_CHANNEL_TEXT[t.level] + 1.0),
                Color32::WHITE,
            );
        }
        if resp.clicked() {
            self.play(ci, now);
        }
        ui.add_space(14.0);
        let prog = self.lib.program_at(ci, self.now).cloned();
        match &prog {
            Some(pg) => {
                if t.aurora {
                    let g = widgets::fit(
                        ui.painter(),
                        &pg.title,
                        t.font(20.0),
                        t.text,
                        ui.available_width(),
                    );
                    let (row, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(row.min, g, t.text);
                } else {
                    ui.label(
                        RichText::new(&pg.title)
                            .size(INFO_TITLE_TEXT[t.level] + 1.0)
                            .strong()
                            .color(t.text),
                    );
                }
                let left = ((pg.stop - self.now + 59) / 60).max(0);
                let timing = format!(
                    "{} – {}  ·  {} min left{}",
                    hm(pg.start),
                    hm(pg.stop),
                    left,
                    if pg.category.is_empty() {
                        String::new()
                    } else {
                        format!("  ·  {}", pg.category)
                    }
                );
                if t.aurora {
                    let g = widgets::fit(
                        ui.painter(),
                        &timing,
                        t.font(15.0),
                        t.dim,
                        ui.available_width(),
                    );
                    let (row, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(row.min, g, t.dim);
                } else {
                    ui.label(RichText::new(timing).color(t.dim));
                }
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                widgets::progress(
                    ui.painter(),
                    r.shrink2(vec2(0.0, 1.0)),
                    (self.now - pg.start) as f32 / (pg.stop - pg.start).max(1) as f32,
                    &t,
                );
                if !pg.desc.is_empty() {
                    ui.add_space(4.0);
                    let g = widgets::fit_rows(
                        ui.painter(),
                        &pg.desc,
                        egui::FontId::proportional(INFO_DESC_TEXT[t.level] - 1.0),
                        t.dim,
                        ui.available_width(),
                        if short { 2 } else { 3 },
                    );
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, t.dim);
                }
            }
            None => {
                ui.label(RichText::new(&c.name).size(19.0 * t.scale).strong());
                ui.label(RichText::new("No information").color(t.dim));
            }
        }
        ui.add_space(10.0);
        // Buttons in remote order: Watch, Favorite, Record, (Watch from start).
        let ring = self.nav.show_focus();
        let az = self.nav.zone == Zone::Actions;
        let fire = self.nav.fire;
        let from_start = prog.is_some() && c.catchup.is_some();
        self.nav.counts[0] = if from_start { 4 } else { 3 };
        let mut hit: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            let isfav = self.fav.contains(&c.key);
            let rec = self.recording_at(ci, self.now).is_some();
            let mut labels = vec![
                "Watch",
                if isfav { "Favorited" } else { "Favorite" },
                if rec { "Stop recording" } else { "Record" },
            ];
            if from_start {
                labels.push("From start");
            }
            for (k, l) in labels.iter().enumerate() {
                let here = ring && az && self.nav.idx == k;
                let r = if k == 0 {
                    accent_button_focus(ui, &t, l, here)
                } else {
                    soft_button(ui, &t, l)
                };
                if here {
                    widgets::focus_ring(ui.painter(), r.rect, 6.0, &t);
                }
                if r.clicked() || fire == Some((Zone::Actions, k)) {
                    hit = Some(k);
                }
            }
        });
        match hit {
            Some(0) => self.play(ci, now),
            Some(1) => self.toggle_fav(ci, now),
            Some(2) => {
                let (stop, title) = prog
                    .as_ref()
                    .map(|p| (p.stop, p.title.clone()))
                    .unwrap_or((self.now + 3600, c.name.clone()));
                self.schedule_recording(ci, self.now, stop, &title, now);
            }
            Some(3) => {
                if let Some(pg) = &prog {
                    if let Some(u) = m3u::catchup_url(&c, pg.start, pg.stop, self.now) {
                        self.play_url(
                            &u,
                            &format!("{} – {}", c.name, pg.title),
                            c.user_agent.clone(),
                            now,
                        );
                    }
                }
            }
            _ => {}
        }
        ui.add_space(if short { 8.0 } else { 14.0 });
        // Only when at least one row fits; otherwise the remote can't land on a hidden row.
        if ui.available_height() < 64.0 {
            self.nav.counts[1] = 0;
            if self.nav.zone == Zone::UpNext {
                self.nav.zone = Zone::Actions;
                self.nav.idx = 0;
            }
            return;
        }
        section_label(ui, &t, "Up next");
        ui.add_space(2.0);
        let next: Vec<_> = self
            .lib
            .upcoming(ci, self.now, 6)
            .into_iter()
            .skip(1)
            .cloned()
            .collect();
        if next.is_empty() {
            ui.label(RichText::new("No programs").color(t.faint));
        }
        let mut toggle: Option<(i64, i64, String)> = None;
        self.nav.counts[1] = next.len();
        let uz = self.nav.zone == Zone::UpNext;
        let out = egui::ScrollArea::vertical()
            .id_salt("next")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(ui.available_height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                widgets::rail_gutter(ui);
                for (k, pg) in next.iter().enumerate() {
                    let (resp, r) = widgets::row(ui, if t.aurora { 32.0 } else { 40.0 }, false, &t);
                    if ring && uz && self.nav.idx == k {
                        widgets::focus_ring(ui.painter(), r, 8.0, &t);
                        if !ui.clip_rect().contains_rect(r) {
                            ui.scroll_to_rect(r, None);
                        }
                    }
                    if fire == Some((Zone::UpNext, k)) {
                        toggle = Some((pg.start, pg.stop, pg.title.clone()));
                    }
                    let p = ui.painter();
                    p.text(
                        pos2(r.left() + 8.0, r.center().y),
                        Align2::LEFT_CENTER,
                        hm(pg.start),
                        t.font(12.5),
                        t.p.accent_light,
                    );
                    let g = widgets::fit(p, &pg.title, t.font(13.5), t.text, r.width() - 110.0);
                    p.galley(
                        pos2(r.left() + 58.0, r.center().y - g.size().y / 2.0),
                        g,
                        t.text,
                    );
                    let on = self.has_reminder(ci, pg.start);
                    // The bell shows when a reminder is set, or on the row being pointed at ("press to set").
                    let here = ring && uz && self.nav.idx == k;
                    if on || here || resp.hovered() {
                        t.icon(
                            p,
                            pos2(r.right() - 18.0, r.center().y),
                            14.0,
                            Icon::Bell,
                            if on { t.p.accent_light } else { t.dim },
                        );
                    }
                    if resp.clicked() {
                        toggle = Some((pg.start, pg.stop, pg.title.clone()));
                    }
                    resp.on_hover_text(if on { "Delete reminder" } else { "Remind me" });
                }
            });
        widgets::scroll_rail(
            ui.painter(),
            out.inner_rect,
            out.content_size.y,
            out.state.clamped_offset().y,
            &t,
            None,
        );
        if let Some((s, e, ti)) = toggle {
            self.remind(ci, s, e, &ti, now);
        }
    }

    // ------------------------------------------------------------------ Guide

    pub fn guide(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let area = ui.max_rect();
        let body = self.header(
            ui,
            area,
            "TV Guide",
            &day_label(self.guide_t0 + if t.aurora { 0 } else { 1800 }, self.now),
        );
        let list = self.guide_list(self.guide_cat);
        let pps = GUIDE_HALF_HOUR_W / 1800.0;

        // Toolbar: categories + time navigation.
        let bar = Rect::from_min_size(body.min, vec2(body.width(), theme::CONTROL_H + 4.0));
        // Time navigation sits at the right; the category chips scroll in whatever width is left.
        // Remote: Right past the last category reaches these, left to right (1 Earlier, 2 Now, 3 Later, 4 Next day).
        let btn_focus = if self.nav.zone == Zone::GuideCats {
            self.nav.idx
        } else {
            0
        };
        let fired = match self.nav.fire {
            Some((Zone::GuideCats, k)) => k,
            _ => 0,
        };
        let nav_used = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(bar)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    // Right-to-left so the first remote stop (Earlier) sits on the left.
                    for (k, label) in GUIDE_TIME.iter().rev() {
                        let r = soft_button(ui, &t, label);
                        if *k == 4 {
                            // Next day stands apart from the hour steps.
                            ui.add_space(16.0);
                        }
                        if btn_focus == *k {
                            widgets::focus_ring(
                                ui.painter(),
                                r.rect,
                                theme::RADIUS_CONTROL as f32,
                                &t,
                            );
                        }
                        if r.clicked() || fired == *k {
                            match k {
                                1 => self.guide_t0 -= 3600,
                                2 => self.guide_t0 = self.now - self.now.rem_euclid(1800),
                                3 => self.guide_t0 += 3600,
                                _ => self.guide_t0 += 86400,
                            }
                        }
                    }
                    ui.min_rect()
                },
            )
            .inner;
        let chips = Rect::from_min_max(
            bar.min + vec2(0.0, 3.0),
            pos2((nav_used.left() - 16.0).max(bar.left()), bar.bottom()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(chips), |ui| {
            let cats: Vec<(Cat, String)> = self
                .guide_cats()
                .into_iter()
                .map(|c| (c, self.cat_name(c)))
                .collect();
            let out = egui::ScrollArea::horizontal()
                .id_salt("gcats")
                .max_width(chips.width())
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (c, name) in cats {
                            let sel = self.guide_cat == c;
                            let b = egui::Button::new(RichText::new(name).color(if sel {
                                Color32::WHITE
                            } else {
                                t.dim
                            }))
                            .fill(if sel {
                                t.sel_strong
                            } else {
                                alpha(Color32::WHITE, 10)
                            })
                            .corner_radius(CornerRadius::same(15))
                            .min_size(vec2(0.0, 30.0));
                            let r = ui.add(b);
                            if sel && self.nav.zone == Zone::GuideCats && self.nav.idx == 0 {
                                widgets::focus_ring(ui.painter(), r.rect.shrink(2.0), 13.0, &t);
                                if !ui.clip_rect().contains_rect(r.rect) {
                                    r.scroll_to_me(None);
                                }
                            }
                            if r.clicked() {
                                self.guide_cat = c;
                            }
                        }
                    });
                });
            // Soft fade where chips run under either edge.
            let (off, more) = (
                out.state.clamped_offset().x,
                out.content_size.x - out.inner_rect.width() - out.state.clamped_offset().x,
            );
            if more > 1.0 && !t.aurora {
                let fade = Rect::from_min_max(
                    pos2(chips.right() - 48.0, chips.top() - 3.0),
                    pos2(chips.right() + 2.0, chips.bottom()),
                );
                widgets::gradient(
                    ui.painter(),
                    fade,
                    alpha(t.base, 0),
                    t.base,
                    alpha(t.base, 0),
                    t.base,
                );
            }
            if off > 1.0 && !t.aurora {
                let fade = Rect::from_min_max(
                    pos2(chips.left() - 2.0, chips.top() - 3.0),
                    pos2(chips.left() + 40.0, chips.bottom()),
                );
                widgets::gradient(
                    ui.painter(),
                    fade,
                    t.base,
                    alpha(t.base, 0),
                    t.base,
                    alpha(t.base, 0),
                );
            }
        });

        // Info strip for the focused programme.
        if self.guide_sel.is_none() {
            if let Some(&first) = list.first() {
                self.guide_sel = Some((
                    first,
                    self.lib
                        .program_at(first, self.now)
                        .map(|p| p.start)
                        .unwrap_or(self.now),
                ));
            }
        }
        // TV-sized screens: narrower channel column and info strip so more of the grid shows.
        let compact = body.width() < 1000.0 || body.height() < 520.0;
        let chan_w = if compact { 200.0 } else { GUIDE_CHANNEL_W };
        let info = Rect::from_min_size(
            pos2(body.left(), bar.bottom() + 12.0),
            vec2(body.width(), if compact { 100.0 } else { 128.0 }),
        );
        let p = ui.painter().clone();
        card(&p, info, &t);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(info.shrink2(vec2(20.0, if compact { 10.0 } else { 14.0 }))),
            |ui| self.guide_info(ui, now),
        );

        // Grid.
        let grid = Rect::from_min_max(pos2(body.left(), info.bottom() + 12.0), body.max);
        card(&p, grid, &t);
        let g = grid.shrink(if t.aurora { 8.0 } else { 1.0 });
        let tl_x = g.left() + chan_w;
        let span = ((g.right() - tl_x) / pps) as i64;
        self.nav.guide_span = span;
        let ring = self.nav.show_focus() && self.nav.zone == Zone::GuideGrid;
        let t0 = self.guide_t0;
        let t1 = t0 + span;
        let x_of = |ts: i64| tl_x + (ts - t0) as f32 * pps;
        // Ruler.
        let ruler = Rect::from_min_max(g.min, pos2(g.right(), g.top() + t.look.timeline_h));
        let rp = p.with_clip_rect(ruler);
        rp.text(
            pos2(g.left() + 16.0, ruler.center().y),
            Align2::LEFT_CENTER,
            format!("{} · {}", self.cat_name(self.guide_cat), list.len()),
            t.font(12.0),
            t.faint,
        );
        let mut m = t0 - t0.rem_euclid(1800);
        while m < t1 {
            let x = x_of(m);
            if x >= tl_x {
                rp.line_segment(
                    [pos2(x, ruler.bottom() - 8.0), pos2(x, ruler.bottom())],
                    Stroke::new(1.0, t.line),
                );
                rp.text(
                    pos2(x + 6.0, ruler.center().y),
                    Align2::LEFT_CENTER,
                    hm(m),
                    egui::FontId::proportional(t.look.timeline_text),
                    t.dim,
                );
            }
            m += 1800;
        }
        p.line_segment(
            [
                pos2(g.left(), ruler.bottom()),
                pos2(g.right(), ruler.bottom()),
            ],
            Stroke::new(GUIDE_DIVIDER, t.line),
        );
        let rows = Rect::from_min_max(pos2(g.left(), ruler.bottom()), g.max);
        // Horizontal scroll with trackpad / shift+wheel.
        if ui.rect_contains_pointer(rows) {
            let (dx, dy, shift) = ui.input(|i| {
                (
                    i.smooth_scroll_delta.x,
                    i.smooth_scroll_delta.y,
                    i.modifiers.shift,
                )
            });
            let d = if shift && dx == 0.0 { dy } else { dx };
            if d != 0.0 {
                self.guide_t0 -= (d / pps) as i64;
            }
        }
        let mut select: Option<(usize, i64)> = None;
        let mut activate: Option<(usize, i64)> = None;
        let ts = self.now;
        let sel = self.guide_sel;
        let dim_past = self.s.settings.dim_past;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rows), |ui| {
            if list.is_empty() {
                ui.add_space(40.0);
                empty_state(
                    ui,
                    &t,
                    Icon::Guide,
                    "No channels",
                    "Channels appear here once a playlist has loaded.",
                );
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut sa = egui::ScrollArea::vertical()
                .id_salt(("grid", self.guide_cat))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false]);
            if self.nav.guide_scroll {
                self.nav.guide_scroll = false;
                if let Some(pos) = sel.and_then(|(c, _)| list.iter().position(|x| *x == c)) {
                    if let Some(o) = crate::nav::follow_offset(
                        pos,
                        t.look.channel_row_h,
                        &self.nav.guide_vis,
                        rows.height(),
                    ) {
                        sa = sa.vertical_scroll_offset(o);
                    }
                }
            }
            let out = sa.show_rows(ui, t.look.channel_row_h, list.len(), |ui, range| {
                widgets::rail_gutter(ui);
                for idx in range.clone() {
                    let ci = list[idx];
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), t.look.channel_row_h),
                        Sense::hover(),
                    );
                    let c = &self.lib.channels[ci];
                    let p = ui.painter();
                    // Channel cell.
                    let cr = Rect::from_min_size(r.min, vec2(chan_w, t.look.channel_row_h));
                    let mut x = cr.left() + 6.0;
                    if self.s.settings.show_numbers {
                        p.text(
                            pos2(x + GUIDE_NUMBER_MIN_W / 2.0, cr.center().y),
                            Align2::CENTER_CENTER,
                            c.number.to_string(),
                            egui::FontId::proportional(
                                GUIDE_NUMBER_SIZE * 0.75 * t.look.channel_row_h / 41.0,
                            ),
                            t.faint,
                        );
                        x += GUIDE_NUMBER_MIN_W.max(
                            p.layout_no_wrap(c.number.to_string(), t.font(18.0), t.faint)
                                .size()
                                .x,
                        );
                    }
                    let lr = Rect::from_min_size(
                        pos2(x + 8.0, cr.center().y - t.look.logo_h / 2.0),
                        vec2(t.look.logo_w, t.look.logo_h),
                    );
                    t.logo(
                        p,
                        lr,
                        self.art.get(c.logo.as_deref()),
                        c.hue,
                        &initials(&c.name),
                        11.0,
                        6,
                    );
                    let nx = lr.right() + 12.0;
                    let ng = widgets::fit_rows(
                        p,
                        &c.name,
                        t.font(t.look.channel_text),
                        t.text,
                        cr.right() - nx - 6.0,
                        2,
                    );
                    p.galley(pos2(nx, cr.center().y - ng.size().y / 2.0), ng, t.text);
                    if self.fav.contains(&c.key) {
                        t.icon(
                            p,
                            pos2(cr.right() - 12.0, cr.top() + 10.0),
                            9.0,
                            Icon::Star,
                            t.p.accent_light,
                        );
                    }
                    p.line_segment(
                        [pos2(cr.right(), r.top()), pos2(cr.right(), r.bottom())],
                        Stroke::new(GUIDE_DIVIDER, t.line),
                    );
                    // Programme cells.
                    let area = Rect::from_min_max(pos2(tl_x, r.top()), r.max);
                    let cp = p.with_clip_rect(area.intersect(p.clip_rect()));
                    let sched = self.lib.schedule(ci);
                    let first = sched.partition_point(|pg| pg.stop <= t0);
                    let mut any = false;
                    // The now line runs under the cells and their text, never through a title.
                    let now_x = x_of(ts);
                    if now_x > tl_x && now_x < r.right() {
                        cp.line_segment(
                            [pos2(now_x, r.top()), pos2(now_x, r.bottom())],
                            Stroke::new(2.0, alpha(t.p.accent, 150)),
                        );
                    }
                    for pg in sched[first..].iter().take_while(|pg| pg.start < t1) {
                        any = true;
                        let x0 = x_of(pg.start).max(tl_x);
                        let x1 = x_of(pg.stop).min(r.right());
                        let cell = Rect::from_min_max(
                            pos2(x0 + 1.0, r.top() + 2.0),
                            pos2(x1 - 1.0, r.bottom() - 2.0),
                        );
                        if cell.width() < 2.0 {
                            continue;
                        }
                        let id = ui.scope_id().with(("cell", ci, pg.start));
                        let resp = ui.interact(cell, id, Sense::click());
                        let is_sel = sel == Some((ci, pg.start));
                        let live = pg.start <= ts && pg.stop > ts;
                        let past = pg.stop <= ts;
                        let fill = if is_sel {
                            t.sel_strong
                        } else if live {
                            alpha(Color32::WHITE, 20)
                        } else if resp.hovered() {
                            alpha(Color32::WHITE, 26)
                        } else {
                            alpha(Color32::WHITE, 10)
                        };
                        cp.rect_filled(cell, CornerRadius::same(6), fill);
                        // On now: a thin strip along the bottom shows how far in it is.
                        if live && !is_sel {
                            let done = Rect::from_min_max(
                                pos2(cell.left(), cell.bottom() - 3.0),
                                pos2(now_x.clamp(cell.left(), cell.right()), cell.bottom()),
                            );
                            cp.rect_filled(done, CornerRadius::same(1), t.p.accent);
                        }
                        if is_sel && ring && t.aurora {
                            widgets::focus_ring(
                                &cp,
                                cell.shrink(3.0_f32.min(cell.width() * 0.25)),
                                4.0,
                                &t,
                            );
                        } else if is_sel && ring {
                            cp.rect_stroke(
                                cell,
                                CornerRadius::same(6),
                                Stroke::new(2.5, t.p.accent_light),
                                StrokeKind::Inside,
                            );
                        } else if is_sel {
                            cp.rect_stroke(
                                cell,
                                CornerRadius::same(6),
                                Stroke::new(1.5, t.p.accent_light),
                                StrokeKind::Inside,
                            );
                        }
                        let col = if past && dim_past && !is_sel {
                            t.faint
                        } else {
                            t.text
                        };
                        let tx = cell.left().max(tl_x) + 10.0;
                        let avail = cell.right() - tx - 6.0;
                        if avail > 12.0 {
                            let tg = widgets::fit(
                                &cp,
                                &pg.title,
                                egui::FontId::proportional(t.look.program_text),
                                col,
                                avail,
                            );
                            cp.galley(pos2(tx, cell.top() + 4.0), tg, col);
                            if cell.height() >= t.look.program_text + 18.0 {
                                let sg = widgets::fit(
                                    &cp,
                                    &format!("{} – {}", hm(pg.start), hm(pg.stop)),
                                    egui::FontId::proportional(
                                        (t.look.program_desc_text * 0.85).max(theme::MIN_TEXT),
                                    ),
                                    t.faint,
                                    avail,
                                );
                                cp.galley(
                                    pos2(tx, cell.bottom() - t.look.program_desc_text - 4.0),
                                    sg,
                                    t.faint,
                                );
                            }
                        }
                        if self.has_reminder(ci, pg.start) {
                            t.icon(
                                &cp,
                                pos2(
                                    cell.right() - t.look.program_icons * 0.7,
                                    cell.top() + t.look.program_icons * 0.7,
                                ),
                                t.look.program_icons * 0.7,
                                Icon::Bell,
                                t.p.accent_light,
                            );
                        }
                        if resp.clicked() {
                            select = Some((ci, pg.start));
                        }
                        if resp.double_clicked() {
                            activate = Some((ci, pg.start));
                        }
                    }
                    if !any {
                        let cell = Rect::from_min_max(
                            pos2(tl_x + 1.0, r.top() + 2.0),
                            pos2(r.right() - 1.0, r.bottom() - 2.0),
                        );
                        let empty_sel = sel.map_or(false, |(c, s)| {
                            c == ci && (s == i64::MIN || !sched.iter().any(|pg| pg.start == s))
                        });
                        cp.rect_filled(
                            cell,
                            CornerRadius::same(6),
                            if empty_sel {
                                t.sel_strong
                            } else {
                                alpha(Color32::WHITE, 6)
                            },
                        );
                        if empty_sel && ring && t.aurora {
                            widgets::focus_ring(
                                &cp,
                                cell.shrink(3.0_f32.min(cell.width() * 0.25)),
                                4.0,
                                &t,
                            );
                        } else if empty_sel && ring {
                            cp.rect_stroke(
                                cell,
                                CornerRadius::same(6),
                                Stroke::new(2.5, t.p.accent_light),
                                StrokeKind::Inside,
                            );
                        }
                        cp.text(
                            pos2(cell.left() + 10.0, cell.center().y),
                            Align2::LEFT_CENTER,
                            "No information",
                            t.font(12.5),
                            t.faint,
                        );
                        let resp =
                            ui.interact(cell, ui.scope_id().with(("empty", ci)), Sense::click());
                        if resp.clicked() {
                            select = Some((ci, i64::MIN));
                        }
                        if resp.double_clicked() {
                            activate = Some((ci, i64::MIN));
                        }
                    }
                    p.line_segment(
                        [pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())],
                        Stroke::new(1.0, alpha(Color32::WHITE, 8)),
                    );
                }
                range
            });
            self.nav.guide_vis = out.inner;
            widgets::scroll_rail(
                ui.painter(),
                out.inner_rect,
                out.content_size.y,
                out.state.clamped_offset().y,
                &t,
                None,
            );
        });
        // Now marker on the time ruler; each row draws its part of the line under its cells.
        let nx = x_of(ts);
        if nx > tl_x && nx < g.right() {
            p.line_segment(
                [pos2(nx, ruler.top() + 4.0), pos2(nx, ruler.bottom())],
                Stroke::new(2.0, t.p.accent),
            );
            p.circle_filled(pos2(nx, ruler.top() + 6.0), 4.0, t.p.accent);
        }
        if let Some(s) = select {
            self.guide_sel = Some(s);
        }
        if let Some((ci, start)) = activate {
            self.guide_sel = Some((ci, start));
            self.guide_activate(ci, start, now);
        }
    }

    pub fn guide_activate(&mut self, ci: usize, start: i64, now: f64) {
        let pg = self
            .lib
            .schedule(ci)
            .iter()
            .find(|p| p.start == start)
            .cloned();
        match pg {
            Some(pg) if pg.stop <= self.now => {
                let c = self.lib.channels[ci].clone();
                let days = c
                    .catchup
                    .as_ref()
                    .map(|x| x.days.max(1) as i64)
                    .unwrap_or(0);
                let in_window = self.now - pg.start <= days * 86400;
                match m3u::catchup_url(&c, pg.start, pg.stop, self.now).filter(|_| in_window) {
                    Some(u) => self.play_url(
                        &u,
                        &format!("{} – {}", c.name, pg.title),
                        c.user_agent.clone(),
                        now,
                    ),
                    None => self.toast("No catch-up available", now),
                }
            }
            Some(pg) if pg.start > self.now => self.remind(ci, pg.start, pg.stop, &pg.title, now),
            _ => self.play(ci, now),
        }
    }

    fn guide_info(&mut self, ui: &mut egui::Ui, now: f64) {
        let t = self.t;
        let Some((ci, start)) = self.guide_sel.filter(|(c, _)| *c < self.lib.channels.len()) else {
            return;
        };
        let c = self.lib.channels[ci].clone();
        let pg = self
            .lib
            .schedule(ci)
            .iter()
            .find(|p| p.start == start)
            .cloned();
        let full = ui.max_rect();
        let art = Rect::from_min_size(full.min, vec2(full.height() * 16.0 / 9.0, full.height()));
        match self.art.get(pg.as_ref().and_then(|p| p.icon.as_deref())) {
            Some(pic) => t.poster(ui.painter(), art, Some(pic), c.hue, "", 30.0, 12),
            None => t.logo(
                ui.painter(),
                art,
                self.art.get(c.logo.as_deref()),
                c.hue,
                &initials(&c.name),
                30.0,
                12,
            ),
        }
        let rest = Rect::from_min_max(pos2(art.right() + 20.0, full.top()), full.max);
        // Leave a dedicated column for guide actions; long EPG titles and descriptions
        // should never paint through the Watch and Record buttons.
        let actions = if t.aurora {
            let width = match &pg {
                Some(pg) if pg.start <= self.now && pg.stop > self.now && c.catchup.is_some() => {
                    310.0
                }
                Some(pg) if pg.start > self.now => 260.0,
                _ => 205.0,
            };
            let width = width * t.scale.max(1.0);
            let text =
                Rect::from_min_max(rest.min, pos2(rest.right() - width - 10.0, rest.bottom()));
            let p = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
            let live = pg
                .as_ref()
                .is_some_and(|pg| pg.start <= self.now && self.now < pg.stop);
            let title = pg.as_ref().map_or(c.name.as_str(), |pg| pg.title.as_str());
            let g = widgets::fit(
                &p,
                title,
                t.font(20.0),
                t.text,
                text.width() - if live { 62.0 * t.scale } else { 0.0 },
            );
            if live {
                widgets::chip(
                    &p,
                    text.min + vec2(g.size().x + 10.0, 1.0),
                    "LIVE",
                    Color32::from_rgb(218, 53, 68),
                    Color32::WHITE,
                    &t,
                );
            }
            let meta_y = text.top() + g.size().y + 2.0;
            p.galley(text.min, g, t.text);
            let meta = pg.as_ref().map_or_else(
                || "No information".into(),
                |pg| format!("{}  ·  {} – {}", c.name, hm(pg.start), hm(pg.stop)),
            );
            let g = widgets::fit(&p, &meta, t.font(13.0), t.dim, text.width());
            let desc_y = meta_y + g.size().y + 4.0;
            p.galley(pos2(text.left(), meta_y), g, t.dim);
            let lines = ((text.bottom() - desc_y) / (16.0 * t.scale)) as usize;
            if let Some(pg) = pg.as_ref().filter(|_| lines > 0) {
                let g = widgets::fit_rows(&p, &pg.desc, t.font(13.0), t.faint, text.width(), lines);
                p.galley(pos2(text.left(), desc_y), g, t.faint);
            }
            Rect::from_min_max(pos2(rest.right() - width, rest.top()), rest.max)
        } else {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| match &pg {
                Some(pg) => {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&pg.title)
                                .size(t.look.program_title_text + 2.0)
                                .strong(),
                        );
                        if pg.start <= self.now && pg.stop > self.now {
                            let (r, _) = ui.allocate_exact_size(vec2(44.0, 20.0), Sense::hover());
                            widgets::chip(
                                ui.painter(),
                                r.min + vec2(0.0, 1.0),
                                "LIVE",
                                Color32::from_rgb(229, 57, 53),
                                Color32::WHITE,
                                &t,
                            );
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "{}  ·  {} {} – {}{}",
                            c.name,
                            day_label(pg.start, self.now),
                            hm(pg.start),
                            hm(pg.stop),
                            if pg.category.is_empty() {
                                String::new()
                            } else {
                                format!("  ·  {}", pg.category)
                            }
                        ))
                        .color(t.dim),
                    );
                    let g = widgets::fit_rows(
                        ui.painter(),
                        if pg.desc.is_empty() {
                            "No description"
                        } else {
                            &pg.desc
                        },
                        egui::FontId::proportional(INFO_DESC_TEXT[t.level]),
                        t.faint,
                        (ui.available_width() - 330.0).max(200.0),
                        2,
                    );
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, t.faint);
                }
                None => {
                    ui.label(RichText::new(&c.name).size(20.0 * t.scale).strong());
                    ui.label(RichText::new("No information").color(t.dim));
                }
            });
            Rect::from_min_max(
                pos2(full.right() - 420.0, full.bottom() - theme::CONTROL_H),
                full.max,
            )
        };
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(actions)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
            |ui| {
                let Some(pg) = pg else {
                    if accent_button(ui, &t, "Watch").clicked() {
                        self.play(ci, now);
                    }
                    return;
                };
                if pg.stop <= self.now {
                    if c.catchup.is_some() {
                        if accent_button(ui, &t, "Watch (catch-up)").clicked() {
                            self.guide_activate(ci, pg.start, now);
                        }
                    } else {
                        ui.label(RichText::new("No catch-up available").color(t.faint));
                    }
                } else if pg.start > self.now {
                    let on = self.has_reminder(ci, pg.start);
                    if accent_button(ui, &t, if on { "Delete reminder" } else { "Remind me" })
                        .clicked()
                    {
                        self.remind(ci, pg.start, pg.stop, &pg.title, now);
                    }
                    if soft_button(ui, &t, "Record").clicked() {
                        self.schedule_recording(ci, pg.start, pg.stop, &pg.title, now);
                    }
                } else {
                    if accent_button(ui, &t, "Watch").clicked() {
                        self.play(ci, now);
                    }
                    if soft_button(ui, &t, "Record").clicked() {
                        self.schedule_recording(ci, self.now, pg.stop, &pg.title, now);
                    }
                    if c.catchup.is_some() && soft_button(ui, &t, "From start").clicked() {
                        if let Some(u) = m3u::catchup_url(&c, pg.start, pg.stop, self.now) {
                            self.play_url(
                                &u,
                                &format!("{} – {}", c.name, pg.title),
                                c.user_agent.clone(),
                                now,
                            );
                        }
                    }
                }
            },
        );
    }

    // ------------------------------------------------------------------ Movies & shows

    /// Titles in the Movies / TV Shows grid. Built once per library, genre and search, then
    /// shared: the grid draws every frame, and a large VOD list is tens of thousands of titles.
    fn vod_items(&mut self, kind: Kind) -> Rc<Vec<(String, Vec<usize>)>> {
        let key_ok = |c: &Option<(
            u64,
            Kind,
            Option<usize>,
            String,
            Rc<Vec<(String, Vec<usize>)>>,
        )>| {
            c.as_ref().map_or(false, |(v, k, cat, q, _)| {
                *v == self.version && *k == kind && *cat == self.vod_cat && *q == self.vod_query
            })
        };
        if key_ok(&self.vod_cache) {
            return Rc::clone(&self.vod_cache.as_ref().unwrap().4);
        }
        let out = Rc::new(vod_titles(&self.lib, kind, self.vod_cat, &self.vod_query));
        self.vod_cache = Some((
            self.version,
            kind,
            self.vod_cat,
            self.vod_query.clone(),
            Rc::clone(&out),
        ));
        out
    }

    pub fn vod(&mut self, ui: &mut egui::Ui, kind: Kind) {
        self.vod_row = None;
        let t = self.t;
        let now = ui.input(|i| i.time);
        let area = ui.max_rect();
        let items = self.vod_items(kind);
        let (title, all_name) = if kind == Kind::Movie {
            ("Movies", "All movies")
        } else {
            ("TV Shows", "All TV shows")
        };
        let body = self.header(
            ui,
            area,
            title,
            &format!(
                "{} title{}",
                items.len(),
                if items.len() == 1 { "" } else { "s" }
            ),
        );
        let groups: Vec<(String, usize)> = (if kind == Kind::Movie {
            &self.lib.movie_groups
        } else {
            &self.lib.series_groups
        })
        .iter()
        .map(|g| (g.name.clone(), g.titles))
        .collect();
        let ring = self.nav.show_focus();
        // Count is read by the next remote press. nav_step runs before this draw.
        let resume_row = self.continue_for(kind);
        self.nav.resume_n = resume_row.len();
        if resume_row.is_empty() && self.nav.zone == Zone::VodResume {
            self.nav.zone = Zone::VodGrid;
        }
        if items.is_empty() && self.nav.zone == Zone::VodGrid {
            self.nav.zone = Zone::VodCats;
        }
        let z = self.nav.zone;
        let has_sel = self.vod_sel.map_or(false, |s| {
            s < self.lib.channels.len() && self.lib.channels[s].kind == kind
        });
        if kind == Kind::Series && has_sel {
            let sel = self.vod_sel.unwrap();
            let eps = items
                .iter()
                .find(|(_, e)| e.contains(&sel))
                .map(|(_, e)| e.clone())
                .unwrap_or_else(|| vec![sel]);
            self.series_page(ui, body, &eps, now);
            return;
        }
        // TV-sized screen: categories only while choosing one; details replace them.
        let compact = body.width() < 1000.0 && ring;
        let show_cats = !compact || !has_sel;
        // Browsing the posters with the remote folds the categories into a slim strip (the
        // current category, sideways) for more room; Left back into it opens it again.
        let fold_to =
            show_cats && ring && !items.is_empty() && matches!(z, Zone::VodGrid | Zone::VodResume);
        let fold = if self.shot.is_some() {
            if fold_to { 1.0 } else { 0.0 }
        } else {
            ui.ctx().animate_bool_with_time(
                egui::Id::unique(("vodcats-fold", title)),
                fold_to,
                0.22,
            )
        };
        let ease = |k: f32| k * k * (3.0 - 2.0 * k);
        let gw = if show_cats {
            CATS_W + (CATS_SLIM_W - CATS_W) * ease(fold)
        } else {
            0.0
        };
        // Columns follow where the panel is going, so the grid doesn't reflow while it moves.
        let gw_to = if !show_cats {
            0.0
        } else if fold_to {
            CATS_SLIM_W
        } else {
            CATS_W
        };
        let gr = Rect::from_min_size(body.min, vec2(gw, body.height()));
        let dw = if has_sel {
            (body.width() * 0.3).clamp(if compact { 290.0 } else { 300.0 }, 400.0)
        } else {
            0.0
        };
        let dr = Rect::from_min_max(pos2(body.right() - dw, body.top()), body.max);
        let mut lr = Rect::from_min_max(
            pos2(
                if show_cats {
                    gr.right() + 16.0
                } else {
                    body.left()
                },
                body.top(),
            ),
            pos2(
                if has_sel {
                    dr.left() - 16.0
                } else {
                    body.right()
                },
                body.bottom(),
            ),
        );
        let p = ui.painter().clone();
        if show_cats {
            card(&p, gr, &t);
        }
        if show_cats && fold > 0.0 {
            // The folded strip: list icon and the current category name, reading upwards.
            let o = ((fold - 0.5) * 2.0).clamp(0.0, 1.0);
            if o > 0.0 {
                let sp = p.with_clip_rect(gr.shrink(2.0));
                let col = alpha(t.dim, (o * 255.0) as u8);
                t.icon(
                    &sp,
                    pos2(gr.center().x, gr.top() + 30.0),
                    16.0,
                    Icon::List,
                    col,
                );
                let name = self
                    .vod_cat
                    .and_then(|i| groups.get(i))
                    .map_or(all_name.to_string(), |g| g.0.clone());
                let g = widgets::fit(
                    &sp,
                    &name,
                    t.font(14.0),
                    col,
                    (gr.height() - 90.0).max(20.0),
                );
                let at = pos2(
                    gr.center().x - g.size().y / 2.0,
                    gr.top() + 58.0 + g.size().x,
                );
                sp.add(
                    egui::epaint::TextShape::new(at, g, col)
                        .with_angle(-std::f32::consts::FRAC_PI_2),
                );
            }
        }
        if show_cats && fold < 0.5 {
            ui.scope_builder(egui::UiBuilder::new().max_rect(gr.shrink(10.0)), |ui| {
                ui.multiply_opacity(1.0 - fold * 2.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                let out = egui::ScrollArea::vertical()
                    .id_salt(("vodcats", title))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        widgets::rail_gutter(ui);
                        let mut entries = vec![(None, all_name.to_string(), 0usize)];
                        entries.extend(
                            groups
                                .iter()
                                .enumerate()
                                .map(|(i, (n, c))| (Some(i), n.clone(), *c)),
                        );
                        for (gi, name, n) in entries {
                            let sel = self.vod_cat == gi;
                            let (resp, r) = widgets::row_mark(
                                ui,
                                38.0,
                                widgets::Mark::of(sel, z == Zone::VodCats),
                                &t,
                            );
                            let p = ui.painter();
                            let g = widgets::fit(p, &name, t.font(13.5), t.text, r.width() - 56.0);
                            p.galley(
                                pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0),
                                g,
                                t.text,
                            );
                            if gi.is_some() {
                                p.text(
                                    pos2(r.right() - 10.0, r.center().y),
                                    Align2::RIGHT_CENTER,
                                    n.to_string(),
                                    t.font(11.5),
                                    t.faint,
                                );
                            }
                            if sel && ring && z == Zone::VodCats {
                                widgets::focus_ring(p, r, 8.0, &t);
                                if !ui.clip_rect().contains_rect(r) {
                                    ui.scroll_to_rect(r, None);
                                }
                            }
                            if resp.clicked() {
                                self.vod_cat = gi;
                                self.nav.zone = Zone::VodCats;
                            }
                        }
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
        // Continue watching sits above the posters. Up from the first poster row moves into it.
        if !resume_row.is_empty() {
            let sr = Rect::from_min_size(lr.min, vec2(lr.width(), 118.0));
            let focus =
                (ring && z == Zone::VodResume).then(|| self.nav.resume_i.min(resume_row.len() - 1));
            self.continue_strip(ui, sr, &resume_row, now, focus, title);
            lr = Rect::from_min_max(pos2(lr.left(), lr.top() + 132.0), lr.max);
        }
        // Poster grid.
        let pw = if compact { 128.0 } else { 150.0 };
        let ph = pw * 1.5;
        let gap = if compact { 16.0 } else { 18.0 };
        // Leave the scroll rail's gutter clear (widgets::rail_gutter). Sized for where the
        // categories panel is heading, not where it is mid-fold.
        let grid_w = lr.width() + (gw - gw_to);
        let cols = (((grid_w - widgets::RAIL_GUTTER + gap) / (pw + gap)).floor() as usize).max(1);
        let rows = items.len().div_ceil(cols);
        let mut clicked: Option<usize> = None;
        let mut play: Option<usize> = None;
        let mut menu_for: Option<usize> = None;
        self.nav.counts[2] = items.len();
        // Folding the categories changes the column count: bring the focused poster back into view.
        let reflow = self.nav.vod_cols != cols;
        self.nav.vod_cols = cols;
        let focus = self.nav.vod_focus.min(items.len().saturating_sub(1));
        let gz = z == Zone::VodGrid;
        let mut resume_key: Option<String> = None;
        match self.nav.fire {
            Some((Zone::VodGrid, k)) if k < items.len() => clicked = Some(items[k].1[0]),
            Some((Zone::VodGrid, k)) if usize::MAX - k < items.len() => {
                menu_for = Some(items[usize::MAX - k].1[0])
            }
            Some((Zone::VodResume, k)) => resume_key = resume_row.get(k).map(|p| p.key.clone()),
            _ => {}
        }
        if let Some(key) = resume_key {
            self.play_resume(&key, now);
        }
        let follow = (std::mem::take(&mut self.nav.list_scroll) || reflow) && gz;
        ui.scope_builder(egui::UiBuilder::new().max_rect(lr), |ui| {
            if items.is_empty() {
                empty_state(
                    ui,
                    &t,
                    if kind == Kind::Movie {
                        Icon::Movie
                    } else {
                        Icon::Shows
                    },
                    if kind == Kind::Movie {
                        "No movies"
                    } else {
                        "No TV shows"
                    },
                    "Movies and shows appear here when your playlist includes them.",
                );
                return;
            }
            ui.spacing_mut().item_spacing.y = gap;
            let mut sa = egui::ScrollArea::vertical()
                .id_salt(("vodgrid", title))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false]);
            if follow {
                if let Some(o) = crate::nav::follow_offset(
                    focus / cols,
                    ph + 44.0 + gap,
                    &self.nav.vod_vis,
                    lr.height(),
                ) {
                    sa = sa.vertical_scroll_offset(o);
                }
            }
            let out = sa.show_rows(ui, ph + 44.0, rows, |ui, range| {
                widgets::rail_gutter(ui);
                let mut unrated = Vec::new();
                for row in range.clone() {
                    let (rr, _) = ui
                        .allocate_exact_size(vec2(ui.available_width(), ph + 44.0), Sense::hover());
                    for col in 0..cols {
                        let k = row * cols + col;
                        let Some((name, eps)) = items.get(k) else {
                            break;
                        };
                        let ci = eps[0];
                        let left = rr.left() + col as f32 * (pw + gap);
                        let r = Rect::from_min_size(pos2(left, rr.top()), vec2(pw, ph));
                        let resp =
                            ui.interact(r, ui.scope_id().with(("poster", k)), Sense::click());
                        let lift = if t.aurora {
                            ui.ctx().animate_bool_with_time(
                                resp.id,
                                resp.hovered() || (gz && k == focus),
                                0.16,
                            ) * 4.0
                        } else {
                            ui.ctx().animate_bool(resp.id, resp.hovered()) * 4.0
                        };
                        // Keep the hit area and captions fixed while the focused poster grows.
                        let r = if t.aurora {
                            r.shrink2(vec2(4.0 - lift, 6.0 - 1.5 * lift))
                        } else {
                            r.translate(vec2(0.0, -lift))
                        };
                        let p = ui.painter();
                        p.rect_filled(
                            r.translate(vec2(0.0, 6.0)),
                            CornerRadius::same(12),
                            alpha(Color32::BLACK, 70),
                        );
                        let frac = self.item_progress(eps);
                        let c = &self.lib.channels[ci];
                        t.poster(
                            p,
                            r,
                            self.art.get(c.logo.as_deref()),
                            c.hue,
                            &initials(name),
                            34.0,
                            12,
                        );
                        if ring && gz && k == focus {
                            widgets::focus_ring(p, r, 12.0, &t);
                        } else if self.vod_sel == Some(ci) {
                            p.rect_stroke(
                                r,
                                CornerRadius::same(12),
                                Stroke::new(2.0, t.p.accent_light),
                                StrokeKind::Outside,
                            );
                        } else if resp.hovered() {
                            p.rect_stroke(
                                r,
                                CornerRadius::same(12),
                                Stroke::new(1.0, alpha(Color32::WHITE, 90)),
                                StrokeKind::Outside,
                            );
                        }
                        if self.s.my_list.contains(&c.key) {
                            t.icon(
                                p,
                                r.right_top() + vec2(-16.0, 16.0),
                                13.0,
                                Icon::Star,
                                t.p.accent_light,
                            );
                        }
                        if self.all_watched(eps) {
                            let badge = Rect::from_min_size(
                                r.left_top() + vec2(8.0, 8.0),
                                vec2(64.0, 18.0),
                            );
                            p.rect_filled(badge, CornerRadius::same(6), alpha(Color32::BLACK, 180));
                            p.text(
                                badge.center(),
                                Align2::CENTER_CENTER,
                                "Watched",
                                t.font(10.0),
                                Color32::WHITE,
                            );
                        }
                        if let Some(frac) = frac {
                            widgets::gradient_rounded(
                                p,
                                Rect::from_min_max(pos2(r.left(), r.bottom() - 18.0), r.max),
                                12.0,
                                alpha(Color32::BLACK, 0),
                                alpha(Color32::BLACK, 0),
                                alpha(Color32::BLACK, 160),
                                alpha(Color32::BLACK, 160),
                            );
                            widgets::progress(
                                p,
                                Rect::from_min_size(
                                    pos2(r.left() + 10.0, r.bottom() - 9.0),
                                    vec2(r.width() - 20.0, 4.0),
                                ),
                                frac,
                                &t,
                            );
                        }
                        let score = eps.iter().find_map(|&i| {
                            let raw = &self.lib.channels[i].rating;
                            rating_score(raw).filter(|n| *n > 0.0)?;
                            rating_text(raw)
                        });
                        if score.is_none() {
                            unrated.push(ci);
                        }
                        if let Some(label) = score.as_deref().and_then(|s| s.strip_prefix("★ ")) {
                            let g = widgets::fit(p, label, t.font(11.0), t.p.accent_light, 44.0);
                            let badge = Rect::from_min_size(
                                r.left_bottom() + vec2(8.0, -32.0),
                                vec2(g.size().x + 31.0, 20.0),
                            );
                            p.rect_filled(
                                badge,
                                CornerRadius::same(10),
                                alpha(Color32::BLACK, 190),
                            );
                            t.icon(
                                p,
                                pos2(badge.left() + 11.0, badge.center().y),
                                10.0,
                                Icon::Star,
                                t.p.accent_light,
                            );
                            p.galley(
                                pos2(badge.left() + 22.0, badge.center().y - g.size().y / 2.0),
                                g,
                                t.p.accent_light,
                            );
                        }
                        let g = widgets::fit_rows(p, name, t.font(13.0), t.text, pw, 2);
                        p.galley(
                            pos2(
                                left,
                                if t.aurora {
                                    rr.top() + ph + 8.0
                                } else {
                                    r.bottom() + lift + 8.0
                                },
                            ),
                            g,
                            t.text,
                        );
                        if resp.clicked() {
                            clicked = Some(ci);
                        }
                        if resp.double_clicked() {
                            play = Some(ci);
                        }
                        if resp.clicked() {
                            self.nav.vod_focus = k;
                        }
                    }
                }
                (range, unrated)
            });
            let place = gz.then(|| format!("{} of {}", focus + 1, items.len()));
            widgets::scroll_rail(
                ui.painter(),
                out.inner_rect,
                out.content_size.y,
                out.state.clamped_offset().y,
                &t,
                place.as_deref(),
            );
            // Rows drawn, as poster-row indices.
            let (vis, unrated) = out.inner;
            self.nav.vod_vis = vis;
            self.want_wikidata(&unrated);
        });
        if let Some(c) = clicked {
            self.vod_sel = Some(c);
            self.nav.zone = Zone::VodDetail;
            self.nav.idx = 0;
        }
        if let Some(c) = menu_for {
            self.vod_item_menu(c);
        }
        if let Some(c) = play {
            self.play(c, now);
        }
        if has_sel {
            let sel = self.vod_sel.unwrap();
            // A newly picked title's details fade in and settle from the right (180 ms).
            let since_id = egui::Id::unique(("vod-detail-since", title));
            let since = ui.ctx().data_mut(|d| {
                let e = d.get_temp_mut_or_insert_with(since_id, || (sel, now));
                if e.0 != sel {
                    *e = (sel, now);
                }
                e.1
            });
            let k = if self.shot.is_some() {
                1.0
            } else {
                ((now - since) / 0.18).clamp(0.0, 1.0) as f32
            };
            let ease = 1.0 - (1.0 - k).powi(3);
            if k < 1.0 {
                ui.ctx().request_repaint();
            }
            card(&p, dr, &t);
            let eps = items
                .iter()
                .find(|(_, e)| e.contains(&sel))
                .map(|(_, e)| e.clone())
                .unwrap_or_else(|| vec![sel]);
            let inner = dr.shrink(16.0).translate(vec2((1.0 - ease) * 12.0, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.multiply_opacity(ease);
                self.vod_detail(ui, sel, &eps, kind, now)
            });
        }
    }

    pub(crate) fn continue_for(&self, kind: Kind) -> Vec<crate::store::WatchProgress> {
        self.s
            .progress
            .iter()
            .filter(|p| {
                self.lib
                    .by_key
                    .get(&p.key)
                    .is_some_and(|&i| self.lib.channels[i].kind == kind)
            })
            .cloned()
            .collect()
    }

    fn all_watched(&self, eps: &[usize]) -> bool {
        !eps.is_empty()
            && eps.iter().all(|&i| {
                self.lib
                    .channels
                    .get(i)
                    .is_some_and(|c| self.s.watched.contains(&c.key))
            })
    }

    fn item_progress(&self, eps: &[usize]) -> Option<f32> {
        self.s.progress.iter().find_map(|p| {
            eps.iter()
                .any(|&i| self.lib.channels.get(i).is_some_and(|c| c.key == p.key))
                .then_some(p.pos_ms as f32 / p.dur_ms.max(1) as f32)
        })
    }

    fn latest_in(&self, eps: &[usize]) -> Option<usize> {
        self.s.progress.iter().find_map(|p| {
            eps.iter()
                .copied()
                .find(|&i| self.lib.channels.get(i).is_some_and(|c| c.key == p.key))
        })
    }

    /// Seasons in order. Titles with no episode code sit in season 0, after the real seasons.
    pub(crate) fn series_seasons(&self, eps: &[usize]) -> Vec<(u32, Vec<usize>)> {
        use std::collections::BTreeMap;
        let mut map: BTreeMap<u32, Vec<(u32, String, usize)>> = BTreeMap::new();
        for &i in eps {
            let name = &self.lib.channels[i].name;
            let (mark, _) = crate::model::episode_label(name);
            map.entry(mark.season)
                .or_default()
                .push((mark.episode, name.clone(), i));
        }
        let mut seasons: Vec<(u32, Vec<usize>)> = map
            .into_iter()
            .map(|(s, mut v)| {
                v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
                (s, v.into_iter().map(|(_, _, i)| i).collect())
            })
            .collect();
        if seasons.len() > 1 {
            if let Some(i) = seasons.iter().position(|(s, _)| *s == 0) {
                let extra = seasons.remove(i);
                seasons.push(extra);
            }
        }
        if seasons.is_empty() {
            seasons.push((0, eps.to_vec()));
        }
        seasons
    }

    fn continue_strip(
        &mut self,
        ui: &mut egui::Ui,
        r: Rect,
        items: &[crate::store::WatchProgress],
        now: f64,
        focus: Option<usize>,
        salt: &str,
    ) {
        let t = self.t;
        section_label(
            &mut ui.new_child(egui::UiBuilder::new().max_rect(r)),
            &t,
            "Continue watching",
        );
        let mut play: Option<String> = None;
        let (cw, ch) = (300.0, 92.0);
        let stride = cw + 14.0;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(pos2(r.left(), r.top() + 22.0), r.max)),
            |ui| {
                let mut sa = egui::ScrollArea::horizontal()
                    .id_salt(("contstrip", salt))
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if let Some(i) = focus {
                    let view = r.width().max(cw);
                    let max_off = (items.len() as f32 * stride - view).max(0.0);
                    let target = (i as f32 * stride - (view - cw) * 0.5).clamp(0.0, max_off);
                    sa = sa.horizontal_scroll_offset(target);
                }
                sa.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        for (n, item) in items.iter().enumerate() {
                            let (card, resp) = ui.allocate_exact_size(vec2(cw, ch), Sense::click());
                            let p = ui.painter();
                            p.rect_filled(card, CornerRadius::same(12), alpha(t.card, 230));
                            p.rect_stroke(
                                card,
                                CornerRadius::same(12),
                                Stroke::new(1.0, t.line),
                                StrokeKind::Inside,
                            );
                            let ci = self.lib.by_key.get(&item.key).copied();
                            let (hue, logo, initials_s) = match ci {
                                Some(i) => {
                                    let c = &self.lib.channels[i];
                                    (c.hue, c.logo.clone(), initials(&c.name))
                                }
                                None => (0.6, None, initials(&item.title)),
                            };
                            let pr =
                                Rect::from_min_size(card.min + vec2(8.0, 8.0), vec2(51.0, 76.0));
                            t.poster(
                                p,
                                pr,
                                self.art.get(logo.as_deref()),
                                hue,
                                &initials_s,
                                15.0,
                                6,
                            );
                            let tx = pr.right() + 14.0;
                            let g = widgets::fit(
                                p,
                                &item.title,
                                t.font_medium(17.0),
                                t.text,
                                card.right() - tx - 12.0,
                            );
                            p.galley(pos2(tx, card.top() + 14.0), g, t.text);
                            p.text(
                                pos2(tx, card.top() + 40.0),
                                Align2::LEFT_TOP,
                                remain(item.pos_ms, item.dur_ms),
                                t.font(13.0),
                                t.dim,
                            );
                            widgets::progress(
                                p,
                                Rect::from_min_max(
                                    pos2(tx, card.bottom() - 20.0),
                                    pos2(card.right() - 14.0, card.bottom() - 16.0),
                                ),
                                item.pos_ms as f32 / item.dur_ms.max(1) as f32,
                                &t,
                            );
                            if focus == Some(n) {
                                widgets::focus_ring(p, card, 12.0, &t);
                            } else if resp.hovered() {
                                p.rect_stroke(
                                    card,
                                    CornerRadius::same(12),
                                    Stroke::new(1.5, t.p.accent_light),
                                    StrokeKind::Outside,
                                );
                            }
                            if resp.clicked() {
                                play = Some(item.key.clone());
                            }
                        }
                    });
                });
            },
        );
        if let Some(k) = play {
            self.play_resume(&k, now);
        }
    }

    /// Full-width series page: poster, resume, seasons and episode cards.
    fn series_page(&mut self, ui: &mut egui::Ui, body: Rect, eps: &[usize], now: f64) {
        let t = self.t;
        if eps.is_empty() {
            return;
        }
        let seasons = self.series_seasons(eps);
        let show = show_name(&self.lib.channels[eps[0]].name);
        let playlist = self.lib.channels[eps[0]].playlist;
        self.request_series(playlist, &show);
        let overview = self
            .series_detail(playlist, &show)
            .map(|d| d.plot.clone())
            .unwrap_or_default();
        let cover = self
            .series_detail(playlist, &show)
            .and_then(|d| d.cover.clone());
        let resume = self.latest_in(eps);
        if self.vod_show != show {
            self.vod_show = show.clone();
            self.vod_season = resume
                .and_then(|i| seasons.iter().position(|(_, es)| es.contains(&i)))
                .unwrap_or(0);
            self.nav.idx = 0;
        }
        let season_i = self.vod_season.min(seasons.len().saturating_sub(1));
        self.vod_season = season_i;
        let season_eps = seasons
            .get(season_i)
            .map(|(_, e)| e.clone())
            .unwrap_or_default();
        // Play, and From start when there is a saved place. List, later and watched are on Hold OK.
        let buttons = if resume.is_some() { 2 } else { 1 };
        self.nav.detail_from = buttons;
        self.nav.seasons = seasons.len();
        self.nav.counts[3] = buttons + season_eps.len();
        let ring = self.nav.show_focus() && self.nav.zone == Zone::VodDetail;
        let idx = self.nav.idx.min(self.nav.counts[3].saturating_sub(1));
        let fire = match self.nav.fire {
            Some((Zone::VodDetail, k)) => Some(k),
            _ => None,
        };
        let rep = resume.unwrap_or(eps[0]);
        let p = ui.painter().clone();
        let poster = Rect::from_min_size(body.min + vec2(4.0, 4.0), vec2(120.0, 180.0));
        p.rect_filled(
            poster.translate(vec2(0.0, 8.0)),
            CornerRadius::same(14),
            alpha(Color32::BLACK, 90),
        );
        let logo = self.lib.channels[eps[0]].logo.clone().or(cover);
        let hue = self.lib.channels[eps[0]].hue;
        t.poster(
            &p,
            poster,
            self.art
                .get_fade(logo.as_deref(), crate::art::FADE_DETAIL_S),
            hue,
            &initials(&show),
            36.0,
            14,
        );
        let x = poster.right() + 22.0;
        let text_w = (body.right() - x - 16.0).max(40.0);
        let g = widgets::fit(&p, &show, t.font(26.0), t.text, text_w);
        let mut y = body.top() + 6.0;
        let gh = g.size().y;
        p.galley(pos2(x, y), g, t.text);
        y += gh + 8.0;
        let rating = resume
            .and_then(|i| rating_text(&self.lib.channels[i].rating))
            .or_else(|| {
                eps.iter()
                    .find_map(|&i| rating_text(&self.lib.channels[i].rating))
            })
            .unwrap_or_default();
        let runtime = resume
            .map(|i| channel_runtime(&self.lib.channels[i], &self.s.progress))
            .filter(|s| *s > 0)
            .or_else(|| {
                eps.iter().find_map(|&i| {
                    let s = channel_runtime(&self.lib.channels[i], &self.s.progress);
                    (s > 0).then_some(s)
                })
            })
            .unwrap_or(0);
        let tags = crate::model::genres(Kind::Series, &self.lib.channels[eps[0]].group).join(" · ");
        let facts = join_facts(&[rating, tags, clock_len(runtime)]);
        let line_w = (body.right() - x - 16.0).max(40.0);
        if !facts.is_empty() {
            let (facts, star) = star_lead(&facts);
            let gm = widgets::fit(&p, &facts, t.font(13.5), t.dim, line_w);
            let mh = gm.size().y;
            if star {
                paint_star(&p, pos2(x, y), &gm, &t);
            }
            p.galley(pos2(x, y), gm, t.dim);
            y += mh + 6.0;
        }
        let n_ep: usize = seasons.iter().map(|(_, e)| e.len()).sum();
        let counts = format!(
            "{} season{}   ·   {} episode{}",
            seasons.len(),
            if seasons.len() == 1 { "" } else { "s" },
            n_ep,
            if n_ep == 1 { "" } else { "s" }
        );
        let gc = widgets::fit(&p, &counts, t.font(13.5), t.dim, line_w);
        let ch = gc.size().y;
        p.galley(pos2(x, y), gc, t.dim);
        y += ch + 8.0;
        if !overview.is_empty() {
            let go = widgets::fit_rows(&p, &overview, t.font(13.0), t.dim, line_w, 3);
            let oh = go.size().y;
            p.galley(pos2(x, y), go, t.dim);
            y += oh + 8.0;
        } else if self.series_pending(playlist, &show) {
            p.text(
                pos2(x, y),
                Align2::LEFT_TOP,
                "Loading episode names…",
                t.font(13.0),
                t.faint,
            );
            y += 22.0;
        }
        if let Some(i) = resume {
            if let Some(pr) = self
                .s
                .progress
                .iter()
                .find(|pr| self.lib.channels.get(i).is_some_and(|c| c.key == pr.key))
                .cloned()
            {
                let c = &self.lib.channels[i];
                let (mark, _) = crate::model::episode_label(&c.name);
                let lab = crate::model::best_episode_title(&c.name, &c.tvg_name, &c.ep_title);
                let line = if mark.season > 0 {
                    format!("S{} E{}   {}", mark.season, mark.episode, lab)
                } else {
                    lab
                };
                let gl = widgets::fit(
                    &p,
                    &line,
                    t.font(13.0),
                    t.text,
                    (body.right() - x - 140.0).max(40.0),
                );
                let lh = gl.size().y;
                p.galley(pos2(x, y), gl, t.text);
                y += lh + 6.0;
                widgets::progress(
                    &p,
                    Rect::from_min_size(
                        pos2(x, y),
                        vec2((body.right() - x - 24.0).min(420.0), 5.0),
                    ),
                    pr.pos_ms as f32 / pr.dur_ms.max(1) as f32,
                    &t,
                );
                y += 14.0;
                p.text(
                    pos2(x, y),
                    Align2::LEFT_TOP,
                    remain(pr.pos_ms, pr.dur_ms),
                    t.font(12.0),
                    t.faint,
                );
                y += 18.0;
            }
        }
        y += 10.0;
        let mut act: Option<usize> = fire.filter(|k| *k < buttons);
        let play_label = match resume {
            Some(i) => {
                let (m, _) = crate::model::episode_label(&self.lib.channels[i].name);
                if m.season > 0 {
                    format!("Resume   S{} E{}", m.season, m.episode)
                } else {
                    "Resume".into()
                }
            }
            None => "Play".into(),
        };
        let mark_i = if idx >= buttons {
            season_eps.get(idx - buttons).copied().unwrap_or(rep)
        } else {
            rep
        };
        self.vod_row = Some(mark_i);
        let labels: Vec<(String, bool)> = if resume.is_some() {
            vec![(play_label, true), ("From start".into(), false)]
        } else {
            vec![(play_label, true)]
        };
        let btn_w = (body.right() - x - 8.0).max(88.0);
        let texts: Vec<String> = labels.iter().map(|(s, _)| s.clone()).collect();
        let btn_h = action_block_height(&action_widths(&p, &t, &texts, btn_w), btn_w);
        let btn_r = Rect::from_min_size(pos2(x, y), vec2(btn_w, btn_h));
        let focus = (ring && idx < buttons).then_some(idx);
        if let Some(k) = action_row(
            ui,
            &t,
            btn_r,
            &labels,
            focus,
            ui.scope_id().with(("series_actions", show.clone())),
        ) {
            act = Some(k);
        }
        match act {
            Some(0) => self.play(
                resume.unwrap_or(season_eps.first().copied().unwrap_or(eps[0])),
                now,
            ),
            Some(1) if resume.is_some() => self.play_from_start(resume.unwrap(), now),
            _ => {}
        }
        let chip_y = poster.bottom().max(btn_r.bottom()) + 12.0;
        let labels: Vec<String> = seasons
            .iter()
            .map(|(n, es)| season_chip_label(*n, es.len()))
            .collect();
        let widths: Vec<f32> = labels
            .iter()
            .map(|label| {
                p.layout_no_wrap(label.clone(), t.font(13.0), Color32::WHITE)
                    .size()
                    .x
                    + 22.0
            })
            .collect();
        let xs = chip_run(&widths, theme::SPACE_XS);
        let content_w = xs
            .last()
            .zip(widths.last())
            .map(|(x, w)| x + w)
            .unwrap_or(0.0);
        let mut season_click: Option<usize> = None;
        let strip = Rect::from_min_size(
            pos2(body.left(), chip_y),
            vec2(body.width(), theme::CONTROL_H),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(strip), |ui| {
            let mut sa = egui::ScrollArea::horizontal()
                .id_salt(("seasons", &show))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false]);
            if ring && idx >= buttons {
                if let Some(&x) = xs.get(season_i) {
                    sa = sa.horizontal_scroll_offset((x - theme::SPACE_LG).max(0.0));
                }
            }
            sa.show(ui, |ui| {
                let (band, _) = ui.allocate_exact_size(
                    vec2(content_w.max(1.0), theme::CONTROL_H),
                    Sense::hover(),
                );
                let p = ui.painter();
                for (i, label) in labels.iter().enumerate() {
                    let cr = Rect::from_min_size(
                        pos2(band.left() + xs[i], band.top()),
                        vec2(widths[i], theme::CONTROL_H),
                    );
                    let on = i == season_i;
                    p.rect_filled(
                        cr,
                        CornerRadius::same(theme::RADIUS_CONTROL),
                        if on {
                            t.sel_strong
                        } else {
                            alpha(Color32::WHITE, 14)
                        },
                    );
                    p.text(
                        cr.center(),
                        Align2::CENTER_CENTER,
                        label,
                        t.font(13.0),
                        if on { Color32::WHITE } else { t.dim },
                    );
                    if ring && on && idx >= buttons {
                        widgets::focus_ring(p, cr, theme::RADIUS_CONTROL as f32, &t);
                    }
                    let resp =
                        ui.interact(cr, ui.scope_id().with(("season", &show, i)), Sense::click());
                    if resp.clicked() {
                        season_click = Some(i);
                    }
                }
            });
        });
        if let Some(i) = season_click {
            self.vod_season = i;
            self.nav.idx = buttons;
            self.nav.list_scroll = true;
        }
        let has_plot = season_eps.iter().any(|&e| {
            let plot = &self.lib.channels[e].plot;
            !plot.is_empty() && plot != &overview
        });
        let has_prog = season_eps.iter().any(|&e| {
            let key = &self.lib.channels[e].key;
            self.s.progress.iter().any(|pr| pr.key == *key)
        });
        // A number with no description is one line. A 78pt row left a blank slab, so a season
        // of six only showed two. The card stops at the last episode when they all fit.
        let tall = has_plot || has_prog;
        let row_h = if tall { 88.0 } else { 52.0 };
        let gap = 6.0;
        let n = season_eps.len() as f32;
        let content_h = if n == 0.0 {
            72.0
        } else {
            24.0 + n * row_h + (n - 1.0) * gap
        };
        let list_top = chip_y + 40.0;
        let list = Rect::from_min_max(
            pos2(body.left(), list_top),
            pos2(body.right(), (list_top + content_h).min(body.bottom())),
        );
        card(&p, list, &t);
        let mut play_ep: Option<usize> = fire
            .filter(|k| *k >= buttons)
            .and_then(|k| season_eps.get(k - buttons).copied());
        let here = ring && idx >= buttons;
        let follow = std::mem::take(&mut self.nav.list_scroll) && here;
        let list_vis = self.nav.list_vis.clone();
        ui.scope_builder(egui::UiBuilder::new().max_rect(list.shrink(12.0)), |ui| {
            ui.spacing_mut().item_spacing.y = gap;
            let mut sa = egui::ScrollArea::vertical()
                .id_salt(("serieseps", &show, season_i))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false]);
            if follow {
                if let Some(o) = crate::nav::follow_offset(
                    idx - buttons,
                    row_h + gap,
                    &list_vis,
                    ui.available_height(),
                ) {
                    sa = sa.vertical_scroll_offset(o);
                }
            }
            let place = here.then(|| format!("{} of {}", idx - buttons + 1, season_eps.len()));
            let out = sa.show_rows(ui, row_h, season_eps.len(), |ui, range| {
                widgets::rail_gutter(ui);
                for k in range.clone() {
                    let e = season_eps[k];
                    let (resp, r) = widgets::row(ui, row_h, false, &t);
                    let focused = ring && idx == k + buttons;
                    if focused {
                        widgets::focus_ring(ui.painter(), r, 12.0, &t);
                    }
                    let name = self.lib.channels[e].name.clone();
                    let tvg = self.lib.channels[e].tvg_name.clone();
                    let key = self.lib.channels[e].key.clone();
                    let ep_title = self.lib.channels[e].ep_title.clone();
                    let plot = self.lib.channels[e].plot.clone();
                    let (mark, _) = crate::model::episode_label(&name);
                    let label = crate::model::best_episode_title(&name, &tvg, &ep_title);
                    let plot = if plot == overview {
                        String::new()
                    } else {
                        plot
                    };
                    let seen_ep = self.s.watched.contains(&key);
                    let prog = self.s.progress.iter().find(|pr| pr.key == key).cloned();
                    let p = ui.painter();
                    let badge_h = (r.height() - 12.0).min(48.0);
                    let badge_w = if badge_h < 46.0 { 52.0 } else { 60.0 };
                    let badge = Rect::from_center_size(
                        pos2(r.left() + 8.0 + badge_w / 2.0, r.center().y),
                        vec2(badge_w, badge_h),
                    );
                    p.rect_filled(
                        badge,
                        CornerRadius::same(10),
                        if focused {
                            t.p.accent
                        } else {
                            alpha(t.p.accent, 46)
                        },
                    );
                    let code = if mark.season > 0 {
                        format!("S{:02}", mark.season)
                    } else {
                        "EP".into()
                    };
                    let num = if mark.episode > 0 {
                        format!("E{:02}", mark.episode)
                    } else {
                        format!("{:02}", k + 1)
                    };
                    p.text(
                        pos2(badge.center().x, badge.center().y - 9.0),
                        Align2::CENTER_CENTER,
                        code,
                        t.font(11.0),
                        alpha(Color32::WHITE, 210),
                    );
                    p.text(
                        pos2(badge.center().x, badge.center().y + 9.0),
                        Align2::CENTER_CENTER,
                        num,
                        t.font(if badge_h < 46.0 { 14.0 } else { 16.0 }),
                        Color32::WHITE,
                    );
                    let text_x = badge.right() + 12.0;
                    let tw = (r.right() - text_x - 96.0).max(40.0);
                    let g = widgets::fit(p, &label, t.font(16.0), t.text, tw);
                    let title_h = g.size().y;
                    let title_y = if plot.is_empty() {
                        r.center().y - title_h / 2.0
                    } else {
                        r.top() + 8.0
                    };
                    p.galley(pos2(text_x, title_y), g, t.text);
                    if !plot.is_empty() {
                        let gp = widgets::fit_rows(p, &plot, t.font(12.5), t.dim, tw, 2);
                        p.galley(pos2(text_x, title_y + title_h + 2.0), gp, t.dim);
                    }
                    if let Some(pr) = &prog {
                        p.text(
                            pos2(r.right() - 16.0, r.top() + 8.0),
                            Align2::RIGHT_TOP,
                            remain(pr.pos_ms, pr.dur_ms),
                            t.font(12.0),
                            t.p.accent_light,
                        );
                        widgets::progress(
                            p,
                            Rect::from_min_size(
                                pos2(text_x, r.bottom() - 12.0),
                                vec2(r.right() - text_x - 16.0, 4.0),
                            ),
                            pr.pos_ms as f32 / pr.dur_ms.max(1) as f32,
                            &t,
                        );
                    } else if seen_ep {
                        p.text(
                            pos2(r.right() - 16.0, r.center().y),
                            Align2::RIGHT_CENTER,
                            "Watched",
                            t.font(12.5),
                            t.p.accent_light,
                        );
                    }
                    if resp.clicked() {
                        play_ep = Some(e);
                    }
                }
                range
            });
            widgets::scroll_rail(
                ui.painter(),
                out.inner_rect,
                out.content_size.y,
                out.state.clamped_offset().y,
                &t,
                place.as_deref(),
            );
            self.nav.list_vis = out.inner;
        });
        if let Some(e) = play_ep {
            self.vod_sel = Some(e);
            self.play(e, now);
        }
    }

    fn vod_detail(&mut self, ui: &mut egui::Ui, ci: usize, eps: &[usize], kind: Kind, now: f64) {
        let t = self.t;
        let c = self.lib.channels[ci].clone();
        let film = if kind == Kind::Movie {
            self.request_vod(&c);
            self.film_detail(&c)
        } else {
            None
        };
        let title = if kind == Kind::Series {
            show_name(&c.name)
        } else {
            c.name.clone()
        };
        let w = ui.available_width();
        let saved = self.s.progress.iter().find(|p| p.key == c.key).cloned();
        let tags = film
            .filter(|d| !d.genre.is_empty())
            .map(|d| d.genre.clone())
            .unwrap_or_else(|| crate::model::genres(kind, &c.group).join(" · "));
        let year = film.map(|d| d.year.clone()).unwrap_or_default();
        let mut parts = vec![
            rating_label(&c.rating),
            year,
            tags,
            clock_len(runtime_secs(c.runtime_s, saved.as_ref().map(|p| p.dur_ms))),
        ];
        if kind == Kind::Series {
            parts.push(format!(
                "{} episode{}",
                eps.len(),
                if eps.len() == 1 { "" } else { "s" }
            ));
        }
        let facts = join_facts(&parts);
        // Play, and From start when there is a saved place. List, later and watched are on Hold OK.
        let ring = self.nav.show_focus() && self.nav.zone == Zone::VodDetail;
        let fire = match self.nav.fire {
            Some((Zone::VodDetail, k)) => Some(k),
            _ => None,
        };
        let show_eps = kind == Kind::Series && eps.len() > 1;
        let resume = saved.is_some();
        let nbtn = if resume { 2 } else { 1 };
        let idx = self.nav.idx;
        let mut hit = fire.filter(|k| *k < nbtn);
        let labels: Vec<(String, bool)> = if resume {
            vec![("Resume".into(), true), ("From start".into(), false)]
        } else {
            vec![("Play".into(), true)]
        };
        let p = ui.painter().with_clip_rect(ui.max_rect());
        let texts: Vec<String> = labels.iter().map(|(s, _)| s.clone()).collect();
        let btn_h = action_block_height(&action_widths(&p, &t, &texts, w), w);
        let title_g = widgets::fit_rows(&p, &title, t.font(21.0), t.text, w, 2);
        let (facts, fact_star) = star_lead(&facts);
        let fact_g = if facts.is_empty() {
            None
        } else {
            Some(widgets::fit_rows(&p, &facts, t.font(13.5), t.dim, w, 2))
        };
        let title_h = title_g.size().y;
        let fact_h = fact_g.as_ref().map(|g| g.size().y + 6.0).unwrap_or(0.0);
        let prog_h = if saved.is_some() { 36.0 } else { 0.0 };
        let area_h = ui.available_height();
        let mut chrome = title_h + 8.0 + fact_h + prog_h + btn_h;
        let mut notes = Vec::new();
        if let Some(d) = film {
            for (label, text) in [("Director", d.director.as_str()), ("Cast", d.cast.as_str())] {
                if !text.is_empty() {
                    let g = widgets::fit(&p, &format!("{label}  {text}"), t.font(12.5), t.dim, w);
                    let h = g.size().y + 4.0;
                    if chrome + h <= area_h {
                        notes.push((g, h));
                        chrome += h;
                    }
                }
            }
        }
        if kind == Kind::Movie && !c.plot.is_empty() {
            for rows in (1..=4).rev() {
                let g = widgets::fit_rows(&p, &c.plot, t.font(12.5), t.dim, w, rows);
                let h = g.size().y + 8.0;
                if chrome + h <= area_h {
                    notes.push((g, h));
                    chrome += h;
                    break;
                }
            }
        }
        self.nav.detail_from = 0;
        self.nav.seasons = 0;
        self.nav.counts[3] = nbtn + if show_eps { eps.len() } else { 0 };
        let poster_budget = (area_h - chrome - 12.0).max(0.0);
        let poster_h = if poster_budget >= 72.0 {
            poster_budget.min(200.0)
        } else {
            0.0
        };
        let used_gap = if poster_h > 0.0 { 12.0 } else { 0.0 };
        let packed = (poster_h + used_gap + chrome).min(area_h.max(1.0));
        let (block, _) = ui.allocate_exact_size(vec2(w, packed), Sense::hover());
        let btn_y = (block.bottom() - btn_h).max(block.top());
        let p = p.with_clip_rect(Rect::from_min_max(block.min, pos2(block.right(), btn_y)));
        let mut y = block.top();
        if poster_h >= 72.0 {
            let pw = (poster_h / 1.5).min(w * 0.62).min(w).max(1.0);
            let ph = (pw * 1.5).min(poster_h);
            let pr =
                Rect::from_center_size(pos2(block.center().x, y + poster_h / 2.0), vec2(pw, ph));
            p.rect_filled(
                pr.translate(vec2(0.0, 6.0)),
                CornerRadius::same(14),
                alpha(Color32::BLACK, 80),
            );
            t.poster(
                &p,
                pr,
                self.art
                    .get_fade(c.logo.as_deref(), crate::art::FADE_DETAIL_S),
                c.hue,
                &initials(&title),
                36.0,
                14,
            );
            y += poster_h + used_gap;
        }
        p.galley(pos2(block.left(), y), title_g, t.text);
        y += title_h + 8.0;
        if let Some(g) = fact_g {
            if fact_star {
                paint_star(&p, pos2(block.left(), y), &g, &t);
            }
            p.galley(pos2(block.left(), y), g, t.dim);
            y += fact_h;
        }
        for (g, h) in notes {
            p.galley(pos2(block.left(), y), g, t.dim);
            y += h;
        }
        if let Some(pr) = &saved {
            widgets::progress(
                &p,
                Rect::from_min_size(pos2(block.left(), y), vec2(w.min(220.0), 6.0)),
                pr.pos_ms as f32 / pr.dur_ms.max(1) as f32,
                &t,
            );
            p.text(
                pos2(block.left(), y + 10.0),
                Align2::LEFT_TOP,
                remain(pr.pos_ms, pr.dur_ms),
                t.font(12.0),
                t.dim,
            );
        }
        let btn_r = Rect::from_min_size(pos2(block.left(), btn_y), vec2(w, btn_h));
        let focus = (ring && idx < nbtn).then_some(idx);
        let id = ui.scope_id().with(("vod_actions", ci));
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(ui.max_rect()));
        let action = action_row(ui, &t, btn_r, &labels, focus, id);
        ui.set_clip_rect(clip);
        if let Some(k) = action {
            hit = Some(k);
        }
        match hit {
            Some(0) => self.play(ci, now),
            Some(1) if resume => self.play_from_start(ci, now),
            _ => {}
        }
        if show_eps {
            ui.add_space(12.0);
            section_label(ui, &t, "Episodes");
            let mut play: Option<usize> = fire
                .filter(|k| *k >= nbtn)
                .and_then(|k| eps.get(k - nbtn).copied());
            let out = egui::ScrollArea::vertical()
                .id_salt(("eps", ci))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .max_height(ui.available_height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    widgets::rail_gutter(ui);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (k, &e) in eps.iter().enumerate() {
                        let (resp, r) = widgets::row(ui, 36.0, false, &t);
                        if ring && idx == k + nbtn {
                            widgets::focus_ring(ui.painter(), r, 8.0, &t);
                            if !ui.clip_rect().contains_rect(r) {
                                ui.scroll_to_rect(r, None);
                            }
                        }
                        let p = ui.painter();
                        t.icon(
                            p,
                            pos2(r.left() + 14.0, r.center().y),
                            10.0,
                            Icon::Play,
                            t.p.accent_light,
                        );
                        let g = widgets::fit(
                            p,
                            &self.lib.channels[e].name,
                            t.font(13.0),
                            t.text,
                            r.width() - 40.0,
                        );
                        p.galley(
                            pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0),
                            g,
                            t.text,
                        );
                        if resp.clicked() {
                            play = Some(e);
                        }
                    }
                });
            widgets::scroll_rail(
                ui.painter(),
                out.inner_rect,
                out.content_size.y,
                out.state.clamped_offset().y,
                &t,
                None,
            );
            if let Some(e) = play {
                self.play(e, now);
            }
        }
    }

    // ------------------------------------------------------------------ Search

    pub fn search(&mut self, ui: &mut egui::Ui) {
        let t = self.t;
        let now = ui.input(|i| i.time);
        let area = ui.max_rect();
        let body = self.header(ui, area, "Search", "Channels, films, shows and programs");
        let bar = Rect::from_min_size(
            body.min,
            vec2(
                if t.aurora {
                    body.width()
                } else {
                    body.width().min(720.0)
                },
                46.0,
            ),
        );
        let ring = self.nav.show_focus();
        let z = self.nav.zone;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
            {
                // A button that opens the on-screen keyboard (OK on the remote).
                let (r, resp) = ui.allocate_exact_size(bar.size(), Sense::CLICK);
                let p = ui.painter();
                if t.aurora {
                    crate::aurora::glass(p, r, 23);
                } else {
                    p.rect_filled(
                        r,
                        CornerRadius::same(theme::RADIUS_CONTROL),
                        theme::mix(t.base, Color32::BLACK, 0.25),
                    );
                    p.rect_stroke(
                        r,
                        CornerRadius::same(theme::RADIUS_CONTROL),
                        Stroke::new(1.0, t.line),
                        StrokeKind::Inside,
                    );
                }
                t.icon(
                    p,
                    pos2(r.left() + 22.0, r.center().y),
                    16.0,
                    Icon::Search,
                    t.dim,
                );
                let (s, col) = if self.query.is_empty() {
                    ("Press OK, type a name, then Done", t.faint)
                } else {
                    (self.query.as_str(), t.text)
                };
                let g = widgets::fit(p, s, t.font(17.0), col, r.width() - 60.0);
                p.galley(
                    pos2(r.left() + 44.0, r.center().y - g.size().y / 2.0),
                    g,
                    col,
                );
                if ring && z == Zone::SearchBox {
                    widgets::focus_ring(p, r, if t.aurora { 23.0 } else { 10.0 }, &t);
                }
                if resp.clicked() {
                    self.nav.zone = Zone::SearchBox;
                    self.open_osk(crate::nav::OskTarget::Query);
                }
            }
        });
        let q = self.query.trim().to_lowercase();
        let rest = Rect::from_min_max(pos2(body.left(), bar.bottom() + 16.0), body.max);
        if q.is_empty() {
            self.nav.search_n = [0; 3];
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
                empty_state(
                    ui,
                    &t,
                    Icon::Search,
                    "Search",
                    "Press OK, type a channel, film, show or programme, then Done.",
                );
            });
            return;
        }
        let fresh = self
            .search_cache
            .as_ref()
            .map_or(true, |(qq, v, _, _, _)| *qq != q || *v != self.version);
        if fresh {
            let mut titles: Vec<SearchTitle> = vec![];
            let mut seen: std::collections::HashMap<(Kind, String), usize> =
                std::collections::HashMap::new();
            for kind in [Kind::Movie, Kind::Series] {
                let list = if kind == Kind::Movie {
                    &self.lib.movies
                } else {
                    &self.lib.series
                };
                for &i in list {
                    let name = &self.lib.channels[i].name;
                    let show = if kind == Kind::Series {
                        show_name(name)
                    } else {
                        name.clone()
                    };
                    let (_, episode) = crate::model::episode_label(name);
                    let show_l = show.to_lowercase();
                    let episode_l = episode.to_lowercase();
                    if !show_l.contains(&q)
                        && !name.to_lowercase().contains(&q)
                        && !episode_l.contains(&q)
                    {
                        continue;
                    }
                    let matched_episode =
                        kind == Kind::Series && !show_l.contains(&q) && episode_l.contains(&q);
                    match seen.get(&(kind, show.clone())) {
                        Some(&k) => {
                            titles[k].ids.push(i);
                            if titles[k].blurb.is_empty() && matched_episode {
                                titles[k].blurb = episode.clone();
                            }
                        }
                        None => {
                            if titles.len() >= 80 {
                                continue;
                            }
                            seen.insert((kind, show.clone()), titles.len());
                            titles.push(SearchTitle {
                                kind,
                                title: show,
                                ids: vec![i],
                                blurb: if matched_episode {
                                    episode
                                } else {
                                    String::new()
                                },
                            });
                        }
                    }
                }
            }
            let chans: Vec<usize> = self
                .lib
                .live
                .iter()
                .copied()
                .filter(|i| self.lib.channels[*i].name.to_lowercase().contains(&q))
                .take(200)
                .collect();
            let mut progs = vec![];
            'outer: for &ci in &self.lib.live {
                let s = self.lib.schedule(ci);
                let from = s.partition_point(|p| p.stop <= self.now);
                for (k, pg) in s.iter().enumerate().skip(from) {
                    if pg.title.to_lowercase().contains(&q) {
                        progs.push((ci, k));
                        if progs.len() >= 200 {
                            break 'outer;
                        }
                    }
                }
            }
            progs.sort_by_key(|(ci, k)| self.lib.schedule(*ci)[*k].start);
            self.search_cache = Some((q.clone(), self.version, titles, chans, progs));
        }
        let (_, _, titles, chans, progs) = self.search_cache.clone().unwrap();
        self.nav.search_n = [titles.len(), chans.len(), progs.len()];
        if std::mem::take(&mut self.nav.search_focus) {
            self.nav.idx = 0;
            self.nav.zone = if !titles.is_empty() {
                Zone::SearchTitles
            } else if !chans.is_empty() {
                Zone::SearchChannels
            } else if !progs.is_empty() {
                Zone::SearchPrograms
            } else {
                Zone::SearchBox
            };
        }
        let z = self.nav.zone;
        let gap = 12.0;
        let col_w = (rest.width() - gap * 2.0) / 3.0;
        let cols_r = [0.0, 1.0, 2.0].map(|i| {
            Rect::from_min_size(
                pos2(rest.left() + i * (col_w + gap), rest.top()),
                vec2(col_w, rest.height()),
            )
        });
        let p = ui.painter().clone();
        for r in &cols_r {
            card(&p, *r, &t);
        }
        let mut play: Option<usize> = None;
        let mut goto: Option<usize> = None;
        let mut open_title: Option<usize> = None;
        let mut menu_for: Option<usize> = None;
        let mut remind: Option<(usize, usize)> = None;
        let idx = self.nav.idx;
        let follow = std::mem::take(&mut self.nav.list_scroll);
        match self.nav.fire {
            Some((Zone::SearchTitles, k)) if k < titles.len() => open_title = Some(k),
            Some((Zone::SearchTitles, k)) if usize::MAX - k < titles.len() => {
                menu_for = Some(titles[usize::MAX - k].ids[0])
            }
            Some((Zone::SearchChannels, k)) if k < chans.len() => goto = Some(chans[k]),
            Some((Zone::SearchChannels, k)) if usize::MAX - k < chans.len() => {
                menu_for = Some(chans[usize::MAX - k])
            }
            // Hold OK on a program: its options (remind, record, watch from start…).
            Some((Zone::SearchPrograms, k)) if k >= progs.len() && usize::MAX - k < progs.len() => {
                let (ci, pk) = progs[usize::MAX - k];
                let st = self.lib.schedule(ci)[pk].start;
                self.programme_menu(ci, st);
            }
            Some((Zone::SearchPrograms, k)) if k < progs.len() => {
                let (ci, pk) = progs[k];
                if self.lib.schedule(ci)[pk].start <= self.now {
                    goto = Some(ci);
                } else {
                    remind = Some((ci, pk));
                }
            }
            _ => {}
        }
        let list_vis = self.nav.list_vis.clone();
        let mut new_vis = None;
        // Films and shows.
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(cols_r[0].shrink(10.0)),
            |ui| {
                section_label(ui, &t, &format!("Films & shows · {}", titles.len()));
                if titles.is_empty() {
                    ui.label(RichText::new("Nothing found").color(t.faint));
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                let here = z == Zone::SearchTitles;
                let mut sa = egui::ScrollArea::vertical()
                    .id_salt("sti")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if follow && here {
                    if let Some(o) =
                        crate::nav::follow_offset(idx, 58.0, &list_vis, ui.available_height())
                    {
                        sa = sa.vertical_scroll_offset(o);
                    }
                }
                let out = sa.show_rows(ui, 56.0, titles.len(), |ui, range| {
                    widgets::rail_gutter(ui);
                    for k in range.clone() {
                        let hit = &titles[k];
                        let (resp, r) = widgets::row(ui, 56.0, false, &t);
                        if ring && here && k == idx {
                            widgets::focus_ring(ui.painter(), r, 8.0, &t);
                        }
                        let ci = hit.ids[0];
                        let c = &self.lib.channels[ci];
                        let p = ui.painter();
                        let pr = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(30.0, 44.0));
                        t.poster(
                            p,
                            pr,
                            self.art.get(c.logo.as_deref()),
                            c.hue,
                            &initials(&hit.title),
                            11.0,
                            5,
                        );
                        let kind_s = if hit.kind == Kind::Movie {
                            "Film"
                        } else {
                            "Show"
                        };
                        let sub = if !hit.blurb.is_empty() {
                            hit.blurb.clone()
                        } else if hit.kind == Kind::Series {
                            format!(
                                "{kind_s}  ·  {} episode{}",
                                hit.ids.len(),
                                if hit.ids.len() == 1 { "" } else { "s" }
                            )
                        } else {
                            kind_s.into()
                        };
                        let g = widgets::fit(p, &hit.title, t.font(14.0), t.text, r.width() - 52.0);
                        p.galley(r.min + vec2(44.0, 8.0), g, t.text);
                        let g2 = widgets::fit(p, &sub, t.font(12.0), t.dim, r.width() - 52.0);
                        p.galley(r.min + vec2(44.0, 30.0), g2, t.dim);
                        if resp.clicked() {
                            open_title = Some(k);
                        }
                    }
                    range
                });
                let place = here.then(|| format!("{} of {}", idx + 1, titles.len().max(1)));
                widgets::scroll_rail(
                    ui.painter(),
                    out.inner_rect,
                    out.content_size.y,
                    out.state.clamped_offset().y,
                    &t,
                    place.as_deref(),
                );
                if here {
                    new_vis = Some(out.inner);
                }
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(cols_r[1].shrink(10.0)),
            |ui| {
                section_label(ui, &t, &format!("Channels · {}", chans.len()));
                if chans.is_empty() {
                    ui.label(RichText::new("Nothing found").color(t.faint));
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                let here = z == Zone::SearchChannels;
                let mut sa = egui::ScrollArea::vertical()
                    .id_salt("sch")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if follow && here {
                    if let Some(o) =
                        crate::nav::follow_offset(idx, 54.0, &list_vis, ui.available_height())
                    {
                        sa = sa.vertical_scroll_offset(o);
                    }
                }
                let out = sa.show_rows(ui, 52.0, chans.len(), |ui, range| {
                    widgets::rail_gutter(ui);
                    for k in range.clone() {
                        let ci = chans[k];
                        let (resp, r) = widgets::row(ui, 52.0, false, &t);
                        if ring && here && k == idx {
                            widgets::focus_ring(ui.painter(), r, 8.0, &t);
                        }
                        let c = &self.lib.channels[ci];
                        let p = ui.painter();
                        t.logo(
                            p,
                            Rect::from_min_size(r.min + vec2(8.0, 9.0), vec2(50.0, 34.0)),
                            self.art.get(c.logo.as_deref()),
                            c.hue,
                            &initials(&c.name),
                            12.0,
                            7,
                        );
                        let g = widgets::fit(p, &c.name, t.font(14.0), t.text, r.width() - 80.0);
                        p.galley(r.min + vec2(70.0, 8.0), g, t.text);
                        let sub = self
                            .lib
                            .program_at(ci, self.now)
                            .map(|p| p.title.clone())
                            .unwrap_or_else(|| c.group.clone());
                        let g2 = widgets::fit(p, &sub, t.font(12.0), t.dim, r.width() - 80.0);
                        p.galley(r.min + vec2(70.0, 28.0), g2, t.dim);
                        if resp.clicked() {
                            goto = Some(ci);
                        }
                        if resp.double_clicked() {
                            play = Some(ci);
                        }
                    }
                    range
                });
                let place = here.then(|| format!("{} of {}", idx + 1, chans.len().max(1)));
                widgets::scroll_rail(
                    ui.painter(),
                    out.inner_rect,
                    out.content_size.y,
                    out.state.clamped_offset().y,
                    &t,
                    place.as_deref(),
                );
                if here {
                    new_vis = Some(out.inner);
                }
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(cols_r[2].shrink(10.0)),
            |ui| {
                section_label(ui, &t, &format!("Programs · {}", progs.len()));
                if progs.is_empty() {
                    ui.label(RichText::new("Nothing found").color(t.faint));
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                let here = z == Zone::SearchPrograms;
                let mut sa = egui::ScrollArea::vertical()
                    .id_salt("spr")
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false]);
                if follow && here {
                    if let Some(o) =
                        crate::nav::follow_offset(idx, 54.0, &list_vis, ui.available_height())
                    {
                        sa = sa.vertical_scroll_offset(o);
                    }
                }
                let out = sa.show_rows(ui, 52.0, progs.len(), |ui, range| {
                    widgets::rail_gutter(ui);
                    for k in range.clone() {
                        let (ci, pk) = progs[k];
                        let pg = &self.lib.schedule(ci)[pk];
                        let (resp, r) = widgets::row(ui, 52.0, false, &t);
                        if ring && here && k == idx {
                            widgets::focus_ring(ui.painter(), r, 8.0, &t);
                        }
                        let p = ui.painter();
                        let live = pg.start <= self.now;
                        p.text(
                            r.min + vec2(8.0, 10.0),
                            Align2::LEFT_TOP,
                            if live {
                                "Now".to_string()
                            } else {
                                hm(pg.start)
                            },
                            t.font(12.0),
                            t.p.accent_light,
                        );
                        p.text(
                            r.min + vec2(8.0, 30.0),
                            Align2::LEFT_TOP,
                            day_label(pg.start, self.now),
                            t.font(10.5),
                            t.faint,
                        );
                        let g = widgets::fit(p, &pg.title, t.font(13.5), t.text, r.width() - 78.0);
                        p.galley(r.min + vec2(62.0, 8.0), g, t.text);
                        let g2 = widgets::fit(
                            p,
                            &self.lib.channels[ci].name,
                            t.font(12.0),
                            t.dim,
                            r.width() - 78.0,
                        );
                        p.galley(r.min + vec2(62.0, 28.0), g2, t.dim);
                        if resp.clicked() {
                            if live {
                                goto = Some(ci);
                            } else {
                                remind = Some((ci, pk));
                            }
                        }
                        if resp.double_clicked() && live {
                            play = Some(ci);
                        }
                    }
                    range
                });
                let place = here.then(|| format!("{} of {}", idx + 1, progs.len().max(1)));
                widgets::scroll_rail(
                    ui.painter(),
                    out.inner_rect,
                    out.content_size.y,
                    out.state.clamped_offset().y,
                    &t,
                    place.as_deref(),
                );
                if here {
                    new_vis = Some(out.inner);
                }
            },
        );
        if let Some(v) = new_vis {
            self.nav.list_vis = v;
        }
        if let Some(ci) = menu_for {
            self.channel_menu(ci);
        }
        if let Some(k) = open_title {
            let hit = titles[k].clone();
            let mut ci = hit.ids[0];
            if hit.kind == Kind::Series && !hit.blurb.is_empty() {
                if let Some(i) = hit.ids.iter().copied().find(|&i| {
                    crate::model::episode_label(&self.lib.channels[i].name).1 == hit.blurb
                }) {
                    ci = i;
                }
            }
            self.vod_cat = None;
            self.vod_query.clear();
            self.vod_show.clear();
            self.vod_sel = Some(ci);
            self.go_screen(if hit.kind == Kind::Movie {
                Screen::Movies
            } else {
                Screen::Shows
            });
            self.nav.zone = Zone::VodDetail;
            self.nav.idx = 0;
        }
        if let Some(ci) = goto {
            self.cat = Cat::All;
            self.sel = Some(ci);
            self.go_screen(Screen::Tv);
            self.sel = Some(ci);
            self.scroll_to_sel = true;
        }
        if let Some(ci) = play {
            self.play(ci, now);
        }
        if let Some((ci, pk)) = remind {
            let pg = self.lib.schedule(ci)[pk].clone();
            self.remind(ci, pg.start, pg.stop, &pg.title, now);
        }
    }
}

/// Every season is a chip, including titles with no episode code (season 0).
pub fn season_chip_label(season: u32, episodes: usize) -> String {
    if season == 0 {
        format!("Other  ·  {episodes}")
    } else {
        format!("Season {season}  ·  {episodes}")
    }
}

/// Left edge of each chip. Nothing is dropped when the run is wider than the screen.
pub fn chip_run(widths: &[f32], gap: f32) -> Vec<f32> {
    let mut x = 0.0;
    let mut xs = Vec::with_capacity(widths.len());
    for w in widths {
        xs.push(x);
        x += w + gap;
    }
    xs
}

fn remain(pos: u64, dur: u64) -> String {
    let left = dur.saturating_sub(pos) / 1000;
    if left >= 3600 {
        format!("{}h {:02}m left", left / 3600, left / 60 % 60)
    } else {
        format!("{}m left", (left / 60).max(1))
    }
}

/// Titles for the Movies / TV Shows grid: one per film, or one per show with its episodes,
/// in genre `cat` (None = all) whose names contain `query`.
fn vod_titles(
    lib: &crate::model::Library,
    kind: Kind,
    cat: Option<usize>,
    query: &str,
) -> Vec<(String, Vec<usize>)> {
    let groups = if kind == Kind::Movie {
        &lib.movie_groups
    } else {
        &lib.series_groups
    };
    let all = if kind == Kind::Movie {
        &lib.movies
    } else {
        &lib.series
    };
    let src: &[usize] = match cat {
        Some(g) if g < groups.len() => &groups[g].channels,
        _ => all,
    };
    let q = query.to_lowercase();
    let mut out: Vec<(String, Vec<usize>)> = vec![];
    let mut idx: std::collections::HashMap<String, usize> = Default::default();
    for &i in src {
        let name = &lib.channels[i].name;
        if !q.is_empty() && !name.to_lowercase().contains(&q) {
            continue;
        }
        let title = if kind == Kind::Series {
            show_name(name)
        } else {
            name.clone()
        };
        match idx.get(&title) {
            Some(&k) if kind == Kind::Series => out[k].1.push(i),
            _ => {
                idx.insert(title.clone(), out.len());
                out.push((title, vec![i]));
            }
        }
    }
    out
}

#[cfg(test)]
mod vod_tests {
    use super::vod_titles;

    #[test]
    fn vod_titles_group_episodes_and_filter() {
        use crate::model::Kind;
        let text = "#EXTM3U\n\
#EXTINF:-1 group-title=\"Drama\",North S01E01\nhttp://s/series/u/p/1.mkv\n\
#EXTINF:-1 group-title=\"Drama\",North S01E02\nhttp://s/series/u/p/2.mkv\n\
#EXTINF:-1 group-title=\"Drama\",South S01E01\nhttp://s/series/u/p/3.mkv\n\
#EXTINF:-1 group-title=\"Films\",Quiet Fields\nhttp://s/movie/u/p/9.mp4\n";
        let mut lib = crate::model::Library::default();
        lib.channels = crate::m3u::parse(text, 1, 0).channels;
        lib.finish();
        let shows = vod_titles(&lib, Kind::Series, None, "");
        let names: Vec<_> = shows.iter().map(|(n, e)| (n.as_str(), e.len())).collect();
        assert_eq!(names, vec![("North", 2), ("South", 1)]);
        assert_eq!(vod_titles(&lib, Kind::Series, None, "sou").len(), 1);
        assert_eq!(vod_titles(&lib, Kind::Movie, None, "").len(), 1);
        assert!(vod_titles(&lib, Kind::Movie, None, "north").is_empty());
    }
}

/// "Show Name S01 E02" -> "Show Name".
pub fn show_name(name: &str) -> String {
    crate::model::show_name(name)
}

const ACTION_H: f32 = 36.0;
const ACTION_GAP: f32 = 8.0;
const ACTION_PAD: f32 = 16.0;

/// "7.8" reads as a star rating. A word such as "PG-13" stays as written.
fn rating_label(raw: &str) -> String {
    let s = raw.trim();
    match rating_score(s) {
        Some(n) if n > 0.0 => format!("★ {s}"),
        Some(_) => String::new(),
        None => s.to_string(),
    }
}

fn rating_score(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let n = if s.contains(',') {
        s.replace(',', ".").parse::<f64>()
    } else {
        s.parse()
    }
    .ok()?;
    n.is_finite().then_some(n)
}

/// The UI font has no "★": a leading one becomes room for the star icon (`paint_star`).
fn star_lead(text: &str) -> (String, bool) {
    match text.strip_prefix("★ ") {
        Some(rest) => (format!("     {rest}"), true),
        None => (text.to_string(), false),
    }
}

/// The star icon in the room `star_lead` left at the start of a galley drawn at `at`.
fn paint_star(p: &egui::Painter, at: egui::Pos2, g: &egui::Galley, t: &theme::Ui) {
    let row_h = g.rows.first().map_or(g.size().y, |r| r.rect().height());
    t.icon(
        p,
        pos2(at.x + 6.0, at.y + row_h / 2.0),
        11.0,
        Icon::Star,
        t.p.accent_light,
    );
}

fn rating_text(raw: &str) -> Option<String> {
    let s = rating_label(raw);
    if s.is_empty() { None } else { Some(s) }
}

/// Hours and minutes. Empty when the length is unknown.
fn clock_len(secs: u32) -> String {
    if secs == 0 {
        return String::new();
    }
    let m = secs / 60;
    if m >= 60 {
        let h = m / 60;
        let rm = m % 60;
        if rm == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {rm}m")
        }
    } else {
        format!("{}m", m.max(1))
    }
}

fn runtime_secs(runtime_s: u32, dur_ms: Option<u64>) -> u32 {
    if runtime_s > 0 {
        runtime_s
    } else {
        dur_ms
            .map(|ms| (ms / 1000).min(u64::from(u32::MAX)) as u32)
            .filter(|s| *s > 0)
            .unwrap_or(0)
    }
}

fn channel_runtime(ch: &crate::model::Channel, progress: &[crate::store::WatchProgress]) -> u32 {
    let dur = progress
        .iter()
        .find(|pr| pr.key == ch.key)
        .map(|pr| pr.dur_ms);
    runtime_secs(ch.runtime_s, dur)
}

fn join_facts(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join("   ·   ")
}

fn action_widths(p: &egui::Painter, t: &theme::Ui, labels: &[String], max_w: f32) -> Vec<f32> {
    let cap = max_w.max(1.0);
    let min_w = 88.0_f32.min(cap);
    labels
        .iter()
        .map(|label| {
            let g = p.layout_no_wrap(label.clone(), t.font(14.0), Color32::WHITE);
            let icon = if widgets::button_icon(label).is_some() {
                widgets::BUTTON_ICON + widgets::BUTTON_ICON_GAP
            } else {
                0.0
            };
            (g.size().x + icon + ACTION_PAD * 2.0).clamp(min_w, cap)
        })
        .collect()
}

fn action_rows(widths: &[f32], max_w: f32) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut x = 0.0;
    for (i, w) in widths.iter().enumerate() {
        if rows.is_empty() || (x > 0.0 && x + w > max_w + 0.5) {
            rows.push(vec![i]);
            x = w + ACTION_GAP;
        } else {
            rows.last_mut().unwrap().push(i);
            x += w + ACTION_GAP;
        }
    }
    rows
}

fn action_block_height(widths: &[f32], max_w: f32) -> f32 {
    if widths.is_empty() {
        return 0.0;
    }
    let n = action_rows(widths, max_w).len() as f32;
    n * ACTION_H + (n - 1.0).max(0.0) * ACTION_GAP
}

/// Paint Play / From start / My list inside `area`. A button that does not fit moves to the next row.
/// Indices stay in label order, which is what the remote already walks.
fn action_row(
    ui: &mut egui::Ui,
    t: &theme::Ui,
    area: Rect,
    labels: &[(String, bool)],
    focus: Option<usize>,
    id: egui::Id,
) -> Option<usize> {
    let texts: Vec<String> = labels.iter().map(|(s, _)| s.clone()).collect();
    let widths = action_widths(ui.painter(), t, &texts, area.width());
    let rows = action_rows(&widths, area.width());
    let mut clicked = None;
    let mut y = area.top();
    for row in rows {
        let mut x = area.left();
        for i in row {
            let w = widths[i];
            let r = Rect::from_min_size(pos2(x, y), vec2(w, ACTION_H));
            let (label, accent) = &labels[i];
            let p = ui.painter();
            if *accent {
                p.rect_filled(r, CornerRadius::same(theme::RADIUS_CONTROL), t.p.accent);
            } else {
                p.rect_filled(
                    r,
                    CornerRadius::same(theme::RADIUS_CONTROL),
                    alpha(Color32::WHITE, 16),
                );
                p.rect_stroke(
                    r,
                    CornerRadius::same(theme::RADIUS_CONTROL),
                    Stroke::new(1.0, t.line),
                    StrokeKind::Inside,
                );
            }
            let icon = widgets::button_icon(label);
            let icon_w = if icon.is_some() {
                widgets::BUTTON_ICON + widgets::BUTTON_ICON_GAP
            } else {
                0.0
            };
            let g = widgets::fit(
                p,
                label,
                t.font(14.0),
                Color32::WHITE,
                (w - ACTION_PAD * 2.0 - icon_w).max(1.0),
            );
            let left = r.center().x - (g.size().x + icon_w) / 2.0;
            if let Some(ic) = icon {
                t.icon(
                    p,
                    pos2(left + widgets::BUTTON_ICON / 2.0, r.center().y),
                    widgets::BUTTON_ICON,
                    ic,
                    Color32::WHITE,
                );
            }
            p.galley(
                pos2(left + icon_w, r.center().y - g.size().y / 2.0),
                g,
                Color32::WHITE,
            );
            if focus == Some(i) {
                widgets::focus_ring(p, r, theme::RADIUS_CONTROL as f32, t);
            }
            let resp = ui.interact(r, id.with(i), Sense::click());
            if resp.hovered() && focus != Some(i) {
                p.rect_stroke(
                    r,
                    CornerRadius::same(theme::RADIUS_CONTROL),
                    Stroke::new(1.5, alpha(Color32::WHITE, 90)),
                    StrokeKind::Outside,
                );
            }
            if resp.clicked() {
                clicked = Some(i);
            }
            x += w + ACTION_GAP;
        }
        y += ACTION_H + ACTION_GAP;
    }
    clicked
}

/// Headline and hint for an empty channel list. It says why the list is empty: still loading,
/// the playlist failed (with the reason), no live channels at all, or just an empty group.
fn empty_list_text(
    cat: Cat,
    loading: Option<&str>,
    errors: &[String],
    no_live: bool,
) -> (String, String) {
    match cat {
        Cat::Favorites => {
            return (
                "No favorites yet".into(),
                "Hold OK on a channel to add it to Favorites.".into(),
            );
        }
        Cat::History => {
            return (
                "Nothing watched yet".into(),
                "Channels you watch show up here.".into(),
            );
        }
        Cat::List(_) => {
            return (
                "This list is empty".into(),
                "Hold OK on a channel and choose Add to list.".into(),
            );
        }
        _ => {}
    }
    if no_live {
        if let Some(status) = loading {
            return ("Loading channels…".into(), status.to_string());
        }
        // Guide failures do not empty the list; a playlist failure does.
        if let Some(e) = errors
            .iter()
            .find(|e| e.starts_with("Playlist"))
            .or(errors.first())
        {
            return (
                "The playlist could not be loaded".into(),
                format!("{e}\nCheck its address and login in Settings > Playlists."),
            );
        }
        return (
            "No live channels".into(),
            "This playlist has no live TV channels. Films and shows are under Movies and TV Shows."
                .into(),
        );
    }
    ("No channels".into(), String::new())
}

#[cfg(test)]
mod tests {
    use super::{
        GUIDE_TIME, action_block_height, action_rows, chip_run, clock_len, empty_list_text,
        join_facts, rating_label, season_chip_label,
    };

    #[test]
    fn clock_and_facts_skip_blanks() {
        assert_eq!(clock_len(0), "");
        assert_eq!(clock_len(45), "1m");
        assert_eq!(clock_len(3600), "1h");
        assert_eq!(clock_len(5400), "1h 30m");
        assert_eq!(rating_label(""), "");
        assert_eq!(rating_label("7.8"), "★ 7.8");
        assert_eq!(rating_label("PG-13"), "PG-13");
        assert_eq!(
            join_facts(&[String::new(), "Drama".into(), "1h 30m".into()]),
            "Drama   ·   1h 30m"
        );
    }

    #[test]
    fn action_buttons_wrap_inside_the_row() {
        let widths = vec![120.0, 110.0, 150.0];
        assert_eq!(action_rows(&widths, 258.0), vec![vec![0, 1], vec![2]]);
        assert_eq!(action_rows(&widths, 700.0), vec![vec![0, 1, 2]]);
        assert!((action_block_height(&widths, 258.0) - (36.0 * 2.0 + 8.0)).abs() < 0.1);
    }

    #[test]
    fn empty_list_says_why() {
        use crate::app::Cat;
        let err = vec![
            "TV guide e.xml: timeout".to_string(),
            "Playlist \"Home\": http status: 404".to_string(),
        ];
        assert_eq!(
            empty_list_text(Cat::Favorites, None, &[], false).0,
            "No favorites yet"
        );
        assert_eq!(
            empty_list_text(Cat::History, None, &[], false).0,
            "Nothing watched yet"
        );
        let (h, hint) = empty_list_text(Cat::All, Some("Loading playlist…"), &[], true);
        assert_eq!(
            (h.as_str(), hint.as_str()),
            ("Loading channels…", "Loading playlist…")
        );
        let (h, hint) = empty_list_text(Cat::All, None, &err, true);
        assert_eq!(h, "The playlist could not be loaded");
        assert!(hint.starts_with("Playlist \"Home\": http status: 404\n"));
        assert_eq!(
            empty_list_text(Cat::All, None, &[], true).0,
            "No live channels"
        );
        // Channels exist elsewhere: an empty group is just empty, with no Favorites hint.
        assert_eq!(
            empty_list_text(Cat::Group(0), None, &err, false),
            ("No channels".to_string(), String::new())
        );
    }

    #[test]
    fn guide_time_labels_follow_the_remote() {
        assert_eq!(
            GUIDE_TIME,
            [
                (1, "‹ Earlier"),
                (2, "Now"),
                (3, "Later ›"),
                (4, "Next day ›")
            ]
        );
    }

    #[test]
    fn every_season_stays_in_the_row_when_it_is_wider_than_the_screen() {
        let seasons = [(1u32, 8usize), (2, 10), (3, 6), (4, 9), (0, 2)];
        let labels: Vec<String> = seasons
            .iter()
            .map(|(n, c)| season_chip_label(*n, *c))
            .collect();
        assert_eq!(labels.len(), seasons.len());
        assert_eq!(labels[0], "Season 1  ·  8");
        assert_eq!(labels[4], "Other  ·  2");
        let widths = vec![120.0; seasons.len()];
        let xs = chip_run(&widths, 8.0);
        assert_eq!(xs.len(), seasons.len());
        let body = 400.0;
        let end = xs[4] + widths[4];
        assert!(end > body);
        assert!((xs[4] - (120.0 + 8.0) * 4.0).abs() < 0.1);
    }
}
