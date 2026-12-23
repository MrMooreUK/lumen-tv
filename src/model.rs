//! Core data: channels, programmes, the loaded library.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Live,
    Movie,
    Series,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct Catchup {
    pub mode: String,
    pub days: u32,
    pub source: String,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Channel {
    /// Stable key used for favourites / history: playlist id + url.
    pub key: String,
    pub name: String,
    pub number: u32,
    pub logo: Option<String>,
    pub group: String,
    pub url: String,
    pub tvg_id: String,
    pub tvg_name: String,
    pub catchup: Option<Catchup>,
    pub user_agent: Option<String>,
    pub playlist: u64,
    pub kind: Kind,
    /// Colour seed for the generated logo tile.
    pub hue: f32,
    /// Star rating from the playlist (`rating` or `tvg-rating`), when the line has one.
    pub rating: String,
    /// Length in seconds from `#EXTINF`, when that number is a real duration and not -1.
    pub runtime_s: u32,
    /// Episode or film description, when the playlist or the provider sent one.
    pub plot: String,
    /// Episode title from the provider. Empty means the title is still inside `name`.
    pub ep_title: String,
    /// Index into `Library::schedules`.
    pub sched: Option<usize>,
    /// Number given in order (the playlist had no tvg-chno), so it can be renumbered once
    /// repeated entries are removed.
    pub auto_number: bool,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub desc: String,
    pub category: String,
    /// Programme picture from the guide (XMLTV <icon src>), if any.
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Group {
    pub name: String,
    pub channels: Vec<usize>,
    /// Movies in the genre, or distinct shows (not episodes) for a series genre.
    pub titles: usize,
}

/// Season and episode read from a playlist title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpMark {
    pub season: u32,
    pub episode: u32,
}

/// "Show Name S01 E02" -> "Show Name". Also `S01E02`, `S1 E2`, `1x02`,
/// `Season 1 Episode 2` and dotted names such as `Show.Name.S01E02`.
pub fn show_name(name: &str) -> String {
    match find_ep(name) {
        Some((_, start, _)) if start > 0 => {
            let t = name[..start]
                .trim_end_matches(|c: char| matches!(c, ' ' | '-' | '.' | '|' | '_' | ':' | '/'))
                .trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
        _ => {}
    }
    name.to_string()
}

/// Name shown while an episode plays. A provider title replaces the bare `S01E02` line.
pub fn watch_title(c: &Channel) -> String {
    if c.kind == Kind::Series {
        let ep = best_episode_title(&c.name, &c.tvg_name, &c.ep_title);
        if episode_title_known(&ep) {
            let show = show_name(&c.name);
            if show.is_empty() || show.eq_ignore_ascii_case(&ep) {
                return ep;
            }
            return format!("{show} · {ep}");
        }
    }
    c.name.clone()
}

/// Title to show on an episode row. Provider title wins, then a real title in the playlist line.
/// The show's own name is not an episode title.
pub fn best_episode_title(name: &str, tvg_name: &str, ep_title: &str) -> String {
    let show = show_name(name);
    if episode_title_known(ep_title) && !same_text(ep_title, &show) {
        return ep_title.to_string();
    }
    let (_, from_name) = episode_label(name);
    let (_, from_tvg) = episode_label(tvg_name);
    let tvg_ok = episode_title_known(&from_tvg)
        && !same_text(&from_tvg, &show)
        && !same_text(tvg_name, &show);
    if tvg_ok && !episode_title_known(&from_name) {
        from_tvg
    } else if !from_name.is_empty() {
        from_name
    } else if tvg_ok {
        from_tvg
    } else {
        from_name
    }
}

fn same_text(a: &str, b: &str) -> bool {
    let b = norm(b);
    !b.is_empty() && norm(a) == b
}

/// "Episode 2" is a placeholder. A real title has words of its own.
pub fn episode_title_known(title: &str) -> bool {
    let n = norm(title);
    if n.is_empty() {
        return false;
    }
    let rest = n
        .strip_prefix("episode")
        .or_else(|| n.strip_prefix("ep"))
        .unwrap_or("");
    !(rest != n && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

/// Episode code plus the title that follows it. Films and unmatched names come back as season 0.
pub fn episode_label(name: &str) -> (EpMark, String) {
    match find_ep(name) {
        Some((mark, _, end)) => {
            let rest = name[end..].trim_matches(|c: char| {
                matches!(c, ' ' | '-' | '.' | '|' | '_' | ':' | '/' | '[' | ']')
            });
            let title = if rest.chars().any(|c| c.is_alphabetic()) {
                if rest.contains(' ') || !rest.contains('.') {
                    rest.to_string()
                } else {
                    rest.replace('.', " ")
                }
            } else {
                format!("Episode {}", mark.episode)
            };
            (mark, title)
        }
        None => (
            EpMark {
                season: 0,
                episode: 0,
            },
            name.to_string(),
        ),
    }
}

fn find_ep(name: &str) -> Option<(EpMark, usize, usize)> {
    let b: Vec<u8> = name.bytes().map(|c| c.to_ascii_lowercase()).collect();
    find_season_phrase(&b)
        .or_else(|| find_sxe(&b))
        .or_else(|| find_nxn(&b))
}

fn is_sep(c: u8) -> bool {
    matches!(
        c,
        b' ' | b'.' | b'-' | b'_' | b'|' | b'/' | b'[' | b']' | b'(' | b')'
    )
}

fn boundary(b: &[u8], i: usize) -> bool {
    i == 0 || is_sep(b[i - 1]) || !b[i - 1].is_ascii_alphanumeric()
}

/// At most four digits. A longer run (a year, a resolution) is not an episode number.
fn read_num(b: &[u8], mut i: usize) -> Option<(u32, usize)> {
    if i >= b.len() || !b[i].is_ascii_digit() {
        return None;
    }
    let mut n: u32 = 0;
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() && digits < 4 {
        n = n.saturating_mul(10).saturating_add((b[i] - b'0') as u32);
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i].is_ascii_digit() {
        return None;
    }
    Some((n, i))
}

fn skip_seps(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && is_sep(b[i]) {
        i += 1;
    }
    i
}

fn starts_with_word(b: &[u8], i: usize, word: &[u8]) -> bool {
    i + word.len() <= b.len()
        && &b[i..i + word.len()] == word
        && (i + word.len() == b.len() || !b[i + word.len()].is_ascii_alphanumeric())
}

fn episode_ok(season: u32, episode: u32) -> bool {
    (1..=80).contains(&season) && (1..=999).contains(&episode)
}

fn find_sxe(b: &[u8]) -> Option<(EpMark, usize, usize)> {
    let mut i = 0;
    while i < b.len() {
        if b[i] == b's' && boundary(b, i) {
            if let Some((season, j)) = read_num(b, i + 1) {
                let k = skip_seps(b, j);
                if k < b.len() && b[k] == b'e' {
                    if let Some((episode, end)) = read_num(b, k + 1) {
                        if episode_ok(season, episode) {
                            return Some((EpMark { season, episode }, i, end));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn find_nxn(b: &[u8]) -> Option<(EpMark, usize, usize)> {
    let mut i = 0;
    while i < b.len() {
        if boundary(b, i) {
            if let Some((season, j)) = read_num(b, i) {
                if j < b.len() && (b[j] == b'x') {
                    if let Some((episode, end)) = read_num(b, j + 1) {
                        if episode_ok(season, episode) {
                            return Some((EpMark { season, episode }, i, end));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn find_season_phrase(b: &[u8]) -> Option<(EpMark, usize, usize)> {
    let mut i = 0;
    while i < b.len() {
        if boundary(b, i) && starts_with_word(b, i, b"season") {
            let j = skip_seps(b, i + 6);
            if let Some((season, k)) = read_num(b, j) {
                let window = (k + 24).min(b.len());
                let mut p = k;
                while p < window {
                    let word = if starts_with_word(b, p, b"episode") {
                        Some(7)
                    } else if starts_with_word(b, p, b"ep") {
                        Some(2)
                    } else {
                        None
                    };
                    if let Some(wlen) = word {
                        if boundary(b, p) {
                            let mut q = skip_seps(b, p + wlen);
                            if q < b.len() && b[q] == b'.' {
                                q = skip_seps(b, q + 1);
                            }
                            if let Some((episode, end)) = read_num(b, q) {
                                if episode_ok(season, episode) {
                                    return Some((EpMark { season, episode }, i, end));
                                }
                            }
                        }
                    }
                    p += 1;
                }
            }
        }
        i += 1;
    }
    None
}

/// Playlist group titles for films and series are several genres joined with `;`
/// (`Drama;Thriller`, `Comedy;TV Comedy`). Each genre is its own category.
/// A series tag `TV Drama` is the same genre as `Drama`. Live TV groups stay whole.
pub fn genres(kind: Kind, group: &str) -> Vec<String> {
    if kind == Kind::Live {
        let name = group.trim();
        return vec![if name.is_empty() {
            "Other".into()
        } else {
            name.to_string()
        }];
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let raw = group.trim();
    let parts: Vec<&str> = if raw.is_empty() {
        vec!["Other"]
    } else {
        raw.split(';').collect()
    };
    for part in parts {
        let mut name = part.trim();
        if name.is_empty() {
            continue;
        }
        if kind == Kind::Series {
            if let Some(rest) = name
                .strip_prefix("TV ")
                .or_else(|| name.strip_prefix("tv "))
            {
                let rest = rest.trim();
                if !rest.is_empty() {
                    name = rest;
                }
            }
        }
        if seen.insert(name.to_lowercase()) {
            out.push(name.to_string());
        }
    }
    if out.is_empty() {
        out.push("Other".into());
    }
    out
}

#[derive(Default)]
pub struct Library {
    pub channels: Vec<Channel>,
    pub groups: Vec<Group>,
    pub movies: Vec<usize>,
    pub movie_groups: Vec<Group>,
    pub series: Vec<usize>,
    pub series_groups: Vec<Group>,
    pub schedules: Vec<Vec<Program>>,
    pub by_key: HashMap<String, usize>,
    pub live: Vec<usize>,
}

impl Library {
    /// After a guide failed to download: give each channel that has no programmes now the
    /// programmes it had in `old` (the library on screen until this update). The old schedules
    /// are moved, not copied; `old` is about to be dropped. Returns how many channels got one.
    pub fn carry_guides(&mut self, old: &mut Library) -> usize {
        let mut moved: HashMap<usize, usize> = HashMap::new();
        let mut n = 0;
        for c in self.channels.iter_mut().filter(|c| c.sched.is_none()) {
            let Some(oi) = old
                .by_key
                .get(&c.key)
                .and_then(|&i| old.channels.get(i))
                .and_then(|o| o.sched)
            else {
                continue;
            };
            let si = match moved.get(&oi) {
                Some(&si) => si,
                None => {
                    let Some(progs) = old.schedules.get_mut(oi).map(std::mem::take) else {
                        continue;
                    };
                    if progs.is_empty() {
                        continue;
                    }
                    self.schedules.push(progs);
                    let si = self.schedules.len() - 1;
                    moved.insert(oi, si);
                    si
                }
            };
            c.sched = Some(si);
            n += 1;
        }
        n
    }

    pub fn schedule(&self, ch: usize) -> &[Program] {
        match self.channels.get(ch).and_then(|c| c.sched) {
            Some(i) => &self.schedules[i],
            None => &[],
        }
    }

    /// Index of the programme on air at `t`, using binary search.
    pub fn program_at(&self, ch: usize, t: i64) -> Option<&Program> {
        let s = self.schedule(ch);
        let i = s.partition_point(|p| p.stop <= t);
        s.get(i).filter(|p| p.start <= t)
    }

    pub fn upcoming(&self, ch: usize, t: i64, n: usize) -> Vec<&Program> {
        let s = self.schedule(ch);
        let i = s.partition_point(|p| p.stop <= t);
        s[i.min(s.len())..].iter().take(n).collect()
    }

    /// Build groups, VOD lists and the key index after channels are filled.
    pub fn finish(&mut self) {
        self.groups.clear();
        self.movie_groups.clear();
        self.series_groups.clear();
        self.movies.clear();
        self.series.clear();
        self.live.clear();
        self.by_key.clear();
        let mut gi: HashMap<(Kind, String), usize> = HashMap::new();
        for (i, c) in self.channels.iter().enumerate() {
            self.by_key.insert(c.key.clone(), i);
            let list = match c.kind {
                Kind::Live => {
                    self.live.push(i);
                    &mut self.groups
                }
                Kind::Movie => {
                    self.movies.push(i);
                    &mut self.movie_groups
                }
                Kind::Series => {
                    self.series.push(i);
                    &mut self.series_groups
                }
            };
            let names = match c.kind {
                Kind::Live => vec![if c.group.is_empty() {
                    "Other".to_string()
                } else {
                    c.group.clone()
                }],
                kind => genres(kind, &c.group),
            };
            for name in names {
                let idx = *gi.entry((c.kind, name.clone())).or_insert_with(|| {
                    list.push(Group {
                        name,
                        channels: vec![],
                        titles: 0,
                    });
                    list.len() - 1
                });
                list[idx].channels.push(i);
            }
        }
        for g in &mut self.movie_groups {
            g.titles = g.channels.len();
        }
        for g in &mut self.groups {
            g.titles = g.channels.len();
        }
        for g in &mut self.series_groups {
            let mut shows = HashSet::new();
            for &i in &g.channels {
                shows.insert(show_name(&self.channels[i].name));
            }
            g.titles = shows.len();
        }
        sort_genres(&mut self.movie_groups);
        sort_genres(&mut self.series_groups);
    }
}

/// Latest releases first, Other last, the rest A–Z.
fn sort_genres(groups: &mut [Group]) {
    groups.sort_by(|a, b| {
        genre_rank(&a.name)
            .cmp(&genre_rank(&b.name))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn genre_rank(name: &str) -> u8 {
    if name.starts_with("Latest") {
        0
    } else if name == "Other" {
        2
    } else {
        1
    }
}

/// Lower-case alphanumerics only, for loose name matching.
pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub fn hue_of(s: &str) -> f32 {
    let mut h: u32 = 2166136261;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    (h % 360) as f32 / 360.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(name: &str, group: &str, kind: Kind) -> Channel {
        Channel {
            key: name.into(),
            name: name.into(),
            number: 0,
            logo: None,
            group: group.into(),
            url: String::new(),
            tvg_id: String::new(),
            tvg_name: String::new(),
            catchup: None,
            user_agent: None,
            playlist: 1,
            kind,
            hue: 0.0,
            sched: None,
            auto_number: false,
            rating: String::new(),
            runtime_s: 0,
            plot: String::new(),
            ep_title: String::new(),
        }
    }

    #[test]
    fn watch_title_uses_the_episode_name() {
        let mut c = ch("North S01E02", "Drama", Kind::Series);
        assert_eq!(watch_title(&c), "North S01E02");
        c.ep_title = "The Door".into();
        assert_eq!(watch_title(&c), "North · The Door");
    }

    #[test]
    fn genres_split_combined_titles() {
        assert_eq!(
            genres(Kind::Movie, "Drama;Thriller"),
            vec!["Drama".to_string(), "Thriller".to_string()]
        );
        assert_eq!(
            genres(Kind::Series, "Comedy;TV Comedy"),
            vec!["Comedy".to_string()]
        );
        assert_eq!(
            genres(Kind::Series, "Reality;TV Latest Releases"),
            vec!["Reality".to_string(), "Latest Releases".to_string()]
        );
        assert_eq!(
            genres(Kind::Movie, "TV Movie"),
            vec!["TV Movie".to_string()]
        );
        assert_eq!(
            genres(Kind::Live, "News;Sport"),
            vec!["News;Sport".to_string()]
        );
        assert_eq!(genres(Kind::Movie, "  "), vec!["Other".to_string()]);
    }

    #[test]
    fn vod_categories_are_single_genres() {
        let mut lib = Library::default();
        lib.channels
            .push(ch("Harbour", "Drama;Thriller", Kind::Movie));
        lib.channels
            .push(ch("North S01 E01", "Drama;TV Drama", Kind::Series));
        lib.channels
            .push(ch("North S01 E02", "Drama;TV Drama", Kind::Series));
        lib.channels.push(ch(
            "Quiz S01 E01",
            "Reality;TV Latest Releases",
            Kind::Series,
        ));
        lib.channels.push(ch("News", "News;Sport", Kind::Live));
        lib.finish();
        let movies: Vec<_> = lib
            .movie_groups
            .iter()
            .map(|g| (g.name.as_str(), g.titles))
            .collect();
        assert_eq!(movies, vec![("Drama", 1), ("Thriller", 1)]);
        let shows: Vec<_> = lib
            .series_groups
            .iter()
            .map(|g| (g.name.as_str(), g.titles))
            .collect();
        assert_eq!(
            shows,
            vec![("Latest Releases", 1), ("Drama", 1), ("Reality", 1)]
        );
        assert_eq!(
            lib.groups
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>(),
            vec!["News;Sport"]
        );
    }

    #[test]
    fn episode_titles_cover_the_usual_playlist_shapes() {
        assert_eq!(show_name("North S01 E01"), "North");
        assert_eq!(show_name("North S01E02"), "North");
        assert_eq!(show_name("North S1 E2"), "North");
        assert_eq!(show_name("North 1x02"), "North");
        assert_eq!(show_name("North Season 1 Episode 2"), "North");
        assert_eq!(show_name("North Season 1 Ep. 2"), "North");
        assert_eq!(show_name("Show.Name.S01E02.Pilot"), "Show.Name");
        assert_eq!(show_name("Demo 1920x1080"), "Demo 1920x1080");
        let (m, t) = episode_label("The Office S01 E02 Diversity Day");
        assert_eq!((m.season, m.episode, t.as_str()), (1, 2, "Diversity Day"));
        let (m, t) = episode_label("Show.Name.S01E02.Pilot");
        assert_eq!((m.season, m.episode, t.as_str()), (1, 2, "Pilot"));
        let (m, t) = episode_label("Quiz Season 3 Episode 4 The Final");
        assert_eq!((m.season, m.episode, t.as_str()), (3, 4, "The Final"));
        let (m, t) = episode_label("North 2x05");
        assert_eq!((m.season, m.episode), (2, 5));
        assert_eq!(t, "Episode 5");
        assert_eq!(episode_label("A Film").0.season, 0);
        assert_eq!(
            best_episode_title("North S01E02", "North S01E02 The Door", ""),
            "The Door"
        );
        assert_eq!(
            best_episode_title("The Golden Life S01E01", "The Golden Life", ""),
            "Episode 1"
        );
        assert_eq!(
            best_episode_title(
                "The Golden Life S01E01",
                "The Golden Life",
                "The Golden Life"
            ),
            "Episode 1"
        );
        assert_eq!(
            best_episode_title("North S01E02", "North", "The Door"),
            "The Door"
        );
        assert!(!episode_title_known("Episode 2"));
        assert!(episode_title_known("The Door"));
    }

    #[test]
    fn a_failed_guide_keeps_the_old_programmes() {
        let base = crate::m3u::parse("#EXTM3U\n#EXTINF:-1,X\nhttp://h/x.ts\n", 1, 0)
            .channels
            .remove(0);
        let ch = |key: &str, sched: Option<usize>| Channel {
            key: key.into(),
            sched,
            ..base.clone()
        };
        let prog = |t: &str| Program {
            start: 0,
            stop: 1,
            title: t.into(),
            desc: String::new(),
            category: String::new(),
            icon: None,
        };
        let mut old = Library {
            channels: vec![ch("a", Some(0)), ch("b", Some(1)), ch("c", Some(0))],
            schedules: vec![vec![prog("A")], vec![prog("B")]],
            ..Default::default()
        };
        old.finish();
        // New load: "b" got a fresh guide, "a" and "c" (same guide id) lost theirs, "d" never had one.
        let mut new = Library {
            channels: vec![
                ch("a", None),
                ch("b", Some(0)),
                ch("c", None),
                ch("d", None),
            ],
            schedules: vec![vec![prog("B2")]],
            ..Default::default()
        };
        new.finish();
        assert_eq!(new.carry_guides(&mut old), 2);
        assert_eq!(new.schedule(0)[0].title, "A");
        assert_eq!(new.schedule(1)[0].title, "B2");
        assert_eq!(new.channels[0].sched, new.channels[2].sched);
        assert!(new.channels[3].sched.is_none());
        assert_eq!(new.schedules.len(), 2);
    }
}

pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split_whitespace()
        .filter(|w| w.chars().next().map_or(false, |c| c.is_alphanumeric()))
        .collect();
    let mut s: String = words
        .iter()
        .take(2)
        .filter_map(|w| w.chars().next())
        .collect();
    if s.chars().count() < 2 {
        s = name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect();
    }
    s.to_uppercase()
}
