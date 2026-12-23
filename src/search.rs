//! Search matching. A query matches when every word in it is found in the text, in any order.
//! Case, accents and apostrophes are ignored, and other punctuation counts as a space.
//! Each word may also match across word breaks, so "spiderman" finds "Spider-Man".

use crate::app::{App, SearchTitle};
use crate::model::{Kind, episode_label};
use crate::screens::show_name;
use std::collections::HashMap;

/// Longest voice query kept, in characters.
const VOICE_QUERY_MAX: usize = 100;

/// Cleans what the TV's speech service heard before it reaches the search box: control and
/// invisible direction characters go, runs of white space become one space, and the text is cut
/// to 100 characters. None when nothing is left.
pub fn sanitise_voice_query(raw: &str) -> Option<String> {
    let spaced: String = raw
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else if c.is_control()
                || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
            {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let capped: String = joined.chars().take(VOICE_QUERY_MAX).collect();
    let capped = capped.trim_end();
    (!capped.is_empty()).then(|| capped.to_string())
}

/// Most films and shows, channels and programmes shown in each column.
const MAX_TITLES: usize = 80;
const MAX_ROWS: usize = 200;

/// Plain ASCII for the common accented Latin letters. Anything else is returned as None.
fn fold(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĺ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ř' => "r",
        'ś' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ț' => "t",
        'þ' => "th",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// Lowercase, accents folded, apostrophes dropped, other punctuation turned into single spaces.
pub fn search_norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            // Apostrophes join: "Grey's" is "greys".
            '\'' | '’' | '‘' | 'ʼ' | '`' => {}
            // Combining accents left over from decomposed text.
            '\u{300}'..='\u{36f}' => {}
            _ if c.is_ascii_alphanumeric() => out.push(c),
            _ => match fold(c) {
                Some(f) => out.push_str(f),
                None if c.is_alphanumeric() => out.push(c),
                None => {
                    if !out.is_empty() && !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
            },
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// A search query, ready to test against many names.
pub struct Needle {
    words: Vec<String>,
}

impl Needle {
    pub fn new(query: &str) -> Self {
        Needle {
            words: search_norm(query)
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(str::to_string)
                .collect(),
        }
    }

    pub fn matches(&self, text: &str) -> bool {
        if self.words.is_empty() {
            return false;
        }
        let spaced = search_norm(text);
        if self.words.iter().all(|w| spaced.contains(w.as_str())) {
            return true;
        }
        let compact: String = spaced.chars().filter(|c| *c != ' ').collect();
        self.words
            .iter()
            .all(|w| spaced.contains(w.as_str()) || compact.contains(w.as_str()))
    }
}

/// What a search found: films and shows, live channels, and upcoming programmes (channel, index).
#[derive(Default)]
pub struct SearchHits {
    pub titles: Vec<SearchTitle>,
    pub chans: Vec<usize>,
    pub progs: Vec<(usize, usize)>,
}

impl App {
    pub fn search_hits(&self, needle: &Needle) -> SearchHits {
        let mut titles: Vec<SearchTitle> = vec![];
        let mut seen: HashMap<(Kind, String), usize> = HashMap::new();
        for kind in [Kind::Movie, Kind::Series] {
            let list = if kind == Kind::Movie {
                &self.lib.movies
            } else {
                &self.lib.series
            };
            for &i in list {
                let name = &self.lib.channels[i].name;
                let show = if kind == Kind::Series {
                    show_name(name)
                } else {
                    name.clone()
                };
                let (_, episode) = episode_label(name);
                let show_hit = needle.matches(&show);
                let episode_hit = needle.matches(&episode);
                if !show_hit && !episode_hit && !needle.matches(name) {
                    continue;
                }
                let matched_episode = kind == Kind::Series && !show_hit && episode_hit;
                match seen.get(&(kind, show.clone())) {
                    Some(&k) => {
                        titles[k].ids.push(i);
                        if titles[k].blurb.is_empty() && matched_episode {
                            titles[k].blurb = episode.clone();
                        }
                    }
                    None => {
                        if titles.len() >= MAX_TITLES {
                            continue;
                        }
                        seen.insert((kind, show.clone()), titles.len());
                        titles.push(SearchTitle {
                            kind,
                            title: show,
                            ids: vec![i],
                            blurb: if matched_episode {
                                episode
                            } else {
                                String::new()
                            },
                        });
                    }
                }
            }
        }
        // Channels the user hid, or whose group they hid, stay out of search like the other lists.
        let live: Vec<usize> = self
            .lib
            .live
            .iter()
            .copied()
            .filter(|&i| !self.hidden_channel(&self.lib.channels[i]))
            .collect();
        let chans: Vec<usize> = live
            .iter()
            .copied()
            .filter(|&i| needle.matches(&self.lib.channels[i].name))
            .take(MAX_ROWS)
            .collect();
        let mut progs = vec![];
        'outer: for &ci in &live {
            let s = self.lib.schedule(ci);
            let from = s.partition_point(|p| p.stop <= self.now);
            for (k, pg) in s.iter().enumerate().skip(from) {
                if needle.matches(&pg.title) {
                    progs.push((ci, k));
                    if progs.len() >= MAX_ROWS {
                        break 'outer;
                    }
                }
            }
        }
        progs.sort_by_key(|(ci, k)| self.lib.schedule(*ci)[*k].start);
        SearchHits {
            titles,
            chans,
            progs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Needle, sanitise_voice_query, search_norm};
    use crate::app::App;
    use crate::model::Program;
    use crate::nav::OskTarget;
    use eframe::egui;

    fn hit(query: &str, text: &str) -> bool {
        Needle::new(query).matches(text)
    }

    #[test]
    fn names_match_without_case_accents_or_punctuation() {
        assert!(hit("greys anatomy", "Grey's Anatomy"));
        assert!(hit("grey’s anatomy", "Greys Anatomy"));
        assert!(hit("amelie", "Amélie"));
        assert!(hit("AMÉLIE", "amelie"));
        assert!(hit("spiderman", "Spider-Man"));
        assert!(hit("spider man", "Spider-Man"));
        assert!(hit("spider-man", "Spiderman"));
        assert!(hit("911", "9-1-1"));
        assert!(hit("strasse", "Straße"));
        assert!(hit("coeur", "Cœur"));
        assert!(hit("nino", "Niño"));
        // Accents typed as a base letter plus a combining mark fold too.
        assert!(hit("amelie", "Ame\u{301}lie"));
    }

    #[test]
    fn every_word_must_match_in_any_order() {
        assert!(hit("game thrones", "Game of Thrones"));
        assert!(hit("thrones game", "Game of Thrones"));
        assert!(!hit("game thrones", "Game of Crowns"));
        assert!(!hit("greys house", "Grey's Anatomy"));
    }

    #[test]
    fn a_query_with_no_letters_or_digits_matches_nothing() {
        assert!(!hit("", "Anything"));
        assert!(!hit("  ", "Anything"));
        assert!(!hit("-- !", "Anything -- !"));
    }

    #[test]
    fn norm_drops_apostrophes_and_spaces_out_other_punctuation() {
        assert_eq!(search_norm("Grey's Anatomy"), "greys anatomy");
        assert_eq!(
            search_norm("  Spider-Man: Far From Home. "),
            "spider man far from home"
        );
        assert_eq!(search_norm("Ça va?"), "ca va");
    }

    fn app_with(text: &str) -> App {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Some("unused.png".into()));
        app.lib.channels = crate::m3u::parse(text, 1, 0).channels;
        app.lib.finish();
        app
    }

    fn programme(start: i64, title: &str) -> Program {
        Program {
            start,
            stop: start + 1800,
            title: title.into(),
            desc: String::new(),
            category: String::new(),
            icon: None,
        }
    }

    fn lists() -> App {
        let mut app = app_with(
            "#EXTM3U\n\
             #EXTINF:-1 group-title=\"News\",Spider-Man Channel\nhttp://a/1.ts\n\
             #EXTINF:-1 group-title=\"News\",Hidden Spider Channel\nhttp://a/2.ts\n\
             #EXTINF:-1 group-title=\"Kids\",Spider Kids\nhttp://a/3.ts\n\
             #EXTINF:-1 group-title=\"VOD\",Amélie\nhttp://a/movie/4.mp4\n\
             #EXTINF:-1 group-title=\"VOD\",Grey's Anatomy S01E01 Pilot\nhttp://a/series/5.mp4\n\
             #EXTINF:-1 group-title=\"VOD\",Grey's Anatomy S01E02 The First Cut\nhttp://a/series/6.mp4\n",
        );
        app.now = 1000;
        for ci in [0, 1, 2] {
            let s = app.lib.schedules.len();
            app.lib.schedules.push(vec![
                programme(-2000, "Spider-Man (ended)"),
                programme(2000, "Spider-Man"),
            ]);
            app.lib.channels[ci].sched = Some(s);
        }
        app
    }

    #[test]
    fn search_finds_loosely_typed_films_shows_channels_and_programmes() {
        let app = lists();
        let h = app.search_hits(&Needle::new("amelie"));
        assert_eq!(h.titles.len(), 1);
        assert_eq!(h.titles[0].title, "Amélie");

        let h = app.search_hits(&Needle::new("greys anatomy"));
        assert_eq!(h.titles.len(), 1);
        assert_eq!(h.titles[0].title, "Grey's Anatomy");
        assert_eq!(h.titles[0].ids.len(), 2);

        let h = app.search_hits(&Needle::new("first cut"));
        assert_eq!(h.titles[0].blurb, "The First Cut");

        let h = app.search_hits(&Needle::new("spiderman"));
        assert_eq!(h.chans, [0]);
        // Programmes that have ended are left out.
        assert_eq!(h.progs.len(), 3);
        assert!(
            h.progs
                .iter()
                .all(|&(ci, k)| app.lib.schedule(ci)[k].start == 2000)
        );
    }

    #[test]
    fn hidden_channels_and_hidden_groups_stay_out_of_search() {
        let mut app = lists();
        let key = app.lib.channels[1].key.clone();
        app.s.hidden.push(key);
        app.s.hidden_groups.push("Kids".into());
        app.sync_sets();
        let h = app.search_hits(&Needle::new("spider"));
        assert_eq!(h.chans, [0]);
        assert_eq!(h.progs.len(), 1);
        assert_eq!(h.progs[0].0, 0);
    }

    #[test]
    fn a_blocked_channel_is_still_found_and_stays_behind_its_pin() {
        let mut app = lists();
        app.s.settings.pin = "4321".into();
        let key = app.lib.channels[0].key.clone();
        app.s.blocked.push(key);
        app.sync_sets();
        let h = app.search_hits(&Needle::new("spiderman"));
        assert_eq!(h.chans, [0]);
        assert!(app.is_blocked(0, 1.0));
    }

    #[test]
    fn voice_text_is_cleaned_before_it_reaches_the_search_box() {
        let clean = |s: &str| sanitise_voice_query(s);
        assert_eq!(clean("greys anatomy").as_deref(), Some("greys anatomy"));
        assert_eq!(
            clean("  Grey's   Anatomy \n").as_deref(),
            Some("Grey's Anatomy")
        );
        // New lines and tabs are word breaks. Other control characters are dropped.
        assert_eq!(
            clean("game\r\nof\tthrones").as_deref(),
            Some("game of thrones")
        );
        assert_eq!(clean("ame\0lie\x1b[31m").as_deref(), Some("amelie[31m"));
        assert_eq!(clean("a \u{7f}\u{85} b").as_deref(), Some("a b"));
        assert_eq!(clean("\u{202E}evil\u{200B}").as_deref(), Some("evil"));
        assert_eq!(clean("Amélie").as_deref(), Some("Amélie"));
        for empty in ["", "   ", "\n\t\r", "\0\x1b", "\u{200B}"] {
            assert_eq!(clean(empty), None, "{empty:?}");
        }
    }

    #[test]
    fn voice_text_is_cut_to_100_characters_on_a_character_boundary() {
        let long = "a".repeat(250);
        assert_eq!(sanitise_voice_query(&long).unwrap().chars().count(), 100);
        let accents = "é".repeat(150);
        let cut = sanitise_voice_query(&accents).unwrap();
        assert_eq!(cut.chars().count(), 100);
        assert_eq!(cut.len(), 200);
        let emoji = "😀".repeat(120);
        assert_eq!(sanitise_voice_query(&emoji).unwrap().chars().count(), 100);
        // A cut that lands on a space leaves no trailing space.
        let spaced = format!("{} {}", "b".repeat(99), "c".repeat(10));
        assert_eq!(sanitise_voice_query(&spaced).unwrap(), "b".repeat(99));
    }

    #[test]
    fn a_voice_result_fills_the_search_box_and_runs_the_search() {
        for (said, found) in [
            ("greys anatomy", "Grey's Anatomy"),
            ("Grey's Anatomy\n", "Grey's Anatomy"),
            ("amelie", "Amélie"),
        ] {
            let mut app = lists();
            app.query = "old".into();
            app.open_osk(OskTarget::Query);
            app.voice_result(said);
            assert!(app.osk.is_none(), "the keyboard closes, as with Done");
            assert_eq!(app.query, said.trim());
            assert!(app.nav.search_focus, "focus lands on the first result");
            let h = app.search_hits(&Needle::new(&app.query));
            assert_eq!(h.titles.len(), 1, "{said:?}");
            assert_eq!(h.titles[0].title, found);
        }
    }

    #[test]
    fn a_voice_result_replaces_what_was_typed_and_is_cleaned() {
        let mut app = lists();
        app.open_osk(OskTarget::Query);
        app.osk_press("x");
        app.voice_result("  spider\u{0}man\n");
        assert_eq!(app.query, "spiderman");
    }

    #[test]
    fn a_stale_or_empty_voice_result_changes_nothing() {
        // The keyboard was closed before the answer came back.
        let mut app = lists();
        app.query = "kept".into();
        app.voice_result("amelie");
        assert!(app.osk.is_none());
        assert_eq!(app.query, "kept");

        // The keyboard is open for something else, such as a playlist address.
        app.open_osk(OskTarget::PlLoc);
        app.voice_result("amelie");
        assert_eq!(app.osk.as_ref().unwrap().text, "");
        assert_eq!(app.query, "kept");

        // Cancelled, or nothing usable heard: the search keyboard stays open as it was.
        app.osk = None;
        app.open_osk(OskTarget::Query);
        for nothing in ["", "  \n", "\0"] {
            app.voice_result(nothing);
            assert!(app.osk.is_some());
            assert_eq!(app.query, "kept");
        }
    }
}
