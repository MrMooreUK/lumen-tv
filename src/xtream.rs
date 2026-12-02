//! Episode names and descriptions from an Xtream Codes provider.
//! The M3U line is often only `Show S01E02`. The player API has the real title and plot.

use crate::model::{self, episode_label};
use crate::store::{PlaylistSource, SourceKind};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Creds {
    pub base: String,
    pub user: String,
    pub pass: String,
}

#[derive(Clone, Debug)]
pub struct SeriesHit {
    pub id: String,
    pub norm: String,
    pub base: String,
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
}

/// Login for an Xtream playlist, or for an M3U link that is really an Xtream server.
pub fn creds(pl: &PlaylistSource, sample_url: &str) -> Option<Creds> {
    match pl.kind {
        SourceKind::Xtream => {
            let base = pl.location.trim().trim_end_matches('/').to_string();
            if base.is_empty() || pl.username.is_empty() {
                None
            } else {
                Some(Creds { base, user: pl.username.clone(), pass: pl.password.clone() })
            }
        }
        SourceKind::M3u => creds_from_url(&pl.location).or_else(|| creds_from_series_url(sample_url)),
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

pub fn load_series(creds: &Creds, ua: &str, show: &str, catalog: Option<Vec<SeriesHit>>) -> LoadOut {
    let (catalog, fetched) = match catalog {
        Some(c) => (c, false),
        None => match fetch_catalog(creds, ua) {
            Ok(c) => (c, true),
            Err(_) => return LoadOut { catalog: None, detail: None, missing: false },
        },
    };
    let catalog_out = fetched.then(|| catalog.clone());
    let Some(hit) = find_hit(&catalog, show) else {
        return LoadOut { catalog: catalog_out, detail: None, missing: true };
    };
    match fetch_detail(creds, ua, &hit.id) {
        Ok(d) => LoadOut { catalog: catalog_out, detail: Some(d), missing: false },
        Err(_) => LoadOut { catalog: catalog_out, detail: None, missing: false },
    }
}

pub fn find_hit<'a>(hits: &'a [SeriesHit], show: &str) -> Option<&'a SeriesHit> {
    let n = model::norm(show);
    let b = base_name(show);
    hits.iter().find(|h| h.norm == n).or_else(|| hits.iter().find(|h| !b.is_empty() && h.base == b))
}

fn fetch_catalog(creds: &Creds, ua: &str) -> Result<Vec<SeriesHit>, String> {
    let v = get_api(creds, ua, "get_series", &[])?;
    let hits = hits_from(&v);
    if hits.is_empty() { Err("The provider returned no series.".into()) } else { Ok(hits) }
}

fn fetch_detail(creds: &Creds, ua: &str, series_id: &str) -> Result<SeriesDetail, String> {
    let v = get_api(creds, ua, "get_series_info", &[("series_id", series_id)])?;
    let info = v.get("info").and_then(|i| i.as_object());
    let plot = info.and_then(|i| text(i.get("plot"))).unwrap_or_default();
    let cover = info.and_then(|i| text(i.get("cover"))).filter(|s| s.starts_with("http"));
    let rating = info.and_then(|i| text(i.get("rating"))).unwrap_or_default();
    let mut episodes = Vec::new();
    if let Some(map) = v.get("episodes").and_then(|e| e.as_object()) {
        for (key, val) in map {
            let season_key = key.parse().unwrap_or(0);
            let Some(rows) = val.as_array() else { continue };
            for row in rows {
                if let Some(ep) = episode_from(row, season_key) {
                    episodes.push(ep);
                }
            }
        }
    }
    if plot.is_empty() && episodes.is_empty() {
        return Err("The provider returned no episode details.".into());
    }
    Ok(SeriesDetail { plot, cover, rating, episodes })
}

pub fn hits_from(v: &Value) -> Vec<SeriesHit> {
    let rows: Vec<&Value> = if let Some(a) = v.as_array() {
        a.iter().collect()
    } else if let Some(o) = v.as_object() {
        o.get("data").and_then(|d| d.as_array()).map(|a| a.iter().collect()).unwrap_or_else(|| o.values().filter(|x| x.get("series_id").is_some() || x.get("name").is_some()).collect())
    } else {
        Vec::new()
    };
    rows.into_iter()
        .filter_map(|row| {
            let name = text(row.get("name"))?;
            let id = text(row.get("series_id")).or_else(|| text(row.get("id")))?;
            Some(SeriesHit { id, norm: model::norm(&name), base: base_name(&name) })
        })
        .collect()
}

pub fn episode_from(row: &Value, season_key: u32) -> Option<EpisodeInfo> {
    let id = text(row.get("id"))?;
    let info = row.get("info").and_then(|i| i.as_object());
    let season = text(row.get("season"))
        .and_then(|s| s.parse().ok())
        .or_else(|| info.and_then(|i| text(i.get("season")).and_then(|s| s.parse().ok())))
        .filter(|s| *s > 0)
        .unwrap_or(season_key);
    let episode = text(row.get("episode_num")).and_then(|s| s.parse().ok()).unwrap_or(0);
    let title = useful_title(&text(row.get("title")).unwrap_or_default(), episode);
    let plot = info.and_then(|i| text(i.get("plot"))).unwrap_or_default();
    let runtime_s = info.map(runtime_of).unwrap_or(0);
    let image = info.and_then(|i| text(i.get("movie_image")).or_else(|| text(i.get("cover_big")))).filter(|s| s.starts_with("http"));
    let rating = info.and_then(|i| text(i.get("rating"))).unwrap_or_default();
    Some(EpisodeInfo { id, season, episode, title, plot, runtime_s, image, rating })
}

/// Drop titles that are only the episode number. A title after `S01E02` is kept.
pub fn useful_title(title: &str, episode: u32) -> String {
    let t = plain(title);
    if t.is_empty() {
        return String::new();
    }
    let (mark, rest) = episode_label(&t);
    let body = if mark.episode > 0 { rest } else { t };
    if generic_episode(&body, episode) || (mark.episode > 0 && generic_episode(&body, mark.episode)) {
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
    x == format!("episode{n}") || x == format!("episode{n:02}") || x == format!("e{n}") || x == format!("e{n:02}") || x == format!("ep{n}") || x == format!("ep{n:02}")
}

fn runtime_of(info: &serde_json::Map<String, Value>) -> u32 {
    if let Some(n) = info.get("duration_secs").and_then(num_u32) {
        if n > 0 {
            return n;
        }
    }
    text(info.get("duration")).and_then(|s| clock_secs(&s)).unwrap_or(0)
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
    v.as_u64().map(|n| n as u32).or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn text(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => plain(s),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if s.is_empty() || s == "null" || s == "0" { None } else { Some(s) }
}

/// Strip the tags and line breaks providers put in plots.
pub fn plain(s: &str) -> String {
    let s = s.replace("&nbsp;", " ").replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("<br>", " ").replace("<br/>", " ").replace("<br />", " ");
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
    let base = left.split("/get.php").next()?.split("/player_api.php").next()?.trim_end_matches('/').to_string();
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
    Some(Creds { base, user: user?, pass: pass.unwrap_or_default() })
}

fn creds_from_series_url(url: &str) -> Option<Creds> {
    let path = url.split('?').next().unwrap_or(url);
    let parts: Vec<&str> = path.split('/').collect();
    let i = parts.iter().position(|p| p.eq_ignore_ascii_case("series"))?;
    if parts.len() < i + 4 {
        return None;
    }
    let base = parts[..i].join("/");
    if !base.starts_with("http") {
        return None;
    }
    Some(Creds { base, user: dec(parts[i + 1]), pass: dec(parts[i + 2]) })
}

fn get_api(creds: &Creds, ua: &str, action: &str, extra: &[(&str, &str)]) -> Result<Value, String> {
    let mut url = format!("{}/player_api.php?username={}&password={}&action={action}", creds.base.trim_end_matches('/'), enc(&creds.user), enc(&creds.pass));
    for (k, v) in extra {
        url.push('&');
        url.push_str(k);
        url.push('=');
        url.push_str(&enc(v));
    }
    let agent = if ua.is_empty() { "LumenTV/1.0" } else { ua };
    let resp = ureq::get(&url).header("User-Agent", agent).config().timeout_global(Some(Duration::from_secs(40))).build().call().map_err(|e| crate::redact::redact_urls(&e.to_string()))?;
    let mut body = resp.into_body();
    let body = body.with_config().limit(crate::loader::API_MAX).read_to_string().map_err(|e| crate::redact::redact_urls(&e.to_string()))?;
    serde_json::from_str(&body).map_err(|_| "The provider's series list could not be read.".to_string())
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
            b'%' if i + 2 < b.len() => match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                Ok(v) => {
                    out.push(v);
                    i += 3;
                    continue;
                }
                Err(_) => out.push(b[i]),
            },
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
    fn titles_and_plots_come_from_the_provider() {
        let catalog = hits_from(&serde_json::from_str(r#"[{"series_id":12,"name":"North (2019)"}]"#).unwrap());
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
        assert_eq!((c.base.as_str(), c.user.as_str(), c.pass.as_str()), ("http://h:8080", "u", "p&x"));
        assert_eq!(stream_id("http://h:8080/series/u/p/55.mkv"), Some("55".into()));
        let from_ep = creds_from_series_url("http://h:8080/series/u/p/55.mkv").unwrap();
        assert_eq!(from_ep.base, "http://h:8080");
    }
}
