//! Stream info during playback (Hold OK → Stream info): what is playing and how well it is
//! arriving. Off, Compact (one line, top right) or Detailed (a panel, top right). It never takes
//! focus, so Up / Down still change channel; Back turns it off.
//!
//! The numbers come from the video engine once a second (`video::stream_info`, Java
//! `VideoPlayer.streamInfo`).

use crate::theme::{self, Ui, alpha};
use crate::video::State;
use crate::widgets;
use eframe::egui::{Align2, Color32, CornerRadius, Painter, Rect, Stroke, StrokeKind, pos2, vec2};
use std::collections::VecDeque;

pub const MODES: [&str; 3] = ["Off", "Compact", "Detailed"];
/// Seconds of bitrate kept for the sparkline.
pub const HISTORY: usize = 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    /// New pictures acquired by the app's renderer per second.
    pub fps: f32,
    /// Frames released to the video surface by the decoder per second.
    pub decoder_fps: Option<f32>,
    /// Frame rate the stream declares, when it does.
    pub nominal_fps: f32,
    pub codec: String,
    pub hdr: String,
    pub audio: String,
    /// Network rate over the last second, kilobits per second.
    pub kbps: u64,
    pub buffer_ms: u64,
    pub dropped: u64,
    pub shown: u64,
    pub video_decoder: String,
    pub audio_decoder: String,
}

impl Info {
    /// From the engine's "key\tvalue" lines. Unknown keys are ignored; None when empty.
    pub fn parse(pairs: &[(String, String)]) -> Option<Info> {
        if pairs.is_empty() {
            return None;
        }
        let mut i = Info::default();
        for (k, v) in pairs {
            match k.as_str() {
                "size" => {
                    if let Some((w, h)) = v.split_once('x') {
                        i.width = w.parse().unwrap_or(0);
                        i.height = h.parse().unwrap_or(0);
                    }
                }
                "fps" => i.fps = v.parse().unwrap_or(0.0),
                "decoder_fps" => i.decoder_fps = v.parse().ok(),
                "nominal_fps" => i.nominal_fps = v.parse().unwrap_or(0.0),
                "codec" => i.codec = v.clone(),
                "hdr" => i.hdr = v.clone(),
                "audio" => i.audio = v.clone(),
                "kbps" => i.kbps = v.parse().unwrap_or(0),
                "buffer_ms" => i.buffer_ms = v.parse().unwrap_or(0),
                "dropped" => i.dropped = v.parse().unwrap_or(0),
                "shown" => i.shown = v.parse().unwrap_or(0),
                "vdec" => i.video_decoder = v.clone(),
                "adec" => i.audio_decoder = v.clone(),
                _ => {}
            }
        }
        Some(i)
    }

    /// "1080p50", "2160p", "720p25"… from the height and the best frame rate known.
    pub fn quality(&self) -> String {
        if self.height == 0 {
            return String::new();
        }
        let fps = if self.nominal_fps > 0.0 {
            self.nominal_fps
        } else {
            self.fps
        };
        let f = fps.round() as u32;
        if f > 0 {
            format!("{}p{}", self.height, f)
        } else {
            format!("{}p", self.height)
        }
    }

    pub fn dropped_pct(&self) -> f32 {
        let total = self.dropped + self.shown;
        if total == 0 {
            0.0
        } else {
            self.dropped as f32 * 100.0 / total as f32
        }
    }

    /// Software decoders are named by Android's own codec packages; anything else is the chip.
    pub fn hardware(&self) -> Option<bool> {
        let d = self.video_decoder.to_ascii_lowercase();
        if d.is_empty() {
            return None;
        }
        Some(
            !(d.starts_with("c2.android.") || d.starts_with("omx.google.") || d.contains("ffmpeg")),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Health {
    Smooth,
    LowBuffer,
    Buffering,
    DecoderDrops,
    DecoderStalled,
    PictureStalled,
    PictureSlow,
    Paused,
    Waiting,
}

impl Health {
    pub fn word(self) -> &'static str {
        match self {
            Health::Smooth => "Smooth",
            Health::LowBuffer => "Low buffer",
            Health::Buffering => "Buffering",
            Health::DecoderDrops => "Decoder dropping frames",
            Health::DecoderStalled => "Decoder stalled",
            Health::PictureStalled => "Picture stalled",
            Health::PictureSlow => "Picture skipping frames",
            Health::Paused => "Paused",
            Health::Waiting => "Waiting for playback",
        }
    }

    fn colour(self) -> Color32 {
        match self {
            Health::Smooth => Color32::from_rgb(102, 187, 106),
            Health::LowBuffer | Health::DecoderDrops | Health::PictureSlow => {
                Color32::from_rgb(255, 183, 77)
            }
            Health::Buffering | Health::DecoderStalled | Health::PictureStalled => {
                Color32::from_rgb(239, 83, 80)
            }
            Health::Paused | Health::Waiting => Color32::LIGHT_GRAY,
        }
    }
}

/// Judge the current sample using the engine state and the rates on both sides of the surface.
pub fn health(i: &Info, state: State, buffering: bool) -> Health {
    if state == State::Paused {
        Health::Paused
    } else if buffering {
        Health::Buffering
    } else if state != State::Playing {
        Health::Waiting
    } else if i.fps == 0.0 && i.decoder_fps.is_some_and(|fps| fps > 0.0) {
        Health::PictureStalled
    } else if i.dropped_pct() > 1.0 {
        Health::DecoderDrops
    } else if i.width > 0 && i.fps == 0.0 && i.decoder_fps == Some(0.0) {
        Health::DecoderStalled
    } else if i
        .decoder_fps
        .is_some_and(|fps| fps >= 10.0 && i.fps < fps * 0.8)
    {
        Health::PictureSlow
    } else if i.buffer_ms < 2000 {
        Health::LowBuffer
    } else {
        Health::Smooth
    }
}

pub fn mbps(kbps: u64) -> String {
    format!("{:.1} Mb/s", kbps as f64 / 1000.0)
}

/// Keep the last `HISTORY` bitrate samples.
pub fn push_sample(hist: &mut VecDeque<f32>, kbps: u64) {
    hist.push_back(kbps as f32);
    while hist.len() > HISTORY {
        hist.pop_front();
    }
}

/// Made-up numbers for build screenshots (`LUMEN_INFO=1`).
pub fn sample() -> Info {
    Info {
        width: 1920,
        height: 1080,
        fps: 49.8,
        decoder_fps: Some(50.0),
        nominal_fps: 50.0,
        codec: "H.264 High".into(),
        hdr: "SDR".into(),
        audio: "E-AC-3 · 5.1 · 48 kHz".into(),
        kbps: 6200,
        buffer_ms: 4800,
        dropped: 12,
        shown: 9800,
        video_decoder: "c2.amlogic.avc.decoder".into(),
        audio_decoder: "c2.android.aac.decoder".into(),
    }
}

/// Draw the panel in the top-right title-safe corner. `compact` forces one line (also used
/// while an error card is up, so the two never overlap).
#[allow(clippy::too_many_arguments)] // one paint call, each argument is a distinct input
pub fn paint(
    p: &Painter,
    screen: Rect,
    t: &Ui,
    mode: u8,
    info: Option<&Info>,
    hist: &VecDeque<f32>,
    status: crate::video::Status,
    compact: bool,
) {
    if mode == 0 {
        return;
    }
    let right = screen.right() - theme::SAFE_X;
    // Below the player's clock, which has the top-right corner.
    let top = screen.top() + theme::SAFE_Y + 44.0;
    let Some(i) = info else {
        pill(
            p,
            right,
            top,
            t,
            "Stream info · waiting for the stream…",
            None,
        );
        return;
    };
    let h = health(i, status.state, status.buffering);
    if mode == 1 || compact {
        let mut parts = vec![];
        if !i.quality().is_empty() {
            parts.push(i.quality());
        }
        if !i.codec.is_empty() {
            parts.push(i.codec.clone());
        }
        parts.push(mbps(i.kbps));
        parts.push(format!("Buffer {:.1} s", i.buffer_ms as f64 / 1000.0));
        if h != Health::Smooth {
            parts.push(h.word().into());
        }
        pill(p, right, top, t, &parts.join("  ·  "), Some(h));
        return;
    }
    detailed(p, right, top, t, i, hist, h);
}

fn pill(p: &Painter, right: f32, top: f32, t: &Ui, text: &str, h: Option<Health>) {
    let g = p.layout_no_wrap(text.to_string(), t.font(15.0), t.text);
    let dot = if h.is_some() { 18.0 } else { 0.0 };
    let w = g.size().x + 28.0 + dot;
    let r = Rect::from_min_size(pos2(right - w, top), vec2(w, 36.0));
    p.rect_filled(r, CornerRadius::same(18), alpha(Color32::BLACK, 200));
    if let Some(h) = h {
        p.circle_filled(pos2(r.left() + 20.0, r.center().y), 5.0, h.colour());
    }
    p.galley(
        pos2(r.left() + 14.0 + dot, r.center().y - g.size().y / 2.0),
        g,
        t.text,
    );
}

fn detailed(p: &Painter, right: f32, top: f32, t: &Ui, i: &Info, hist: &VecDeque<f32>, h: Health) {
    let w = 330.0;
    let label_w = 78.0;
    let row = 24.0;
    let mut rows: Vec<(&str, String)> = vec![];
    if i.width > 0 {
        rows.push(("Video", i.quality()));
        let fmt = [i.codec.as_str(), i.hdr.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ");
        if !fmt.is_empty() {
            rows.push(("", fmt));
        }
        if let Some(fps) = i.decoder_fps {
            rows.push((
                "Frames",
                format!("{fps:.0} decoded / {:.0} acquired", i.fps),
            ));
        }
    }
    if !i.audio.is_empty() {
        rows.push(("Audio", i.audio.clone()));
    }
    rows.push(("Bitrate", mbps(i.kbps)));
    rows.push(("Buffer", format!("{:.1} s", i.buffer_ms as f64 / 1000.0)));
    if i.decoder_fps.is_some() {
        rows.push((
            "Drops",
            format!("{} in the last second ({:.1}%)", i.dropped, i.dropped_pct()),
        ));
    }
    if let Some(hw) = i.hardware() {
        rows.push((
            "Decoder",
            if hw {
                "Hardware".into()
            } else {
                "Software".into()
            },
        ));
    }
    let head = 40.0;
    let height = head + rows.len() as f32 * row + 16.0;
    let r = Rect::from_min_size(pos2(right - w, top), vec2(w, height));
    p.rect_filled(r, CornerRadius::same(16), alpha(Color32::BLACK, 217));
    p.rect_stroke(
        r,
        CornerRadius::same(16),
        Stroke::new(1.0, alpha(Color32::WHITE, 22)),
        StrokeKind::Inside,
    );
    // Header: label left, health right (always the word next to the colour).
    p.text(
        pos2(r.left() + 16.0, r.top() + 20.0),
        Align2::LEFT_CENTER,
        "STREAM",
        t.font(13.0),
        t.faint,
    );
    let word = p.layout_no_wrap(h.word().to_string(), t.font(14.0), t.text);
    let wx = r.right() - 16.0 - word.size().x;
    p.circle_filled(pos2(wx - 11.0, r.top() + 20.0), 5.0, h.colour());
    p.galley(pos2(wx, r.top() + 20.0 - word.size().y / 2.0), word, t.text);
    let mut y = r.top() + head;
    for (label, value) in rows {
        let cy = y + row / 2.0;
        if !label.is_empty() {
            p.text(
                pos2(r.left() + 16.0, cy),
                Align2::LEFT_CENTER,
                label,
                t.font(13.0),
                t.faint,
            );
        }
        let vx = r.left() + 16.0 + label_w;
        let g = widgets::fit(p, &value, t.font(15.0), t.text, r.right() - 16.0 - vx);
        let vw = g.size().x;
        p.galley(pos2(vx, cy - g.size().y / 2.0), g, t.text);
        match label {
            // 60 s of bitrate beside the number.
            "Bitrate" if hist.len() > 1 => {
                let sx = vx + vw + 12.0;
                let sr = Rect::from_min_max(pos2(sx, cy - 8.0), pos2(r.right() - 16.0, cy + 8.0));
                sparkline(p, sr, hist, t);
            }
            "Buffer" => {
                let bx = vx + vw + 12.0;
                let br = Rect::from_min_max(pos2(bx, cy - 3.0), pos2(r.right() - 16.0, cy + 3.0));
                if br.width() > 20.0 {
                    // Full at 10 s or more.
                    widgets::progress(p, br, (i.buffer_ms as f32 / 10_000.0).clamp(0.0, 1.0), t);
                }
            }
            _ => {}
        }
        y += row;
    }
}

fn sparkline(p: &Painter, r: Rect, hist: &VecDeque<f32>, t: &Ui) {
    if r.width() < 20.0 {
        return;
    }
    let max = hist.iter().cloned().fold(1.0f32, f32::max);
    let n = hist.len().max(2) as f32 - 1.0;
    let pts: Vec<_> = hist
        .iter()
        .enumerate()
        .map(|(k, v)| {
            pos2(
                r.left() + r.width() * k as f32 / n,
                r.bottom() - r.height() * (v / max).clamp(0.0, 1.0),
            )
        })
        .collect();
    p.add(eframe::egui::Shape::line(
        pts,
        Stroke::new(1.5, t.p.accent_light),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(s: &str) -> Vec<(String, String)> {
        s.lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parses_engine_lines_and_judges_health() {
        let i = Info::parse(&pairs("size\t1920x1080\nfps\t49.9\nnominal_fps\t50.0\ncodec\tH.264 High\nkbps\t6200\nbuffer_ms\t4800\ndropped\t5\nshown\t995\nvdec\tc2.amlogic.avc.decoder\nnew_key\tx\n")).unwrap();
        assert_eq!(i.quality(), "1080p50");
        assert_eq!(i.hardware(), Some(true));
        assert!((i.dropped_pct() - 0.5).abs() < 0.01);
        assert_eq!(health(&i, State::Playing, false), Health::Smooth);
        assert_eq!(health(&i, State::Playing, true), Health::Buffering);
        let thin = Info {
            buffer_ms: 1500,
            ..i.clone()
        };
        assert_eq!(health(&thin, State::Playing, false), Health::LowBuffer);
        let dropping = Info {
            dropped: 50,
            shown: 950,
            ..i
        };
        assert_eq!(
            health(&dropping, State::Playing, false),
            Health::DecoderDrops
        );
        assert!(Info::parse(&[]).is_none());
        assert_eq!(
            Info {
                video_decoder: "c2.android.avc.decoder".into(),
                ..Default::default()
            }
            .hardware(),
            Some(false)
        );
    }

    #[test]
    fn a_slow_or_stalled_picture_is_distinct_from_buffering_and_pause() {
        let stalled =
            Info::parse(&pairs("fps\t0.0\ndecoder_fps\t50.0\nbuffer_ms\t8000\n")).unwrap();
        assert_eq!(
            health(&stalled, State::Playing, false),
            Health::PictureStalled
        );
        assert_eq!(health(&stalled, State::Paused, false), Health::Paused);
        assert_eq!(health(&stalled, State::Playing, true), Health::Buffering);
        let slow = Info {
            fps: 12.0,
            ..stalled
        };
        assert_eq!(health(&slow, State::Playing, false), Health::PictureSlow);
        let decoder_stalled = Info {
            width: 1920,
            fps: 0.0,
            decoder_fps: Some(0.0),
            ..slow
        };
        assert_eq!(
            health(&decoder_stalled, State::Playing, false),
            Health::DecoderStalled
        );
        let audio_only = Info {
            width: 0,
            ..decoder_stalled
        };
        assert_eq!(health(&audio_only, State::Playing, false), Health::Smooth);
    }

    #[test]
    fn history_keeps_a_minute() {
        let mut h = VecDeque::new();
        for k in 0..100 {
            push_sample(&mut h, k);
        }
        assert_eq!(h.len(), HISTORY);
        assert_eq!(h.front().copied(), Some(40.0));
    }
}
