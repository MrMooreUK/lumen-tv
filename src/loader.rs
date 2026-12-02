//! Background loading: fetch playlists and guides on worker threads, merge into a Library.

use crate::model::{norm, Library};
use crate::store::PlaylistSource;
use crate::{m3u, xmltv};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

pub enum Msg {
    Status(String),
    Done(Box<Library>, Vec<String>),
}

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

fn open_with(agent: &ureq::Agent, loc: &str, ua: &str) -> Result<Box<dyn Read + Send>, String> {
    let loc = loc.trim();
    if loc.starts_with("http://") || loc.starts_with("https://") {
        let ua = if ua.is_empty() { "LumenTV/1.0" } else { ua };
        let resp = agent.get(loc).header("User-Agent", ua).call().map_err(|e| e.to_string())?;
        Ok(Box::new(resp.into_body().into_reader()))
    } else {
        let p = loc.strip_prefix("file://").unwrap_or(loc);
        let f = std::fs::File::open(p).map_err(|e| e.to_string())?;
        Ok(Box::new(f))
    }
}

/// Reader that transparently un-gzips.
fn maybe_gz(r: Box<dyn Read + Send>) -> Box<dyn BufRead + Send> {
    let mut br = BufReader::with_capacity(1 << 16, r);
    let gz = br.fill_buf().map(|b| b.len() >= 2 && b[0] == 0x1f && b[1] == 0x8b).unwrap_or(false);
    if gz {
        Box::new(BufReader::with_capacity(1 << 16, flate2::read::MultiGzDecoder::new(br)))
    } else {
        Box::new(br)
    }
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
}

pub fn spawn(job: Job, tx: Sender<Msg>, ctx: eframe::egui::Context) {
    thread::spawn(move || {
        let mut errors = vec![];
        let mut lib = Library::default();
        let now = chrono::Utc::now().timestamp();
        let lists: Vec<_> = job.playlists.iter().filter(|p| p.enabled).cloned().collect();

        // Fetch every playlist in parallel.
        let _ = tx.send(Msg::Status(format!("Loading {} playlist(s)…", lists.len())));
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
                        maybe_gz(open(&p.playlist_url(), &ua)?).read_to_string(&mut s).map_err(|e| e.to_string())?;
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
                    number = parsed.channels.iter().map(|c| c.number).max().unwrap_or(number);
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
                Err(e) => errors.push(format!("Playlist \"{}\": {}", p.name, e)),
            }
        }
        // Messy playlists list the same thing many times: show each once.
        lib.channels = dedupe(std::mem::take(&mut lib.channels));
        renumber(&mut lib.channels);
        // Guides in parallel.
        if !epg_urls.is_empty() {
            let _ = tx.send(Msg::Status(format!("Updating TV guide from {} source(s)…", epg_urls.len())));
            ctx.request_repaint();
        }
        let keep_from = now - job.past_days.max(0) * 86400 - 3600 * 3;
        let keep_to = now + 8 * 86400;
        let shift = job.epg_shift_min * 60;
        let ghandles: Vec<_> = epg_urls
            .iter()
            .map(|u| {
                let u = u.clone();
                let ua = job.user_agent.clone();
                thread::spawn(move || -> Result<xmltv::Guide, String> {
                    Ok(xmltv::parse(maybe_gz(open(&u, &ua)?), keep_from, keep_to, shift))
                })
            })
            .collect();
        let mut by_id: HashMap<String, usize> = HashMap::new();
        let mut by_name: HashMap<String, usize> = HashMap::new();
        let mut icons: HashMap<usize, String> = HashMap::new();
        for (h, u) in ghandles.into_iter().zip(epg_urls.iter()) {
            match h.join().unwrap_or_else(|_| Err("crashed".into())) {
                Ok(g) => {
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
                Err(e) => errors.push(format!("TV guide {}: {}", short(u), e)),
            }
        }
        for c in lib.channels.iter_mut() {
            if c.sched.is_some() {
                continue;
            }
            let s = (!c.tvg_id.is_empty())
                .then(|| by_id.get(&c.tvg_id).copied())
                .flatten()
                .or_else(|| (!c.tvg_name.is_empty()).then(|| by_name.get(&norm(&c.tvg_name)).copied()).flatten())
                .or_else(|| by_name.get(&norm(&c.name)).copied());
            c.sched = s;
            if c.logo.is_none() {
                if let Some(ic) = s.and_then(|i| icons.get(&i)) {
                    c.logo = Some(ic.clone());
                }
            }
        }
        lib.finish();
        let _ = tx.send(Msg::Done(Box::new(lib), errors));
        ctx.request_repaint();
    });
}

fn short(u: &str) -> String {
    let s = u.split('?').next().unwrap_or(u);
    if s.chars().count() > 48 { format!("{}…", s.chars().take(48).collect::<String>()) } else { s.to_string() }
}

/// Per-playlist catch-up type (store::CatchupType, from the picker in p081.C3112).
/// Auto keeps what each channel's attributes say; the forced types apply to every live channel.
fn apply_catchup_type(chs: &mut [crate::model::Channel], ty: crate::store::CatchupType) {
    use crate::store::CatchupType;
    for c in chs.iter_mut().filter(|c| c.kind == crate::model::Kind::Live) {
        match ty {
            CatchupType::Auto => {}
            CatchupType::None => c.catchup = None,
            CatchupType::XtreamCodes | CatchupType::Flussonic => {
                let days = c.catchup.as_ref().map(|x| x.days).unwrap_or(1);
                let mode = if ty == CatchupType::XtreamCodes { "xc" } else { "flussonic" };
                c.catchup = Some(crate::model::Catchup { mode: mode.into(), days, source: String::new() });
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
    let mut by_name: HashMap<(Kind, String, String), usize> = HashMap::with_capacity(channels.len());
    for c in channels {
        let url = c.url.trim().to_string();
        let name = norm(&c.name);
        let group = if c.kind == Kind::Live { norm(&c.group) } else { String::new() };
        let name_key = (c.kind, name.clone(), group);
        let hit = by_url.get(&url).copied().or_else(|| if name.is_empty() { None } else { by_name.get(&name_key).copied() });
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
    for c in channels.iter_mut().filter(|c| c.kind == crate::model::Kind::Live) {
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
        let names: Vec<_> = d.iter().map(|c| (c.name.as_str(), c.group.as_str())).collect();
        assert_eq!(names, vec![("News One", "News"), ("News One", "Sport"), ("Quiet Fields (2023)", "Action")]);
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
        let res = super::open_with(&agent, &url, "").and_then(|r| super::maybe_gz(r).read_to_string(&mut text).map_err(|e| e.to_string()));
        assert!(res.is_err());
        assert!(t.elapsed() < Duration::from_secs(10));
    }
}
