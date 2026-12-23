//! Free ratings from Wikidata, for films and shows the provider gives no rating for.
//! Wikidata records review scores (IMDb, Metacritic, Rotten Tomatoes) for many titles and
//! needs no account or key. Titles are looked up in small batches, only as they come on screen.

use serde_json::Value;
use std::time::Duration;

const ENDPOINT: &str = "https://query.wikidata.org/sparql";
/// Wikimedia asks automated clients to name themselves.
const AGENT: &str = "LumenTV/2 (https://github.com/MrMooreUK/lumen-tv)";
/// Titles per request: keeps each query quick on the public endpoint.
pub const BATCH: usize = 25;

const IMDB: &str = "Q37312";
const METACRITIC: &str = "Q150248";
const ROTTEN_TOMATOES: &str = "Q105584";

/// A title to look up: its name as listed and the year, if the listing gives one.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub title: String,
    pub year: Option<u16>,
}

/// Splits a playlist name such as "EN - Inception (2010) [4K]" into "Inception" and 2010.
pub fn title_year(name: &str) -> Want {
    let mut s = name.trim().to_string();
    // Language or quality prefixes: "EN - ", "4K| ", "NF: ".
    if let Some((head, rest)) = s.split_once([' ', '|', ':', '-']).filter(|(h, _)| {
        (2..=4).contains(&h.len())
            && h.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    }) {
        let rest = rest.trim_start_matches([' ', '|', ':', '-']).trim();
        if !rest.is_empty() && head.len() < s.len() {
            s = rest.to_string();
        }
    }
    // Bracketed tags anywhere: "[4K]", "[MULTI]".
    while let (Some(a), Some(b)) = (s.find('['), s.find(']')) {
        if b < a {
            break;
        }
        s.replace_range(a..=b, " ");
    }
    let mut year = None;
    let words: Vec<&str> = s.split_whitespace().collect();
    let mut keep = words.len();
    if let Some(last) = words.last() {
        let y = last.trim_matches(|c| c == '(' || c == ')');
        if y.len() == 4 {
            if let Ok(n) = y.parse::<u16>() {
                if (1900..=2100).contains(&n) && words.len() > 1 {
                    year = Some(n);
                    keep -= 1;
                }
            }
        }
    }
    let title = words[..keep]
        .join(" ")
        .trim_end_matches([' ', '-', ':', '|'])
        .to_string();
    Want { title, year }
}

fn literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' | '\r' | '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One SPARQL query for the whole batch: items whose English label is the title, released
/// within a year of the listed one, with a review score from one of the three sources.
pub fn query(wants: &[Want]) -> String {
    let rows: Vec<String> = wants
        .iter()
        .enumerate()
        .map(|(i, w)| {
            format!(
                "({i} {}@en {})",
                literal(&w.title),
                w.year.map_or("UNDEF".to_string(), |y| y.to_string())
            )
        })
        .collect();
    format!(
        "SELECT ?i ?item ?score ?by WHERE {{ VALUES (?i ?q ?y) {{ {} }} ?item rdfs:label ?q . \
         VALUES ?by {{ wd:{IMDB} wd:{METACRITIC} wd:{ROTTEN_TOMATOES} }} \
         ?item p:P444 ?st . ?st ps:P444 ?score ; pq:P447 ?by . \
         OPTIONAL {{ ?item wdt:P577 ?d }} OPTIONAL {{ ?item wdt:P580 ?s }} \
         FILTER(!BOUND(?y) || (BOUND(?d) && ABS(YEAR(?d) - ?y) <= 1) || (BOUND(?s) && ABS(YEAR(?s) - ?y) <= 1)) }}",
        rows.join(" ")
    )
}

/// A score as a mark out of ten: "7.8/10" → 7.8, "74/100" → 7.4, "93%" → 9.3.
fn out_of_ten(raw: &str, by: &str) -> Option<f64> {
    let s = raw.trim();
    let n = if let Some((a, b)) = s.split_once('/') {
        let a: f64 = a.trim().parse().ok()?;
        let b: f64 = b.trim().parse().ok()?;
        (b > 0.0).then(|| a / b * 10.0)?
    } else if let Some(p) = s.strip_suffix('%') {
        p.trim().parse::<f64>().ok()? / 10.0
    } else {
        let n: f64 = s.parse().ok()?;
        if by == METACRITIC || n > 10.0 {
            n / 10.0
        } else {
            n
        }
    };
    (n > 0.0 && n <= 10.0).then_some(n)
}

/// The rating for each want, by position, as text out of ten ("7.4"). A title that matched
/// more than one item (two films of the same name and no year) is left unrated.
pub fn ratings_from(v: &Value, n: usize) -> Vec<Option<String>> {
    // Per want: item id → best (source rank, score). IMDb first, then Metacritic, then RT.
    let mut found: Vec<std::collections::HashMap<String, (u8, f64)>> = vec![Default::default(); n];
    let rows = v
        .pointer("/results/bindings")
        .and_then(|b| b.as_array())
        .cloned()
        .unwrap_or_default();
    for row in rows {
        let get = |k: &str| {
            row.pointer(&format!("/{k}/value"))
                .and_then(|x| x.as_str())
                .map(str::to_string)
        };
        let (Some(i), Some(item), Some(score), Some(by)) =
            (get("i"), get("item"), get("score"), get("by"))
        else {
            continue;
        };
        let Ok(i) = i.parse::<usize>() else { continue };
        let by = by.rsplit('/').next().unwrap_or_default().to_string();
        let rank = match by.as_str() {
            IMDB => 0,
            METACRITIC => 1,
            _ => 2,
        };
        let Some(score) = out_of_ten(&score, &by) else {
            continue;
        };
        if let Some(slot) = found.get_mut(i) {
            let e = slot.entry(item).or_insert((rank, score));
            if rank < e.0 {
                *e = (rank, score);
            }
        }
    }
    found
        .into_iter()
        .map(|items| {
            if items.len() != 1 {
                return None;
            }
            let (_, score) = items.into_values().next()?;
            Some(format!("{:.1}", (score * 10.0).round() / 10.0))
        })
        .collect()
}

/// Looks the batch up. Errors (no network, endpoint busy) give no ratings.
pub fn lookup(wants: &[Want]) -> Result<Vec<Option<String>>, String> {
    if wants.is_empty() {
        return Ok(Vec::new());
    }
    let resp = ureq::get(ENDPOINT)
        .query("query", query(wants))
        .query("format", "json")
        .header("User-Agent", AGENT)
        .header("Accept", "application/sparql-results+json")
        .config()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .call()
        .map_err(|e| e.to_string())?;
    let bytes = resp
        .into_body()
        .with_config()
        .limit(4 << 20)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    Ok(ratings_from(&v, wants.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_split_into_title_and_year() {
        assert_eq!(
            title_year("Inception (2010)"),
            Want {
                title: "Inception".into(),
                year: Some(2010)
            }
        );
        assert_eq!(
            title_year("Cek Khodam 2026"),
            Want {
                title: "Cek Khodam".into(),
                year: Some(2026)
            }
        );
        assert_eq!(
            title_year("EN - The Matrix [4K] 1999"),
            Want {
                title: "The Matrix".into(),
                year: Some(1999)
            }
        );
        assert_eq!(
            title_year("2012"),
            Want {
                title: "2012".into(),
                year: None
            }
        );
        assert_eq!(
            title_year("Sketch"),
            Want {
                title: "Sketch".into(),
                year: None
            }
        );
    }

    #[test]
    fn scores_become_marks_out_of_ten_preferring_imdb() {
        let v = serde_json::json!({"results": {"bindings": [
            {"i": {"value": "0"}, "item": {"value": "http://www.wikidata.org/entity/Q25188"}, "score": {"value": "87%"}, "by": {"value": "http://www.wikidata.org/entity/Q105584"}},
            {"i": {"value": "0"}, "item": {"value": "http://www.wikidata.org/entity/Q25188"}, "score": {"value": "8.8/10"}, "by": {"value": "http://www.wikidata.org/entity/Q37312"}},
            {"i": {"value": "1"}, "item": {"value": "http://www.wikidata.org/entity/Q1"}, "score": {"value": "74/100"}, "by": {"value": "http://www.wikidata.org/entity/Q150248"}},
            {"i": {"value": "2"}, "item": {"value": "http://www.wikidata.org/entity/Q2"}, "score": {"value": "60/100"}, "by": {"value": "http://www.wikidata.org/entity/Q150248"}},
            {"i": {"value": "2"}, "item": {"value": "http://www.wikidata.org/entity/Q3"}, "score": {"value": "70/100"}, "by": {"value": "http://www.wikidata.org/entity/Q150248"}}
        ]}});
        assert_eq!(
            ratings_from(&v, 4),
            vec![Some("8.8".into()), Some("7.4".into()), None, None]
        );
    }

    #[test]
    fn query_escapes_titles() {
        let q = query(&[Want {
            title: "Say \"Hi\"".into(),
            year: None,
        }]);
        assert!(q.contains(r#"(0 "Say \"Hi\""@en UNDEF)"#), "{q}");
    }
}
