//! M3U / M3U8 playlist reader (see MECHANICS.md "Playlists").

use crate::model::{Catchup, Channel, Kind, hue_of};

pub struct Parsed {
    pub channels: Vec<Channel>,
    pub epg_urls: Vec<String>,
}

fn attr(line: &str, key: &str) -> Option<String> {
    // Finds key="value" (or key=value) case-insensitively.
    let lower = line.to_ascii_lowercase();
    let pat = format!("{}=", key);
    let mut from = 0;
    while let Some(pos) = lower[from..].find(&pat) {
        let at = from + pos;
        let ok_before = at == 0 || matches!(lower.as_bytes()[at - 1], b' ' | b'\t' | b',' | b':');
        let vstart = at + pat.len();
        if ok_before {
            let rest = &line[vstart..];
            if let Some(r) = rest.strip_prefix('"') {
                let end = r.find('"').unwrap_or(r.len());
                return Some(r[..end].trim().to_string());
            }
            let end = rest
                .find(|c: char| c.is_whitespace() || c == ',')
                .unwrap_or(rest.len());
            return Some(rest[..end].trim().to_string());
        }
        from = vstart;
    }
    None
}

/// Title after the last comma that is outside quotes.
fn title(line: &str) -> String {
    let mut in_q = false;
    let mut last = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_q = !in_q,
            ',' if !in_q => last = Some(i),
            _ => {}
        }
    }
    last.map(|i| line[i + 1..].trim().to_string())
        .unwrap_or_default()
}

/// Seconds after `#EXTINF:`. Live lines use -1, which is not a runtime.
fn extinf_runtime(rest: &str) -> u32 {
    let n: String = rest
        .trim_start()
        .chars()
        .take_while(|c| *c == '-' || c.is_ascii_digit())
        .collect();
    match n.parse::<i64>() {
        Ok(s) if s > 0 => u32::try_from(s).unwrap_or(0),
        _ => 0,
    }
}

pub fn kind_of(url: &str, group: &str) -> Kind {
    let u = url.to_ascii_lowercase();
    if u.contains("/series/") {
        Kind::Series
    } else if u.contains("/movie/") || u.contains("/movies/") {
        Kind::Movie
    } else {
        let g = group.to_ascii_lowercase();
        if g.starts_with("vod")
            || g.contains("movies") && (u.ends_with(".mp4") || u.ends_with(".mkv"))
        {
            Kind::Movie
        } else {
            Kind::Live
        }
    }
}

pub fn parse(text: &str, playlist: u64, start_number: u32) -> Parsed {
    let mut out = Parsed {
        channels: Vec::with_capacity(text.len() / 200),
        epg_urls: vec![],
    };
    let mut pending: Option<Channel> = None;
    let mut grp: Option<String> = None;
    let mut ua: Option<String> = None;
    let mut n = start_number;
    let mut keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    // A byte-order mark (saved by some Windows editors) is not whitespace to trim(), and would
    // hide the #EXTM3U header and its TV guide address.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTM3U") {
            for k in ["url-tvg", "x-tvg-url", "tvg-url"] {
                if let Some(v) = attr(rest, k) {
                    out.epg_urls.extend(
                        v.split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty()),
                    );
                }
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let name = title(rest);
            let tvg_name = attr(rest, "tvg-name").unwrap_or_default();
            let display = if name.is_empty() {
                tvg_name.clone()
            } else {
                name
            };
            let catchup = attr(rest, "catchup")
                .or_else(|| attr(rest, "catchup-type"))
                .map(|m| Catchup {
                    mode: m,
                    days: attr(rest, "catchup-days")
                        .or_else(|| attr(rest, "timeshift"))
                        .and_then(|d| d.parse().ok())
                        .unwrap_or(1),
                    source: attr(rest, "catchup-source").unwrap_or_default(),
                });
            let number = attr(rest, "tvg-chno").and_then(|v| v.parse().ok());
            let rating = attr(rest, "rating")
                .or_else(|| attr(rest, "tvg-rating"))
                .unwrap_or_default();
            let plot = attr(rest, "description")
                .or_else(|| attr(rest, "tvg-description"))
                .or_else(|| attr(rest, "tvg-desc"))
                .or_else(|| attr(rest, "plot"))
                .or_else(|| attr(rest, "desc"))
                .map(|s| crate::xtream::plain(&s))
                .unwrap_or_default();
            pending = Some(Channel {
                key: String::new(),
                hue: hue_of(&display),
                name: display,
                number: number.unwrap_or(0),
                logo: attr(rest, "tvg-logo").filter(|s| !s.is_empty()),
                group: attr(rest, "group-title").unwrap_or_default(),
                url: String::new(),
                tvg_id: attr(rest, "tvg-id").unwrap_or_default(),
                tvg_name,
                catchup,
                user_agent: attr(rest, "user-agent"),
                playlist,
                kind: Kind::Live,
                sched: None,
                auto_number: number.is_none(),
                rating,
                runtime_s: extinf_runtime(rest),
                plot,
                ep_title: String::new(),
            });
        } else if let Some(g) = line.strip_prefix("#EXTGRP:") {
            grp = Some(g.trim().to_string());
        } else if let Some(o) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some(v) = o.strip_prefix("http-user-agent=") {
                ua = Some(v.trim().to_string());
            }
        } else if line.starts_with('#') {
            continue;
        } else if let Some(mut c) = pending.take() {
            c.url = line.to_string();
            if c.group.is_empty() {
                if let Some(g) = grp.take() {
                    c.group = g;
                }
            }
            if c.user_agent.is_none() {
                c.user_agent = ua.take();
            }
            c.kind = kind_of(&c.url, &c.group);
            if c.kind == Kind::Live {
                if c.number == 0 {
                    n += 1;
                    c.number = n;
                } else {
                    n = n.max(c.number);
                }
            }
            // The stream link identifies a channel (repeats are removed in loader::dedupe), minus
            // the parts that change by themselves. Two links that only differ there keep their
            // full link as the key so they stay apart.
            c.key = channel_key(playlist, &c.url);
            if !keys.insert(c.key.clone()) {
                c.key = format!("{}|{}", playlist, c.url);
            }
            grp = None;
            ua = None;
            out.channels.push(c);
        }
    }
    out
}

/// Query parameters that rotate or carry the login. Left out of a channel's key so favourites,
/// history and blocks survive a new token or a changed password.
const VOLATILE_PARAMS: [&str; 14] = [
    "token",
    "auth",
    "auth_token",
    "access_token",
    "wmsauthsign",
    "signature",
    "sig",
    "expires",
    "hdnts",
    "hdntl",
    "md5",
    "username",
    "password",
    "pass",
];

/// The saved identity of a playlist channel: `<playlist>|<stable link>`.
///
/// - Xtream Codes links (`…/live/USER/PASS/123.ts`, also `movie/` and `series/`) become
///   `xt:live/123`, so a new password or server address keeps the same key.
/// - Other links drop `VOLATILE_PARAMS` from the query and any `|Header=…` suffix.
pub fn channel_key(playlist: u64, url: &str) -> String {
    format!("{}|{}", playlist, stable_link(url))
}

fn stable_link(url: &str) -> String {
    let url = url.split('|').next().unwrap_or(url).trim();
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let path = base
        .split("://")
        .nth(1)
        .and_then(|r| r.split_once('/'))
        .map_or("", |(_, p)| p);
    let segs: Vec<&str> = path.split('/').collect();
    if segs.len() >= 4 {
        let n = segs.len();
        let kind = segs[n - 4];
        let id = segs[n - 1].split('.').next().unwrap_or("");
        if matches!(kind, "live" | "movie" | "series")
            && !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
        {
            return format!("xt:{kind}/{id}");
        }
    }
    let Some(q) = query else {
        return base.to_string();
    };
    let kept: Vec<&str> = q
        .split('&')
        .filter(|kv| {
            let k = kv.split('=').next().unwrap_or("").to_ascii_lowercase();
            !k.is_empty() && !VOLATILE_PARAMS.contains(&k.as_str())
        })
        .collect();
    if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}

/// A key saved by an older version (`<playlist>|<full link>`) in today's form. Anything that is
/// not a playlist key (Stalker keys, stream links saved as progress keys) comes back unchanged.
pub fn migrate_key(key: &str) -> String {
    match key.split_once('|') {
        Some((pl, url))
            if !pl.is_empty() && pl.bytes().all(|b| b.is_ascii_digit()) && url.contains("://") =>
        {
            format!("{pl}|{}", stable_link(url))
        }
        _ => key.to_string(),
    }
}

/// Catch-up URL for a past programme (MECHANICS.md: estimated rules, standard IPTV templates).
pub fn catchup_url(c: &Channel, start: i64, stop: i64, now: i64) -> Option<String> {
    let cu = c.catchup.as_ref()?;
    let dur = ((stop - start) / 60).max(1);
    let fill = |tpl: &str| -> String {
        let st = chrono::DateTime::from_timestamp(start, 0).unwrap_or_default();
        let mut s = tpl
            .replace("${start}", &start.to_string())
            .replace("{utc}", &start.to_string())
            .replace("${end}", &stop.to_string())
            .replace("{utcend}", &stop.to_string())
            .replace("${now}", &now.to_string())
            .replace("{lutc}", &now.to_string())
            .replace("${timestamp}", &now.to_string())
            .replace("${duration}", &(stop - start).to_string())
            .replace("{duration}", &(stop - start).to_string())
            .replace("${offset}", &(now - start).to_string())
            .replace("{offset:1}", &(now - start).to_string());
        for (k, f) in [
            ("{Y}", "%Y"),
            ("{m}", "%m"),
            ("{d}", "%d"),
            ("{H}", "%H"),
            ("{M}", "%M"),
            ("{S}", "%S"),
        ] {
            s = s.replace(k, &st.format(f).to_string());
        }
        s
    };
    let mode = cu.mode.to_ascii_lowercase();
    if !cu.source.is_empty() {
        let src = fill(&cu.source);
        return Some(if mode == "append" {
            format!("{}{}", c.url, src)
        } else {
            src
        });
    }
    if mode == "flussonic" || mode == "fs" {
        // Flussonic archive links (estimated, public Flussonic URL scheme):
        // .../index.m3u8 -> .../index-START-DURATION.m3u8, .../mpegts -> .../timeshift_abs-START.ts
        let secs = stop - start;
        if let Some(i) = c.url.rfind("/mpegts") {
            return Some(format!("{}/timeshift_abs-{}.ts", &c.url[..i], start));
        }
        if let Some(i) = c.url.rfind('/') {
            let file = &c.url[i + 1..];
            let stem = file.split(".m3u8").next().unwrap_or(file);
            let stem = if stem.is_empty() || !file.contains(".m3u8") {
                "index"
            } else {
                stem
            };
            let q = file.find('?').map(|k| &file[k..]).unwrap_or("");
            return Some(format!(
                "{}/{}-{}-{}.m3u8{}",
                &c.url[..i],
                stem,
                start,
                secs,
                q
            ));
        }
    }
    if mode == "xc" {
        // server/live/user/pass/id.ext -> server/timeshift/user/pass/min/YYYY-MM-DD:HH-MM/id.ext
        let parts: Vec<&str> = c.url.split('/').collect();
        if parts.len() >= 7 {
            let n = parts.len();
            let st = chrono::DateTime::from_timestamp(start, 0).unwrap_or_default();
            let base = parts[..n - 4].join("/");
            return Some(format!(
                "{}/timeshift/{}/{}/{}/{}/{}",
                base,
                parts[n - 3],
                parts[n - 2],
                dur,
                st.format("%Y-%m-%d:%H-%M"),
                parts[n - 1]
            ));
        }
    }
    let sep = if c.url.contains('?') { '&' } else { '?' };
    Some(format!("{}{}utc={}&lutc={}", c.url, sep, start, now))
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_attributes_and_groups() {
        let txt = "#EXTM3U url-tvg=\"http://e/epg.xml.gz\"\n#EXTINF:-1 tvg-id=\"a.uk\" tvg-name=\"A HD\" tvg-logo=\"http://l/a.png\" group-title=\"News, World\" catchup=\"shift\" catchup-days=\"5\",A HD\nhttp://s/a.ts\n#EXTINF:-1,B\n#EXTGRP:Sport\n#EXTVLCOPT:http-user-agent=UA1\nhttp://s/b.ts\n#EXTINF:-1 group-title=\"Films\",Film\nhttp://s/movie/u/p/1.mp4\n";
        let p = super::parse(txt, 7, 0);
        assert_eq!(p.epg_urls, vec!["http://e/epg.xml.gz"]);
        assert_eq!(p.channels.len(), 3);
        let a = &p.channels[0];
        assert_eq!(
            (
                a.name.as_str(),
                a.tvg_id.as_str(),
                a.group.as_str(),
                a.number
            ),
            ("A HD", "a.uk", "News, World", 1)
        );
        assert_eq!(a.catchup.as_ref().unwrap().days, 5);
        assert_eq!(p.channels[1].group, "Sport");
        assert_eq!(p.channels[1].user_agent.as_deref(), Some("UA1"));
        assert_eq!(p.channels[2].kind, crate::model::Kind::Movie);
        assert_eq!(p.channels[0].runtime_s, 0);
        let film = super::parse(
            "#EXTINF:5400 group-title=\"Drama\" rating=\"7.8\",Quiet Fields\nhttp://s/movie/u/p/9.mp4\n",
            1,
            0,
        );
        assert_eq!(film.channels[0].runtime_s, 5400);
        assert_eq!(film.channels[0].rating, "7.8");
        let ep = super::parse(
            "#EXTINF:-1 plot=\"They open the door.\",North S01E02\nhttp://s/series/u/p/55.mkv\n",
            1,
            0,
        );
        assert_eq!(ep.channels[0].plot, "They open the door.");
    }

    #[test]
    fn catchup_links() {
        let mut c = super::parse("#EXTINF:-1,X\nhttp://s:80/live/u/p/42.ts\n", 1, 0)
            .channels
            .remove(0);
        c.catchup = Some(crate::model::Catchup {
            mode: "xc".into(),
            days: 3,
            source: String::new(),
        });
        let u = super::catchup_url(&c, 1_700_000_000, 1_700_003_600, 1_700_010_000).unwrap();
        assert_eq!(u, "http://s:80/timeshift/u/p/60/2023-11-14:22-13/42.ts");
        c.catchup.as_mut().unwrap().mode = "default".into();
        assert!(
            super::catchup_url(&c, 1, 2, 3)
                .unwrap()
                .ends_with("?utc=1&lutc=3")
        );
    }

    #[test]
    fn keys_survive_a_new_password_or_token() {
        use super::{channel_key, migrate_key};
        assert_eq!(
            channel_key(3, "http://a:80/live/u/p/123.ts"),
            "3|xt:live/123"
        );
        assert_eq!(
            channel_key(3, "http://b:8080/live/u2/p2/123.m3u8"),
            "3|xt:live/123"
        );
        assert_eq!(channel_key(3, "http://a/movie/u/p/77.mkv"), "3|xt:movie/77");
        assert_eq!(
            channel_key(1, "http://h/ch.m3u8?id=5&token=abc"),
            channel_key(1, "http://h/ch.m3u8?token=zzz&id=5")
        );
        assert_eq!(
            channel_key(1, "http://h/ch.m3u8?id=5&token=abc"),
            "1|http://h/ch.m3u8?id=5"
        );
        assert_eq!(
            channel_key(1, "http://h/ch.ts|User-Agent=X"),
            "1|http://h/ch.ts"
        );
        // Different channels stay different.
        assert_ne!(
            channel_key(1, "http://h/play?id=5"),
            channel_key(1, "http://h/play?id=6")
        );
        // Old keys move to the new form; other keys are left alone.
        assert_eq!(
            migrate_key("3|http://a:80/live/u/p/123.ts"),
            "3|xt:live/123"
        );
        assert_eq!(migrate_key("3|xt:live/123"), "3|xt:live/123");
        assert_eq!(migrate_key("3:stalker:42"), "3:stalker:42");
        assert_eq!(migrate_key("http://h/rec.ts"), "http://h/rec.ts");
        // Two lines whose links only differ in the token keep apart.
        let p = super::parse(
            "#EXTM3U\n#EXTINF:-1,A\nhttp://h/x?token=1\n#EXTINF:-1,B\nhttp://h/x?token=2\n",
            1,
            0,
        );
        assert_ne!(p.channels[0].key, p.channels[1].key);
    }

    #[test]
    fn header_after_a_byte_order_mark_is_read() {
        let p = super::parse(
            "\u{feff}#EXTM3U url-tvg=\"http://g/e.xml\"\r\n#EXTINF:-1,One\r\nhttp://s/1.ts\r\n",
            1,
            1,
        );
        assert_eq!(p.epg_urls, vec!["http://g/e.xml".to_string()]);
        assert_eq!(p.channels.len(), 1);
        assert_eq!(p.channels[0].name, "One");
    }
}
