//! Pop-ups that work with the TV remote: PIN number pad, options menu (long press OK) and the
//! on-screen keyboard.

use crate::app::App;
use crate::store;
use crate::theme;
use crate::widgets;
use eframe::egui::{self, vec2, Align2, Color32, CornerRadius, Sense};

impl App {
    /// PIN prompt with an on-screen number pad (TV remotes have no number keys).
    pub fn pin_overlay(&mut self, ctx: &egui::Context, now: f64) {
        if self.pin.is_none() {
            return;
        }
        let t = self.t;
        let waiting = now < self.pin_wait_until;
        let typed = self.pin.as_ref().map_or(0, |p| p.1.len());
        let ring = self.nav.show_focus();
        let focus = self.nav.pin_key;
        let wait_left = (self.pin_wait_until - now).ceil();
        let mut press: Option<&'static str> = None;
        let resp = egui::Modal::new(egui::Id::unique("pin")).show(ctx, |ui| {
            ui.set_width(278.0);
            ui.vertical_centered(|ui| {
                ui.heading("Enter PIN");
                ui.add_space(8.0);
                if waiting {
                    ui.label(format!("You entered the wrong PIN 5 times. Try again in {wait_left} sec."));
                    ui.ctx().request_repaint();
                }
                let (dots, _) = ui.allocate_exact_size(vec2(store::PIN_DIGITS as f32 * 34.0, 24.0), Sense::hover());
                for k in 0..store::PIN_DIGITS {
                    let c = egui::pos2(dots.left() + 17.0 + k as f32 * 34.0, dots.center().y);
                    if k < typed {
                        ui.painter().circle_filled(c, 7.0, t.p.accent_light);
                    } else {
                        ui.painter().circle_stroke(c, 7.0, egui::Stroke::new(1.5, t.dim));
                    }
                }
                ui.add_space(10.0);
            });
            egui::Grid::new("pinpad").spacing(vec2(10.0, 10.0)).show(ui, |ui| {
                for (k, key) in App::PIN_PAD.iter().enumerate() {
                    let r = ui.add_sized(vec2(86.0, 46.0), egui::Button::new(egui::RichText::new(*key).size(if key.len() == 1 { 20.0 } else { 14.0 })));
                    if ring && k == focus {
                        widgets::focus_ring(ui.painter(), r.rect, 8.0, &t);
                    }
                    if r.clicked() && (!waiting || *key == "Cancel") {
                        press = Some(key);
                    }
                    if k % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
        // Number keys on a keyboard work too.
        if !waiting {
            for ev in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Text(s) = ev {
                    for ch in s.chars().filter(|c| c.is_ascii_digit()) {
                        let d = App::PIN_PAD.iter().find(|k| k.len() == 1 && k.starts_with(ch)).copied().unwrap_or("0");
                        self.pin_press(d, now);
                    }
                }
            }
        }
        if let Some(k) = press {
            self.pin_press(k, now);
        } else if resp.should_close() {
            self.pin = None;
        }
    }

    /// Options menu (long press OK).
    pub fn menu_overlay(&mut self, ctx: &egui::Context, now: f64) {
        let Some(m) = self.menu.as_ref() else { return };
        let t = self.t;
        let ring = self.nav.show_focus();
        let title = m.title.clone();
        let items: Vec<String> = m.items.iter().map(|x| x.0.clone()).collect();
        let idx = m.idx;
        let check = m.check;
        let mut pick = None;
        let resp = egui::Modal::new(egui::Id::unique("options")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(egui::RichText::new(&title).size(17.0).strong());
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            for (k, label) in items.iter().enumerate() {
                let (resp, r) = widgets::row(ui, 40.0, k == idx && ring, &t);
                ui.painter().text(egui::pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER, label, t.font(14.0), t.text);
                if check == Some(k) {
                    // Tick for the current value (drawn: the TV font has no tick character).
                    let c = egui::pos2(r.right() - 22.0, r.center().y);
                    let st = egui::Stroke::new(2.2, t.p.accent_light);
                    ui.painter().line_segment([c + egui::vec2(-6.0, 0.0), c + egui::vec2(-2.0, 4.5)], st);
                    ui.painter().line_segment([c + egui::vec2(-2.0, 4.5), c + egui::vec2(6.0, -5.0)], st);
                }
                if k == idx && ring {
                    widgets::focus_ring(ui.painter(), r, 8.0, &t);
                }
                if resp.clicked() {
                    pick = Some(k);
                }
            }
        });
        if let Some(k) = pick {
            if let Some(m) = self.menu.take() {
                let act = m.items[k].1.clone();
                self.run_menu(act, now);
            }
        } else if resp.should_close() {
            self.menu = None;
        }
    }

    /// On-screen keyboard for typing with the remote (playlist addresses, search, PIN…).
    pub fn osk_overlay(&mut self, ctx: &egui::Context) {
        let Some(o) = self.osk.as_ref() else { return };
        let t = self.t;
        let ring = self.nav.show_focus();
        let rows = crate::nav::osk_rows(o.upper);
        let shown = if o.password { "•".repeat(o.text.chars().count()) } else { o.text.clone() };
        let (title, row, key, upper) = (o.title.clone(), o.row, o.key, o.upper);
        let mut press: Option<&'static str> = None;
        let resp = egui::Modal::new(egui::Id::unique("osk")).show(ctx, |ui| {
            let unit = 54.0;
            let gap = 6.0;
            let w = unit * 10.0 + gap * 9.0;
            ui.set_width(w);
            ui.label(egui::RichText::new(&title).size(15.0).color(t.dim));
            let (fr, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
            ui.painter().rect_filled(fr, CornerRadius::same(8), theme::mix(t.base, Color32::BLACK, 0.3));
            let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
            let g = ui.painter().layout_no_wrap(format!("{shown}{}", if blink { "|" } else { " " }), t.font(17.0), t.text);
            let gx = (fr.right() - 12.0 - g.size().x).min(fr.left() + 12.0);
            ui.painter().with_clip_rect(fr.shrink(4.0)).galley(egui::pos2(gx, fr.center().y - g.size().y / 2.0), g, t.text);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = gap;
            for (ri, r) in rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (ki, (label, units)) in r.iter().enumerate() {
                        let kw = unit * *units as f32 + gap * (*units as f32 - 1.0);
                        let mut b = egui::Button::new(egui::RichText::new(*label).size(if label.len() == 1 { 18.0 } else { 14.0 }));
                        if *label == "Done" {
                            b = b.fill(t.p.accent);
                        } else if *label == "ABC" && upper {
                            b = b.fill(t.sel_strong);
                        }
                        let resp = ui.add_sized(vec2(kw, 42.0), b);
                        if ring && ri == row && ki == key {
                            widgets::focus_ring(ui.painter(), resp.rect, 8.0, &t);
                        }
                        if resp.clicked() {
                            press = Some(*label);
                        }
                    }
                });
            }
        });
        if let Some(l) = press {
            self.osk_press(l);
        } else if resp.should_close() {
            self.osk = None;
        }
    }

    /// Typing on a real keyboard while the on-screen keyboard is open.
    pub fn osk_type(&mut self, raw: &mut egui::RawInput) {
        let Some(o) = self.osk.as_mut() else { return };
        let mut done = false;
        raw.events.retain(|ev| match ev {
            egui::Event::Text(s) => {
                if o.target == crate::nav::OskTarget::PinNew {
                    // PINs: digits only, at most 4.
                    for c in s.chars().filter(|c| c.is_ascii_digit()) {
                        if o.text.chars().count() < 4 {
                            o.text.push(c);
                        }
                    }
                } else {
                    o.text.push_str(s);
                }
                false
            }
            egui::Event::Key { key: egui::Key::Backspace, pressed, .. } => {
                if *pressed {
                    o.text.pop();
                }
                false
            }
            egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.command => {
                done = true;
                false
            }
            _ => true,
        });
        if done {
            self.osk_press("Done");
        }
    }
}
