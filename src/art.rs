//! Artwork: channel logos, movie and show posters (playlist `tvg-logo`), guide channel icons and
//! programme pictures (XMLTV `<icon src>`). Fetched on worker threads, shrunk, cached on disk,
//! and uploaded as textures. Anything that fails keeps the generated tile.

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// Downloads running at once.
const MAX_PARALLEL: usize = 8;
/// Requests waiting; older ones (scrolled away) are dropped and asked for again when seen.
const MAX_QUEUE: usize = 256;
/// Largest picture accepted.
const MAX_BYTES: u64 = 12 << 20;
/// Pictures are shrunk to fit this square before upload (sharp on a 2x screen at poster size).
const MAX_SIDE: u32 = 560;
/// Graphics memory the pictures may use. Over this, the ones not seen for longest are let go
/// (the disk cache brings them back quickly). A full-size poster is about 1 MB. TVs with under
/// 3 GB of memory (most sticks and boxes) get a third of it.
fn texture_budget() -> usize {
    static BUDGET: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *BUDGET.get_or_init(|| match total_memory_kb() {
        Some(kb) if kb < 3 * 1024 * 1024 => 32 << 20,
        _ => 96 << 20,
    })
}

/// `MemTotal` from /proc/meminfo (Android and Linux); None elsewhere.
fn total_memory_kb() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    info.lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
}
/// A picture drawn within this many seconds is on screen and is never let go.
const KEEP_RECENT_S: f64 = 2.0;
/// How often (seconds) the memory check runs.
const TRIM_EVERY_S: f64 = 3.0;

enum Slot {
    Pending,
    /// Texture, the time (egui seconds) it arrived for the fade-in, when it was last drawn,
    /// and its size in bytes.
    Ready {
        tex: TextureHandle,
        at: f64,
        used: f64,
        bytes: usize,
    },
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
    /// Bytes held by `Ready` textures.
    texture_bytes: usize,
    last_trim: f64,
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
        Art {
            inner: RefCell::new(Inner {
                slots: HashMap::new(),
                queue: VecDeque::new(),
                running: 0,
                last_arrival: f64::NEG_INFINITY,
                texture_bytes: 0,
                last_trim: 0.0,
                tx,
                rx,
                agent,
            }),
            ctx: ctx.clone(),
        }
    }

    /// The picture for a link, if it has arrived, fading in over the logo time.
    pub fn get(&self, url: Option<&str>) -> Option<Pic> {
        self.get_fade(url, FADE_LOGO_S)
    }

    /// The picture for a link with a chosen fade-in time. Asking for it starts the download.
    pub fn get_fade(&self, url: Option<&str>, fade_s: f64) -> Option<Pic> {
        let url = url.map(str::trim).filter(|u| !u.is_empty())?;
        let mut s = self.inner.borrow_mut();
        let now = self.ctx.input(|i| i.time);
        match s.slots.get_mut(url) {
            Some(Slot::Ready {
                tex: t, at, used, ..
            }) => {
                *used = now;
                let age = now - *at;
                let opacity = if fade_s <= 0.0 {
                    1.0
                } else {
                    (age / fade_s).clamp(0.0, 1.0) as f32
                };
                if opacity < 1.0 {
                    self.ctx.request_repaint();
                }
                return Some(Pic {
                    tex: t.clone(),
                    opacity,
                });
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
                Some(img) => {
                    let bytes = img.width() * img.height() * 4;
                    s.texture_bytes += bytes;
                    Slot::Ready {
                        tex: self.ctx.load_texture(
                            format!("art:{url}"),
                            img,
                            TextureOptions::LINEAR,
                        ),
                        at: now,
                        used: now,
                        bytes,
                    }
                }
                None => Slot::Failed,
            };
            if let Some(Slot::Ready { bytes, .. }) = s.slots.insert(url, slot) {
                s.texture_bytes -= bytes;
            }
        }
        let now = self.ctx.input(|i| i.time);
        if now - s.last_trim >= TRIM_EVERY_S {
            s.last_trim = now;
            trim(&mut s, now, texture_budget());
        }
        while s.running < MAX_PARALLEL {
            let Some(url) = s.queue.pop_front() else {
                break;
            };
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

/// Let go of the pictures not drawn for longest until the total fits `budget`. Pictures drawn
/// in the last `KEEP_RECENT_S` stay even over budget, so nothing on screen blinks out.
fn trim(s: &mut Inner, now: f64, budget: usize) {
    if s.texture_bytes <= budget {
        return;
    }
    let mut old: Vec<(f64, String)> = s
        .slots
        .iter()
        .filter_map(|(u, slot)| match slot {
            Slot::Ready { used, .. } if now - used > KEEP_RECENT_S => Some((*used, u.clone())),
            _ => None,
        })
        .collect();
    old.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, url) in old {
        if s.texture_bytes <= budget {
            break;
        }
        if let Some(Slot::Ready { bytes, .. }) = s.slots.remove(&url) {
            s.texture_bytes -= bytes;
        }
    }
}

fn cache_path(url: &str) -> Option<PathBuf> {
    let mut h = std::hash::DefaultHasher::new();
    url.hash(&mut h);
    Some(
        crate::platform::cache_dir()?
            .join("art")
            .join(format!("{:016x}", h.finish())),
    )
}

fn fetch(agent: &ureq::Agent, url: &str) -> Option<Vec<u8>> {
    if url.starts_with("http://") || url.starts_with("https://") {
        let cache = cache_path(url);
        if let Some(b) = cache.as_ref().and_then(|p| std::fs::read(p).ok()) {
            return Some(b);
        }
        let resp = agent.get(url).call().ok()?;
        let mut b = Vec::new();
        resp.into_body()
            .into_reader()
            .take(MAX_BYTES)
            .read_to_end(&mut b)
            .ok()?;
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
    let img = if img.width() > MAX_SIDE || img.height() > MAX_SIDE {
        img.thumbnail(MAX_SIDE, MAX_SIDE)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_and_shrinks_local_picture() {
        let dir = std::env::temp_dir().join("lumen-art-test");
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("poster.png");
        image::RgbaImage::from_pixel(1000, 1500, image::Rgba([200, 40, 40, 255]))
            .save(&f)
            .unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
        let img = super::load(&agent, &format!("file://{}", f.display())).unwrap();
        assert_eq!(img.size, [373, 560]);
        assert!(super::load(&agent, "/no/such/file.png").is_none());
    }

    #[test]
    fn trim_lets_go_of_the_least_recently_drawn_and_keeps_what_is_on_screen() {
        let ctx = eframe::egui::Context::default();
        let art = super::Art::new(&ctx);
        let mut s = art.inner.borrow_mut();
        let img = || eframe::egui::ColorImage::filled([10, 10], eframe::egui::Color32::RED);
        // used at: a=1, b=5, c=9 (on screen), each 400 bytes.
        for (u, used) in [("a", 1.0), ("b", 5.0), ("c", 9.0)] {
            let tex = ctx.load_texture(u, img(), Default::default());
            s.slots.insert(
                u.into(),
                super::Slot::Ready {
                    tex,
                    at: 0.0,
                    used,
                    bytes: 400,
                },
            );
            s.texture_bytes += 400;
        }
        super::trim(&mut s, 10.0, 800);
        assert!(!s.slots.contains_key("a"));
        assert!(s.slots.contains_key("b") && s.slots.contains_key("c"));
        assert_eq!(s.texture_bytes, 800);
        // Over budget but only on-screen pictures left: nothing more goes.
        super::trim(&mut s, 10.0, 0);
        assert!(s.slots.contains_key("c"));
        assert_eq!(s.texture_bytes, 400);
    }
}
