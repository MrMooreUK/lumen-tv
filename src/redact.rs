//! Hides logins in error text and logs. Error messages and stream links can carry the
//! provider login (`user:pass@host`, `?username=..&password=..`, `/live/USER/PASS/1.ts`),
//! and those texts end up on screen, in the saved recordings list and in logcat.

/// Query keys whose value is a secret.
const SECRET_KEYS: [&str; 7] = [
    "username",
    "password",
    "user",
    "pass",
    "token",
    "access_token",
    "mac",
];
/// Path words after which Xtream puts `USER/PASS` (`/live/U/P/1.ts`, `/timeshift/U/P/60/..`).
const LOGIN_PATHS: [&str; 4] = ["live", "movie", "series", "timeshift"];

/// Hides the login in every link (`scheme://...`) inside `msg`, leaving other text as it is.
/// Error shown when the TV refuses an update step. The exception text is redacted first.
pub fn refused_step(text: &str) -> String {
    format!("The TV refused this step ({}).", redact_urls(text))
}

pub fn redact_urls(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(at) = rest.find("://") {
        // The scheme is the letters just before "://".
        let start = rest[..at]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
            .map_or(0, |i| i + 1);
        let scheme_ok = start < at && rest.as_bytes()[start].is_ascii_alphabetic();
        let tail = &rest[at + 3..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')'))
            .unwrap_or(tail.len());
        if scheme_ok {
            out.push_str(&rest[..start]);
            out.push_str(&rest[start..at + 3]);
            out.push_str(&redact_link(&tail[..end]));
        } else {
            out.push_str(&rest[..at + 3 + end]);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// One link without its `scheme://`: host part, path, query and fragment.
fn redact_link(after: &str) -> String {
    let (rest, frag) = match after.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (after, None),
    };
    let (before_q, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    // Percent-encoded separators are read as the separators they stand for
    // (`/live%2FUSER%2FPASS`, `?password%3DSECRET`), so an encoded login is hidden too.
    let before_q = decode_separators(before_q);
    let before_q = before_q.as_str();
    let query = query.map(decode_separators);
    let frag = frag.map(decode_separators);
    let (auth, path) = match before_q.split_once('/') {
        Some((a, p)) => (a, Some(p)),
        None => (before_q, None),
    };
    // user:pass@host -> host
    let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let mut s = host.to_string();
    if let Some(path) = path {
        s.push('/');
        let segs: Vec<&str> = path.split('/').collect();
        // USER and PASS after the login word, even when nothing follows (`/live/USER/PASS`).
        // The login word is matched without regard to case (`/Live/...`).
        let at = segs.iter().enumerate().position(|(i, g)| {
            LOGIN_PATHS.contains(&g.to_ascii_lowercase().as_str())
                && i + 1 < segs.len()
                && !segs[i + 1].is_empty()
        });
        // With a PASS segment after it, both are hidden. With only USER and nothing more, that
        // one segment is hidden unless it looks like a file (`/live/1.ts` stays readable).
        let pair = |a: usize| segs.get(a + 2).is_some_and(|p| !p.is_empty());
        for (i, g) in segs.iter().enumerate() {
            if i > 0 {
                s.push('/');
            }
            let hide = match at {
                Some(a) if i == a + 1 => pair(a) || !g.contains('.'),
                Some(a) if i == a + 2 => pair(a),
                _ => false,
            };
            if hide {
                s.push_str("***");
            } else {
                s.push_str(g);
            }
        }
    }
    if let Some(q) = query {
        s.push('?');
        s.push_str(&redact_params(&q));
    }
    if let Some(f) = frag {
        s.push('#');
        s.push_str(&redact_params(&f));
    }
    s
}

/// Turns `%2F` into `/` and `%3D` into `=`, in either hex case. Other escapes are left alone.
fn decode_separators(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        // Read the two digits as bytes: slicing the string at i + 1..i + 3 panics when a
        // percent sign is followed by part of a multibyte character (for example "%aé").
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let rep = match (b[i + 1].to_ascii_lowercase(), b[i + 2].to_ascii_lowercase()) {
                (b'2', b'f') => Some('/'),
                (b'3', b'd') => Some('='),
                _ => None,
            };
            if let Some(c) = rep {
                out.push(c);
                i += 3;
                continue;
            }
        }
        // Copy one whole character, so multibyte text is kept.
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_params(q: &str) -> String {
    q.split('&')
        .map(|p| match p.split_once('=') {
            // A fragment can start with a path-like slash: `#/password=SECRET`.
            Some((k, _))
                if SECRET_KEYS
                    .contains(&k.trim_start_matches('/').to_ascii_lowercase().as_str()) =>
            {
                format!("{k}=***")
            }
            _ => p.to_string(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::redact_urls;

    #[test]
    fn hides_logins_in_links() {
        let cases = [
            (
                "bad uri: http://h:80/get.php?username=FAKEU&password=FAKEP&type=m3u_plus is missing host",
                "bad uri: http://h:80/get.php?username=***&password=***&type=m3u_plus is missing host",
            ),
            (
                "io: x https://u:pw@host.tld/list.m3u?token=abc",
                "io: x https://host.tld/list.m3u?token=***",
            ),
            (
                "see http://h/live/FAKEU/FAKEP/123.ts)",
                "see http://h/live/***/***/123.ts)",
            ),
            (
                "http: invalid format at http://h/get.php?password=FAKEP",
                "http: invalid format at http://h/get.php?password=***",
            ),
            (
                "http://h/movie/FAKEU/FAKEP/9.mp4",
                "http://h/movie/***/***/9.mp4",
            ),
            (
                "http://h/base/series/FAKEU/FAKEP/5.mkv?x=1",
                "http://h/base/series/***/***/5.mkv?x=1",
            ),
            (
                "http://h/timeshift/FAKEU/FAKEP/60/2026-12-02:10-00/42.ts",
                "http://h/timeshift/***/***/60/2026-12-02:10-00/42.ts",
            ),
            (
                "portal http://h/c/?mac=00:1A:79:00:00:01&type=stb",
                "portal http://h/c/?mac=***&type=stb",
            ),
            (
                "http://h/get.php?Username=FAKEU&PASSWORD=FAKEP",
                "http://h/get.php?Username=***&PASSWORD=***",
            ),
            (
                "http://h/Live/FAKEU/FAKEP/123.ts",
                "http://h/Live/***/***/123.ts",
            ),
            (
                "http://h/MOVIE/FAKEU/FAKEP/9.mp4",
                "http://h/MOVIE/***/***/9.mp4",
            ),
            (
                "http://h/Series/FAKEU/FAKEP/5.mkv",
                "http://h/Series/***/***/5.mkv",
            ),
            (
                "http://h/TIMESHIFT/FAKEU/FAKEP/60/x.ts",
                "http://h/TIMESHIFT/***/***/60/x.ts",
            ),
            ("http://h/live/FAKEU/FAKEP", "http://h/live/***/***"),
            ("http://h/live/FAKEU/FAKEP/", "http://h/live/***/***/"),
            (
                "http://h/list.m3u#password=FAKEP",
                "http://h/list.m3u#password=***",
            ),
            (
                "http://h/get.php?type=m3u#username=FAKEU&password=FAKEP",
                "http://h/get.php?type=m3u#username=***&password=***",
            ),
        ];
        for (input, want) in cases {
            let got = redact_urls(input);
            assert_eq!(got, want);
            assert!(!got.contains("FAKE"), "{got}");
        }
    }

    #[test]
    fn leaves_other_text_and_plain_links_alone() {
        for t in [
            "no url here",
            "http status: 404",
            "io: Connection refused (os error 111)",
            "http://host.tld",
            "http://host.tld/",
            "https://h/list.m3u?type=m3u_plus",
            "",
            "://",
            "x:// y",
        ] {
            assert_eq!(redact_urls(t), t, "{t}");
        }
        // Several links, and text with multibyte characters around them.
        assert_eq!(
            redact_urls("\u{e9}\u{1F4FA} http://a/get.php?pass=X then rtsp://u:p@b/s \u{e9}"),
            "\u{e9}\u{1F4FA} http://a/get.php?pass=*** then rtsp://b/s \u{e9}"
        );
        // A short Xtream-looking path is not mangled (no USER/PASS pair).
        assert_eq!(redact_urls("http://h/live/1.ts"), "http://h/live/1.ts");
        assert_eq!(redact_urls("http://h/Live/1.ts"), "http://h/Live/1.ts");
        assert_eq!(
            redact_urls("http://h/list.m3u#type=m3u_plus"),
            "http://h/list.m3u#type=m3u_plus"
        );
    }

    #[test]
    fn hides_encoded_fragment_and_short_path_logins() {
        let cases = [
            (
                "http://h/live%2FFAKEU%2FFAKEP%2F1.ts",
                "http://h/live/***/***/1.ts",
            ),
            ("http://h/live%2fFAKEU%2fFAKEP", "http://h/live/***/***"),
            (
                "http://h/get.php?password%3DFAKEP&type=m3u",
                "http://h/get.php?password=***&type=m3u",
            ),
            (
                "http://h/get.php?username%3dFAKEU",
                "http://h/get.php?username=***",
            ),
            (
                "http://h/list.m3u#/password=FAKEP",
                "http://h/list.m3u#/password=***",
            ),
            (
                "http://h/list.m3u#/username=FAKEU&x=1",
                "http://h/list.m3u#/username=***&x=1",
            ),
            (
                "http://h/get.php?access_token=FAKET&type=m3u",
                "http://h/get.php?access_token=***&type=m3u",
            ),
            (
                "http://h/get.php?Access_Token=FAKET",
                "http://h/get.php?Access_Token=***",
            ),
            ("http://h/live/FAKEU", "http://h/live/***"),
            ("http://h/Live/FAKEU", "http://h/Live/***"),
            ("http://h/movie/FAKEU", "http://h/movie/***"),
        ];
        for (input, want) in cases {
            let got = redact_urls(input);
            assert_eq!(got, want);
            assert!(!got.contains("FAKE"), "{got}");
        }
        // Still left alone: a file straight after the login word, and unrelated escapes.
        assert_eq!(redact_urls("http://h/live/1.ts"), "http://h/live/1.ts");
        assert_eq!(
            redact_urls("http://h/live/1.ts?x=a%20b"),
            "http://h/live/1.ts?x=a%20b"
        );
        assert_eq!(
            redact_urls("caf\u{e9} http://h/a%2"),
            "caf\u{e9} http://h/a%2"
        );
    }

    #[test]
    fn a_percent_before_a_multibyte_character_does_not_panic() {
        // Used to panic ("byte index is not a char boundary") while hiding an encoded login.
        assert_eq!(
            super::redact_urls("bad http://h/%a\u{e9}"),
            "bad http://h/%a\u{e9}"
        );
        assert_eq!(
            super::redact_urls("bad http://h/%\u{20ac}?x=1"),
            "bad http://h/%\u{20ac}?x=1"
        );
        assert_eq!(
            super::redact_urls("http://h/live/FAKEU/FAKEP/%\u{20ac}"),
            "http://h/live/***/***/%\u{20ac}"
        );
    }

    #[test]
    fn the_tv_refused_message_hides_logins() {
        use super::refused_step;
        let s = refused_step("install failed: https://u:FAKEP@h/LumenTV.apk?token=SECRET");
        assert_eq!(
            s,
            "The TV refused this step (install failed: https://h/LumenTV.apk?token=***)."
        );
        assert!(!s.contains("FAKE") && !s.contains("SECRET"));
        assert_eq!(
            refused_step("nothing to hide"),
            "The TV refused this step (nothing to hide)."
        );
    }
}
