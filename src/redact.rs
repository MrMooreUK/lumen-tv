//! Hides logins in error text and logs. Error messages and stream links can carry the
//! provider login (`user:pass@host`, `?username=..&password=..`, `/live/USER/PASS/1.ts`),
//! and those texts end up on screen, in the saved recordings list and in logcat.

/// Query keys whose value is a secret.
const SECRET_KEYS: [&str; 6] = ["username", "password", "user", "pass", "token", "mac"];
/// Path words after which Xtream puts `USER/PASS` (`/live/U/P/1.ts`, `/timeshift/U/P/60/..`).
const LOGIN_PATHS: [&str; 4] = ["live", "movie", "series", "timeshift"];

/// Hides the login in every link (`scheme://...`) inside `msg`, leaving other text as it is.
pub fn redact_urls(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(at) = rest.find("://") {
        // The scheme is the letters just before "://".
        let start = rest[..at].rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))).map_or(0, |i| i + 1);
        let scheme_ok = start < at && rest.as_bytes()[start].is_ascii_alphabetic();
        let tail = &rest[at + 3..];
        let end = tail.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')')).unwrap_or(tail.len());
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

/// One link without its `scheme://`: host part, path and query.
fn redact_link(after: &str) -> String {
    let (before_q, query) = match after.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (after, None),
    };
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
        // The first login word that still has USER, PASS and a file after it.
        let at = segs.iter().enumerate().position(|(i, g)| LOGIN_PATHS.contains(g) && i + 3 < segs.len());
        for (i, g) in segs.iter().enumerate() {
            if i > 0 {
                s.push('/');
            }
            match at {
                Some(a) if i == a + 1 || i == a + 2 => s.push_str("***"),
                _ => s.push_str(g),
            }
        }
    }
    if let Some(q) = query {
        s.push('?');
        let parts: Vec<String> = q
            .split('&')
            .map(|p| match p.split_once('=') {
                Some((k, _)) if SECRET_KEYS.contains(&k.to_ascii_lowercase().as_str()) => format!("{k}=***"),
                _ => p.to_string(),
            })
            .collect();
        s.push_str(&parts.join("&"));
    }
    s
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
            ("io: x https://u:pw@host.tld/list.m3u?token=abc", "io: x https://host.tld/list.m3u?token=***"),
            ("see http://h/live/FAKEU/FAKEP/123.ts)", "see http://h/live/***/***/123.ts)"),
            ("http: invalid format at http://h/get.php?password=FAKEP", "http: invalid format at http://h/get.php?password=***"),
            ("http://h/movie/FAKEU/FAKEP/9.mp4", "http://h/movie/***/***/9.mp4"),
            ("http://h/base/series/FAKEU/FAKEP/5.mkv?x=1", "http://h/base/series/***/***/5.mkv?x=1"),
            ("http://h/timeshift/FAKEU/FAKEP/60/2026-12-02:10-00/42.ts", "http://h/timeshift/***/***/60/2026-12-02:10-00/42.ts"),
            ("portal http://h/c/?mac=00:1A:79:00:00:01&type=stb", "portal http://h/c/?mac=***&type=stb"),
            ("http://h/get.php?Username=FAKEU&PASSWORD=FAKEP", "http://h/get.php?Username=***&PASSWORD=***"),
        ];
        for (input, want) in cases {
            let got = redact_urls(input);
            assert_eq!(got, want);
            assert!(!got.contains("FAKE"), "{got}");
        }
    }

    #[test]
    fn leaves_other_text_and_plain_links_alone() {
        for t in ["no url here", "http status: 404", "io: Connection refused (os error 111)", "http://host.tld", "http://host.tld/", "https://h/list.m3u?type=m3u_plus", "", "://", "x:// y"] {
            assert_eq!(redact_urls(t), t, "{t}");
        }
        // Several links, and text with multibyte characters around them.
        assert_eq!(
            redact_urls("\u{e9}\u{1F4FA} http://a/get.php?pass=X then rtsp://u:p@b/s \u{e9}"),
            "\u{e9}\u{1F4FA} http://a/get.php?pass=*** then rtsp://b/s \u{e9}"
        );
        // A short Xtream-looking path is not mangled.
        assert_eq!(redact_urls("http://h/live/1.ts"), "http://h/live/1.ts");
    }
}
