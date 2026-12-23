//! Connection test (Settings → Player → Test connection). Downloads from Cloudflare's public
//! speed-test server on four connections for 10 seconds, then times how long the user's own
//! provider takes to answer. The verdict is written as what the user will see: "HD plays
//! smoothly", "4K may pause to buffer".
//!
//! Nothing about the user is sent: the download link carries only a byte count, and the provider
//! is asked for its front page (no login).

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const SERVER: &str = "speed.cloudflare.com";
const DOWN_URL: &str = "https://speed.cloudflare.com/__down?bytes=50000000";
/// Seconds of downloading. The first `WARMUP_S` are left out of the result (connections opening).
pub const TEST_S: f64 = 10.0;
const WARMUP_S: f64 = 2.0;
const CONNECTIONS: usize = 4;

/// Speeds a stream needs, megabits per second (common streaming guidance).
pub const HD_MBPS: f64 = 8.0;
pub const UHD_MBPS: f64 = 25.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Internet download speed, megabits per second.
    pub mbps: f64,
    /// Time for the provider to answer, or why it could not be reached. None: no provider set.
    pub provider: Option<Result<u64, String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    /// Seconds elapsed and the speed so far.
    Testing {
        elapsed: f64,
        mbps: f64,
    },
    /// The provider check after the download.
    Provider {
        mbps: f64,
    },
    Done(Outcome),
    Failed(String),
}

#[derive(Default)]
struct Shared {
    bytes: AtomicU64,
    cancel: AtomicBool,
    /// Bytes at the end of the warm-up.
    warm_bytes: AtomicU64,
    provider_started: AtomicBool,
    result: Mutex<Option<Result<Outcome, String>>>,
}

pub struct SpeedTest {
    pub phase: Phase,
    started: Option<Instant>,
    shared: Arc<Shared>,
    /// Address of the user's provider, e.g. `http://host:8080/` (from the first playlist).
    provider: Option<String>,
}

impl SpeedTest {
    pub fn new(provider: Option<String>) -> Self {
        SpeedTest {
            phase: Phase::Idle,
            started: None,
            shared: Arc::new(Shared::default()),
            provider,
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Testing { .. } | Phase::Provider { .. })
    }

    pub fn start(&mut self, ctx: &eframe::egui::Context) {
        if self.running() {
            return;
        }
        self.shared.cancel.store(true, Ordering::Relaxed);
        let shared = Arc::new(Shared::default());
        self.shared = shared.clone();
        self.started = Some(Instant::now());
        self.phase = Phase::Testing {
            elapsed: 0.0,
            mbps: 0.0,
        };
        let provider = self.provider.clone();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("speedtest".into())
            .spawn(move || {
                let r = run(&shared, provider.as_deref());
                *shared.result.lock().unwrap() = Some(r);
                ctx.request_repaint();
            })
            .ok();
    }

    /// Stop a running test (Back). The threads notice within a moment and end.
    pub fn cancel(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
        if self.running() {
            self.phase = Phase::Idle;
        }
    }

    /// Once per frame while the test screen is open.
    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        if !self.running() {
            return;
        }
        if let Some(r) = self.shared.result.lock().unwrap().take() {
            self.phase = match r {
                Ok(o) => Phase::Done(o),
                Err(e) => Phase::Failed(e),
            };
            return;
        }
        let elapsed = self.started.map_or(0.0, |s| s.elapsed().as_secs_f64());
        let mbps = mbps(
            self.shared.bytes.load(Ordering::Relaxed),
            elapsed.min(TEST_S),
        );
        self.phase = if self.shared.provider_started.load(Ordering::Relaxed) {
            Phase::Provider {
                mbps: final_mbps(&self.shared),
            }
        } else {
            Phase::Testing {
                elapsed: elapsed.min(TEST_S),
                mbps,
            }
        };
        if matches!(self.phase, Phase::Testing { .. }) {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

impl Drop for SpeedTest {
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
    }
}

fn mbps(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.0 {
        0.0
    } else {
        bytes as f64 * 8.0 / secs / 1_000_000.0
    }
}

fn final_mbps(s: &Shared) -> f64 {
    let all = s.bytes.load(Ordering::Relaxed);
    let warm = s.warm_bytes.load(Ordering::Relaxed);
    mbps(all.saturating_sub(warm), TEST_S - WARMUP_S)
}

fn run(s: &Arc<Shared>, provider: Option<&str>) -> Result<Outcome, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_per_read(Some(Duration::from_secs(8)))
        .user_agent("LumenTV speed test")
        .build()
        .into();
    let start = Instant::now();
    let deadline = start + Duration::from_secs_f64(TEST_S);
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let workers: Vec<_> = (0..CONNECTIONS)
        .map(|_| {
            let (s, agent, errors) = (s.clone(), agent.clone(), errors.clone());
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                while Instant::now() < deadline && !s.cancel.load(Ordering::Relaxed) {
                    let resp = match agent.get(DOWN_URL).call() {
                        Ok(r) => r,
                        Err(e) => {
                            errors.lock().unwrap().push(e.to_string());
                            return;
                        }
                    };
                    let mut body = resp.into_body().into_reader();
                    loop {
                        if Instant::now() >= deadline || s.cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        match body.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                s.bytes.fetch_add(n as u64, Ordering::Relaxed);
                            }
                            Err(e) => {
                                errors.lock().unwrap().push(e.to_string());
                                return;
                            }
                        }
                    }
                }
            })
        })
        .collect();
    // Note the bytes at the end of the warm-up, so opening connections do not lower the result.
    while Instant::now() < start + Duration::from_secs_f64(WARMUP_S)
        && !s.cancel.load(Ordering::Relaxed)
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    s.warm_bytes
        .store(s.bytes.load(Ordering::Relaxed), Ordering::Relaxed);
    for w in workers {
        let _ = w.join();
    }
    if s.cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let mbps = final_mbps(s);
    if s.bytes.load(Ordering::Relaxed) == 0 {
        let why = errors.lock().unwrap().first().cloned().unwrap_or_default();
        return Err(format!(
            "Could not reach the internet test server ({SERVER}). {}",
            crate::redact::redact_urls(&why)
        )
        .trim()
        .to_string());
    }
    s.provider_started.store(true, Ordering::Relaxed);
    let provider = provider.map(|u| ping(&agent, u));
    Ok(Outcome { mbps, provider })
}

/// Time until the provider's server answers (any HTTP status counts: it is reachable).
fn ping(agent: &ureq::Agent, url: &str) -> Result<u64, String> {
    let t = Instant::now();
    match agent
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .call()
    {
        Ok(_) => Ok(t.elapsed().as_millis() as u64),
        Err(e) => Err(crate::redact::redact_urls(&e.to_string())),
    }
}

/// `scheme://host[:port]/` of the first enabled playlist on the internet, without any login.
pub fn provider_root(playlists: &[crate::store::PlaylistSource]) -> Option<String> {
    playlists.iter().filter(|p| p.enabled).find_map(|p| {
        let loc = p.playlist_url();
        let (scheme, rest) = loc.split_once("://")?;
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let host = rest.split(['/', '?', '#']).next()?;
        let host = host.rsplit('@').next()?;
        (!host.is_empty()).then(|| format!("{scheme}://{host}/"))
    })
}

/// Headline, what it means, and the one thing to try (empty when nothing is needed).
pub fn verdict(o: &Outcome) -> (&'static str, String, &'static str) {
    let m = o.mbps;
    let (head, body) = if m >= UHD_MBPS {
        ("Good for 4K", "HD and 4K play smoothly.")
    } else if m >= HD_MBPS {
        ("Good for HD", "HD plays smoothly. 4K may pause to buffer.")
    } else if m >= 3.0 {
        (
            "Standard quality only",
            "Standard quality plays. HD may pause to buffer.",
        )
    } else {
        ("Too slow for TV", "Channels will pause to buffer often.")
    };
    let slow_provider = matches!(o.provider, Some(Ok(ms)) if ms > 1500);
    let unreachable = matches!(o.provider, Some(Err(_)));
    let tip = if m < UHD_MBPS {
        "Try a network cable, move the TV closer to the router, or pause other downloads."
    } else if unreachable || slow_provider {
        "Your connection is fine. If channels pause, the provider is the likely cause."
    } else {
        ""
    };
    (head, body.to_string(), tip)
}

/// Where a speed sits on the gauge (0..1). Log scale up to 100 Mb/s so HD and 4K marks are apart.
pub fn gauge(mbps: f64) -> f32 {
    ((1.0 + mbps.max(0.0)).ln() / (101.0f64).ln()).clamp(0.0, 1.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts_read_as_outcomes() {
        let o = |mbps, provider| Outcome { mbps, provider };
        assert_eq!(verdict(&o(40.0, Some(Ok(80)))).0, "Good for 4K");
        assert_eq!(verdict(&o(40.0, Some(Ok(80)))).2, "");
        assert_eq!(verdict(&o(12.0, None)).0, "Good for HD");
        assert!(verdict(&o(12.0, None)).1.contains("4K may pause"));
        assert_eq!(verdict(&o(4.0, None)).0, "Standard quality only");
        assert_eq!(verdict(&o(1.0, None)).0, "Too slow for TV");
        assert!(
            verdict(&o(60.0, Some(Err("timeout".into()))))
                .2
                .contains("provider")
        );
        assert!(gauge(8.0) < gauge(25.0) && gauge(25.0) < gauge(100.0));
        assert_eq!(gauge(1000.0), 1.0);
    }

    #[test]
    fn provider_root_drops_the_login() {
        use crate::store::{PlaylistSource, SourceKind};
        let m3u = PlaylistSource {
            enabled: true,
            location: "http://user:pw@tv.example:8080/get.php?username=u&password=p".into(),
            ..Default::default()
        };
        assert_eq!(
            provider_root(&[m3u]).as_deref(),
            Some("http://tv.example:8080/")
        );
        let xt = PlaylistSource {
            enabled: true,
            kind: SourceKind::Xtream,
            location: "https://panel.example".into(),
            username: "u".into(),
            password: "p".into(),
            ..Default::default()
        };
        assert_eq!(
            provider_root(&[xt]).as_deref(),
            Some("https://panel.example/")
        );
        let file = PlaylistSource {
            enabled: true,
            location: "/sdcard/list.m3u".into(),
            ..Default::default()
        };
        assert_eq!(provider_root(&[file]), None);
    }
}
