//! Artwork: channel logos, movie and show posters (playlist `tvg-logo`), guide channel icons and
//! programme pictures (XMLTV `<icon src>`). Fetched on worker threads, shrunk, cached on disk,
//! and uploaded as textures. Anything that fails keeps the generated tile.

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

/// Downloads running at once.
const MAX_PARALLEL: usize = 8;
/// Requests waiting; older ones (scrolled away) are dropped and asked for again when seen.
const MAX_QUEUE: usize = 256;
/// Largest picture accepted.
const MAX_BYTES: u64 = 12 << 20;
/// Pictures are shrunk to fit this square before upload (sharp on a 2x screen at poster size).
const MAX_SIDE: u32 = 560;

enum Slot {
    Pending,
    /// Texture and the time (egui seconds) it arrived, for the fade-in.
    Ready(TextureHandle, f64),
    Failed,
}

/// Fade-in when a logo arrives: the original's default view fade, 150 ms (classes3.dex `C2210.m5000`).
pub const FADE_LOGO_S: f64 = 0.150;
/// Cross-fade of the movie / show detail picture, 500 ms (`C3385.m5757` → `C2210.m5000/m5002(…, 500L)`).
pub const FADE_DETAIL_S: f64 = 0.500;

/// A loaded picture with its current opacity (0..1) while fading in.
#[derive(Clone)]
pub struct Pic {
    pub tex: TextureHandle,
    pub opacity: f32,
}

struct Inner {
    slots: HashMap<String, Slot>,
    queue: VecDeque<String>,
    running: usize,
    /// When the latest picture arrived (egui seconds), so callers can wait for fades to end.
    last_arrival: f64,
    tx: Sender<(String, Option<ColorImage>)>,
    rx: Receiver<(String, Option<ColorImage>)>,
    agent: ureq::Agent,
}

pub struct Art {
    inner: RefCell<Inner>,
    ctx: Context,
}

impl Art {
    pub fn new(ctx: &Context) -> Self {
        let (tx, rx) = channel();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .user_agent("LumenTV/1.0")
            .build()
            .into();
        Art { inner: RefCell::new(Inner { slots: HashMap::new(), queue: VecDeque::new(), running: 0, last_arrival: f64::NEG_INFINITY, tx, rx, agent }), ctx: ctx.clone() }
    }

    /// The picture for a link, if it has arrived, fading in over the logo time.
    pub fn get(&self, url: Option<&str>) -> Option<Pic> {
        self.get_fade(url, FADE_LOGO_S)
    }

    /// The picture for a link with a chosen fade-in time. Asking for it starts the download.
    pub fn get_fade(&self, url: Option<&str>, fade_s: f64) -> Option<Pic> {
        let url = url.map(str::trim).filter(|u| !u.is_empty())?;
        let mut s = self.inner.borrow_mut();
        match s.slots.get(url) {
            Some(Slot::Ready(t, at)) => {
                let age = self.ctx.input(|i| i.time) - at;
                let opacity = if fade_s <= 0.0 { 1.0 } else { (age / fade_s).clamp(0.0, 1.0) as f32 };
                if opacity < 1.0 {
                    self.ctx.request_repaint();
                }
                return Some(Pic { tex: t.clone(), opacity });
            }
            Some(_) => return None,
            None => {}
        }
        s.slots.insert(url.to_string(), Slot::Pending);
        // Newest first: what is on screen now wins over what scrolled away.
        s.queue.push_front(url.to_string());
        if s.queue.len() > MAX_QUEUE {
            if let Some(old) = s.queue.pop_back() {
                s.slots.remove(&old);
            }
        }
        None
    }

    /// True while pictures are still downloading, waiting, or fading in.
    pub fn busy(&self) -> bool {
        let s = self.inner.borrow();
        let fading = self.ctx.input(|i| i.time) - s.last_arrival < FADE_DETAIL_S;
        s.running > 0 || !s.queue.is_empty() || fading
    }

    /// Once per frame: upload finished pictures and start queued downloads.
    pub fn pump(&self) {
        let mut s = self.inner.borrow_mut();
        while let Ok((url, img)) = s.rx.try_recv() {
            s.running -= 1;
            let now = self.ctx.input(|i| i.time);
            s.last_arrival = now;
            let slot = match img {
                Some(img) => Slot::Ready(self.ctx.load_texture(format!("art:{url}"), img, TextureOptions::LINEAR), now),
                None => Slot::Failed,
            };
            s.slots.insert(url, slot);
        }
        while s.running < MAX_PARALLEL {
            let Some(url) = s.queue.pop_front() else { break };
            s.running += 1;
            let tx = s.tx.clone();
            let agent = s.agent.clone();
            let ctx = self.ctx.clone();
            std::thread::spawn(move || {
                let img = load(&agent, &url);
                let _ = tx.send((url, img));
                ctx.request_repaint();
            });
        }
    }
}

fn cache_path(url: &str) -> Option<PathBuf> {
    let mut h = std::hash::DefaultHasher::new();
    url.hash(&mut h);
    Some(crate::platform::cache_dir()?.join("art").join(format!("{:016x}", h.finish())))
}

fn fetch(agent: &ureq::Agent, url: &str) -> Option<Vec<u8>> {
    if url.starts_with("http://") || url.starts_with("https://") {
        let cache = cache_path(url);
        if let Some(b) = cache.as_ref().and_then(|p| std::fs::read(p).ok()) {
            return Some(b);
        }
        let resp = agent.get(url).call().ok()?;
        let mut b = Vec::new();
        resp.into_body().into_reader().take(MAX_BYTES).read_to_end(&mut b).ok()?;
        if let Some(p) = cache {
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let _ = std::fs::write(p, &b);
        }
        Some(b)
    } else {
        std::fs::read(url.strip_prefix("file://").unwrap_or(url)).ok()
    }
}

/// Download (or read) and decode one picture, shrunk to `MAX_SIDE`.
pub fn load(agent: &ureq::Agent, url: &str) -> Option<ColorImage> {
    decode(&fetch(agent, url)?)
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > MAX_SIDE || img.height() > MAX_SIDE { img.thumbnail(MAX_SIDE, MAX_SIDE) } else { img };
    let rgba = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_and_shrinks_local_picture() {
        let dir = std::env::temp_dir().join("lumen-art-test");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("poster.png");
        image::RgbaImage::from_pixel(1000, 1500, image::Rgba([200, 40, 40, 255])).save(&f).unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        let img = super::load(&agent, &format!("file://{}", f.display())).unwrap();
        assert_eq!(img.size, [373, 560]);
        assert!(super::load(&agent, "/no/such/file.png").is_none());
    }
}
