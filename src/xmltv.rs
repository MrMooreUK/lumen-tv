//! Streaming XMLTV reader (see MECHANICS.md "EPG").

use crate::model::Program;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;
use std::io::BufRead;

#[derive(Default)]
pub struct Guide {
    /// channel id -> programmes (unsorted until `sort`)
    pub programs: HashMap<String, Vec<Program>>,
    /// channel id -> display names
    pub names: HashMap<String, Vec<String>>,
    pub icons: HashMap<String, String>,
}

/// "20241128100000 +0100" -> unix seconds.
pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 12 {
        return None;
    }
    let num = |a: usize, b: usize| digits.get(a..b).and_then(|x| x.parse::<u32>().ok());
    let (y, mo, d, h, mi) = (
        num(0, 4)? as i32,
        num(4, 6)?,
        num(6, 8)?,
        num(8, 10)?,
        num(10, 12)?,
    );
    let sec = num(12, 14).unwrap_or(0);
    let date = chrono::NaiveDate::from_ymd_opt(y, mo, d)?;
    let t = date.and_hms_opt(h, mi, sec)?.and_utc().timestamp();
    let rest = s[digits.len()..].trim();
    // "+0100", "-0530", "+01:00" or "+01". Only ASCII digits count, so odd text after the sign
    // (multibyte characters, "UTC") cannot panic and just means no offset.
    let off = match rest.as_bytes().first() {
        Some(&sign @ (b'+' | b'-')) => {
            let tz: String = rest[1..]
                .chars()
                .filter(|c| c.is_ascii_digit())
                .take(4)
                .collect();
            let hh: i64 = tz.get(0..2).and_then(|x| x.parse().ok()).unwrap_or(0);
            let mm: i64 = tz.get(2..4).and_then(|x| x.parse().ok()).unwrap_or(0);
            (if sign == b'-' { -1 } else { 1 }) * (hh * 3600 + mm * 60)
        }
        _ => 0,
    };
    Some(t - off)
}

fn get_attr(e: &BytesStart, key: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.as_ref() == key {
            return a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned());
        }
    }
    None
}

fn entity(name: &str) -> &'static str {
    match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
}

#[derive(PartialEq)]
enum Field {
    None,
    Title,
    Desc,
    Category,
    DisplayName,
}

/// Parse an XMLTV document. Programmes outside [keep_from, keep_to] are skipped to save memory.
pub fn parse<R: BufRead>(src: R, keep_from: i64, keep_to: i64, shift: i64) -> Guide {
    let mut g = Guide::default();
    let mut r = Reader::from_reader(src);
    // Real guides often carry a bare "&" ("Tom & Jerry") or a mistyped closing tag. Strict
    // parsing stops at the first one and drops every programme after it, so read past both.
    r.config_mut().allow_dangling_amp = true;
    r.config_mut().check_end_names = false;
    let mut buf = Vec::with_capacity(4096);
    let mut cur: Option<(String, Program)> = None;
    let mut cur_ch: Option<String> = None;
    let mut field = Field::None;
    let mut text = String::new();
    loop {
        let ev = match r.read_event_into(&mut buf) {
            Ok(e) => e,
            Err(_) => break,
        };
        match ev {
            Event::Start(ref e) | Event::Empty(ref e)
                if field != Field::None
                    && !matches!(
                        e.name().as_ref(),
                        "title"
                            | "desc"
                            | "category"
                            | "display-name"
                            | "programme"
                            | "channel"
                            | "tv"
                    ) =>
            {
                // Markup inside a text field (<br/>, <p>, <i>): a word break, never glue
                // ("Episode 5<br/>Michael" read as "Episode 5Michael") or a reset.
                if !text.is_empty() && !text.ends_with(char::is_whitespace) {
                    text.push(' ');
                }
            }
            Event::End(ref e)
                if field != Field::None
                    && !matches!(
                        e.name().as_ref(),
                        "title"
                            | "desc"
                            | "category"
                            | "display-name"
                            | "programme"
                            | "channel"
                            | "tv"
                    ) =>
            {
                if !text.is_empty() && !text.ends_with(char::is_whitespace) {
                    text.push(' ');
                }
            }
            Event::Start(ref e) | Event::Empty(ref e) => {
                let is_empty = matches!(ev, Event::Empty(_));
                match e.name().as_ref() {
                    "programme" => {
                        let start = get_attr(e, "start").and_then(|s| parse_time(&s));
                        let stop = get_attr(e, "stop").and_then(|s| parse_time(&s));
                        let ch = get_attr(e, "channel");
                        cur = match (start, stop, ch) {
                            (Some(s), Some(t), Some(ch))
                                if t + shift >= keep_from && s + shift <= keep_to =>
                            {
                                Some((
                                    ch,
                                    Program {
                                        start: s + shift,
                                        stop: t + shift,
                                        title: String::new(),
                                        desc: String::new(),
                                        category: String::new(),
                                        icon: None,
                                    },
                                ))
                            }
                            _ => None,
                        };
                    }
                    "channel" => cur_ch = get_attr(e, "id"),
                    "title" if cur.is_some() => field = Field::Title,
                    "desc" if cur.is_some() => field = Field::Desc,
                    "category" if cur.is_some() => field = Field::Category,
                    "display-name" if cur_ch.is_some() => field = Field::DisplayName,
                    "icon" => {
                        if let Some((_, p)) = cur.as_mut() {
                            if p.icon.is_none() {
                                p.icon = get_attr(e, "src").filter(|s| !s.is_empty());
                            }
                        } else if let (Some(id), Some(src)) = (cur_ch.as_ref(), get_attr(e, "src"))
                        {
                            g.icons.insert(id.clone(), src);
                        }
                    }
                    _ => {}
                }
                if !is_empty {
                    text.clear();
                }
            }
            Event::Text(t) => {
                if field != Field::None {
                    text.push_str(&t);
                }
            }
            Event::CData(t) => {
                if field != Field::None {
                    text.push_str(&t);
                }
            }
            Event::GeneralRef(rf) => {
                if field != Field::None {
                    if let Ok(Some(c)) = rf.resolve_char_ref() {
                        text.push(c);
                    } else {
                        text.push_str(entity(&rf));
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "programme" => {
                    if let Some((ch, p)) = cur.take() {
                        g.programs.entry(ch).or_default().push(p);
                    }
                }
                "channel" => cur_ch = None,
                "title" | "desc" | "category" | "display-name" => {
                    let v = text.trim().to_string();
                    match field {
                        Field::Title => {
                            if let Some((_, p)) = cur.as_mut() {
                                if p.title.is_empty() {
                                    p.title = v;
                                }
                            }
                        }
                        Field::Desc => {
                            if let Some((_, p)) = cur.as_mut() {
                                if p.desc.is_empty() {
                                    p.desc = v.split_whitespace().collect::<Vec<_>>().join(" ");
                                }
                            }
                        }
                        Field::Category => {
                            if let Some((_, p)) = cur.as_mut() {
                                if p.category.is_empty() {
                                    p.category = v;
                                }
                            }
                        }
                        Field::DisplayName => {
                            if let Some(id) = cur_ch.as_ref() {
                                g.names.entry(id.clone()).or_default().push(v);
                            }
                        }
                        Field::None => {}
                    }
                    field = Field::None;
                    text.clear();
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    for v in g.programs.values_mut() {
        v.sort_by_key(|p| p.start);
        v.dedup_by(|a, b| a.start == b.start);
    }
    g
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_programmes() {
        let x = r#"<?xml version="1.0"?><tv><channel id="a.uk"><display-name>A HD</display-name><icon src="http://i/a.png"/></channel>
<programme start="20261128100000 +0100" stop="20261128110000 +0100" channel="a.uk"><title lang="en">News &amp; Weather</title><desc>Daily &#8211; news</desc><category>News</category></programme></tv>"#;
        let g = super::parse(x.as_bytes(), 0, i64::MAX, 0);
        let p = &g.programs["a.uk"][0];
        assert_eq!(p.title, "News & Weather");
        assert_eq!(p.desc, "Daily – news");
        assert_eq!(p.stop - p.start, 3600);
        assert_eq!(p.start, super::parse_time("20261128090000 +0000").unwrap());
        assert_eq!(g.names["a.uk"], vec!["A HD"]);
        assert_eq!(g.icons["a.uk"], "http://i/a.png");
    }

    #[test]
    fn markup_inside_a_description_separates_words() {
        let x = r#"<tv><programme start="20261128100000 +0000" stop="20261128110000 +0000" channel="b"><title>The Wheel</title><desc>S7 E5 — Episode 5<br/>Michael hosts<br>his <i>hit</i> show</desc></programme></tv>"#;
        let g = super::parse(x.as_bytes(), 0, i64::MAX, 0);
        assert_eq!(
            g.programs["b"][0].desc,
            "S7 E5 — Episode 5 Michael hosts his hit show"
        );
    }

    #[test]
    fn a_bare_ampersand_does_not_end_the_guide() {
        let x = r#"<tv><programme start="20261128100000 +0000" stop="20261128110000 +0000" channel="a"><title>Tom & Jerry</title></programme>
<programme start="20261128110000 +0000" stop="20261128120000 +0000" channel="a"><title>News</titel></programme>
<programme start="20261128120000 +0000" stop="20261128130000 +0000" channel="a"><title>Later &amp; more</title></programme></tv>"#;
        let g = super::parse(x.as_bytes(), 0, i64::MAX, 0);
        let titles: Vec<_> = g.programs["a"].iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles.len(), 3);
        assert_eq!(titles[0], "Tom & Jerry");
        assert_eq!(titles[2], "Later & more");
    }

    #[test]
    fn time_zone_offsets_keep_their_minutes_and_odd_text_is_safe() {
        let base = super::parse_time("20261128100000 +0000").unwrap();
        assert_eq!(super::parse_time("20261128100000 +0100"), Some(base - 3600));
        assert_eq!(
            super::parse_time("20261128100000 +01:00"),
            Some(base - 3600)
        );
        assert_eq!(
            super::parse_time("20261128100000 +0530"),
            Some(base - (5 * 3600 + 1800))
        );
        assert_eq!(
            super::parse_time("20261128100000 +05:30"),
            Some(base - (5 * 3600 + 1800))
        );
        assert_eq!(
            super::parse_time("20261128100000 -0330"),
            Some(base + 3 * 3600 + 1800)
        );
        assert_eq!(super::parse_time("20261128100000 +01"), Some(base - 3600));
        assert_eq!(super::parse_time("20261128100000"), Some(base));
        // Used to panic: a multibyte character where the offset digits should be.
        for odd in [
            "20261128100000 +a\u{e9}b",
            "20261128100000 +\u{e9}\u{e9}\u{e9}",
            "20261128100000 -\u{1F4FA}00",
            "20261128100000 +0\u{e9}0",
            "20261128100000 \u{e9}",
        ] {
            assert_eq!(super::parse_time(odd), Some(base), "{odd}");
        }
    }
}
