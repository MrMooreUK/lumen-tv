//! Pop-ups that work with the TV remote: PIN number pad, options menu (long press OK) and the
//! on-screen keyboard.

use crate::app::App;
use crate::store;
use crate::theme;
use crate::widgets;
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, Sense, pos2, vec2};

/// Space kept clear above and below a pop-up menu.
const MENU_MARGIN: f32 = 24.0;

impl App {
    pub fn open_speed_test(&mut self) {
        self.speed = Some(crate::speedtest::SpeedTest::new(
            crate::speedtest::provider_root(&self.s.playlists),
        ));
    }

    /// Remote keys on the connection test: OK starts (or starts again), Back cancels a running
    /// test or closes the screen.
    pub fn speed_btn(&mut self, b: crate::nav::Btn) {
        use crate::nav::Btn;
        let Some(s) = self.speed.as_mut() else { return };
        match b {
            Btn::Ok if !s.running() => {
                if let Some(ctx) = self.ui_ctx.clone() {
                    s.start(&ctx);
                }
            }
            Btn::Back if s.running() => s.cancel(),
            Btn::Back => self.speed = None,
            _ => {}
        }
    }

    /// The connection test screen: a card over a dimmed page.
    pub fn speed_overlay(&mut self, ctx: &egui::Context) {
        use crate::speedtest::{HD_MBPS, Phase, SERVER, TEST_S, UHD_MBPS, gauge, verdict};
        let Some(s) = self.speed.as_ref() else { return };
        let t = self.t;
        let phase = s.phase.clone();
        let screen = ctx.content_rect();
        let mut clicked = false;
        egui::Area::new(egui::Id::unique("speedtest")).fixed_pos(screen.min).order(egui::Order::Foreground).show(ctx, |ui| {
            let p = ui.painter().clone();
            let scrim = ui.allocate_rect(screen, Sense::click());
            p.rect_filled(screen, 0.0, theme::alpha(Color32::BLACK, 170));
            let card = egui::Rect::from_center_size(screen.center(), vec2(600.0, 390.0));
            p.rect_filled(card.translate(vec2(0.0, 6.0)), CornerRadius::same(18), theme::alpha(Color32::BLACK, 90));
            widgets::status_card(&p, card, &t);
            let left = card.left() + 32.0;
            let width = card.width() - 64.0;
            let mut y = card.top() + 28.0;
            let title = match &phase {
                Phase::Idle => "Test your connection".to_string(),
                Phase::Testing { .. } => "Measuring your internet speed…".to_string(),
                Phase::Provider { .. } => "Checking your TV provider…".to_string(),
                Phase::Done(o) => verdict(o).0.to_string(),
                Phase::Failed(_) => "The test could not finish".to_string(),
            };
            p.text(egui::pos2(left, y), Align2::LEFT_TOP, title, t.font(26.0), t.text);
            y += 48.0;
            let number = |p: &egui::Painter, y: f32, mbps: f64| {
                let g = p.layout_no_wrap(format!("{mbps:.1}"), t.font(44.0), t.text);
                let w = g.size().x;
                p.galley(egui::pos2(left, y), g, t.text);
                p.text(egui::pos2(left + w + 8.0, y + 30.0), Align2::LEFT_CENTER, "Mb/s", t.font(17.0), t.dim);
            };
            let meter = |p: &egui::Painter, y: f32, mbps: f64| {
                let bar = egui::Rect::from_min_size(egui::pos2(left, y), vec2(width, 8.0));
                widgets::progress(p, bar, gauge(mbps), &t);
                for (mark, label) in [(HD_MBPS, "HD"), (UHD_MBPS, "4K")] {
                    let x = bar.left() + bar.width() * gauge(mark);
                    p.line_segment([egui::pos2(x, bar.top() - 4.0), egui::pos2(x, bar.bottom() + 4.0)], egui::Stroke::new(2.0, t.text));
                    p.text(egui::pos2(x, bar.bottom() + 8.0), Align2::CENTER_TOP, label, t.font(13.0), t.dim);
                }
            };
            let hint = match &phase {
                Phase::Idle => "OK  start test     Back  close",
                Phase::Testing { .. } | Phase::Provider { .. } => "Back  cancel",
                Phase::Done(_) => "OK  test again     Back  done",
                Phase::Failed(_) => "OK  try again     Back  close",
            };
            match &phase {
                Phase::Idle => {
                    let g = widgets::fit_rows(&p, &format!("Downloads from {SERVER} for {TEST_S:.0} seconds to measure your internet speed, then checks how quickly your TV provider answers. Nothing about you or your playlists is sent."), t.font(15.0), t.dim, width, 4);
                    p.galley(egui::pos2(left, y), g, t.dim);
                    y += 96.0;
                    for (need, what) in [(HD_MBPS, "HD needs about"), (UHD_MBPS, "4K needs about")] {
                        p.text(egui::pos2(left, y), Align2::LEFT_TOP, format!("{what} {need:.0} Mb/s"), t.font(15.0), t.text);
                        y += 26.0;
                    }
                }
                Phase::Testing { elapsed, mbps } => {
                    number(&p, y, *mbps);
                    y += 72.0;
                    meter(&p, y, *mbps);
                    y += 52.0;
                    p.text(egui::pos2(left, y), Align2::LEFT_TOP, format!("{:.0} of {TEST_S:.0} seconds", elapsed.floor()), t.font(15.0), t.dim);
                    // Every frame, so the meter glides instead of stepping.
                    ctx.request_repaint();
                }
                Phase::Provider { mbps } => {
                    number(&p, y, *mbps);
                    y += 72.0;
                    meter(&p, y, *mbps);
                }
                Phase::Done(o) => {
                    number(&p, y, o.mbps);
                    y += 72.0;
                    meter(&p, y, o.mbps);
                    y += 46.0;
                    let (_, body, tip) = verdict(o);
                    p.text(egui::pos2(left, y), Align2::LEFT_TOP, body, t.font(17.0), t.text);
                    y += 28.0;
                    let provider = match &o.provider {
                        Some(Ok(ms)) if *ms > 1500 => format!("Your TV provider is slow to answer ({ms} ms)."),
                        Some(Ok(ms)) => format!("Your TV provider answered in {ms} ms."),
                        Some(Err(e)) => format!("Your TV provider did not answer: {e}"),
                        None => "No online playlist to check the provider against.".to_string(),
                    };
                    let g = widgets::fit_rows(&p, &provider, t.font(15.0), t.dim, width, 2);
                    let gh = g.size().y;
                    p.galley(egui::pos2(left, y), g, t.dim);
                    y += gh + 8.0;
                    if !tip.is_empty() {
                        let g = widgets::fit_rows(&p, tip, t.font(15.0), t.p.accent_light, width, 2);
                        p.galley(egui::pos2(left, y), g, t.p.accent_light);
                    }
                }
                Phase::Failed(e) => {
                    let g = widgets::fit_rows(&p, e, t.font(15.0), t.dim, width, 4);
                    p.galley(egui::pos2(left, y), g, t.dim);
                }
            }
            widgets::hints(&p, egui::pos2(left, card.bottom() - 30.0), egui::Align::Min, hint, &t);
            clicked = scrim.clicked();
        });
        // Pointer users (the preview window): a click does what OK does.
        if clicked {
            self.speed_btn(crate::nav::Btn::Ok);
        }
    }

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
                    ui.label(format!(
                        "You entered the wrong PIN 5 times. Try again in {wait_left} sec."
                    ));
                    ui.ctx().request_repaint();
                }
                let (dots, _) = ui.allocate_exact_size(
                    vec2(store::PIN_DIGITS as f32 * 34.0, 24.0),
                    Sense::hover(),
                );
                for k in 0..store::PIN_DIGITS {
                    let c = egui::pos2(dots.left() + 17.0 + k as f32 * 34.0, dots.center().y);
                    if k < typed {
                        ui.painter().circle_filled(c, 7.0, t.p.accent_light);
                    } else {
                        ui.painter()
                            .circle_stroke(c, 7.0, egui::Stroke::new(1.5, t.dim));
                    }
                }
                ui.add_space(10.0);
            });
            egui::Grid::new("pinpad")
                .spacing(vec2(10.0, 10.0))
                .show(ui, |ui| {
                    for (k, key) in App::PIN_PAD.iter().enumerate() {
                        let r = ui.add_sized(
                            vec2(86.0, 46.0),
                            egui::Button::new(egui::RichText::new(*key).size(if key.len() == 1 {
                                20.0
                            } else {
                                14.0
                            })),
                        );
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
                        let d = App::PIN_PAD
                            .iter()
                            .find(|k| k.len() == 1 && k.starts_with(ch))
                            .copied()
                            .unwrap_or("0");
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
        let born_id = egui::Id::unique("menu_born");
        let Some(m) = self.menu.as_ref() else {
            ctx.data_mut(|d| d.remove::<f64>(born_id));
            return;
        };
        // Opening: the menu rises a little into place as it fades in (180 ms, ease-out).
        let born = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(born_id, || now));
        let k = if self.shot.is_some() {
            1.0
        } else {
            ((now - born) / 0.18).clamp(0.0, 1.0) as f32
        };
        let rise = -(1.0 - (1.0 - k).powi(3)) + 1.0;
        if k < 1.0 {
            ctx.request_repaint();
        }
        let t = self.t;
        let ring = self.nav.show_focus();
        let title = m.title.clone();
        let items: Vec<String> = m.items.iter().map(|x| x.0.clone()).collect();
        let idx = m.idx;
        let check = m.check;
        let mut pick = None;
        // A long menu (Hold OK while watching has up to 17 items) scrolls inside the screen
        // instead of growing past it. The title, padding and frame take about 90 points.
        let max_list_h = (ctx.content_rect().height() - 2.0 * MENU_MARGIN - 90.0).max(120.0);
        let mut modal = egui::Modal::new(egui::Id::unique("options"));
        modal.area = modal
            .area
            .anchor(Align2::CENTER_CENTER, vec2(0.0, rise * 18.0));
        let resp = modal.show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(egui::RichText::new(&title).size(17.0).strong());
            ui.add_space(8.0);
            let out = egui::ScrollArea::vertical()
                .id_salt("options-list")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .max_height(max_list_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    widgets::rail_gutter(ui);
                    // Let focus rings draw past the list's sides; top and bottom stay clipped to it.
                    let c = ui.clip_rect();
                    ui.set_clip_rect(Rect::from_min_max(
                        pos2(c.left() - 8.0, c.top()),
                        pos2(c.right() + 8.0, c.bottom()),
                    ));
                    ui.spacing_mut().item_spacing.y = 4.0;
                    // Action menus get an icon column (aligned for every row); choice lists stay plain.
                    let icons: Vec<Option<widgets::Icon>> =
                        items.iter().map(|l| menu_icon(l)).collect();
                    let icon_col = icons.iter().filter(|i| i.is_some()).count() >= 2;
                    for (k, label) in items.iter().enumerate() {
                        let (resp, r) = widgets::row(ui, 40.0, k == idx && ring, &t);
                        let mut x = r.left() + 14.0;
                        if icon_col {
                            if let Some(ic) = icons[k] {
                                t.icon(
                                    ui.painter(),
                                    egui::pos2(x + 8.0, r.center().y),
                                    widgets::BUTTON_ICON,
                                    ic,
                                    t.dim,
                                );
                            }
                            x += 16.0 + 12.0;
                        }
                        ui.painter().text(
                            egui::pos2(x, r.center().y),
                            Align2::LEFT_CENTER,
                            label,
                            t.font(14.0),
                            t.text,
                        );
                        if check == Some(k) {
                            // Tick for the current value (drawn: the TV font has no tick character).
                            let c = egui::pos2(r.right() - 22.0, r.center().y);
                            let st = egui::Stroke::new(2.2, t.p.accent_light);
                            ui.painter().line_segment(
                                [c + egui::vec2(-6.0, 0.0), c + egui::vec2(-2.0, 4.5)],
                                st,
                            );
                            ui.painter().line_segment(
                                [c + egui::vec2(-2.0, 4.5), c + egui::vec2(6.0, -5.0)],
                                st,
                            );
                        }
                        if k == idx {
                            // Keep the focused item on screen (scrolls only when it is not fully shown;
                            // the margin keeps its focus ring clear of the edge).
                            ui.scroll_to_rect(r.expand(6.0), None);
                            if ring {
                                widgets::focus_ring(ui.painter(), r, 8.0, &t);
                            }
                        }
                        if resp.clicked() {
                            pick = Some(k);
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
        let rows = crate::nav::osk_rows_for(o.upper, crate::nav::osk_mic(o.target));
        let shown = if o.password {
            "•".repeat(o.text.chars().count())
        } else {
            o.text.clone()
        };
        let (title, row, key, upper) = (o.title.clone(), o.row, o.key, o.upper);
        let mut press: Option<&'static str> = None;
        let resp = egui::Modal::new(egui::Id::unique("osk")).show(ctx, |ui| {
            let unit = 54.0;
            let gap = 6.0;
            let w = unit * 10.0 + gap * 9.0;
            ui.set_width(w);
            ui.label(egui::RichText::new(&title).size(15.0).color(t.dim));
            let (fr, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
            ui.painter().rect_filled(
                fr,
                CornerRadius::same(8),
                theme::mix(t.base, Color32::BLACK, 0.3),
            );
            let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
            let g = ui.painter().layout_no_wrap(
                format!("{shown}{}", if blink { "|" } else { " " }),
                t.font(17.0),
                t.text,
            );
            let gx = (fr.right() - 12.0 - g.size().x).min(fr.left() + 12.0);
            ui.painter().with_clip_rect(fr.shrink(4.0)).galley(
                egui::pos2(gx, fr.center().y - g.size().y / 2.0),
                g,
                t.text,
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = gap;
            for (ri, r) in rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (ki, (label, units)) in r.iter().enumerate() {
                        let kw = unit * *units as f32 + gap * (*units as f32 - 1.0);
                        let mut b = egui::Button::new(
                            egui::RichText::new(*label).size(if label.len() == 1 {
                                18.0
                            } else {
                                14.0
                            }),
                        );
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

    /// The Mic key: hand the search to the TV's speech screen. The answer is picked up by
    /// `voice_poll`.
    pub fn voice_start(&mut self) {
        if self.voice_pending {
            return;
        }
        if crate::platform::start_voice() {
            self.voice_pending = true;
        } else {
            self.voice_failed = true;
        }
    }

    /// Each frame while the speech screen is open: take its answer when it arrives.
    pub fn voice_poll(&mut self, ctx: &egui::Context) {
        if self.voice_failed {
            self.voice_failed = false;
            let now = ctx.input(|i| i.time);
            self.toast("Voice search is not available.", now);
        }
        if !self.voice_pending {
            return;
        }
        match crate::platform::poll_voice_result() {
            Some(raw) => {
                self.voice_pending = false;
                self.voice_result(&raw);
            }
            None => ctx.request_repaint_after(std::time::Duration::from_millis(250)),
        }
    }

    /// What the speech screen heard. It goes into the search box and runs like Done. Nothing
    /// usable, or a keyboard that is no longer the search box, leaves everything as it was.
    pub fn voice_result(&mut self, raw: &str) {
        let Some(text) = crate::search::sanitise_voice_query(raw) else {
            return;
        };
        match self.osk.as_mut() {
            Some(o) if o.target == crate::nav::OskTarget::Query => {
                o.text = text;
                self.osk_press("Done");
            }
            _ => {}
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
            egui::Event::Key {
                key: egui::Key::Backspace,
                pressed,
                ..
            } => {
                if *pressed {
                    o.text.pop();
                }
                false
            }
            egui::Event::Key {
                key: egui::Key::Enter,
                pressed: true,
                modifiers,
                ..
            } if modifiers.command => {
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

/// Icon for an action in the Hold OK menu (`widgets::button_icon` covers the shared actions).
fn menu_icon(label: &str) -> Option<widgets::Icon> {
    use widgets::Icon;
    let l = label.to_ascii_lowercase();
    Some(if l.contains("favorite") {
        if l.starts_with("remove") {
            Icon::Star
        } else {
            Icon::StarOutline
        }
    } else if l.contains("watch later") {
        Icon::History
    } else if l.starts_with("mark as") {
        Icon::Check
    } else if l.contains("my list")
        || l.starts_with("add to list")
        || l.starts_with("remove from list")
    {
        Icon::List
    } else if l.starts_with("tv guide") {
        Icon::Guide
    } else if l.starts_with("block") || l.starts_with("unblock") {
        Icon::Lock
    } else if l.starts_with("hide") || l.starts_with("unhide") {
        Icon::Close
    } else if l.starts_with("sleep timer") {
        Icon::History
    } else if l.starts_with("remind") {
        Icon::Bell
    } else if l.starts_with("stream info")
        || l.starts_with("multi-view")
        || l.starts_with("picture")
    {
        Icon::Tv
    } else if l.starts_with("search") {
        Icon::Search
    } else {
        return widgets::button_icon(label);
    })
}
