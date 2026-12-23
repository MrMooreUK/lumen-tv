//! Background loading: fetch playlists and guides on worker threads, merge into a Library.

use crate::model::{Channel, Kind, Library, norm, show_name};
use crate::redact::redact_urls;
use crate::store::PlaylistSource;
use crate::{m3u, xmltv, xtream};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

/// Every message carries the generation of the load that sent it (`Job::generation`), so
/// the app can ignore a load that a newer one has replaced.
pub enum Msg {
    Status(u64, String),
    /// Generation, the new library, problems to show, and whether any guide failed to load
    /// (the app then keeps the previous programmes of channels left without any).
    Done(u64, Box<Library>, Vec<String>, bool),
    /// The channels, before the guides have downloaded (guides can take a long time). Sent
    /// only when guides follow; `Done` then brings the same channels in the same order.
    Channels(u64, Box<Library>),
    /// Rating updates use the channel order shared by Channels and Done.
    Ratings(
        u64,
        u64,
        Vec<(usize, String)>,
        Option<Vec<xtream::SeriesHit>>,
    ),
}

/// Guide links found inside each playlist (`url-tvg`) at its last successful load, so a
/// playlist that fails to update still gets its guide refreshed.
static HEADER_GUIDES: std::sync::Mutex<Option<HashMap<u64, Vec<String>>>> =
    std::sync::Mutex::new(None);

/// Seconds to look up and connect to a server.
const CONNECT_S: u64 = 15;
/// Seconds a server may stay silent (waiting for the reply, or between pieces of it).
const IDLE_S: u64 = 30;

/// HTTP client for playlists, guides and recordings. Without limits, a server that takes the
/// connection and then goes quiet holds the loading screen, or a recording, forever. There is
/// no cap on the total time, so a large guide on a slow link still finishes.
pub(crate) fn http() -> ureq::Agent {
    http_with(Duration::from_secs(CONNECT_S), Duration::from_secs(IDLE_S))
}

fn http_with(connect: Duration, idle: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_resolve(Some(connect))
        .timeout_connect(Some(connect))
        .timeout_per_read(Some(idle))
        .build()
        .into()
}

fn open(loc: &str, ua: &str) -> Result<Box<dyn Read + Send>, String> {
    open_with(&http(), loc, ua)
}

/// Where each playlist's address finally led after redirects (a short link to the provider's
/// get.php, say). The Xtream API lives on that server, not on the short link's.
static RESOLVED: std::sync::Mutex<Option<HashMap<u64, String>>> = std::sync::Mutex::new(None);

/// The address playlist `id` was last downloaded from, after redirects, when it differs.
pub fn resolved_location(id: u64) -> Option<String> {
    RESOLVED
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&id).cloned())
}

/// Open a playlist and remember where its redirects ended.
fn open_playlist(id: u64, loc: &str, ua: &str) -> Result<Box<dyn Read + Send>, String> {
    let loc = loc.trim();
    if !(loc.starts_with("http://") || loc.starts_with("https://")) {
        return open(loc, ua);
    }
    let agent_ua = if ua.is_empty() { "LumenTV/1.0" } else { ua };
    let resp = http()
        .get(loc)
        .header("User-Agent", agent_ua)
        .call()
        .map_err(|e| e.to_string())?;
    let end = {
        use ureq::ResponseExt;
        resp.get_uri().to_string()
    };
    let mut m = RESOLVED.lock().unwrap();
    let m = m.get_or_insert_with(HashMap::new);
    if end != loc {
        m.insert(id, end);
    } else {
        m.remove(&id);
    }
    Ok(Box::new(resp.into_body().into_reader()))
}

fn open_with(agent: &ureq::Agent, loc: &str, ua: &str) -> Result<Box<dyn Read + Send>, String> {
    let loc = loc.trim();
    if loc.starts_with("http://") || loc.starts_with("https://") {
        let ua = if ua.is_empty() { "LumenTV/1.0" } else { ua };
        let resp = agent
            .get(loc)
            .header("User-Agent", ua)
            .call()
            .map_err(|e| e.to_string())?;
        Ok(Box::new(resp.into_body().into_reader()))
    } else {
        let p = loc.strip_prefix("file://").unwrap_or(loc);
        let f = std::fs::File::open(p).map_err(|e| e.to_string())?;
        Ok(Box::new(f))
    }
}

/// Most text read for one playlist, after un-gzipping. Real playlists with films and series
/// run to about 150 MB at the very top end (hundreds of thousands of entries); this stops a
/// runaway or hostile server (or a gzip bomb) from filling the TV's memory, which on Android
/// takes the whole app down.
pub const PLAYLIST_MAX: u64 = 256 << 20;
/// Most XMLTV read for one guide, after un-gzipping. Guides are streamed (only the programmes
/// in the time window are kept), so this only bounds time: full-week guides for thousands of
/// channels are a few hundred MB unpacked.
pub const GUIDE_MAX: u64 = 512 << 20;

/// Most JSON read from a provider API call (Xtream series lists, Stalker channel lists). The
/// HTTP library's default is 10 MB, which a big provider's series catalogue can pass; real
/// ones are well under this.
pub const API_MAX: u64 = 64 << 20;
/// Most text read from an HLS playlist (the list of video pieces of one stream).
pub const HLS_MAX: u64 = 10 << 20;

/// Reader that hands out at most `left` bytes, then fails if the source still has more, and
/// records that it did. The bytes up to the cap are delivered first, so a guide keeps the part
/// that was read.
pub(crate) struct Capped<R> {
    inner: R,
    left: u64,
    over: bool,
    hit: Arc<AtomicBool>,
}

impl<R: Read> Capped<R> {
    pub(crate) fn new(inner: R, cap: u64) -> Self {
        Self {
            inner,
            left: cap,
            over: false,
            hit: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.over {
            self.hit.store(true, Ordering::Relaxed);
            return Err(std::io::Error::other("larger than the limit"));
        }
        // Ask for one byte more than is left, so going over is noticed.
        let want = buf
            .len()
            .min(usize::try_from(self.left.saturating_add(1)).unwrap_or(usize::MAX));
        let mut n = self.inner.read(&mut buf[..want])?;
        if n as u64 > self.left {
            if self.left == 0 {
                // Never return Ok(0) here: that would read as a clean end of file.
                self.hit.store(true, Ordering::Relaxed);
                self.over = true;
                return Err(std::io::Error::other("larger than the limit"));
            }
            n = self.left as usize;
            self.over = true;
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Reader that transparently un-gzips, and stops (with an error) after `cap` bytes of what it
/// hands out. The flag is set when the cap was hit.
fn maybe_gz(r: Box<dyn Read + Send>, cap: u64) -> (Box<dyn BufRead + Send>, Arc<AtomicBool>) {
    let mut br = BufReader::with_capacity(1 << 16, r);
    let gz = br
        .fill_buf()
        .map(|b| b.len() >= 2 && b[0] == 0x1f && b[1] == 0x8b)
        .unwrap_or(false);
    let plain: Box<dyn Read + Send> = if gz {
        Box::new(flate2::read::MultiGzDecoder::new(br))
    } else {
        Box::new(br)
    };
    let capped = Capped::new(plain, cap);
    let hit = capped.hit.clone();
    (Box::new(BufReader::with_capacity(1 << 16, capped)), hit)
}

enum Fetch {
    Text(String),
    Live(Vec<crate::model::Channel>),
}

pub struct Job {
    pub playlists: Vec<PlaylistSource>,
    pub user_agent: String,
    pub epg_shift_min: i64,
    pub past_days: i64,
    /// Increases with every load the app starts.
    pub generation: u64,
    /// The channels on screen now. A playlist that fails to load keeps its channels from here
    /// instead of disappearing until the next successful update.
    pub previous: Vec<crate::model::Channel>,
}

pub fn spawn(job: Job, tx: Sender<Msg>, ctx: eframe::egui::Context) {
    thread::spawn(move || {
        let mut errors = vec![];
        let mut lib = Library::default();
        let now = chrono::Utc::now().timestamp();
        let lists: Vec<_> = job
            .playlists
            .iter()
            .filter(|p| p.enabled)
            .cloned()
            .collect();
        let gen_ = job.generation;

        // Fetch every playlist in parallel.
        let _ = tx.send(Msg::Status(
            gen_,
            if lists.len() == 1 {
                "Loading playlist…".to_string()
            } else {
                format!("Loading {} playlists…", lists.len())
            },
        ));
        ctx.request_repaint();
        let handles: Vec<_> = lists
            .iter()
            .map(|p| {
                let p = p.clone();
                let ua = job.user_agent.clone();
                thread::spawn(move || -> Result<(u64, Fetch), String> {
                    if p.kind == crate::store::SourceKind::Stalker {
                        Ok((p.id, Fetch::Live(crate::stalker::load(&p, &ua)?)))
                    } else {
                        let mut s = String::new();
                        maybe_gz(open_playlist(p.id, &p.playlist_url(), &ua)?, PLAYLIST_MAX)
                            .0
                            .read_to_string(&mut s)
                            .map_err(|e| e.to_string())?;
                        Ok((p.id, Fetch::Text(s)))
                    }
                })
            })
            .collect();
        let mut epg_urls: Vec<String> = lists.iter().flat_map(|p| p.epg_urls()).collect();
        let mut number = 0;
        for (h, p) in handles.into_iter().zip(lists.iter()) {
            match h.join().unwrap_or_else(|_| Err("crashed".into())) {
                Ok((id, Fetch::Text(text))) => {
                    let mut parsed = m3u::parse(&text, id, number);
                    apply_catchup_type(&mut parsed.channels, p.catchup);
                    number = parsed
                        .channels
                        .iter()
                        .map(|c| c.number)
                        .max()
                        .unwrap_or(number);
                    HEADER_GUIDES
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(id, parsed.epg_urls.clone());
                    for u in parsed.epg_urls {
                        if !epg_urls.contains(&u) {
                            epg_urls.push(u);
                        }
                    }
                    lib.channels.extend(parsed.channels);
                }
                Ok((_, Fetch::Live(chs))) => {
                    number = chs.iter().map(|c| c.number).max().unwrap_or(number);
                    lib.channels.extend(chs);
                }
                Err(e) => {
                    let kept = keep_previous(&job.previous, p.id, number);
                    if kept.is_empty() {
                        errors.push(format!("Playlist \"{}\": {}", p.name, redact_urls(&e)));
                    } else {
                        errors.push(format!("Playlist \"{}\" could not be updated, so its channels from the last update are shown. {}", p.name, redact_urls(&e)));
                        number = kept.iter().map(|c| c.number).max().unwrap_or(number);
                        lib.channels.extend(kept);
                        let header = HEADER_GUIDES
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&p.id).cloned())
                            .unwrap_or_default();
                        for u in header {
                            if !epg_urls.contains(&u) {
                                epg_urls.push(u);
                            }
                        }
                    }
                }
            }
        }
        // Messy playlists list the same thing many times: show each once.
        lib.channels = dedupe(std::mem::take(&mut lib.channels));
        renumber(&mut lib.channels);
        // Guides in parallel.
        if !epg_urls.is_empty() {
            let mut early = Library {
                channels: lib.channels.clone(),
                ..Default::default()
            };
            early.finish();
            let _ = tx.send(Msg::Channels(gen_, Box::new(early)));
            let _ = tx.send(Msg::Status(
                gen_,
                if epg_urls.len() == 1 {
                    "Updating TV guide…".to_string()
                } else {
                    format!("Updating TV guide from {} sources…", epg_urls.len())
                },
            ));
            ctx.request_repaint();
        }
        spawn_ratings(&lists, &lib.channels, &job.user_agent, gen_, &tx, &ctx);
        let keep_from = now - job.past_days.max(0) * 86400 - 3600 * 3;
        let keep_to = now + 8 * 86400;
        let shift = job.epg_shift_min * 60;
        let ghandles: Vec<_> = epg_urls
            .iter()
            .map(|u| {
                let u = u.clone();
                let ua = job.user_agent.clone();
                thread::spawn(move || -> Result<(xmltv::Guide, bool), String> {
                    let (r, too_big) = maybe_gz(open(&u, &ua)?, GUIDE_MAX);
                    let g = xmltv::parse(r, keep_from, keep_to, shift);
                    Ok((g, too_big.load(Ordering::Relaxed)))
                })
            })
            .collect();
        let mut by_id: HashMap<String, usize> = HashMap::new();
        let mut by_name: HashMap<String, usize> = HashMap::new();
        let mut icons: HashMap<usize, String> = HashMap::new();
        let mut guide_failed = false;
        for (h, u) in ghandles.into_iter().zip(epg_urls.iter()) {
            match h.join().unwrap_or_else(|_| Err("crashed".into())) {
                Ok((g, too_big)) => {
                    if too_big {
                        errors.push(format!(
                            "TV guide {}: larger than {} MB, only the first part was read",
                            redact_urls(&short(u)),
                            GUIDE_MAX >> 20
                        ));
                    }
                    for (id, progs) in g.programs {
                        if by_id.contains_key(&id) {
                            continue;
                        }
                        let i = lib.schedules.len();
                        lib.schedules.push(progs);
                        if let Some(names) = g.names.get(&id) {
                            for n in names {
                                by_name.entry(norm(n)).or_insert(i);
                            }
                        }
                        if let Some(ic) = g.icons.get(&id) {
                            icons.insert(i, ic.clone());
                        }
                        by_name.entry(norm(&id)).or_insert(i);
                        by_id.insert(id, i);
                    }
                }
                Err(e) => {
                    guide_failed = true;
                    errors.push(format!(
                        "TV guide {} could not be updated, so its last programmes are kept. {}",
                        redact_urls(&short(u)),
                        redact_urls(&e)
                    ));
                }
            }
        }
        for c in lib.channels.iter_mut() {
            if c.sched.is_some() {
                continue;
            }
            let s = (!c.tvg_id.is_empty())
                .then(|| by_id.get(&c.tvg_id).copied())
                .flatten()
                .or_else(|| {
                    (!c.tvg_name.is_empty())
                        .then(|| by_name.get(&norm(&c.tvg_name)).copied())
                        .flatten()
                })
                .or_else(|| by_name.get(&norm(&c.name)).copied());
            c.sched = s;
            if c.logo.is_none() {
                if let Some(ic) = s.and_then(|i| icons.get(&i)) {
                    c.logo = Some(ic.clone());
                }
            }
        }
        lib.finish();
        let _ = tx.send(Msg::Done(gen_, Box::new(lib), errors, guide_failed));
        ctx.request_repaint();
    });
}

fn spawn_ratings(
    lists: &[PlaylistSource],
    channels: &[Channel],
    ua: &str,
    generation: u64,
    tx: &Sender<Msg>,
    ctx: &eframe::egui::Context,
) {
    let mut by_playlist: HashMap<u64, Vec<(usize, &Channel)>> = HashMap::new();
    for (i, c) in channels
        .iter()
        .enumerate()
        .filter(|(_, c)| c.kind != Kind::Live)
    {
        by_playlist.entry(c.playlist).or_default().push((i, c));
    }
    for pl in lists {
        let Some(chs) = by_playlist.remove(&pl.id) else {
            continue;
        };
        let Some((creds, sample)) = chs
            .iter()
            .find_map(|(_, c)| xtream::creds(pl, &c.url).map(|creds| (creds, *c)))
        else {
            continue;
        };
        let ua = if ua.is_empty() {
            sample.user_agent.clone().unwrap_or_default()
        } else {
            ua.to_string()
        };
        let mut movies = Vec::new();
        let mut shows: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, c) in chs.into_iter().filter(|(_, c)| c.rating.is_empty()) {
            match c.kind {
                Kind::Movie => {
                    if let Some(id) = xtream::stream_id(&c.url) {
                        movies.push((i, id));
                    }
                }
                Kind::Series => shows.entry(show_name(&c.name)).or_default().push(i),
                Kind::Live => {}
            }
        }
        let playlist = pl.id;
        let tx = tx.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            if !movies.is_empty() {
                let ratings = xtream::load_vod_ratings(&creds, &ua);
                let updates: Vec<_> = movies
                    .into_iter()
                    .filter_map(|(i, id)| {
                        let rating = ratings
                            .get(&id)
                            .or_else(|| ratings.get(id.trim_start_matches('0')))?;
                        Some((i, rating.clone()))
                    })
                    .collect();
                if !updates.is_empty() {
                    let _ = tx.send(Msg::Ratings(generation, playlist, updates, None));
                    ctx.request_repaint();
                }
            }
            if !shows.is_empty() {
                let catalog = xtream::load_series_catalog(&creds, &ua);
                if !catalog.is_empty() {
                    let mut by_name = HashMap::new();
                    for hit in &catalog {
                        by_name.entry(hit.norm.as_str()).or_insert(hit);
                    }
                    let mut updates = Vec::new();
                    for (show, indices) in shows {
                        let hit = by_name
                            .get(norm(&show).as_str())
                            .copied()
                            .or_else(|| xtream::find_hit(&catalog, &show));
                        if let Some(hit) = hit.filter(|h| !h.rating.is_empty()) {
                            updates.extend(indices.into_iter().map(|i| (i, hit.rating.clone())));
                        }
                    }
                    let _ = tx.send(Msg::Ratings(generation, playlist, updates, Some(catalog)));
                    ctx.request_repaint();
                }
            }
        });
    }
}

/// The previously loaded channels of playlist `id`, ready to be merged again: guide links
/// cleared (the guide is matched afresh) and numbers given in order after `after`.
fn keep_previous(
    previous: &[crate::model::Channel],
    id: u64,
    after: u32,
) -> Vec<crate::model::Channel> {
    let mut n = after;
    previous
        .iter()
        .filter(|c| c.playlist == id)
        .map(|c| {
            let mut c = c.clone();
            c.sched = None;
            if c.auto_number {
                n += 1;
                c.number = n;
            }
            c
        })
        .collect()
}

fn short(u: &str) -> String {
    let s = u.split('?').next().unwrap_or(u);
    if s.chars().count() > 48 {
        format!("{}…", s.chars().take(48).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Per-playlist catch-up type (store::CatchupType, from the picker in p081.C3112).
/// Auto keeps what each channel's attributes say; the forced types apply to every live channel.
fn apply_catchup_type(chs: &mut [crate::model::Channel], ty: crate::store::CatchupType) {
    use crate::store::CatchupType;
    for c in chs
        .iter_mut()
        .filter(|c| c.kind == crate::model::Kind::Live)
    {
        match ty {
            CatchupType::Auto => {}
            CatchupType::None => c.catchup = None,
            CatchupType::XtreamCodes | CatchupType::Flussonic => {
                let days = c.catchup.as_ref().map(|x| x.days).unwrap_or(1);
                let mode = if ty == CatchupType::XtreamCodes {
                    "xc"
                } else {
                    "flussonic"
                };
                c.catchup = Some(crate::model::Catchup {
                    mode: mode.into(),
                    days,
                    source: String::new(),
                });
            }
        }
    }
}

/// Remove repeated entries, keeping the first and filling in anything it lacks (logo, guide id,
/// catch-up) from the copies. Repeats are: the same stream link (in any playlist); a live channel
/// with the same name in the same group; a movie or episode with the same title (VOD lists often
/// repeat titles under several categories).
pub fn dedupe(channels: Vec<crate::model::Channel>) -> Vec<crate::model::Channel> {
    use crate::model::Kind;
    let mut out: Vec<crate::model::Channel> = Vec::with_capacity(channels.len());
    let mut by_url: HashMap<String, usize> = HashMap::with_capacity(channels.len());
    let mut by_name: HashMap<(Kind, String, String), usize> =
        HashMap::with_capacity(channels.len());
    for c in channels {
        let url = c.url.trim().to_string();
        let name = norm(&c.name);
        let group = if c.kind == Kind::Live {
            norm(&c.group)
        } else {
            String::new()
        };
        let name_key = (c.kind, name.clone(), group);
        let hit = by_url.get(&url).copied().or_else(|| {
            if name.is_empty() {
                None
            } else {
                by_name.get(&name_key).copied()
            }
        });
        match hit {
            Some(i) => {
                let k = &mut out[i];
                if k.logo.is_none() {
                    k.logo = c.logo;
                }
                if k.tvg_id.is_empty() {
                    k.tvg_id = c.tvg_id;
                }
                if k.catchup.is_none() {
                    k.catchup = c.catchup;
                }
                if k.user_agent.is_none() {
                    k.user_agent = c.user_agent;
                }
                if k.plot.is_empty() {
                    k.plot = c.plot;
                }
                if k.ep_title.is_empty() {
                    k.ep_title = c.ep_title;
                }
                by_url.entry(url).or_insert(i);
            }
            None => {
                let i = out.len();
                by_url.insert(url, i);
                if !name.is_empty() {
                    by_name.insert(name_key, i);
                }
                out.push(c);
            }
        }
    }
    out
}

/// Live channels without their own number count up in order, with no gaps left by removed
/// repeats; channels with a number from the playlist keep it.
pub fn renumber(channels: &mut [crate::model::Channel]) {
    let mut n = 0;
    for c in channels
        .iter_mut()
        .filter(|c| c.kind == crate::model::Kind::Live)
    {
        if c.auto_number {
            n += 1;
            c.number = n;
        } else {
            n = n.max(c.number);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn duplicates_removed() {
        let text = "#EXTM3U\n\
#EXTINF:-1 group-title=\"News\",News One\nhttp://a/1.ts\n\
#EXTINF:-1 group-title=\"News\" tvg-logo=\"http://l/1.png\",News One\nhttp://a/1.ts\n\
#EXTINF:-1 group-title=\"All\",News One (copy)\nhttp://a/1.ts\n\
#EXTINF:-1 group-title=\"News\",NEWS ONE\nhttp://b/1.ts\n\
#EXTINF:-1 group-title=\"Sport\",News One\nhttp://c/1.ts\n\
#EXTINF:-1 group-title=\"Action\",Quiet Fields (2023)\nhttp://a/movie/u/p/9.mp4\n\
#EXTINF:-1 group-title=\"New\",Quiet Fields (2023)\nhttp://a/movie/u/p/10.mp4\n";
        let p = crate::m3u::parse(text, 1, 0);
        let mut d = super::dedupe(p.channels);
        super::renumber(&mut d);
        assert_eq!((d[0].number, d[1].number), (1, 2));
        let names: Vec<_> = d
            .iter()
            .map(|c| (c.name.as_str(), c.group.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("News One", "News"),
                ("News One", "Sport"),
                ("Quiet Fields (2023)", "Action")
            ]
        );
        assert_eq!(d[0].logo.as_deref(), Some("http://l/1.png"));
    }

    /// A server that answers `head` (possibly nothing) and then goes quiet.
    fn silent_server(head: &'static [u8]) -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut req = [0u8; 1024];
                let _ = s.read(&mut req);
                let _ = s.write_all(head);
                std::thread::sleep(std::time::Duration::from_secs(20));
            }
        });
        format!("http://{addr}/list.m3u")
    }

    #[test]
    fn a_silent_server_gives_up_instead_of_hanging() {
        use std::io::Read;
        use std::time::{Duration, Instant};
        let agent = super::http_with(Duration::from_secs(2), Duration::from_secs(1));
        // No reply at all.
        let t = Instant::now();
        assert!(super::open_with(&agent, &silent_server(b""), "").is_err());
        assert!(t.elapsed() < Duration::from_secs(10));
        // Headers, part of the playlist, then nothing.
        let url = silent_server(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n#EXTM3U\n");
        let t = Instant::now();
        let mut text = String::new();
        let res = super::open_with(&agent, &url, "").and_then(|r| {
            super::maybe_gz(r, super::PLAYLIST_MAX)
                .0
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())
        });
        assert!(res.is_err());
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn bodies_over_the_cap_fail_and_say_so() {
        use std::io::Read;
        let data = vec![b'a'; 1000];
        // Exactly at the cap is fine.
        let (mut r, hit) = super::maybe_gz(Box::new(std::io::Cursor::new(data.clone())), 1000);
        let mut s = String::new();
        assert_eq!(r.read_to_string(&mut s).unwrap(), 1000);
        assert!(!hit.load(std::sync::atomic::Ordering::Relaxed));
        // One byte over fails, and the flag is set.
        let (mut r, hit) = super::maybe_gz(Box::new(std::io::Cursor::new(data.clone())), 999);
        let err = r.read_to_string(&mut String::new()).unwrap_err();
        assert!(err.to_string().contains("larger than"), "{err}");
        assert!(hit.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn gzip_is_capped_after_unpacking() {
        use std::io::{Read, Write};
        // 8 MB of zeros packs to a few KB: a gzip bomb in miniature.
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&vec![0u8; 8 << 20]).unwrap();
        let packed = enc.finish().unwrap();
        assert!(packed.len() < 100_000);
        let (mut r, hit) = super::maybe_gz(Box::new(std::io::Cursor::new(packed.clone())), 1 << 20);
        assert!(r.read_to_end(&mut Vec::new()).is_err());
        assert!(hit.load(std::sync::atomic::Ordering::Relaxed));
        // Under the cap it unpacks in full.
        let (mut r, hit) = super::maybe_gz(Box::new(std::io::Cursor::new(packed)), 16 << 20);
        let mut out = Vec::new();
        r.read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), 8 << 20);
        assert!(!hit.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn a_guide_over_the_cap_keeps_what_was_read() {
        let mut x = String::from("<tv>");
        for i in 0..200 {
            x.push_str(&format!("<programme start=\"20261128{:02}0000 +0000\" stop=\"20261128{:02}3000 +0000\" channel=\"a\"><title>T{i}</title></programme>", i % 24, i % 24));
        }
        x.push_str("</tv>");
        let (r, hit) = super::maybe_gz(Box::new(std::io::Cursor::new(x.into_bytes())), 4000);
        let g = crate::xmltv::parse(r, 0, i64::MAX, 0);
        assert!(hit.load(std::sync::atomic::Ordering::Relaxed));
        let n = g.programs.get("a").map_or(0, |v| v.len());
        assert!(n > 0 && n < 200, "{n}");
    }
}
