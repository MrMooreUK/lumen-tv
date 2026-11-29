//! Background loading: fetch playlists and guides on worker threads, merge into a Library.

use crate::model::{norm, Library};
use crate::store::PlaylistSource;
use crate::{m3u, xmltv};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::Sender;
use std::thread;

pub enum Msg {
    Status(String),
    Done(Box<Library>, Vec<String>),
}

fn open(loc: &str, ua: &str) -> Result<Box<dyn Read + Send>, String> {
    let loc = loc.trim();
    if loc.starts_with("http://") || loc.starts_with("https://") {
        let ua = if ua.is_empty() { "LumenTV/1.0" } else { ua };
        let resp = ureq::get(loc).header("User-Agent", ua).call().map_err(|e| e.to_string())?;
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
                thread::spawn(move || -> Result<(u64, String), String> {
                    let mut s = String::new();
                    maybe_gz(open(&p.playlist_url(), &ua)?).read_to_string(&mut s).map_err(|e| e.to_string())?;
                    Ok((p.id, s))
                })
            })
            .collect();
        let mut epg_urls: Vec<String> = lists.iter().flat_map(|p| p.epg_urls()).collect();
        let mut number = 0;
        for (h, p) in handles.into_iter().zip(lists.iter()) {
            match h.join().unwrap_or_else(|_| Err("crashed".into())) {
                Ok((id, text)) => {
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
                Err(e) => errors.push(format!("Playlist \"{}\": {}", p.name, e)),
            }
        }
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
