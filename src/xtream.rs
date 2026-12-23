//! Film and series metadata from an Xtream Codes provider.

use crate::model::{self, episode_label};
use crate::store::{PlaylistSource, SourceKind};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Creds {
    pub base: String,
    pub user: String,
    pub pass: String,
    /// The server the streams come from, tried when `base` doesn't answer as an Xtream server
    /// (some providers hand out a playlist address whose API is a blank web server).
    pub fallback: Option<Box<Creds>>,
}

#[derive(Clone, Debug)]
pub struct SeriesHit {
    pub id: String,
    pub norm: String,
    pub base: String,
    pub rating: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct VodDetail {
    pub rating: String,
    pub plot: String,
    pub cast: String,
    pub director: String,
    pub genre: String,
    pub year: String,
    pub runtime_s: u32,
    pub youtube_trailer: String,
    pub tmdb_id: String,
}

#[derive(Clone, Debug)]
pub struct EpisodeInfo {
    pub id: String,
    pub season: u32,
    pub episode: u32,
    pub title: String,
    pub plot: String,
    pub runtime_s: u32,
    pub image: Option<String>,
    pub rating: String,
}

#[derive(Clone, Debug)]
pub struct SeriesDetail {
    pub plot: String,
    pub cover: Option<String>,
    pub rating: String,
    pub episodes: Vec<EpisodeInfo>,
}

#[derive(Clone, Debug)]
pub struct LoadOut {
    pub catalog: Option<Vec<SeriesHit>>,
    pub detail: Option<SeriesDetail>,
    /// The provider answered, and this show is not in its series list.
    pub missing: bool,
    /// Why the lookup failed, when it did not simply miss.
    pub error: Option<String>,
}

/// Login for an Xtream playlist, or for an M3U link that is really an Xtream server.
pub fn creds(pl: &PlaylistSource, sample_url: &str) -> Option<Creds> {
    let mut c = playlist_creds(pl, sample_url)?;
    if let Some(stream) = creds_from_stream_url(sample_url) {
        if api_base(&stream.base) != api_base(&c.base) {
            c.fallback = Some(Box::new(stream));
        }
    }
    Some(c)
}

fn playlist_creds(pl: &PlaylistSource, sample_url: &str) -> Option<Creds> {
    match pl.kind {
        SourceKind::Xtream => {
            let base = api_base(&pl.location);
            if base.is_empty() || pl.username.is_empty() {
                None
            } else {
                Some(Creds {
                    base,
                    user: pl.username.clone(),
                    pass: pl.password.clone(),
                    fallback: None,
                })
            }
        }
        // A short link to the playlist: the server it redirected to has the API.
        SourceKind::M3u => creds_from_url(&pl.location)
            .or_else(|| crate::loader::resolved_location(pl.id).and_then(|u| creds_from_url(&u)))
            .or_else(|| creds_from_stream_url(sample_url)),
        SourceKind::Stalker => None,
    }
}

/// Stream id at the end of `/series/user/pass/12345.mkv`.
pub fn stream_id(url: &str) -> Option<String> {
    let path = url.split('?').next().unwrap_or(url);
    let seg = path.rsplit('/').next().unwrap_or("");
    let stem = seg.rsplit_once('.').map(|(s, _)| s).unwrap_or(seg);
    if stem.is_empty() || !stem.chars().all(|c| c.is_ascii_digit()) {
        None
    } else {
        Some(stem.to_string())
    }
}

pub fn load_vod(creds: &Creds, ua: &str, id: &str) -> Option<VodDetail> {
    let v = get_api(creds, ua, "get_vod_info", &[("vod_id", id)], false).ok()?;
    vod_detail_from(&v)
}

pub fn load_vod_ratings(creds: &Creds, ua: &str) -> HashMap<String, String> {
    get_api(creds, ua, "get_vod_streams", &[], false)
        .map(|v| vod_ratings_from(&v))
        .unwrap_or_default()
}

pub fn load_series_catalog(creds: &Creds, ua: &str) -> Vec<SeriesHit> {
    get_api(creds, ua, "get_series", &[], false)
        .map(|v| hits_from(&v))
        .unwrap_or_default()
}

fn vod_ratings_from(v: &Value) -> HashMap<String, String> {
    rows_of(v)
        .into_iter()
        .filter_map(|row| {
            let id = text(row.get("stream_id"))?;
            let rating = rating_from(row.as_object()?)?;
            Some((id, rating))
        })
        .collect()
}

fn vod_detail_from(v: &Value) -> Option<VodDetail> {
    let info = v.get("info")?.as_object()?;
    let display = |key| {
        text(info.get(key))
            .map(|s| {
                // Free-form metadata can contain stream links. Keep them out of the detail panel.
                s.split_whitespace()
                    .filter(|word| !word.contains("://"))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|s| !s.is_empty())
    };
    let year = ["releasedate", "release_date", "year"]
        .into_iter()
        .find_map(|k| {
            let date = text(info.get(k))?;
            let year = date.get(..4)?;
            (year.bytes().all(|b| b.is_ascii_digit()) && year != "0000").then(|| year.to_string())
        });
    Some(VodDetail {
        rating: rating_from(info).unwrap_or_default(),
        plot: display("plot")
            .or_else(|| display("description"))
            .unwrap_or_default(),
        cast: display("cast")
            .or_else(|| display("actors"))
            .unwrap_or_default(),
        director: display("director").unwrap_or_default(),
        genre: display("genre").unwrap_or_default(),
        year: year.unwrap_or_default(),
        runtime_s: runtime_of(info),
        youtube_trailer: text(info.get("youtube_trailer")).unwrap_or_default(),
        tmdb_id: text(info.get("tmdb_id")).unwrap_or_default(),
    })
}

fn rating_from(info: &serde_json::Map<String, Value>) -> Option<String> {
    let score = |key, max| {
        let raw = text(info.get(key))?;
        let n = raw.parse::<f64>().ok()?;
        (n > 0.0 && n <= max).then_some(n)
    };
    let n = score("rating", 10.0).or_else(|| score("rating_5based", 5.0).map(|n| n * 2.0))?;
    Some(n.to_string())
}

pub fn load_series(
    creds: &Creds,
    ua: &str,
    show: &str,
    group: &str,
    catalog: Option<Vec<SeriesHit>>,
) -> LoadOut {
    if let Some(catalog) = catalog {
        return finish(creds, ua, show, catalog, true);
    }
    // One category is small enough for the TV. The full series list often is not.
    if let Some(cat) = category_id(creds, ua, group) {
        if let Ok(hits) = fetch_catalog(creds, ua, Some(cat.as_str())) {
            if find_hit(&hits, show).is_some() {
                return finish(creds, ua, show, hits, false);
            }
        }
    }
    match fetch_catalog(creds, ua, None) {
        Ok(hits) => finish(creds, ua, show, hits, true),
        Err(e) => LoadOut {
            catalog: None,
            detail: None,
            missing: false,
            error: Some(e),
        },
    }
}

fn finish(creds: &Creds, ua: &str, show: &str, catalog: Vec<SeriesHit>, full: bool) -> LoadOut {
    let keep = full.then(|| catalog.clone());
    let Some(hit) = find_hit(&catalog, show).cloned() else {
        return LoadOut {
            catalog: keep,
            detail: None,
            missing: true,
            error: None,
        };
    };
    match fetch_detail(creds, ua, &hit.id) {
        Ok(d) => LoadOut {
            catalog: keep,
            detail: Some(d),
            missing: false,
            error: None,
        },
        Err(e) => LoadOut {
            catalog: keep,
            detail: None,
            missing: false,
            error: Some(e),
        },
    }
}

pub fn find_hit<'a>(hits: &'a [SeriesHit], show: &str) -> Option<&'a SeriesHit> {
    let n = model::norm(show);
    let b = base_name(show);
    hits.iter()
        .find(|h| h.norm == n || same_show(&h.norm, &n))
        .or_else(|| {
            hits.iter()
                .find(|h| !b.is_empty() && (h.base == b || same_show(&h.base, &b)))
        })
}

/// "North" and "North 2019" are the same show. A short shared prefix is not.
fn same_show(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short.len() >= 4
        && long.starts_with(short)
        && long[short.len()..].chars().all(|c| c.is_ascii_digit())
        && (long.len() - short.len()) == 4
}

fn category_id(creds: &Creds, ua: &str, group: &str) -> Option<String> {
    let g = model::norm(group);
    if g.len() < 3 {
        return None;
    }
    let v = get_api(creds, ua, "get_series_categories", &[], true).ok()?;
    let mut exact = None;
    let mut loose = None;
    for row in rows_of(&v) {
        let Some(name) = text(row.get("category_name")).or_else(|| text(row.get("name"))) else {
            continue;
        };
        let Some(id) = text(row.get("category_id")).or_else(|| text(row.get("id"))) else {
            continue;
        };
        let n = model::norm(&name);
        if n == g {
            exact = Some(id);
            break;
        }
        if loose.is_none() && n.len() >= 4 && (g.contains(n.as_str()) || n.contains(g.as_str())) {
            loose = Some(id);
        }
    }
    exact.or(loose)
}

fn fetch_catalog(
    creds: &Creds,
    ua: &str,
    category: Option<&str>,
) -> Result<Vec<SeriesHit>, String> {
    let extra: Vec<(&str, &str)> = match category {
        Some(id) => vec![("category_id", id)],
        None => vec![],
    };
    let v = get_api(creds, ua, "get_series", &extra, true)?;
    let hits = hits_from(&v);
    if hits.is_empty() {
        Err("The provider returned no series.".into())
    } else {
        Ok(hits)
    }
}

fn fetch_detail(creds: &Creds, ua: &str, series_id: &str) -> Result<SeriesDetail, String> {
    let v = get_api(
        creds,
        ua,
        "get_series_info",
        &[("series_id", series_id)],
        true,
    )?;
    detail_from(&v)
}

pub fn detail_from(v: &Value) -> Result<SeriesDetail, String> {
    let info = v.get("info").and_then(|i| i.as_object());
    let plot = info
        .and_then(|i| text(i.get("plot")).or_else(|| text(i.get("description"))))
        .unwrap_or_default();
    let cover = info
        .and_then(|i| text(i.get("cover")).or_else(|| text(i.get("cover_big"))))
        .filter(|s| s.starts_with("http"));
    let rating = info.and_then(|i| text(i.get("rating"))).unwrap_or_default();
    let mut episodes = Vec::new();
    if let Some(eps) = v.get("episodes") {
        let parsed = eps
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok());
        collect_episodes(parsed.as_ref().unwrap_or(eps), 0, &mut episodes);
    }
    if plot.is_empty() && episodes.is_empty() {
        return Err("The provider returned no episode details.".into());
    }
    Ok(SeriesDetail {
        plot,
        cover,
        rating,
        episodes,
    })
}

fn episode_like(v: &Value) -> bool {
    v.get("id").is_some()
        || v.get("stream_id").is_some()
        || v.get("episode_num").is_some()
        || v.get("title").is_some()
}

fn collect_episodes(v: &Value, season_hint: u32, out: &mut Vec<EpisodeInfo>) {
    match v {
        Value::Array(rows) => {
            for row in rows {
                if row.get("episodes").is_some()
                    && row.get("id").is_none()
                    && row.get("stream_id").is_none()
                    && row.get("episode_num").is_none()
                {
                    let season = num_at(row, "season")
                        .or_else(|| num_at(row, "season_number"))
                        .unwrap_or(season_hint);
                    if let Some(inner) = row.get("episodes") {
                        collect_episodes(inner, season, out);
                    }
                } else if let Some(ep) = episode_from(row, season_hint) {
                    out.push(ep);
                }
            }
        }
        Value::Object(map) => {
            if map.contains_key("id")
                || map.contains_key("stream_id")
                || map.contains_key("episode_num")
                || map.contains_key("title")
            {
                if let Some(ep) = episode_from(v, season_hint) {
                    out.push(ep);
                }
                return;
            }
            for (key, val) in map {
                let season = if episode_like(val) {
                    season_hint
                } else {
                    key.parse().ok().unwrap_or(season_hint)
                };
                collect_episodes(val, season, out);
            }
        }
        _ => {}
    }
}

pub fn hits_from(v: &Value) -> Vec<SeriesHit> {
    let mut out = Vec::new();
    walk_hits(v, &mut out);
    out
}

fn walk_hits(v: &Value, out: &mut Vec<SeriesHit>) {
    match v {
        Value::Array(rows) => {
            for row in rows {
                walk_hits(row, out);
            }
        }
        Value::Object(map) => {
            if let Some(hit) = hit_from(map) {
                out.push(hit);
            } else {
                for val in map.values() {
                    walk_hits(val, out);
                }
            }
        }
        _ => {}
    }
}

fn hit_from(map: &serde_json::Map<String, Value>) -> Option<SeriesHit> {
    if map.contains_key("episode_num") || map.contains_key("category_name") {
        return None;
    }
    let name = text(map.get("name")).or_else(|| text(map.get("title")))?;
    let id = text(map.get("series_id")).or_else(|| text(map.get("id")))?;
    Some(SeriesHit {
        id,
        norm: model::norm(&name),
        base: base_name(&name),
        rating: rating_from(map).unwrap_or_default(),
    })
}

fn rows_of(v: &Value) -> Vec<&Value> {
    if let Some(a) = v.as_array() {
        a.iter().collect()
    } else if let Some(o) = v.as_object() {
        o.get("data")
            .and_then(|d| d.as_array())
            .map(|a| a.iter().collect())
            .unwrap_or_else(|| o.values().collect())
    } else {
        Vec::new()
    }
}

pub fn episode_from(row: &Value, season_key: u32) -> Option<EpisodeInfo> {
    let info = row.get("info").and_then(|i| i.as_object());
    let id = text(row.get("id"))
        .or_else(|| text(row.get("stream_id")))
        .or_else(|| text(row.get("episode_id")))
        .or_else(|| {
            text(row.get("direct_source"))
                .as_deref()
                .and_then(stream_id)
        })
        .unwrap_or_default();
    let season = num_at(row, "season")
        .or_else(|| info.and_then(|i| num_in(i, "season")))
        .filter(|s| *s > 0)
        .unwrap_or(season_key);
    let mut episode = num_at(row, "episode_num")
        .or_else(|| info.and_then(|i| num_in(i, "episode_num")))
        .unwrap_or(0);
    let raw_title = text(row.get("title"))
        .or_else(|| text(row.get("name")))
        .or_else(|| info.and_then(|i| text(i.get("title")).or_else(|| text(i.get("name")))))
        .unwrap_or_default();
    if episode == 0 {
        let (mark, _) = episode_label(&raw_title);
        if mark.episode > 0 {
            episode = mark.episode;
        }
    }
    let title = useful_title(&raw_title, episode);
    let plot = text(row.get("plot"))
        .or_else(|| info.and_then(|i| text(i.get("plot")).or_else(|| text(i.get("description")))))
        .unwrap_or_default();
    let runtime_s = info.map(runtime_of).unwrap_or(0);
    let image = info
        .and_then(|i| text(i.get("movie_image")).or_else(|| text(i.get("cover_big"))))
        .filter(|s| s.starts_with("http"));
    let rating = info.and_then(|i| text(i.get("rating"))).unwrap_or_default();
    if id.is_empty() && title.is_empty() && episode == 0 && plot.is_empty() {
        return None;
    }
    Some(EpisodeInfo {
        id,
        season,
        episode,
        title,
        plot,
        runtime_s,
        image,
        rating,
    })
}

fn num_at(v: &Value, key: &str) -> Option<u32> {
    v.get(key).and_then(as_u32)
}

fn num_in(map: &serde_json::Map<String, Value>, key: &str) -> Option<u32> {
    map.get(key).and_then(as_u32)
}

fn as_u32(raw: &Value) -> Option<u32> {
    raw.as_u64()
        .map(|n| n as u32)
        .or_else(|| raw.as_f64().map(|n| n as u32))
        .or_else(|| raw.as_str().and_then(|s| s.trim().parse().ok()))
        .or_else(|| {
            raw.as_str()
                .and_then(|s| s.trim().parse::<f64>().ok().map(|n| n as u32))
        })
}

/// Drop titles that are only the episode number. A title after `S01E02` is kept.
pub fn useful_title(title: &str, episode: u32) -> String {
    let t = plain(title);
    if t.is_empty() {
        return String::new();
    }
    let (mark, rest) = episode_label(&t);
    let body = if mark.episode > 0 { rest } else { t };
    if generic_episode(&body, episode) || (mark.episode > 0 && generic_episode(&body, mark.episode))
    {
        String::new()
    } else {
        body
    }
}

fn generic_episode(s: &str, n: u32) -> bool {
    if n == 0 {
        return false;
    }
    let x = model::norm(s);
    x == format!("episode{n}")
        || x == format!("episode{n:02}")
        || x == format!("e{n}")
        || x == format!("e{n:02}")
        || x == format!("ep{n}")
        || x == format!("ep{n:02}")
}

fn runtime_of(info: &serde_json::Map<String, Value>) -> u32 {
    if let Some(n) = info.get("duration_secs").and_then(num_u32) {
        if n > 0 {
            return n;
        }
    }
    text(info.get("duration"))
        .and_then(|s| clock_secs(&s))
        .unwrap_or(0)
}

fn clock_secs(s: &str) -> Option<u32> {
    let p: Vec<&str> = s.split(':').collect();
    if p.len() == 3 {
        let h: u32 = p[0].parse().ok()?;
        let m: u32 = p[1].parse().ok()?;
        let sec: u32 = p[2].parse().ok()?;
        return Some(h * 3600 + m * 60 + sec);
    }
    let n: u32 = s.trim().parse().ok()?;
    if n == 0 {
        None
    } else if n <= 300 {
        Some(n * 60)
    } else {
        Some(n)
    }
}

fn num_u32(v: &Value) -> Option<u32> {
    v.as_u64()
        .map(|n| n as u32)
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn text(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => plain(s),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if s.is_empty() || s == "null" || s == "0" {
        None
    } else {
        Some(s)
    }
}

/// Strip the tags and line breaks providers put in plots.
pub fn plain(s: &str) -> String {
    let s = s
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("<br>", " ")
        .replace("<br/>", " ")
        .replace("<br />", " ");
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        if c == '<' {
            tag = true;
            continue;
        }
        if c == '>' {
            tag = false;
            continue;
        }
        if !tag {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn base_name(s: &str) -> String {
    let cut = s.split(['(', '[']).next().unwrap_or(s);
    model::norm(cut)
}

fn creds_from_url(url: &str) -> Option<Creds> {
    let (left, q) = url.split_once('?')?;
    if !left.contains("get.php") && !left.contains("player_api.php") {
        return None;
    }
    let base = left
        .split("/get.php")
        .next()?
        .split("/player_api.php")
        .next()?
        .trim_end_matches('/')
        .to_string();
    let mut user = None;
    let mut pass = None;
    for pair in q.split('&') {
        let (k, v) = pair.split_once('=')?;
        let v = dec(v);
        if k.eq_ignore_ascii_case("username") {
            user = Some(v);
        } else if k.eq_ignore_ascii_case("password") {
            pass = Some(v);
        }
    }
    Some(Creds {
        base,
        user: user?,
        pass: pass.unwrap_or_default(),
        fallback: None,
    })
}

fn creds_from_stream_url(url: &str) -> Option<Creds> {
    let path = url.split('?').next().unwrap_or(url);
    let parts: Vec<&str> = path.split('/').collect();
    let i = parts
        .iter()
        .position(|p| p.eq_ignore_ascii_case("series") || p.eq_ignore_ascii_case("movie"))?;
    if parts.len() < i + 4
        || (parts[i].eq_ignore_ascii_case("movie")
            && (parts.len() != i + 4 || stream_id(path).is_none()))
    {
        return None;
    }
    let base = parts[..i].join("/");
    if !base.starts_with("http") {
        return None;
    }
    Some(Creds {
        base,
        user: dec(parts[i + 1]),
        pass: dec(parts[i + 2]),
        fallback: None,
    })
}

fn get_api(
    creds: &Creds,
    ua: &str,
    action: &str,
    extra: &[(&str, &str)],
    follow_redirects: bool,
) -> Result<Value, String> {
    match get_api_at(creds, ua, action, extra, follow_redirects) {
        Err(e) => match &creds.fallback {
            Some(alt) => get_api_at(alt, ua, action, extra, follow_redirects).map_err(|_| e),
            None => Err(e),
        },
        ok => ok,
    }
}

fn get_api_at(
    creds: &Creds,
    ua: &str,
    action: &str,
    extra: &[(&str, &str)],
    follow_redirects: bool,
) -> Result<Value, String> {
    let base = api_base(&creds.base);
    let mut url = format!(
        "{base}/player_api.php?username={}&password={}&action={action}",
        enc(&creds.user),
        enc(&creds.pass)
    );
    for (k, v) in extra {
        url.push('&');
        url.push_str(k);
        url.push('=');
        url.push_str(&enc(v));
    }
    let agent = if ua.is_empty() { "LumenTV/1.0" } else { ua };
    let request = ureq::get(&url)
        .header("User-Agent", agent)
        .header("Accept", "application/json")
        .config()
        .timeout_global(Some(Duration::from_secs(90)));
    let request = if follow_redirects {
        request
    } else {
        request.max_redirects(0)
    };
    let resp = request
        .build()
        .call()
        .map_err(|e| short_err(&e.to_string()))?;
    if !resp.status().is_success() {
        return Err(format!(
            "The provider returned HTTP {}.",
            resp.status().as_u16()
        ));
    }
    let mut body = resp.into_body();
    let bytes = body
        .with_config()
        .limit(crate::loader::API_MAX)
        .read_to_vec()
        .map_err(|e| short_err(&e.to_string()))?;
    parse_json(&bytes)
}

fn api_base(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let cut = url.split('?').next().unwrap_or(url);
    let cut = cut.split("/get.php").next().unwrap_or(cut);
    let cut = cut.split("/player_api.php").next().unwrap_or(cut);
    cut.trim_end_matches('/').to_string()
}

fn parse_json(body: &[u8]) -> Result<Value, String> {
    let owned;
    let bytes = if body.len() >= 2 && body[0] == 0x1f && body[1] == 0x8b {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(body)
            .read_to_end(&mut out)
            .map_err(|e| short_err(&e.to_string()))?;
        owned = out;
        owned.as_slice()
    } else {
        body
    };
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}').trim();
    if let Ok(v) = serde_json::from_str::<Value>(text) {
        return Ok(v);
    }
    let start = text
        .find(['{', '['])
        .ok_or_else(|| "The provider's series list could not be read.".to_string())?;
    let end = text
        .rfind(['}', ']'])
        .ok_or_else(|| "The provider's series list could not be read.".to_string())?;
    if end < start {
        return Err("The provider's series list could not be read.".into());
    }
    serde_json::from_str(&text[start..=end])
        .map_err(|_| "The provider's series list could not be read.".to_string())
}

fn short_err(e: &str) -> String {
    let e = crate::redact::redact_urls(e).replace('\n', " ");
    let mut s: String = e.chars().take(90).collect();
    if e.chars().count() > 90 {
        s.push('…');
    }
    s
}

/// Percent-encodes a query value (everything but letters, digits and `-_.~`).
pub(crate) fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b[i]),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vod_details_read_provider_text_and_ids() {
        let v = serde_json::json!({
            "info": {
                "rating": "7.4", "rating_5based": 4.5, "plot": "A line.<br>Another line.",
                "cast": "Pat Lee, Jo Bell", "director": "Kim Doe", "genre": "Drama",
                "releasedate": "2021-08-12", "duration_secs": "5400",
                "youtube_trailer": "example", "tmdb_id": 123
            }
        });
        assert_eq!(
            vod_detail_from(&v).unwrap(),
            VodDetail {
                rating: "7.4".into(),
                plot: "A line. Another line.".into(),
                cast: "Pat Lee, Jo Bell".into(),
                director: "Kim Doe".into(),
                genre: "Drama".into(),
                year: "2021".into(),
                runtime_s: 5400,
                youtube_trailer: "example".into(),
                tmdb_id: "123".into(),
            }
        );
        let v = serde_json::json!({
            "info": {
                "description": "A film. http://provider/movie/u/p/12.mp4",
                "actors": "Pat Lee", "releasedate": "", "release_date": "1999-03-02",
                "year": 2000, "duration_secs": 3600, "rating": 8.2
            }
        });
        let d = vod_detail_from(&v).unwrap();
        assert_eq!(
            (
                d.rating.as_str(),
                d.plot.as_str(),
                d.cast.as_str(),
                d.year.as_str(),
                d.runtime_s
            ),
            ("8.2", "A film.", "Pat Lee", "1999", 3600)
        );
        assert_eq!(
            vod_detail_from(&serde_json::json!({"info": {"year": 2000}}))
                .unwrap()
                .year,
            "2000"
        );
        assert_eq!(
            vod_detail_from(&serde_json::json!({"info": {}})),
            Some(VodDetail::default())
        );
        assert_eq!(vod_detail_from(&serde_json::json!({"info": []})), None);
        assert_eq!(vod_detail_from(&serde_json::json!({})), None);
    }

    #[test]
    fn vod_and_series_ratings_accept_strings_numbers_and_fallbacks() {
        let v = serde_json::json!({"data": [
            {"stream_id": 1, "rating": "7.4", "rating_5based": 5},
            {"stream_id": "2", "rating": 8.6},
            {"stream_id": 3, "rating": "", "rating_5based": 3.5},
            {"stream_id": 4, "rating": "0", "rating_5based": "4.25"},
            {"stream_id": 5, "rating": 0, "rating_5based": "0"},
            {"stream_id": 6},
            {"stream_id": 7, "rating": 11, "rating_5based": 6},
            {"rating": 9}
        ]});
        let ratings = vod_ratings_from(&v);
        assert_eq!(
            ratings,
            HashMap::from([
                ("1".into(), "7.4".into()),
                ("2".into(), "8.6".into()),
                ("3".into(), "7".into()),
                ("4".into(), "8.5".into()),
            ])
        );
        for row in v["data"].as_array().unwrap() {
            let detail = vod_detail_from(&serde_json::json!({"info": row})).unwrap();
            let mut show = row.clone();
            show["series_id"] = serde_json::json!(12);
            show["name"] = serde_json::json!("North");
            assert_eq!(hits_from(&show)[0].rating, detail.rating);
        }
        let d = vod_detail_from(
            &serde_json::json!({"info": {"rating": "0.00", "rating_5based": "3.75"}}),
        )
        .unwrap();
        assert_eq!(d.rating, "7.5");
    }

    #[test]
    fn titles_and_plots_come_from_the_provider() {
        let catalog = hits_from(
            &serde_json::from_str(r#"[{"series_id":12,"name":"North (2019)"}]"#).unwrap(),
        );
        let hit = find_hit(&catalog, "North").unwrap();
        assert_eq!(hit.id, "12");
        let row = serde_json::json!({
            "id": "55",
            "episode_num": "2",
            "title": "Episode 2",
            "season": 1,
            "info": {"plot": "They open the door.<br>Then they leave.", "duration_secs": 2400, "movie_image": "http://i/e.jpg", "rating": "8"}
        });
        let named = serde_json::json!({"id": "56", "episode_num": 3, "title": "North S01E03 The Door", "season": 1, "info": []});
        let ep = episode_from(&row, 1).unwrap();
        assert_eq!(ep.title, "");
        assert_eq!(ep.plot, "They open the door. Then they leave.");
        assert_eq!((ep.season, ep.episode, ep.runtime_s), (1, 2, 2400));
        assert_eq!(episode_from(&named, 1).unwrap().title, "The Door");
        assert_eq!(useful_title("Pilot", 2), "Pilot");
        let wrapped =
            hits_from(&serde_json::json!({"series": [{"series_id": 12, "name": "North (2019)"}]}));
        assert_eq!(find_hit(&wrapped, "North 2019").unwrap().id, "12");
        let odd = serde_json::json!({
            "info": {"plot": ""},
            "episodes": {
                "1": {"2": {"stream_id": "55", "episode_num": "2", "title": "The Door", "season": 1, "info": {"plot": "They open the door."}}}
            }
        });
        let detail = detail_from(&odd).unwrap();
        assert_eq!(detail.episodes.len(), 1);
        assert_eq!(detail.episodes[0].id, "55");
        assert_eq!(detail.episodes[0].title, "The Door");
        let listed = serde_json::json!({
            "info": {"plot": "A show"},
            "episodes": [{"id": "9", "season": 1, "episode_num": 4, "title": "Pilot"}]
        });
        let detail = detail_from(&listed).unwrap();
        assert_eq!(
            (
                detail.episodes[0].season,
                detail.episodes[0].episode,
                detail.episodes[0].title.as_str()
            ),
            (1, 4, "Pilot")
        );
        let messy =
            parse_json(b"\xef\xbb\xbfwarning\n[{\"series_id\":3,\"name\":\"Quiz\"}]").unwrap();
        assert_eq!(hits_from(&messy)[0].id, "3");
    }

    #[test]
    fn login_from_a_playlist_link_or_a_series_address() {
        let m3u = PlaylistSource {
            id: 1,
            name: "P".into(),
            kind: SourceKind::M3u,
            location: "http://h:8080/get.php?username=u&password=p%26x&type=m3u_plus".into(),
            username: String::new(),
            password: String::new(),
            enabled: true,
            epg: vec![],
            catchup: Default::default(),
        };
        let c = creds(&m3u, "").unwrap();
        assert_eq!(
            (c.base.as_str(), c.user.as_str(), c.pass.as_str()),
            ("http://h:8080", "u", "p&x")
        );
        assert!(c.fallback.is_none());
        // Streams served from another host: that host is the fallback for API calls.
        let c = creds(&m3u, "http://cdn.example:80/movie/u/p%26x/9.mp4").unwrap();
        assert_eq!(c.base, "http://h:8080");
        assert_eq!(
            c.fallback.as_ref().map(|f| f.base.as_str()),
            Some("http://cdn.example:80")
        );
        assert!(
            creds(&m3u, "http://h:8080/movie/u/p/9.mp4")
                .unwrap()
                .fallback
                .is_none(),
            "same host: no fallback"
        );
        assert_eq!(
            stream_id("http://h:8080/series/u/p/55.mkv"),
            Some("55".into())
        );
        let from_ep = creds_from_stream_url("http://h:8080/series/u/p/55.mkv").unwrap();
        assert_eq!(from_ep.base, "http://h:8080");
        let from_film = creds_from_stream_url("http://h:8080/base/movie/u/p%26x/78.mp4").unwrap();
        assert_eq!(
            (from_film.base.as_str(), from_film.pass.as_str()),
            ("http://h:8080/base", "p&x")
        );
    }
}
