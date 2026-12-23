//! Stalker / Ministra portal (MAG set-top middleware).
//!
//! The portal address and the box MAC are saved with the playlist. A handshake returns a token.
//! Channel lists come from `itv/get_all_channels`. Playback asks `create_link` when the channel
//! is opened, because those addresses expire. `localhost` in a link is the portal itself.

use crate::model::{Catchup, Channel, Kind, hue_of};
use crate::store::{PlaylistSource, SourceKind};
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const UA: &str = "Mozilla/5.0 (QtEmbedded; U; Linux; C) AppleWebKit/533.3 (KHTML, like Gecko) MAG200 stbapp ver: 2 rev: 250 Safari/533.3";

#[derive(Clone)]
struct Session {
    portal: String,
    mac: String,
    token: String,
    at: u64,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

pub fn is_stalker(url: &str) -> bool {
    url.starts_with("stalker://")
}

/// `stalker://{playlist id}/{percent-encoded cmd}`
pub fn stream_url(playlist: u64, cmd: &str) -> String {
    format!("stalker://{playlist}/{}", enc(cmd))
}

/// Twelve hex digits, shown as `00:1A:79:…`.
pub fn normalize_mac(raw: &str) -> Option<String> {
    let hex: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if hex.len() != 12 {
        return None;
    }
    Some(
        hex.as_bytes()
            .chunks(2)
            .map(|c| std::str::from_utf8(c).unwrap_or("00"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

pub fn load(pl: &PlaylistSource, ua: &str) -> Result<Vec<Channel>, String> {
    if pl.kind != SourceKind::Stalker {
        return Err("Not a Stalker portal".into());
    }
    let portal = portal_endpoint(&pl.location);
    let mac = normalize_mac(&pl.username)
        .ok_or_else(|| "Enter the portal MAC address (12 hex digits).".to_string())?;
    let token = token_for(&portal, &mac, ua)?;
    let genres = genre_names(&portal, &mac, &token, ua);
    let rows = channels_json(&portal, &mac, &token, ua)?;
    let mut out = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let Some(ch) = channel_from(row, pl.id, &genres, i) else {
            continue;
        };
        out.push(ch);
    }
    if out.is_empty() {
        return Err("The portal returned no channels.".into());
    }
    Ok(out)
}

/// Exchange a saved `stalker://` address for a stream the player can open.
pub fn resolve(playlists: &[PlaylistSource], url: &str, ua: &str) -> Result<String, String> {
    let rest = url
        .strip_prefix("stalker://")
        .ok_or_else(|| "Not a portal channel".to_string())?;
    let (id, cmd) = rest
        .split_once('/')
        .ok_or_else(|| "This portal channel is incomplete.".to_string())?;
    let id: u64 = id
        .parse()
        .map_err(|_| "This portal channel is incomplete.".to_string())?;
    let cmd = dec(cmd);
    let pl = playlists
        .iter()
        .find(|p| p.id == id && p.kind == SourceKind::Stalker)
        .ok_or_else(|| "That Stalker portal was removed.".to_string())?;
    let portal = portal_endpoint(&pl.location);
    let mac = normalize_mac(&pl.username)
        .ok_or_else(|| "The portal MAC address is not valid.".to_string())?;
    let token = token_for(&portal, &mac, ua)?;
    let linked = create_link(&portal, &mac, &token, &cmd, ua).unwrap_or_else(|_| cmd.clone());
    let play = media_url(&linked).unwrap_or(linked);
    let play = rewrite_host(&portal, &play);
    if play.starts_with("http://")
        || play.starts_with("https://")
        || play.starts_with("rtsp://")
        || play.starts_with("udp://")
        || play.starts_with("rtp://")
    {
        Ok(play)
    } else {
        Err("The portal did not return a stream address.".into())
    }
}

fn portal_endpoint(location: &str) -> String {
    let t = location.trim().trim_end_matches('/');
    if t.rsplit('/').next().unwrap_or("").starts_with("portal.php") {
        t.to_string()
    } else {
        format!("{t}/portal.php")
    }
}

fn host_of(portal: &str) -> String {
    let rest = portal.split_once("://").map(|(_, r)| r).unwrap_or(portal);
    let host = rest.split('/').next().unwrap_or(rest);
    host.to_string()
}

fn rewrite_host(portal: &str, url: &str) -> String {
    let host = host_of(portal);
    url.replace("://localhost", &format!("://{host}"))
        .replace("://127.0.0.1", &format!("://{host}"))
}

/// Drop the middleware verb (`ffmpeg`, `ffrt`, `auto`) and keep the address.
fn media_url(cmd: &str) -> Option<String> {
    let cmd = cmd.trim().trim_matches('"');
    if cmd.starts_with("http://")
        || cmd.starts_with("https://")
        || cmd.starts_with("rtsp://")
        || cmd.starts_with("udp://")
        || cmd.starts_with("rtp://")
    {
        return Some(cmd.to_string());
    }
    let mut parts = cmd.split_whitespace();
    let first = parts.next().unwrap_or("");
    let second = parts.next().unwrap_or("");
    if second.contains("://") {
        return Some(second.to_string());
    }
    if first.contains("://") {
        return Some(first.to_string());
    }
    None
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn token_for(portal: &str, mac: &str, ua: &str) -> Result<String, String> {
    if let Some(s) = SESSION.lock().ok().and_then(|g| g.clone()) {
        if s.portal == portal
            && s.mac == mac
            && now_s().saturating_sub(s.at) < 20 * 60
            && !s.token.is_empty()
        {
            return Ok(s.token);
        }
    }
    let body = get(
        portal,
        mac,
        "",
        &[
            ("type", "stb"),
            ("action", "handshake"),
            ("token", ""),
            ("prehash", "false"),
            ("JsHttpRequest", "1-xml"),
        ],
        ua,
    )?;
    let v: Value = serde_json::from_str(&json_slice(&body))
        .map_err(|_| "The portal did not answer the handshake.".to_string())?;
    let token = v
        .get("js")
        .and_then(|j| j.get("token"))
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if token.is_empty() {
        return Err("The portal refused this MAC address.".into());
    }
    let _ = get(
        portal,
        mac,
        &token,
        &[
            ("type", "stb"),
            ("action", "get_profile"),
            ("hd", "1"),
            ("JsHttpRequest", "1-xml"),
        ],
        ua,
    );
    if let Ok(mut g) = SESSION.lock() {
        *g = Some(Session {
            portal: portal.to_string(),
            mac: mac.to_string(),
            token: token.clone(),
            at: now_s(),
        });
    }
    Ok(token)
}

fn genre_names(portal: &str, mac: &str, token: &str, ua: &str) -> Vec<(String, String)> {
    let Ok(body) = get(
        portal,
        mac,
        token,
        &[
            ("type", "itv"),
            ("action", "get_genres"),
            ("JsHttpRequest", "1-xml"),
        ],
        ua,
    ) else {
        return vec![];
    };
    let Ok(v) = serde_json::from_str::<Value>(&json_slice(&body)) else {
        return vec![];
    };
    array_of(&v)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some((
                        str_field(r, &["id", "genre_id"])?,
                        str_field(r, &["title", "name", "genre_title"])?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn channels_json(portal: &str, mac: &str, token: &str, ua: &str) -> Result<Vec<Value>, String> {
    let body = get(
        portal,
        mac,
        token,
        &[
            ("type", "itv"),
            ("action", "get_all_channels"),
            ("JsHttpRequest", "1-xml"),
        ],
        ua,
    )?;
    let v: Value = serde_json::from_str(&json_slice(&body))
        .map_err(|_| "The portal's channel list could not be read.".to_string())?;
    if let Some(rows) = array_of(&v) {
        if !rows.is_empty() {
            return Ok(rows.to_vec());
        }
    }
    let mut all = vec![];
    for page in 0..40 {
        let p = page.to_string();
        let body = get(
            portal,
            mac,
            token,
            &[
                ("type", "itv"),
                ("action", "get_ordered_list"),
                ("genre", "*"),
                ("p", &p),
                ("JsHttpRequest", "1-xml"),
            ],
            ua,
        )?;
        let v: Value = serde_json::from_str(&json_slice(&body))
            .map_err(|_| "The portal's channel list could not be read.".to_string())?;
        let Some(rows) = array_of(&v) else { break };
        if rows.is_empty() {
            break;
        }
        let n = rows.len();
        all.extend(rows.iter().cloned());
        if n < 10 {
            break;
        }
    }
    if all.is_empty() {
        Err("The portal returned no channels.".into())
    } else {
        Ok(all)
    }
}

fn create_link(
    portal: &str,
    mac: &str,
    token: &str,
    cmd: &str,
    ua: &str,
) -> Result<String, String> {
    let body = get(
        portal,
        mac,
        token,
        &[
            ("type", "itv"),
            ("action", "create_link"),
            ("cmd", cmd),
            ("series", ""),
            ("forced_storage", "0"),
            ("disable_ad", "0"),
            ("download", "0"),
            ("JsHttpRequest", "1-xml"),
        ],
        ua,
    )?;
    let v: Value = serde_json::from_str(&json_slice(&body))
        .map_err(|_| "The portal did not return a stream.".to_string())?;
    v.get("js")
        .and_then(|j| j.get("cmd"))
        .and_then(|c| c.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "The portal did not return a stream.".to_string())
}

fn channel_from(
    row: &Value,
    playlist: u64,
    genres: &[(String, String)],
    index: usize,
) -> Option<Channel> {
    let name = str_field(row, &["name", "title", "ch_name"])?;
    if name.is_empty() {
        return None;
    }
    let cmd = str_field(row, &["cmd", "url", "stream_url"]).unwrap_or_default();
    if cmd.is_empty() {
        return None;
    }
    let id = str_field(row, &["id", "ch_id"]).unwrap_or_else(|| index.to_string());
    let number = str_field(row, &["number", "num", "ch_number"]).and_then(|s| s.parse().ok());
    let genre_id = str_field(row, &["tv_genre_id", "genre_id"]).unwrap_or_default();
    let group = genres
        .iter()
        .find(|(id, _)| id == &genre_id)
        .map(|(_, n)| n.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Live".into());
    let logo =
        str_field(row, &["logo", "logo_url", "stream_icon"]).filter(|s| s.starts_with("http"));
    Some(Channel {
        key: format!("{playlist}:stalker:{id}"),
        name,
        number: number.unwrap_or(0),
        logo,
        group,
        url: stream_url(playlist, &cmd),
        tvg_id: str_field(row, &["xmltv_id", "tvg_id"]).unwrap_or_default(),
        tvg_name: String::new(),
        catchup: None::<Catchup>,
        user_agent: None,
        playlist,
        kind: Kind::Live,
        hue: hue_of(&id),
        rating: String::new(),
        runtime_s: 0,
        plot: String::new(),
        ep_title: String::new(),
        sched: None,
        auto_number: number.is_none(),
    })
}

fn str_field(v: &Value, keys: &[&str]) -> Option<String> {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| match x {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }) {
            let s = s.trim().to_string();
            if !s.is_empty() && s != "null" {
                return Some(s);
            }
        }
    }
    None
}

fn array_of(v: &Value) -> Option<&Vec<Value>> {
    let js = v.get("js").unwrap_or(v);
    if let Some(a) = js.as_array() {
        return Some(a);
    }
    js.get("data").and_then(|d| d.as_array()).or_else(|| {
        js.get("data")
            .and_then(|d| d.get("data"))
            .and_then(|d| d.as_array())
    })
}

fn json_slice(body: &str) -> String {
    let start = body.find('{').unwrap_or(0);
    let end = body.rfind('}').map(|i| i + 1).unwrap_or(body.len());
    if start < end {
        body[start..end].to_string()
    } else {
        body.to_string()
    }
}

fn get(
    portal: &str,
    mac: &str,
    token: &str,
    query: &[(&str, &str)],
    ua: &str,
) -> Result<String, String> {
    let mut url = portal.to_string();
    let join = if url.contains('?') { '&' } else { '?' };
    url.push(join);
    for (i, (k, v)) in query.iter().enumerate() {
        if i > 0 {
            url.push('&');
        }
        url.push_str(k);
        url.push('=');
        url.push_str(&enc(v));
    }
    let agent_ua = if ua.is_empty() { UA } else { ua };
    let mut req = ureq::get(&url)
        .header("User-Agent", agent_ua)
        .header("X-User-Agent", "Model: MAG250; Link: Ethernet")
        .header(
            "Cookie",
            &format!("mac={mac}; stb_lang=en; timezone=Europe/London"),
        );
    if !token.is_empty() {
        req = req.header("Authorization", &format!("Bearer {token}"));
    }
    let resp = req
        .config()
        .timeout_global(Some(Duration::from_secs(25)))
        .build()
        .call()
        .map_err(|e| {
            format!(
                "The portal could not be reached ({})",
                crate::redact::redact_urls(&e.to_string())
            )
        })?;
    let mut body = resp.into_body();
    body.with_config()
        .limit(crate::loader::API_MAX)
        .read_to_string()
        .map_err(|e| e.to_string())
}

fn enc(s: &str) -> String {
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
                    Ok(x) => {
                        out.push(x);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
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
    fn mac_and_portal() {
        assert_eq!(
            normalize_mac("00-1a-79-11-22-33").as_deref(),
            Some("00:1A:79:11:22:33")
        );
        assert_eq!(normalize_mac("001A7911223").as_deref(), None);
        assert_eq!(
            portal_endpoint("http://h/stalker_portal/c/"),
            "http://h/stalker_portal/c/portal.php"
        );
        assert_eq!(
            portal_endpoint("http://h/c/portal.php"),
            "http://h/c/portal.php"
        );
    }

    #[test]
    fn stream_address() {
        assert_eq!(
            media_url("ffmpeg http://cdn/a.ts").as_deref(),
            Some("http://cdn/a.ts")
        );
        assert_eq!(
            rewrite_host(
                "http://portal.example:8080/c/portal.php",
                "http://localhost/ch/1"
            ),
            "http://portal.example:8080/ch/1"
        );
        let u = stream_url(4, "ffrt http://x/a");
        assert!(u.starts_with("stalker://4/"));
        assert_eq!(
            dec(u.split_once("stalker://4/").unwrap().1),
            "ffrt http://x/a"
        );
    }

    #[test]
    fn channel_list_json() {
        let v: Value = serde_json::from_str(r#"{"js":{"data":[{"id":"9","name":"News","cmd":"ffrt http://localhost/ch/9","number":"12","tv_genre_id":"2","logo":"http://i/a.png"}]}}"#).unwrap();
        let rows = array_of(&v).unwrap();
        let ch = channel_from(&rows[0], 3, &[("2".into(), "News".into())], 0).unwrap();
        assert_eq!(ch.name, "News");
        assert_eq!(ch.number, 12);
        assert_eq!(ch.group, "News");
        assert!(!ch.auto_number);
        assert!(ch.url.starts_with("stalker://3/"));
    }
}
