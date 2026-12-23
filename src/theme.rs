//! Colour themes (MECHANICS.md "Themes") and the egui style built from them.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

#[derive(Clone, Copy)]
pub struct Palette {
    pub name: &'static str,
    pub bg: Color32,
    pub dark: Color32,
    pub light: Color32,
    pub accent: Color32,
    pub accent_light: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const fn p(
    name: &'static str,
    bg: u32,
    dark: u32,
    light: u32,
    accent: u32,
    accent_light: u32,
) -> Palette {
    Palette {
        name,
        bg: rgb(bg),
        dark: rgb(dark),
        light: rgb(light),
        accent: rgb(accent),
        accent_light: rgb(accent_light),
    }
}

// Saved settings store palette indices. Append new entries to keep older selections stable.
pub const AURORA: usize = 17;
pub const THEMES: [Palette; 18] = [
    p("Amber", 0x58491d, 0x3a3113, 0x756226, 0xffc107, 0xffe082),
    p("Black", 0x000000, 0x000000, 0x161616, 0x9e9e9e, 0xe0e0e0),
    p("Blue", 0x1f415c, 0x142b3d, 0x29577b, 0x2196f3, 0x90caf9),
    p(
        "Blue grey",
        0x2b383e,
        0x1c2529,
        0x394a53,
        0x607d8b,
        0xb0bec5,
    ),
    p("Brown", 0x3f312c, 0x2a211d, 0x54413b, 0x795548, 0xbcaaa4),
    p("Cyan", 0x174247, 0x0f2c2f, 0x1f585f, 0x00bcd4, 0x80deea),
    p(
        "Dark grey",
        0x292929,
        0x161616,
        0x393939,
        0x757575,
        0xbdbdbd,
    ),
    p("Green", 0x194c1b, 0x103312, 0x216624, 0x4caf50, 0xa5d6a7),
    p("Grey", 0x474747, 0x2f2f2f, 0x5e5e5e, 0x9e9e9e, 0xeeeeee),
    p("Indigo", 0x1f295f, 0x151b3f, 0x2a377f, 0x3f51b5, 0x9fa8da),
    p("Lime", 0x575c1f, 0x3a3d14, 0x747b29, 0xcddc39, 0xe6ee9c),
    p("Orange", 0x553e1c, 0x392912, 0x725325, 0xff9800, 0xffcc80),
    p("Pink", 0x642138, 0x431625, 0x862d4a, 0xe91e63, 0xf48fb1),
    p("Purple", 0x4e1d57, 0x34133a, 0x692674, 0x9c27b0, 0xce93d8),
    p("Red", 0x6b2523, 0x471817, 0x8f312f, 0xf44336, 0xef9a9a),
    p("Teal", 0x12403a, 0x0c2b27, 0x185550, 0x009688, 0x80cbc4),
    p("Yellow", 0x5c5520, 0x3d3915, 0x7a722a, 0xffeb3b, 0xfff59d),
    p("Aurora", 0x282642, 0x101123, 0x5d5ca5, 0x438aff, 0xa1d9ff),
];

pub const DEFAULT_THEME: usize = AURORA;

/// Columns, swatch width, swatch height, and gap for the settings colour grid.
/// `n` is the number of themes. The width cap matches the on-screen swatches.
pub fn theme_grid(n: usize, avail: f32) -> (usize, f32, f32, f32) {
    let gap = 8.0;
    let n = n.max(1);
    // Six across at 960 points keeps all eighteen options visible above the font controls.
    let fit = ((avail + gap) / (80.0 + gap)).floor() as usize;
    let cols = fit.clamp(3.min(n), n);
    let sw = ((avail + gap) / cols as f32 - gap).min(130.0);
    (cols, sw, 56.0, gap)
}

pub fn theme_cell(
    i: usize,
    origin: egui::Pos2,
    cols: usize,
    sw: f32,
    sh: f32,
    gap: f32,
) -> egui::Rect {
    let cols = cols.max(1);
    egui::Rect::from_min_size(
        origin
            + egui::vec2(
                (i % cols) as f32 * (sw + gap),
                (i / cols) as f32 * (sh + gap),
            ),
        egui::vec2(sw, sh),
    )
}

/// Swatch under a press. The gaps between swatches are not a colour.
pub fn theme_at(
    pos: egui::Pos2,
    n: usize,
    origin: egui::Pos2,
    cols: usize,
    sw: f32,
    sh: f32,
    gap: f32,
) -> Option<usize> {
    (0..n).find(|&i| theme_cell(i, origin, cols, sw, sh, gap).contains(pos))
}

/// Next theme for one Left (`-1`) or Right (`+1`). `None` at either end: the highlight stays,
/// and the key is still consumed so the remote does not leave the grid.
pub fn step_theme(cur: usize, n: usize, nudge: i8) -> Option<usize> {
    if nudge == 0 || n == 0 {
        return None;
    }
    let next = cur as isize + isize::from(nudge);
    (next >= 0 && (next as usize) < n).then_some(next as usize)
}

/// Font size levels, from the fontSize summary in classes3.dex SharedPreferencesOnSharedPreferenceChangeListenerC2831
/// (strings 0x7f120256 / 0x7f120255 / 0x7f120254 / 0x7f12035b). Medium (1) matches the guide row layout.
pub const FONT_NAMES: [&str; 4] = ["Small", "Medium", "Large", "Very large"];

/// TvGuideAppearance, built per font size by classes3.dex `ʽʾ.ʻᴵ.ʻ()` (jadx p056.C2310.m5150).
/// Index = font size level. dp / sp values exactly as in the code.
#[derive(Clone, Copy)]
pub struct GuideLook {
    pub group_text: f32,
    pub group_row_h: f32,
    pub channel_row_h: f32,
    pub channel_text: f32,
    pub program_title_text: f32,
    pub program_text: f32,
    pub program_desc_text: f32,
    pub program_icons: f32,
    pub timeline_h: f32,
    pub timeline_text: f32,
    pub logo_w: f32,
    pub logo_h: f32,
}

pub const GUIDE_LOOK: [GuideLook; 4] = [
    GuideLook {
        group_text: 15.0,
        group_row_h: 34.0,
        channel_row_h: 34.0,
        channel_text: 13.0,
        program_title_text: 15.0,
        program_text: 13.0,
        program_desc_text: 12.0,
        program_icons: 14.0,
        timeline_h: 28.0,
        timeline_text: 14.0,
        logo_w: 41.0,
        logo_h: 27.0,
    },
    GuideLook {
        group_text: 16.0,
        group_row_h: 36.0,
        channel_row_h: 41.0,
        channel_text: 14.0,
        program_title_text: 16.0,
        program_text: 15.0,
        program_desc_text: 13.0,
        program_icons: 14.0,
        timeline_h: 28.0,
        timeline_text: 14.0,
        logo_w: 47.0,
        logo_h: 31.0,
    },
    GuideLook {
        group_text: 18.0,
        group_row_h: 40.0,
        channel_row_h: 50.0,
        channel_text: 16.0,
        program_title_text: 18.0,
        program_text: 17.0,
        program_desc_text: 14.0,
        program_icons: 16.0,
        timeline_h: 30.0,
        timeline_text: 16.0,
        logo_w: 51.0,
        logo_h: 34.0,
    },
    GuideLook {
        group_text: 20.0,
        group_row_h: 44.0,
        channel_row_h: 64.0,
        channel_text: 18.0,
        program_title_text: 20.0,
        program_text: 20.0,
        program_desc_text: 16.0,
        program_icons: 17.0,
        timeline_h: 33.0,
        timeline_text: 16.0,
        logo_w: 54.0,
        logo_h: 36.0,
    },
];

/// PlayerAppearance (info panel) text sizes by font level, classes3.dex `ʽʾ.ʾˎ.ʻ()` (jadx p056.C2355.m5240).
pub const INFO_CHANNEL_TEXT: [f32; 4] = [14.0, 15.0, 17.0, 19.0];
pub const INFO_TITLE_TEXT: [f32; 4] = [17.0, 18.0, 20.0, 22.0];
pub const INFO_DESC_TEXT: [f32; 4] = [13.0, 14.0, 16.0, 18.0];

/// Overall UI scale: the level's channel text size relative to Medium (14 sp).
pub fn font_scale(level: usize) -> f32 {
    GUIDE_LOOK[level.min(3)].channel_text / GUIDE_LOOK[1].channel_text
}

/// Derived colours used across the UI.
#[derive(Clone, Copy)]
pub struct Ui {
    pub p: Palette,
    pub aurora: bool,
    pub base: Color32,
    pub panel: Color32,
    pub card: Color32,
    pub hover: Color32,
    pub sel: Color32,
    pub sel_strong: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub line: Color32,
    pub scale: f32,
    pub level: usize,
    pub look: GuideLook,
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    // Colours are stored premultiplied, so blending every channel (alpha included) is exact.
    Color32::from_rgba_premultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

pub fn alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// One scale for every screen. Radii are in points. Spacing is the gap between blocks.
pub const RADIUS_CONTROL: u8 = 10;
pub const RADIUS_ROW: u8 = 10;
pub const RADIUS_CARD: u8 = 14;
pub const RADIUS_POSTER: u8 = 12;
pub const SPACE_XS: f32 = 8.0;
/// Title-safe inset (5% of the 960×540 layout). Many TVs crop the outer edge, so hints, toasts
/// and the clock stay inside this.
pub const SAFE_X: f32 = 48.0;
pub const SAFE_Y: f32 = 27.0;
/// Smallest text size at Medium, read from a sofa about 3 m from the screen.
pub const MIN_TEXT: f32 = 13.0;
/// The type scale (points at the 960×540 layout): caption, body, label, title, headline,
/// display, and the big number of the connection test.
pub const TYPE_SCALE: [f32; 7] = [13.0, 15.0, 17.0, 20.0, 26.0, 34.0, 44.0];
/// Steps from here up are set in Roboto Medium.
pub const MEDIUM_FROM: f32 = 17.0;

/// The scale step nearest to `size` (never below `MIN_TEXT`).
pub fn snap(size: f32) -> f32 {
    let size = size.max(MIN_TEXT);
    // Halfway between two steps rounds up: larger is easier to read.
    TYPE_SCALE
        .iter()
        .rev()
        .copied()
        .min_by(|a, b| (a - size).abs().total_cmp(&(b - size).abs()))
        .unwrap_or(size)
}

pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// Bundle Roboto (Android TV's own typeface; Apache 2.0, see assets/fonts/LICENSE-Roboto.txt)
/// in three weights. Its figures are all one width, so times and numbers line up.
pub fn install_fonts(ctx: &egui::Context) {
    use std::sync::Arc;
    let mut f = egui::FontDefinitions::default();
    let fallbacks: Vec<String> = f
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (name, bytes) in [
        (
            "roboto",
            &include_bytes!("../assets/fonts/Roboto-Regular.ttf")[..],
        ),
        (
            "roboto-medium",
            &include_bytes!("../assets/fonts/Roboto-Medium.ttf")[..],
        ),
        (
            "roboto-bold",
            &include_bytes!("../assets/fonts/Roboto-Bold.ttf")[..],
        ),
    ] {
        f.font_data
            .insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
    }
    let with = |first: &str| {
        std::iter::once(first.to_string())
            .chain(fallbacks.iter().cloned())
            .collect::<Vec<_>>()
    };
    f.families.insert(FontFamily::Proportional, with("roboto"));
    f.families.insert(medium(), with("roboto-medium"));
    f.families.insert(bold(), with("roboto-bold"));
    ctx.set_fonts(f);
}
pub const SPACE_SM: f32 = 12.0;
pub const SPACE_MD: f32 = 16.0;
pub const SPACE_LG: f32 = 24.0;
/// Sofa height for a button, a field, or a pill at the Medium font size.
pub const CONTROL_H: f32 = 36.0;

impl Ui {
    pub fn new(theme: usize, font: usize) -> Self {
        let theme = if theme < THEMES.len() {
            theme
        } else {
            DEFAULT_THEME
        };
        let p = THEMES[theme];
        let black = Color32::from_rgb(6, 8, 11);
        let base = mix(p.dark, black, 0.55);
        let mut ui = Ui {
            p,
            aurora: theme == AURORA,
            base,
            panel: mix(p.dark, black, 0.25),
            card: mix(p.bg, black, 0.35),
            hover: alpha(Color32::WHITE, 14),
            sel: alpha(p.accent, 0x30),
            sel_strong: alpha(p.accent, 0x60),
            text: Color32::from_rgb(236, 240, 244),
            dim: Color32::from_rgb(168, 178, 190),
            // About 4.5:1 on the cards as well as the base, so secondary text reads from the sofa.
            faint: Color32::from_rgb(138, 148, 160),
            line: alpha(Color32::WHITE, 18),
            scale: font_scale(font),
            level: font.min(3),
            look: GUIDE_LOOK[font.min(3)],
        };
        if ui.aurora {
            ui.base = rgb(0x0b0d19);
            ui.panel = rgb(0x202237);
            ui.card = rgb(0x23263c);
            ui.hover = alpha(Color32::WHITE, 22);
            ui.sel = alpha(Color32::WHITE, 24);
            ui.sel_strong = alpha(rgb(0x98b8ff), 68);
            ui.text = rgb(0xf8f9ff);
            ui.dim = rgb(0xced2e5);
            ui.faint = rgb(0xb2b9d2);
            ui.line = alpha(Color32::WHITE, 30);
        }
        ui
    }

    /// Text at a step of the type scale (`TYPE_SCALE`): the size asked for snaps to the nearest
    /// step, sizes from `MEDIUM_FROM` up use Roboto Medium, the rest Roboto Regular.
    pub fn font(&self, size: f32) -> FontId {
        let s = snap(size);
        let family = if self.aurora && s >= 20.0 {
            bold()
        } else if s >= MEDIUM_FROM {
            medium()
        } else {
            FontFamily::Proportional
        };
        FontId::new(s * self.scale, family)
    }

    /// Roboto Medium at a scale step, for labels and buttons below `MEDIUM_FROM`.
    pub fn font_medium(&self, size: f32) -> FontId {
        FontId::new(snap(size) * self.scale, medium())
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let s = self.scale;
        ctx.global_style_mut(|st| {
            st.text_styles = [
                (
                    TextStyle::Heading,
                    FontId::new(26.0 * s, if self.aurora { bold() } else { medium() }),
                ),
                (
                    TextStyle::Body,
                    FontId::new(15.0 * s, FontFamily::Proportional),
                ),
                (
                    TextStyle::Monospace,
                    FontId::new(13.0 * s, FontFamily::Monospace),
                ),
                (TextStyle::Button, FontId::new(15.0 * s, medium())),
                (
                    TextStyle::Small,
                    FontId::new(MIN_TEXT * s, FontFamily::Proportional),
                ),
            ]
            .into();
            st.spacing.item_spacing = egui::vec2(SPACE_XS, SPACE_XS);
            st.spacing.button_padding = egui::vec2(14.0, 8.0);
            st.spacing.interact_size.y = CONTROL_H;
            let v = &mut st.visuals;
            *v = egui::Visuals::dark();
            v.panel_fill = self.base;
            v.window_fill = self.panel;
            v.extreme_bg_color = mix(self.base, Color32::BLACK, 0.3);
            v.faint_bg_color = self.card;
            v.override_text_color = Some(self.text);
            v.hyperlink_color = self.p.accent_light;
            v.selection.bg_fill = self.sel_strong;
            v.selection.stroke = Stroke::new(1.0, self.p.accent_light);
            v.window_corner_radius = CornerRadius::same(RADIUS_CARD);
            v.window_stroke = Stroke::new(1.0, self.line);
            v.popup_shadow.color = alpha(Color32::BLACK, 120);
            let r = CornerRadius::same(if self.aurora { 16 } else { RADIUS_CONTROL });
            for w in [
                &mut v.widgets.noninteractive,
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                w.corner_radius = r;
            }
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.line);
            v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.dim);
            v.widgets.inactive.bg_fill = alpha(Color32::WHITE, 16);
            v.widgets.inactive.weak_bg_fill = alpha(Color32::WHITE, 16);
            v.widgets.inactive.bg_stroke = Stroke::NONE;
            v.widgets.inactive.fg_stroke = Stroke::new(1.0, self.text);
            v.widgets.hovered.bg_fill = alpha(Color32::WHITE, 28);
            v.widgets.hovered.weak_bg_fill = alpha(Color32::WHITE, 28);
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, alpha(self.p.accent, 140));
            v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
            v.widgets.active.bg_fill = self.sel_strong;
            v.widgets.active.weak_bg_fill = self.sel_strong;
            v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
        });
    }
}

/// HSV-ish gradient colours for generated artwork.
pub fn hue_color(h: f32, s: f32, v: f32) -> Color32 {
    let h6 = (h.fract() * 6.0) as i32;
    let f = h.fract() * 6.0 - h6 as f32;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match h6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::{THEMES, step_theme, theme_at, theme_cell, theme_grid};

    #[test]
    fn arrows_walk_every_colour_and_stop_at_the_ends() {
        let n = THEMES.len();
        let mut cur = 0;
        let mut seen = vec![cur];
        while let Some(next) = step_theme(cur, n, 1) {
            assert_eq!(next, cur + 1);
            cur = next;
            seen.push(cur);
        }
        assert_eq!(THEMES[cur].name, "Aurora");
        assert_eq!(THEMES[16].name, "Yellow");
        assert!(step_theme(cur, n, 1).is_none());
        while let Some(next) = step_theme(cur, n, -1) {
            cur = next;
            seen.push(cur);
        }
        assert_eq!(THEMES[cur].name, "Amber");
        assert!(step_theme(cur, n, -1).is_none());
        assert!(step_theme(cur, n, 0).is_none());
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), n);
    }

    #[test]
    fn a_press_lands_on_the_swatch_under_it() {
        let n = THEMES.len();
        let (cols, sw, sh, gap) = theme_grid(n, 900.0);
        let origin = eframe::egui::Pos2::ZERO;
        for i in 0..n {
            let cell = theme_cell(i, origin, cols, sw, sh, gap);
            assert_eq!(
                theme_at(cell.center(), n, origin, cols, sw, sh, gap),
                Some(i)
            );
        }
        let between = eframe::egui::pos2(sw + gap / 2.0, sh / 2.0);
        assert_eq!(theme_at(between, n, origin, cols, sw, sh, gap), None);
    }

    #[test]
    fn fresh_and_older_settings_default_to_aurora_unless_a_theme_is_saved() {
        use crate::store::Settings;
        assert!(super::Ui::new(Settings::default().theme, 1).aurora);
        assert!(super::Ui::new(serde_json::from_str::<Settings>("{}").unwrap().theme, 1).aurora);
        assert!(super::Ui::new(usize::MAX, 1).aurora);
        let saved = serde_json::from_str::<Settings>(r#"{"theme":2}"#).unwrap();
        assert_eq!(super::Ui::new(saved.theme, 1).p.name, "Blue");
    }

    #[test]
    fn sizes_snap_to_the_scale() {
        assert_eq!(super::snap(10.5), 13.0);
        assert_eq!(super::snap(14.0), 15.0);
        assert_eq!(super::snap(13.5), 13.0);
        assert_eq!(super::snap(14.5), 15.0);
        assert_eq!(super::snap(16.0), 17.0);
        assert_eq!(super::snap(18.0), 17.0);
        assert_eq!(super::snap(22.0), 20.0);
        assert_eq!(super::snap(24.0), 26.0);
        assert_eq!(super::snap(44.0), 44.0);
    }
}
