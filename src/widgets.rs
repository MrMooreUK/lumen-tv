//! Painted icons and small reusable visuals.

use crate::theme::{Ui, alpha, hue_color};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    epaint::Mesh, pos2, vec2,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum Icon {
    Tv,
    Guide,
    Movie,
    Shows,
    Search,
    Record,
    Settings,
    Star,
    Play,
    Bell,
    Lock,
    History,
    List,
    Back,
    StarOutline,
    Stop,
    Trash,
    Restart,
    Close,
    Refresh,
    Check,
}

/// Size of the icon drawn before a button's label, and the gap after it.
pub const BUTTON_ICON: f32 = 14.0;
pub const BUTTON_ICON_GAP: f32 = 6.0;

/// The icon for a button, picked from its words so the same action looks the same everywhere.
pub fn button_icon(label: &str) -> Option<Icon> {
    let w = label.trim().to_ascii_lowercase();
    let starts = |p: &str| w.starts_with(p);
    Some(if starts("watch later") || w.contains("watch later") {
        Icon::History
    } else if starts("watch") || starts("play") || starts("resume") {
        Icon::Play
    } else if w == "favorited" {
        Icon::Star
    } else if starts("favorite") || starts("add to favorites") {
        Icon::StarOutline
    } else if (starts("stop") || starts("cancel")) && w.contains("record") || w == "stop" {
        Icon::Stop
    } else if starts("record") {
        Icon::Record
    } else if starts("delete") || starts("remove") {
        Icon::Trash
    } else if starts("from start") || starts("watch from start") {
        Icon::Restart
    } else if w == "cancel" {
        Icon::Close
    } else if starts("try again")
        || starts("check again")
        || starts("check for updates")
        || starts("test connection")
        || starts("update all")
        || starts("refresh")
    {
        Icon::Refresh
    } else {
        return None;
    })
}

/// Four-corner gradient rectangle.
pub fn gradient(p: &Painter, r: Rect, tl: Color32, tr: Color32, bl: Color32, br: Color32) {
    let mut m = Mesh::default();
    let i = m.vertices.len() as u32;
    m.colored_vertex(r.left_top(), tl);
    m.colored_vertex(r.right_top(), tr);
    m.colored_vertex(r.left_bottom(), bl);
    m.colored_vertex(r.right_bottom(), br);
    m.add_triangle(i, i + 1, i + 2);
    m.add_triangle(i + 1, i + 3, i + 2);
    p.add(Shape::mesh(m));
}

/// Rounded rectangle filled with a four-corner gradient (fan mesh from the centre).
pub fn gradient_rounded(
    p: &Painter,
    r: Rect,
    rad: f32,
    tl: Color32,
    tr: Color32,
    bl: Color32,
    br: Color32,
) {
    let rad = rad.min(r.width() / 2.0).min(r.height() / 2.0);
    let col_at = |q: Pos2| {
        let u = ((q.x - r.left()) / r.width()).clamp(0.0, 1.0);
        let v = ((q.y - r.top()) / r.height()).clamp(0.0, 1.0);
        let top = crate::theme::mix(tl, tr, u);
        let bot = crate::theme::mix(bl, br, u);
        crate::theme::mix(top, bot, v)
    };
    let mut m = Mesh::default();
    m.colored_vertex(r.center(), col_at(r.center()));
    let corners = [
        (pos2(r.right() - rad, r.top() + rad), -90.0f32),
        (pos2(r.right() - rad, r.bottom() - rad), 0.0),
        (pos2(r.left() + rad, r.bottom() - rad), 90.0),
        (pos2(r.left() + rad, r.top() + rad), 180.0),
    ];
    let seg = 6;
    for (c, a0) in corners {
        for k in 0..=seg {
            let a = (a0 + 90.0 * k as f32 / seg as f32).to_radians();
            let q = c + vec2(a.cos(), a.sin()) * rad;
            m.colored_vertex(q, col_at(q));
        }
    }
    let n = m.vertices.len() as u32;
    for i in 1..n {
        let j = if i + 1 < n { i + 1 } else { 1 };
        m.add_triangle(0, i, j);
    }
    p.add(Shape::mesh(m));
}

/// Generated logo / poster: rounded gradient tile with initials.
pub fn art_tile(p: &Painter, r: Rect, hue: f32, label: &str, size: f32, radius: u8) {
    // Muted, so a wall of generated posters doesn't out-shout real artwork and the focus ring.
    let a = hue_color(hue, 0.32, 0.46);
    let b = hue_color(hue + 0.08, 0.40, 0.22);
    gradient_rounded(p, r, radius as f32, a, mix_hue(a, b), mix_hue(a, b), b);
    p.rect_stroke(
        r,
        CornerRadius::same(radius),
        Stroke::new(1.0, alpha(Color32::WHITE, 22)),
        StrokeKind::Inside,
    );
    if !label.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(size),
            alpha(Color32::WHITE, 235),
        );
    }
}

/// Tint of the "no logo" placeholder: 0x33FFFFFF (white at 20 %), classes3.dex `C2310.C2311`
/// (drawable 0x7f080124 tinted 872415231), shown by the logo loader `C2210.m5010` when a channel has
/// no logo and while one loads.
pub const LOGO_PLACEHOLDER: Color32 = Color32::from_rgba_premultiplied(0x33, 0x33, 0x33, 0x33);

/// Channel logo. Real picture fitted inside a soft tile (fading in); without one, the original's
/// faint TV placeholder.
pub fn logo(
    p: &Painter,
    r: Rect,
    pic: Option<crate::art::Pic>,
    hue: f32,
    label: &str,
    size: f32,
    radius: u8,
) {
    let _ = (hue, label, size);
    p.rect_filled(r, CornerRadius::same(radius), alpha(Color32::WHITE, 16));
    p.rect_stroke(
        r,
        CornerRadius::same(radius),
        Stroke::new(1.0, alpha(Color32::WHITE, 22)),
        StrokeKind::Inside,
    );
    let fade = pic.as_ref().map(|p| p.opacity).unwrap_or(0.0);
    if fade < 1.0 {
        let s = r.height().min(r.width()) * 0.42;
        icon(
            p,
            r.center(),
            s,
            Icon::Tv,
            LOGO_PLACEHOLDER.gamma_multiply(1.0 - fade),
        );
    }
    let Some(pic) = pic else { return };
    let tex = pic.tex;
    let inner = r.shrink(r.height().min(r.width()) * 0.12);
    let [w, h] = tex.size();
    let k = (inner.width() / w.max(1) as f32).min(inner.height() / h.max(1) as f32);
    let fit = Rect::from_center_size(inner.center(), egui::vec2(w as f32 * k, h as f32 * k));
    p.image(
        tex.id(),
        fit,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE.gamma_multiply(fade),
    );
}

/// Poster or programme picture: fills the whole frame (cropped to fit), rounded corners.
pub fn poster(
    p: &Painter,
    r: Rect,
    pic: Option<crate::art::Pic>,
    hue: f32,
    label: &str,
    size: f32,
    radius: u8,
) {
    let Some(pic) = pic.filter(|p| p.opacity > 0.0) else {
        return art_tile(p, r, hue, label, size, radius);
    };
    if pic.opacity < 1.0 {
        art_tile(p, r, hue, label, size, radius);
    }
    let tex = pic.tex;
    let [w, h] = tex.size();
    let (img, frame) = (w as f32 / h.max(1) as f32, r.width() / r.height().max(1.0));
    let uv = if img > frame {
        let u = frame / img;
        Rect::from_min_max(
            egui::pos2((1.0 - u) / 2.0, 0.0),
            egui::pos2((1.0 + u) / 2.0, 1.0),
        )
    } else {
        let v = img / frame;
        Rect::from_min_max(
            egui::pos2(0.0, (1.0 - v) / 2.0),
            egui::pos2(1.0, (1.0 + v) / 2.0),
        )
    };
    p.add(
        egui::epaint::RectShape::filled(
            r,
            CornerRadius::same(radius),
            Color32::WHITE.gamma_multiply(pic.opacity),
        )
        .with_texture(tex.id(), uv),
    );
    p.rect_stroke(
        r,
        CornerRadius::same(radius),
        Stroke::new(1.0, alpha(Color32::WHITE, 22)),
        StrokeKind::Inside,
    );
}

fn mix_hue(a: Color32, b: Color32) -> Color32 {
    crate::theme::mix(a, b, 0.5)
}

/// Position rail for a list the remote scrolls. The stock bar only appears under a pointer,
/// which a TV never has, so a long list looked endless.
/// Width kept clear on the right of a scrolling list for its rail (`scroll_rail`), so rows,
/// highlights and numbers never run underneath it.
pub const RAIL_GUTTER: f32 = 14.0;

/// Call first inside a scrolling list's contents: narrows them to leave the rail's gutter.
pub fn rail_gutter(ui: &mut egui::Ui) {
    ui.set_max_width((ui.available_width() - RAIL_GUTTER).max(1.0));
}

/// Where toasts were drawn last frame (they are drawn after the screens).
pub fn toast_spots(ctx: &egui::Context) -> Vec<Rect> {
    ctx.data(|d| d.get_temp::<Vec<Rect>>(egui::Id::unique("toast-spots")))
        .unwrap_or_default()
}

pub fn set_toast_spots(ctx: &egui::Context, spots: Vec<Rect>) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("toast-spots"), spots));
}

pub fn scroll_rail(
    p: &Painter,
    view: Rect,
    content_h: f32,
    offset_y: f32,
    t: &Ui,
    place: Option<&str>,
) {
    let view_h = view.height();
    if content_h <= view_h + 8.0 {
        return;
    }
    let track = Rect::from_min_max(
        pos2(
            view.right() - if t.aurora { 6.0 } else { 8.0 },
            view.top() + 4.0,
        ),
        pos2(view.right() - 3.0, view.bottom() - 4.0),
    );
    if !t.aurora {
        p.rect_filled(track, CornerRadius::same(2), alpha(Color32::WHITE, 40));
    }
    let span = (content_h - view_h).max(1.0);
    let thumb_h = (track.height() * (view_h / content_h))
        .max(24.0)
        .min(track.height());
    let travel = (track.height() - thumb_h).max(0.0);
    let y = track.top() + (offset_y.clamp(0.0, span) / span) * travel;
    p.rect_filled(
        Rect::from_min_size(pos2(track.left(), y), vec2(track.width(), thumb_h)),
        CornerRadius::same(2),
        if t.aurora {
            alpha(Color32::WHITE, 125)
        } else {
            t.p.accent_light
        },
    );
    if let Some(place) = place {
        // In the header strip above the list, right-aligned, so it never covers the first row.
        let g = p.layout_no_wrap(place.to_string(), t.font(12.5), t.p.accent_light);
        let mut r = Rect::from_min_size(
            pos2(
                view.right() - g.size().x - 16.0,
                view.top() - g.size().y - 6.0,
            ),
            g.size(),
        );
        // A toast in the header strip would hide it: sit just left of the toast instead.
        for toast in toast_spots(p.ctx()) {
            if toast.intersects(r.expand(4.0)) {
                r = r.translate(vec2(toast.left() - 12.0 - r.right(), 0.0));
            }
        }
        if !t.aurora {
            p.rect_filled(
                r.expand2(vec2(4.0, 2.0)),
                CornerRadius::same(4),
                alpha(t.base, 220),
            );
        }
        p.galley(r.min, g, t.p.accent_light);
    }
}

/// An on/off switch (replaces egui's checkbox, whose box vanished in this theme). The knob
/// slides across as it changes; OK on the remote or a click flips it. `label` may be empty.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, label: &str, t: &Ui) -> egui::Response {
    let track = vec2(46.0, 26.0);
    let g = (!label.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(label.to_string(), t.font(15.0), t.text)
    });
    let w = track.x + g.as_ref().map_or(0.0, |g| 12.0 + g.size().x);
    let (rect, mut resp) = ui.allocate_exact_size(
        vec2(w, crate::theme::CONTROL_H.min(36.0)),
        egui::Sense::click(),
    );
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let k = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let tr = Rect::from_min_size(pos2(rect.left(), rect.center().y - track.y / 2.0), track);
    let p = ui.painter();
    p.rect_filled(
        tr,
        CornerRadius::same(13),
        crate::theme::mix(
            alpha(Color32::WHITE, 38),
            if t.aurora {
                Color32::from_rgb(48, 209, 88)
            } else {
                t.p.accent
            },
            k,
        ),
    );
    if k < 0.5 {
        p.rect_stroke(
            tr,
            CornerRadius::same(13),
            Stroke::new(1.0, t.line),
            StrokeKind::Inside,
        );
    }
    let knob = pos2(tr.left() + 13.0 + k * (track.x - 26.0), tr.center().y);
    p.circle_filled(knob + vec2(0.0, 1.0), 10.0, alpha(Color32::BLACK, 60));
    p.circle_filled(knob, 10.0, Color32::WHITE);
    if let Some(g) = g {
        p.galley(
            pos2(tr.right() + 12.0, rect.center().y - g.size().y / 2.0),
            g,
            t.text,
        );
    }
    let checked = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, checked, label));
    resp
}

pub fn progress(p: &Painter, r: Rect, frac: f32, ui: &Ui) {
    let r2 = CornerRadius::same((r.height() / 2.0) as u8);
    p.rect_filled(r, r2, alpha(Color32::WHITE, 30));
    let mut f = r;
    f.set_width(r.width() * frac.clamp(0.0, 1.0));
    if f.width() > 0.5 {
        p.rect_filled(f, r2, ui.p.accent);
    }
}

pub fn chip(p: &Painter, pos: Pos2, text: &str, fill: Color32, fg: Color32, ui: &Ui) -> Rect {
    let g = p.layout_no_wrap(text.to_string(), ui.font(10.5), fg);
    let r = Rect::from_min_size(pos, g.size() + vec2(12.0, 6.0));
    p.rect_filled(r, CornerRadius::same(5), fill);
    p.galley(r.min + vec2(6.0, 3.0), g, fg);
    r
}

pub fn icon(p: &Painter, c: Pos2, s: f32, which: Icon, col: Color32) {
    let st = Stroke::new(1.7, col);
    let h = s / 2.0;
    match which {
        Icon::Tv => {
            let r = Rect::from_center_size(c - vec2(0.0, s * 0.06), vec2(s, s * 0.68));
            p.rect_stroke(r, CornerRadius::same(3), st, StrokeKind::Middle);
            p.line_segment(
                [
                    pos2(c.x - s * 0.22, r.bottom() + s * 0.16),
                    pos2(c.x + s * 0.22, r.bottom() + s * 0.16),
                ],
                st,
            );
        }
        Icon::Guide => {
            for (i, w) in [0.55f32, 0.95, 0.75].iter().enumerate() {
                let y = c.y - h * 0.6 + i as f32 * h * 0.6;
                p.line_segment(
                    [pos2(c.x - h, y), pos2(c.x - h + s * 0.14, y)],
                    Stroke::new(2.2, col),
                );
                p.line_segment([pos2(c.x - h + s * 0.26, y), pos2(c.x - h + s * w, y)], st);
            }
        }
        Icon::Movie => {
            let r = Rect::from_center_size(c, vec2(s * 0.95, s * 0.72));
            p.rect_stroke(r, CornerRadius::same(3), st, StrokeKind::Middle);
            let tri = vec![
                pos2(c.x - s * 0.13, c.y - s * 0.17),
                pos2(c.x + s * 0.2, c.y),
                pos2(c.x - s * 0.13, c.y + s * 0.17),
            ];
            p.add(Shape::convex_polygon(tri, col, Stroke::NONE));
        }
        Icon::Shows => {
            // Two portrait episode posters. The back one peeks up to the right.
            let card = vec2(s * 0.48, s * 0.72);
            let back = Rect::from_center_size(c + vec2(s * 0.16, -s * 0.1), card);
            p.rect_stroke(back, CornerRadius::same(2), st, StrokeKind::Middle);
            let front = Rect::from_center_size(c + vec2(-s * 0.12, s * 0.08), card);
            p.rect_filled(front, CornerRadius::same(2), alpha(col, 36));
            p.rect_stroke(front, CornerRadius::same(2), st, StrokeKind::Middle);
            let fc = front.center();
            let tri = vec![
                pos2(fc.x - s * 0.07, fc.y - s * 0.11),
                pos2(fc.x + s * 0.11, fc.y),
                pos2(fc.x - s * 0.07, fc.y + s * 0.11),
            ];
            p.add(Shape::convex_polygon(tri, col, Stroke::NONE));
        }
        Icon::Search => {
            p.circle_stroke(c - vec2(s * 0.08, s * 0.08), s * 0.32, st);
            p.line_segment(
                [c + vec2(s * 0.16, s * 0.16), c + vec2(s * 0.42, s * 0.42)],
                Stroke::new(2.2, col),
            );
        }
        Icon::Record => {
            p.circle_stroke(c, s * 0.44, st);
            p.circle_filled(c, s * 0.22, col);
        }
        Icon::Settings => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * s * 0.3, c + d * s * 0.47], Stroke::new(2.6, col));
            }
            p.circle_stroke(c, s * 0.3, st);
            p.circle_stroke(c, s * 0.11, st);
        }
        Icon::Star => {
            let mut pts = vec![];
            for k in 0..10 {
                let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
                let rr = if k % 2 == 0 { h } else { h * 0.45 };
                pts.push(c + vec2(a.cos(), a.sin()) * rr);
            }
            // non-convex: draw as fan of triangles around centre
            for k in 0..10 {
                p.add(Shape::convex_polygon(
                    vec![c, pts[k], pts[(k + 1) % 10]],
                    col,
                    Stroke::NONE,
                ));
            }
        }
        Icon::Play => {
            let tri = vec![
                pos2(c.x - s * 0.28, c.y - s * 0.38),
                pos2(c.x + s * 0.4, c.y),
                pos2(c.x - s * 0.28, c.y + s * 0.38),
            ];
            p.add(Shape::convex_polygon(tri, col, Stroke::NONE));
        }
        Icon::Bell => {
            let r = Rect::from_center_size(c - vec2(0.0, s * 0.05), vec2(s * 0.6, s * 0.62));
            p.rect_stroke(
                r,
                CornerRadius {
                    nw: 9,
                    ne: 9,
                    sw: 1,
                    se: 1,
                },
                st,
                StrokeKind::Middle,
            );
            p.line_segment(
                [
                    pos2(c.x - s * 0.42, r.bottom()),
                    pos2(c.x + s * 0.42, r.bottom()),
                ],
                st,
            );
            p.circle_filled(pos2(c.x, r.bottom() + s * 0.14), s * 0.08, col);
        }
        Icon::Lock => {
            let r = Rect::from_center_size(c + vec2(0.0, s * 0.14), vec2(s * 0.7, s * 0.5));
            p.rect_filled(r, CornerRadius::same(2), col);
            p.circle_stroke(pos2(c.x, r.top()), s * 0.22, st);
        }
        Icon::History => {
            p.circle_stroke(c, s * 0.42, st);
            p.line_segment([c, c - vec2(0.0, s * 0.26)], st);
            p.line_segment([c, c + vec2(s * 0.2, 0.0)], st);
        }
        Icon::List => {
            for i in 0..3 {
                let y = c.y - h * 0.6 + i as f32 * h * 0.6;
                p.line_segment([pos2(c.x - h, y), pos2(c.x + h, y)], st);
            }
        }
        Icon::StarOutline => {
            let mut pts = vec![];
            for k in 0..10 {
                let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
                let rr = if k % 2 == 0 { h } else { h * 0.45 };
                pts.push(c + vec2(a.cos(), a.sin()) * rr);
            }
            p.add(Shape::closed_line(pts, st));
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(c, vec2(s * 0.62, s * 0.62)),
                CornerRadius::same(2),
                col,
            );
        }
        Icon::Trash => {
            let body = Rect::from_min_max(
                pos2(c.x - s * 0.3, c.y - s * 0.22),
                pos2(c.x + s * 0.3, c.y + s * 0.46),
            );
            p.rect_stroke(
                body,
                CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 2,
                    se: 2,
                },
                st,
                StrokeKind::Middle,
            );
            p.line_segment(
                [
                    pos2(c.x - s * 0.44, c.y - s * 0.3),
                    pos2(c.x + s * 0.44, c.y - s * 0.3),
                ],
                st,
            );
            p.line_segment(
                [
                    pos2(c.x - s * 0.13, c.y - s * 0.44),
                    pos2(c.x + s * 0.13, c.y - s * 0.44),
                ],
                st,
            );
            for dx in [-0.1f32, 0.1] {
                p.line_segment(
                    [
                        pos2(c.x + s * dx, c.y - s * 0.08),
                        pos2(c.x + s * dx, c.y + s * 0.32),
                    ],
                    st,
                );
            }
        }
        Icon::Restart => {
            // Skip back to the start: a bar and a left-pointing triangle.
            p.rect_filled(
                Rect::from_center_size(pos2(c.x - s * 0.34, c.y), vec2(s * 0.12, s * 0.66)),
                CornerRadius::same(1),
                col,
            );
            let tri = vec![
                pos2(c.x - s * 0.22, c.y),
                pos2(c.x + s * 0.36, c.y - s * 0.34),
                pos2(c.x + s * 0.36, c.y + s * 0.34),
            ];
            p.add(Shape::convex_polygon(tri, col, Stroke::NONE));
        }
        Icon::Close => {
            let k = s * 0.32;
            p.line_segment([c + vec2(-k, -k), c + vec2(k, k)], Stroke::new(2.0, col));
            p.line_segment([c + vec2(-k, k), c + vec2(k, -k)], Stroke::new(2.0, col));
        }
        Icon::Refresh => {
            // A circular arrow, open at the top right.
            let r = s * 0.38;
            let pts: Vec<Pos2> = (0..=20)
                .map(|k| {
                    let a = (-50.0f32 + 290.0 * k as f32 / 20.0).to_radians();
                    c + vec2(a.cos(), a.sin()) * r
                })
                .collect();
            let end = *pts.last().unwrap();
            p.add(Shape::line(pts, st));
            let tri = vec![
                end + vec2(-s * 0.2, -s * 0.02),
                end + vec2(s * 0.12, -s * 0.16),
                end + vec2(s * 0.06, s * 0.2),
            ];
            p.add(Shape::convex_polygon(tri, col, Stroke::NONE));
        }
        Icon::Check => {
            let st = Stroke::new(2.2, col);
            p.line_segment([c + vec2(-s * 0.36, 0.0), c + vec2(-s * 0.1, s * 0.28)], st);
            p.line_segment(
                [c + vec2(-s * 0.1, s * 0.28), c + vec2(s * 0.4, -s * 0.3)],
                st,
            );
        }
        Icon::Back => {
            p.line_segment(
                [c + vec2(s * 0.15, -s * 0.35), c + vec2(-s * 0.2, 0.0)],
                Stroke::new(2.2, col),
            );
            p.line_segment(
                [c + vec2(-s * 0.2, 0.0), c + vec2(s * 0.15, s * 0.35)],
                Stroke::new(2.2, col),
            );
        }
    }
}

#[derive(Clone, Copy)]
struct RingTarget {
    rect: Rect,
    radius: f32,
    clip: Rect,
}

fn ring_id() -> egui::Id {
    egui::Id::unique("focus_ring_target")
}

/// The remote-control focus ring: marks `r` as focused this frame. The ring itself is drawn once
/// per frame by `FocusRing::paint`, which glides it from the previous item to this one.
pub fn focus_ring(p: &Painter, r: Rect, radius: f32, _t: &Ui) {
    let target = RingTarget {
        rect: r,
        radius,
        clip: p.clip_rect(),
    };
    p.ctx().data_mut(|d| d.insert_temp(ring_id(), Some(target)));
}

/// The gliding focus ring (one per app).
#[derive(Default)]
pub struct FocusRing {
    cur: Option<(Rect, f32)>,
    clip: Option<Rect>,
    last: f64,
}

impl FocusRing {
    /// Draw the ring above everything, easing towards this frame's focused item (≈120 ms).
    pub fn paint(&mut self, ctx: &egui::Context, t: &Ui) {
        let now = ctx.input(|i| i.time);
        let dt = (now - self.last).clamp(0.0, 0.1) as f32;
        self.last = now;
        let Some(tg) = ctx
            .data_mut(|d| d.remove_temp::<Option<RingTarget>>(ring_id()))
            .flatten()
        else {
            self.cur = None;
            return;
        };
        let k = 1.0 - (-dt * if t.aurora { 32.0 } else { 26.0 }).exp();
        let (rect, radius) = match self.cur {
            // Far jumps (another screen or panel) appear in place instead of flying across.
            Some((c, cr))
                if (c.center() - tg.rect.center()).length()
                    < (if t.aurora { 245.0 } else { 700.0 })
                    && dt > 0.0 =>
            {
                let lerp = |a: f32, b: f32| a + (b - a) * k;
                let r = Rect::from_min_max(
                    egui::pos2(lerp(c.min.x, tg.rect.min.x), lerp(c.min.y, tg.rect.min.y)),
                    egui::pos2(lerp(c.max.x, tg.rect.max.x), lerp(c.max.y, tg.rect.max.y)),
                );
                (r, lerp(cr, tg.radius))
            }
            _ => (tg.rect, tg.radius),
        };
        let settled =
            (rect.min - tg.rect.min).length() < 0.5 && (rect.max - tg.rect.max).length() < 0.5;
        self.cur = Some(if settled {
            (tg.rect, tg.radius)
        } else {
            (rect, radius)
        });
        if !settled {
            ctx.request_repaint();
        }
        // While gliding between panels, allow both panels' areas.
        let clip = if settled {
            tg.clip
        } else {
            self.clip.map_or(tg.clip, |c| c.union(tg.clip))
        };
        if settled {
            self.clip = Some(tg.clip);
        }
        let p = ctx
            .layer_painter(egui::LayerId::new(egui::Order::Tooltip, ring_id()))
            .with_clip_rect(clip.expand(6.0));
        if t.aurora {
            let r = rect.expand(2.0);
            let rad = (radius + 2.0) as u8;
            p.rect_stroke(
                r,
                rad,
                Stroke::new(4.0, alpha(t.p.accent_light, 44)),
                StrokeKind::Outside,
            );
            p.rect_stroke(
                r,
                rad,
                Stroke::new(2.0, Color32::WHITE),
                StrokeKind::Outside,
            );
            return;
        }
        let r = rect.expand(3.0);
        p.rect_stroke(
            r,
            CornerRadius::same((radius + 3.0).min(255.0) as u8),
            Stroke::new(2.5, t.p.accent_light),
            egui::StrokeKind::Outside,
        );
    }
}

/// Clickable row area with hover/selected background. Returns the response.
/// Not keyboard-focusable: the remote moves its own focus (see nav.rs).
/// How a list row is marked. Only the row the remote is on is filled; the current choice of a
/// list the remote is not in (the group while browsing channels, the settings tab while
/// changing a setting) keeps only its bar, so one thing on screen looks focused at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    None,
    Selected,
    Focused,
}

impl Mark {
    /// `Focused` when chosen and the remote is in this list, `Selected` when only chosen.
    pub fn of(chosen: bool, here: bool) -> Mark {
        match (chosen, here) {
            (false, _) => Mark::None,
            (true, true) => Mark::Focused,
            (true, false) => Mark::Selected,
        }
    }
}

pub fn row(ui: &mut egui::Ui, h: f32, selected: bool, t: &Ui) -> (egui::Response, Rect) {
    row_mark(ui, h, if selected { Mark::Focused } else { Mark::None }, t)
}

pub fn row_mark(ui: &mut egui::Ui, h: f32, mark: Mark, t: &Ui) -> (egui::Response, Rect) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), egui::Sense::CLICK);
    let p = ui.painter();
    let rad = CornerRadius::same(crate::theme::RADIUS_ROW);
    if t.aurora {
        let k =
            ui.ctx()
                .animate_bool_with_time(resp.id.with("highlight"), mark == Mark::Focused, 0.14);
        let rest = if mark == Mark::Selected {
            t.sel
        } else if resp.hovered() {
            t.hover
        } else {
            Color32::TRANSPARENT
        };
        if rest != Color32::TRANSPARENT || k > 0.0 {
            p.rect_filled(r, rad, crate::theme::mix(rest, t.sel_strong, k));
        }
        return (resp, r);
    }
    let bar = Rect::from_min_size(r.min + vec2(0.0, 8.0), vec2(3.0, (h - 16.0).max(8.0)));
    match mark {
        Mark::Focused => {
            p.rect_filled(r, rad, t.sel_strong);
            p.rect_filled(bar, CornerRadius::same(2), t.p.accent_light);
        }
        Mark::Selected => {
            p.rect_filled(r, rad, alpha(Color32::WHITE, 8));
            p.rect_filled(bar, CornerRadius::same(2), t.p.accent_light);
        }
        Mark::None if resp.hovered() => {
            p.rect_filled(r, rad, t.hover);
        }
        Mark::None => {}
    }
    (resp, r)
}

/// Shared panel for a toast, a playback error, and the sound-sync card.
pub fn status_card(p: &Painter, r: Rect, t: &Ui) {
    if t.aurora {
        p.rect_filled(r, 18, alpha(t.base, 241));
        return crate::aurora::glass(p, r, 18);
    }
    let rad = CornerRadius::same(crate::theme::RADIUS_CARD);
    p.rect_filled(r, rad, alpha(t.panel, 235));
    p.rect_stroke(r, rad, Stroke::new(1.0, t.line), StrokeKind::Inside);
    let bar_h = (r.height() - 24.0).max(8.0);
    p.rect_filled(
        Rect::from_min_size(r.min + vec2(0.0, 12.0), vec2(3.0, bar_h)),
        CornerRadius::same(2),
        t.p.accent,
    );
}

/// Text truncated with an ellipsis to fit `width`.
pub fn fit(
    p: &Painter,
    text: &str,
    font: egui::FontId,
    col: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, col);
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    p.layout_job(job)
}

pub fn fit_rows(
    p: &Painter,
    text: &str,
    font: egui::FontId,
    col: Color32,
    width: f32,
    rows: usize,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, col, width.max(1.0));
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: rows,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    p.layout_job(job)
}

/// "OK  try again     Back  close" → [("OK", "try again"), ("Back", "close")]: pairs are
/// separated by three or more spaces, a key from its words by two.
pub fn hint_pairs(text: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for part in text.split("   ").map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once("  ") {
            Some((k, v)) => out.push((k.trim().to_string(), v.trim().to_string())),
            None => out.push((String::new(), part.to_string())),
        }
    }
    out
}

/// A key on the remote drawn as a keycap: outlined pill, 13 pt Medium.
pub fn keycap(p: &Painter, left_center: Pos2, key: &str, t: &Ui) -> f32 {
    let g = p.layout_no_wrap(key.to_string(), t.font_medium(13.0), t.text);
    let r = Rect::from_min_size(
        pos2(left_center.x, left_center.y - 12.0),
        vec2(g.size().x + 14.0, 24.0),
    );
    p.rect_filled(r, CornerRadius::same(6), alpha(Color32::WHITE, 14));
    p.rect_stroke(
        r,
        CornerRadius::same(6),
        Stroke::new(1.0, alpha(Color32::WHITE, 90)),
        StrokeKind::Inside,
    );
    p.galley(
        pos2(r.left() + 7.0, r.center().y - g.size().y / 2.0),
        g,
        t.text,
    );
    r.width()
}

/// One line of remote hints (keycap + words, repeated), the one style used everywhere.
/// `anchor` is the left, centre or right end of the line at its vertical middle.
pub fn hints(p: &Painter, anchor: Pos2, align: egui::Align, text: &str, t: &Ui) -> Rect {
    let pairs = hint_pairs(text);
    let label_font = t.font(15.0);
    let widths: Vec<(f32, f32)> = pairs
        .iter()
        .map(|(k, v)| {
            let kw = if k.is_empty() {
                0.0
            } else {
                p.layout_no_wrap(k.clone(), t.font_medium(13.0), t.text)
                    .size()
                    .x
                    + 14.0
                    + 8.0
            };
            (
                kw,
                p.layout_no_wrap(v.clone(), label_font.clone(), t.dim)
                    .size()
                    .x,
            )
        })
        .collect();
    let gap = 22.0;
    let total: f32 =
        widths.iter().map(|(k, v)| k + v).sum::<f32>() + gap * pairs.len().saturating_sub(1) as f32;
    let mut x = match align {
        egui::Align::Min => anchor.x,
        egui::Align::Center => anchor.x - total / 2.0,
        egui::Align::Max => anchor.x - total,
    };
    let start = x;
    for ((k, v), (kw, _)) in pairs.iter().zip(widths.iter()) {
        if !k.is_empty() {
            keycap(p, pos2(x, anchor.y), k, t);
            x += kw;
        }
        let g = p.layout_no_wrap(v.clone(), label_font.clone(), t.dim);
        let w = g.size().x;
        p.galley(pos2(x, anchor.y - g.size().y / 2.0), g, t.dim);
        x += w + gap;
    }
    Rect::from_min_max(
        pos2(start, anchor.y - 12.0),
        pos2(start + total, anchor.y + 12.0),
    )
}

/// Small up and down arrows centred on `c`: marks an item being moved with Up / Down.
pub fn move_arrows(p: &Painter, c: Pos2, col: Color32) {
    let tri = |tip: Pos2, dy: f32| {
        vec![
            tip,
            pos2(tip.x - 5.0, tip.y + dy),
            pos2(tip.x + 5.0, tip.y + dy),
        ]
    };
    p.add(egui::Shape::convex_polygon(
        tri(pos2(c.x, c.y - 9.0), 6.0),
        col,
        Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        tri(pos2(c.x, c.y + 9.0), -6.0),
        col,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn aurora_focus_tracks_rows_at_different_frame_rates_and_snaps_across_panels() {
        let t = Ui::new(crate::theme::AURORA, 1);
        for hz in [30, 60, 120] {
            let ctx = egui::Context::default();
            let mut ring = FocusRing::default();
            let mut step = |frame: i32, x: f32, y: f32| {
                let input = egui::RawInput {
                    time: Some(frame as f64 / hz as f64),
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| {
                    focus_ring(
                        ui.painter(),
                        Rect::from_min_size(pos2(x, y), vec2(180.0, 60.0)),
                        10.0,
                        &t,
                    );
                    ring.paint(&ctx, &t);
                })
                .drop_without_applying_deltas();
                ring.cur.unwrap().0.min
            };
            let mut prev = step(0, 42.0, 80.0);
            for frame in 1..=hz / 5 {
                let next = step(frame, 42.0, 143.0);
                assert!(next.y >= prev.y && next.y <= 143.0);
                if frame == 1 {
                    assert!(next.y > 80.0 && next.y < 143.0);
                }
                prev = next;
            }
            assert_eq!(prev.y, 143.0);
            assert_eq!(step(hz / 5 + 1, 500.0, 300.0), pos2(500.0, 300.0));
        }
    }
}
