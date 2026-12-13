//! Lumen TV identity. The first 100 units of the 480 × 100 artwork are the standalone mark.
use crate::{theme, widgets};
use eframe::egui::{self, Color32, Painter, Rect, pos2, vec2};

const ART: &[u8] = include_bytes!("../assets/brand/lumen.png");
pub const SVG: &str = include_str!("../assets/brand/lumen.svg");
const ASPECT: f32 = 4.8;

/// Keep the texture alive with its owning context. Do not load a texture inside a
/// context data lock as the texture manager also needs access to the context.
fn texture(p: &Painter) -> egui::TextureId {
    let id = egui::Id::unique("lumen-identity");
    if let Some(handle) = p.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return handle.id();
    }
    let img = image::load_from_memory(ART)
        .expect("bundled Lumen artwork")
        .into_rgba8();
    let pixels = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    let tex = p
        .ctx()
        .load_texture("Lumen TV", pixels, egui::TextureOptions::LINEAR);
    let texture_id = tex.id();
    p.ctx().data_mut(|d| d.insert_temp(id, tex));
    texture_id
}

pub fn mark(p: &Painter, r: Rect) {
    p.image(
        texture(p),
        r,
        Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0 / ASPECT, 1.0)),
        Color32::WHITE,
    );
}

pub fn wordmark(p: &Painter, center: egui::Pos2, width: f32) {
    p.image(
        texture(p),
        Rect::from_center_size(center, vec2(width, width / ASPECT)),
        Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// Soft bands of light around a quiet centre. One mesh, animated only during launch.
fn light(p: &Painter, r: Rect, time: f32) {
    let mut mesh = egui::epaint::Mesh::default();
    let cyan = Color32::from_rgb(52, 208, 255);
    let violet = Color32::from_rgb(147, 85, 255);
    for layer in 0..3 {
        let k = layer as f32;
        for i in 0..=72 {
            let u = i as f32 / 72.0;
            let phase = time * (0.44 + 0.12 * k) + 0.85 * k;
            let y = 0.76 + 0.10 * (u * 5.5 + phase).sin() + 0.14 * (u * std::f32::consts::PI).sin()
                - 0.08 * k;
            let center = r.min + r.size() * vec2(u, y);
            let edge = (u * 2.0 - 1.0).abs().powi(2);
            let color = theme::mix(cyan, violet, (u + 0.11 * k).min(1.0));
            let n = mesh.vertices.len() as u32;
            for (h, opacity) in [
                (-0.46, 0.),
                (-0.10, 0.18),
                (-0.018, 0.62),
                (0., 1.),
                (0.008, 0.4),
                (0.12, 0.),
            ] {
                let a = opacity * (0.08 + 0.65 * edge) * (1.0 - k * 0.21);
                mesh.colored_vertex(center + vec2(0., h * r.height()), color.gamma_multiply(a));
            }
            if i > 0 {
                for a in n..n + 5 {
                    mesh.add_triangle(a - 6, a, a + 1);
                    mesh.add_triangle(a - 6, a + 1, a - 5);
                }
            }
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

pub fn splash(p: &Painter, r: Rect, elapsed: f32, status: Option<&str>, t: &theme::Ui) {
    let intro = 1.0 - (1.0 - (elapsed / 0.62).clamp(0.0, 1.0)).powi(3);
    let dark = Color32::from_rgb(8, 10, 28);
    widgets::gradient(
        p,
        r,
        Color32::from_rgb(25, 48, 100),
        dark,
        dark,
        Color32::from_rgb(49, 27, 94),
    );
    light(p, r, elapsed);
    let w = (r.width() * 0.42).min(r.height() * 0.85);
    let c = r.center() - vec2(0., r.height() * 0.045);
    let mut logo = p.clone();
    logo.multiply_opacity(intro);
    wordmark(
        &logo,
        c + vec2(0., 12. * (1. - intro)),
        w * (0.94 + 0.06 * intro),
    );
    if let Some(status) = status {
        let mut info = p.clone();
        info.multiply_opacity(((elapsed - 0.36) / 0.28).clamp(0., 1.));
        let col = Color32::from_rgb(205, 217, 245);
        let g = widgets::fit(&info, status, t.font(15.), col, r.width() * 0.8);
        let y = c.y + w / ASPECT * 0.5 + 24.;
        let track = Rect::from_center_size(pos2(c.x, y + g.size().y + 15.), vec2(w * 0.46, 3.));
        info.galley(pos2(c.x - g.size().x / 2., y), g, col);
        info.rect_filled(track, 2, theme::alpha(Color32::WHITE, 36));
        let x = track.center().x - (elapsed * 3.0).cos() * track.width() * 0.34;
        let streak =
            Rect::from_center_size(pos2(x, track.center().y), vec2(track.width() * 0.32, 3.));
        let a = Color32::from_rgb(104, 231, 255);
        let b = Color32::from_rgb(168, 134, 255);
        widgets::gradient_rounded(&info, streak, 1.5, a, b, a, b);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn identity_and_launcher_sizes() {
        for (bytes, size) in [
            (super::ART, (1440, 300)),
            (
                &include_bytes!("../android/res/drawable-xxxhdpi/banner.png")[..],
                (640, 360),
            ),
            (
                &include_bytes!("../android/res/mipmap-xxxhdpi/ic_launcher.png")[..],
                (192, 192),
            ),
            (
                &include_bytes!("../android/res/drawable-xhdpi/banner.png")[..],
                (320, 180),
            ),
            (
                &include_bytes!("../android/res/mipmap-xhdpi/ic_launcher.png")[..],
                (96, 96),
            ),
        ] {
            let img = image::load_from_memory(bytes).unwrap();
            assert_eq!((img.width(), img.height()), size);
        }
    }
}
