//! Core data: channels, programmes, the loaded library.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
    /// Index into `Library::schedules`.
    pub sched: Option<usize>,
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
            let name = if c.group.is_empty() { "Other".to_string() } else { c.group.clone() };
            let idx = *gi.entry((c.kind, name.clone())).or_insert_with(|| {
                list.push(Group { name, channels: vec![] });
                list.len() - 1
            });
            list[idx].channels.push(i);
        }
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

pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| w.chars().next().map_or(false, |c| c.is_alphanumeric())).collect();
    let mut s: String = words.iter().take(2).filter_map(|w| w.chars().next()).collect();
    if s.chars().count() < 2 {
        s = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
    }
    s.to_uppercase()
}
