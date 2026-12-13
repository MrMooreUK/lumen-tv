//! Aurora's materials and scalable symbols. All geometry is in logical TV points.
use crate::theme::{self, Ui, alpha, mix};
use crate::widgets::{self, Icon, gradient_rounded};
use eframe::egui::{
    self, Align2, Color32 as Color, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};

const WHITE: Color = Color::WHITE;
pub const INK: Color = Color::from_rgb(18, 22, 42);
const BLUE: Color = Color::from_rgb(66, 113, 250);
const VIOLET: Color = Color::from_rgb(144, 87, 244);
const ICE: Color = Color::from_rgb(111, 227, 250);

/// A small vertex grid keeps the broad pools of light continuous behind all the panels.
/// No offscreen buffers, blur passes, or idle animation on the TV.
pub fn backdrop(p: &Painter, r: Rect) {
    let mut mesh = egui::epaint::Mesh::default();
    const N: u32 = 28;
    for j in 0..=N {
        for i in 0..=N {
            let x = i as f32 / N as f32;
            let y = j as f32 / N as f32;
            let light = |u: f32, v: f32, w: f32, h: f32| {
                (-((x - u) / w).powi(2) - ((y - v) / h).powi(2)).exp()
            };
            let a = light(0.10, 0.06, 0.36, 0.45);
            let b = light(0.77, -0.12, 0.37, 0.47);
            let c = light(1.02, 0.95, 0.35, 0.55);
            let col = Color::from_rgb(
                (10. + 26. * a + 63. * b + 3. * c) as u8,
                (11. + 49. * a + 24. * b + 29. * c) as u8,
                (24. + 86. * a + 77. * b + 39. * c) as u8,
            );
            mesh.colored_vertex(r.min + r.size() * vec2(x, y), col);
            if i > 0 && j > 0 {
                let k = j * (N + 1) + i;
                mesh.add_triangle(k - N - 2, k - N - 1, k);
                mesh.add_triangle(k - N - 2, k, k - 1);
            }
        }
    }
    p.add(Shape::mesh(mesh));
}

pub fn glass(p: &Painter, r: Rect, radius: u8) {
    let shadow = egui::Shadow {
        offset: [0, 5],
        blur: 14,
        spread: 0,
        color: alpha(Color::BLACK, 44),
    };
    p.add(shadow.as_shape(r, radius));
    gradient_rounded(
        p,
        r,
        radius as f32,
        alpha(WHITE, 27),
        alpha(WHITE, 16),
        alpha(WHITE, 16),
        alpha(WHITE, 10),
    );
    p.rect_stroke(
        r,
        radius,
        Stroke::new(0.8, alpha(WHITE, 38)),
        StrokeKind::Inside,
    );
}

pub fn brand(p: &Painter, r: Rect) {
    let s = r.width();
    gradient_rounded(p, r, s * 0.3, ICE, BLUE, BLUE, VIOLET);
    p.rect_stroke(
        r,
        (s * 0.3) as u8,
        Stroke::new(1., alpha(WHITE, 92)),
        StrokeKind::Inside,
    );
    play(p, r.center() + vec2(s * 0.03, 0.), s * 0.62, WHITE);
}

// Soft folds of colour for empty artwork. Each ribbon fades out inside the rounded
// bounds, so the same drawing works on both wide preview cards and tall posters.
pub fn ribbons(p: &Painter, r: Rect, hue: f32) {
    let mut mesh = egui::epaint::Mesh::default();
    let phase = hue * std::f32::consts::TAU;
    for i in 0..3 {
        let k = i as f32;
        let col = mix(theme::hue_color(hue + 0.08 * k, 0.45, 1.), WHITE, 0.32);
        for j in 0..=32 {
            let x = j as f32 / 32.;
            let edge = (x * std::f32::consts::PI).sin().max(0.);
            let y = 0.51 + (x * 5. + phase + k * 1.2).sin() * 0.17 + (x - 0.5) * (0.5 - k * 0.35);
            let pt = r.min + r.size() * vec2(x, y);
            let h = (0.18 + 0.07 * k) * r.height() * edge;
            let n = mesh.vertices.len() as u32;
            mesh.colored_vertex(
                pt - vec2(0., h.min(pt.y - r.top() - 2.)),
                Color::TRANSPARENT,
            );
            mesh.colored_vertex(pt, alpha(col, (edge * 87.) as u8));
            mesh.colored_vertex(
                pt + vec2(0., h.min(r.bottom() - pt.y - 2.)),
                Color::TRANSPARENT,
            );
            if j > 0 {
                for a in [n, n + 1] {
                    mesh.add_triangle(a - 3, a, a + 1);
                    mesh.add_triangle(a - 3, a + 1, a - 2);
                }
            }
        }
    }
    p.add(Shape::mesh(mesh));
}

fn tile(p: &Painter, r: Rect, hue: f32, label: &str, size: f32, radius: u8) {
    let a = theme::hue_color(hue, 0.58, 0.92);
    let b = theme::hue_color(hue + 0.14, 0.76, 0.52);
    gradient_rounded(
        p,
        r,
        radius as f32,
        a,
        mix(a, b, 0.65),
        mix(a, b, 0.48),
        mix(b, INK, 0.55),
    );
    p.rect_stroke(
        r,
        radius,
        Stroke::new(0.8, alpha(WHITE, 50)),
        StrokeKind::Inside,
    );
    let portrait = r.height() > r.width() && r.width() > 68.;
    if portrait {
        ribbons(p, r, hue);
    }
    let font = egui::FontId::new(size.min(r.height() * 0.55), theme::bold());
    let g = widgets::fit(p, label, font, WHITE, r.width() - 4.);
    let at = if portrait {
        pos2(r.center().x, r.bottom() - r.height() * 0.2)
    } else {
        r.center()
    };
    p.galley(at - g.size() / 2., g, WHITE);
}

impl Ui {
    pub fn logo(
        &self,
        p: &Painter,
        r: Rect,
        pic: Option<crate::art::Pic>,
        hue: f32,
        label: &str,
        size: f32,
        radius: u8,
    ) {
        if self.aurora && pic.is_none() {
            tile(p, r, hue, label, size, radius);
        } else {
            widgets::logo(p, r, pic, hue, label, size, radius);
        }
    }
    pub fn poster(
        &self,
        p: &Painter,
        r: Rect,
        pic: Option<crate::art::Pic>,
        hue: f32,
        label: &str,
        size: f32,
        radius: u8,
    ) {
        if self.aurora && pic.is_none() {
            tile(p, r, hue, label, size, radius);
        } else {
            widgets::poster(p, r, pic, hue, label, size, radius);
        }
    }
    pub fn icon(&self, p: &Painter, c: Pos2, s: f32, which: Icon, col: Color) {
        if !self.aurora {
            return widgets::icon(p, c, s, which, col);
        }
        symbol(p, c, s, which, col);
    }
}

/// Rounded triangle with a slightly offset optical centre.
fn play(p: &Painter, c: Pos2, s: f32, col: Color) {
    let mut pts = Vec::with_capacity(21);
    for (x, y, start) in [(-0.25, -0.33, 180.), (0.34, 0., 300.), (-0.25, 0.33, 60.)] {
        for k in 0..=6 {
            let a = (start + 20. * k as f32).to_radians();
            pts.push(c + vec2(x + 0.085 * a.cos(), y + 0.085 * a.sin()) * s);
        }
    }
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

// A 24-unit grid, with rounded stroke terminals even at the smallest action-button sizes.
fn symbol(p: &Painter, c: Pos2, s: f32, which: Icon, col: Color) {
    let u = s / 24.;
    let at = |x: f32, y: f32| c + vec2(x - 12., y - 12.) * u;
    let w = (u * 2.05).max(1.15);
    let st = Stroke::new(w, col);
    let path = |v: &[(f32, f32)]| {
        let pts: Vec<_> = v.iter().map(|&(x, y)| at(x, y)).collect();
        for q in [pts[0], pts[pts.len() - 1]] {
            p.circle_filled(q, w * 0.5, col);
        }
        p.add(Shape::line(pts, st));
    };
    let frame = |x, y, a, b, r: f32| {
        p.rect_stroke(
            Rect::from_min_max(at(x, y), at(a, b)),
            (r * u).round() as u8,
            st,
            StrokeKind::Middle,
        );
    };
    match which {
        Icon::Tv => {
            frame(1.5, 3.5, 22.5, 17.5, 3.);
            path(&[(7., 21.), (17., 21.)]);
        }
        Icon::Guide => {
            frame(2., 3., 22., 21., 3.);
            path(&[(2., 9.), (22., 9.)]);
            path(&[(2., 15.), (22., 15.)]);
            path(&[(9., 3.), (9., 9.)]);
            path(&[(15., 9.), (15., 15.)]);
            path(&[(7., 15.), (7., 21.)]);
        }
        Icon::Movie => {
            frame(2., 3., 22., 21., 3.);
            for y in [7., 17.] {
                path(&[(2., y), (22., y)]);
                for x in [7., 12., 17.] {
                    path(&[(x, y), (x, if y < 12. { 3. } else { 21. })]);
                }
            }
        }
        Icon::Shows => {
            path(&[(7., 2.), (17., 2.)]);
            path(&[(4.5, 5.5), (19.5, 5.5)]);
            frame(2., 9., 22., 22., 3.);
            play(p, at(12., 15.5), s * 0.34, col);
        }
        Icon::Search => {
            p.circle_stroke(at(10., 10.), 7.7 * u, st);
            path(&[(15.6, 15.6), (22., 22.)]);
        }
        Icon::Record => {
            p.circle_stroke(c, 10. * u, st);
            p.circle_filled(c, 5.6 * u, col);
        }
        Icon::Settings => {
            let mut pts = Vec::with_capacity(48);
            for i in 0..8 {
                for (offset, r) in [
                    (-19., 8.4),
                    (-13., 8.65),
                    (-9., 10.9),
                    (9., 10.9),
                    (13., 8.65),
                    (19., 8.4),
                ] {
                    let a = (45. * i as f32 + offset).to_radians();
                    pts.push(c + vec2(a.cos(), a.sin()) * (r * u));
                }
            }
            p.add(Shape::closed_line(pts, Stroke::new(w * 0.86, col)));
            p.circle_stroke(c, 3.65 * u, st);
        }
        Icon::Play => play(p, c, s, col),
        Icon::List => {
            for y in [5., 12., 19.] {
                p.circle_filled(at(3., y), 1.5 * u, col);
                path(&[(8., y), (21., y)]);
            }
        }
        Icon::Back => path(&[(16., 3.), (7., 12.), (16., 21.)]),
        Icon::Check => path(&[(3., 12.), (9., 18.), (21., 5.)]),
        Icon::Close => {
            path(&[(5., 5.), (19., 19.)]);
            path(&[(5., 19.), (19., 5.)]);
        }
        Icon::History => {
            p.circle_stroke(c, 10. * u, st);
            path(&[(12., 6.), (12., 12.), (16., 14.)]);
        }
        Icon::Lock => {
            p.circle_stroke(at(12., 9.), 5.2 * u, st);
            p.rect_filled(
                Rect::from_min_max(at(3.5, 9.), at(20.5, 22.)),
                (3. * u).round() as u8,
                col,
            );
        }
        Icon::Bell => {
            path(&[
                (3., 18.),
                (5., 15.),
                (5.7, 9.),
                (6.5, 6.),
                (9., 4.),
                (12., 3.4),
                (15., 4.),
                (17.5, 6.),
                (18.3, 9.),
                (19., 15.),
                (21., 18.),
                (3., 18.),
            ]);
            path(&[(10., 21.), (12., 22.), (14., 21.)]);
        }
        Icon::Star | Icon::StarOutline => {
            let pts: Vec<_> = (0..10)
                .map(|k| {
                    let a = (36. * k as f32 - 90.).to_radians();
                    c + vec2(a.cos(), a.sin()) * u * if k % 2 == 0 { 10.8 } else { 5.4 }
                })
                .collect();
            if which == Icon::Star {
                let mut m = egui::epaint::Mesh::default();
                m.colored_vertex(c, col);
                for q in &pts {
                    m.colored_vertex(*q, col);
                }
                for k in 0..10 {
                    m.add_triangle(0, k + 1, (k + 1) % 10 + 1);
                }
                p.add(Shape::mesh(m));
            }
            p.add(Shape::closed_line(
                pts,
                Stroke::new(if which == Icon::Star { u } else { w }, col),
            ));
        }
        Icon::Refresh => {
            let arc: Vec<_> = (0..=32)
                .map(|i| {
                    let a = (2. + 318. * i as f32 / 32.).to_radians();
                    c + vec2(a.cos(), a.sin()) * 9. * u
                })
                .collect();
            p.add(Shape::line(arc, st));
            path(&[(14., 7.), (20., 7.), (20., 1.)]);
        }
        Icon::Trash => {
            path(&[(3., 6.), (21., 6.)]);
            path(&[(9., 3.), (15., 3.)]);
            path(&[(5., 6.), (6., 21.), (18., 21.), (19., 6.)]);
            for x in [10., 14.] {
                path(&[(x, 10.), (x, 17.)]);
            }
        }
        Icon::Restart | Icon::Stop => widgets::icon(p, c, s, which, col),
    }
}

impl crate::app::App {
    pub(crate) fn aurora_rail(&mut self, ui: &mut egui::Ui) {
        use crate::{app::NAV, nav::Zone};
        let t = self.t;
        let p = ui.painter().clone();
        let frame = ui.max_rect();
        let rail = frame.shrink2(vec2(8., 18.)).translate(vec2(6., 0.));
        glass(&p, rail, 28);
        let center = rail.center().x;
        brand(
            &p,
            Rect::from_center_size(pos2(center, rail.top() + 31.), vec2(36., 36.)),
        );
        let top = rail.top() + 64.;
        let step = ((rail.bottom() - top - 7.) / NAV.len() as f32).min(80.);
        for (i, (screen, ic, label)) in NAV.into_iter().enumerate() {
            let r = Rect::from_center_size(
                pos2(center, top + (i as f32 + 0.5) * step),
                vec2(rail.width() - 12., step - 6.),
            );
            let resp = ui.interact(r, ui.scope_id().with(label), egui::Sense::CLICK);
            let active = screen == self.screen;
            let focused = self.nav.zone == Zone::Rail && self.nav.rail == i;
            let zoom = ui.ctx().animate_bool_with_time(
                resp.id.with("zoom"),
                focused || resp.hovered(),
                0.14,
            );
            let k = ui.ctx().animate_bool_with_time(
                resp.id.with("light"),
                focused || (active && self.nav.zone != Zone::Rail),
                0.15,
            );
            let r = r.expand(zoom * 1.4);
            if k > 0. || active || resp.hovered() {
                let base = if active || resp.hovered() {
                    t.hover
                } else {
                    Color::TRANSPARENT
                };
                p.rect_filled(r, 17, mix(base, WHITE, k));
            }
            let col = if k > 0.40 { INK } else { t.text };
            t.icon(
                &p,
                pos2(center, r.center().y - 8.),
                21. + 2. * zoom,
                ic,
                col,
            );
            let font = egui::FontId::new((13. * t.scale).min(14.), theme::medium());
            p.text(
                pos2(center, r.center().y + 13.),
                Align2::CENTER_CENTER,
                label,
                font,
                col,
            );
            if focused {
                widgets::focus_ring(&p, r, 17., &t);
            }
            if resp.clicked() {
                self.go_screen(screen);
            }
        }
    }
}
