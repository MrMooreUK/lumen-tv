//! Add a playlist from your phone: the TV runs a tiny web page on the home network and shows a
//! QR code for it. The phone fills in the form; the playlist appears on the TV straight away.
//! Only reachable on the local network, and only with the random code that is in the QR link.

use crate::app::App;
use crate::store::{CatchupType, PlaylistSource, SourceKind};
use eframe::egui;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Submission {
    pub kind: SourceKind,
    pub name: String,
    pub location: String,
    pub username: String,
    pub password: String,
    pub epg: String,
}

pub struct PhoneLink {
    /// Address to open on the phone (also encoded in the QR code). None without a network.
    pub url: Option<String>,
    /// QR modules, row by row (true = dark).
    pub qr: Vec<Vec<bool>>,
    rx: Receiver<Submission>,
    port: u16,
    tok: String,
    files: Arc<Mutex<Vec<String>>>,
}

/// This device's address on the home network. Connecting a UDP socket only picks the route;
/// nothing is sent.
fn local_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").or_else(|_| s.connect("192.168.255.255:1")).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    // 48 bits: short enough to type from the screen, too many to guess over the home network.
    format!("{:012x}", h.finish() & 0xffff_ffff_ffff)
}

impl PhoneLink {
    pub fn start(ctx: &egui::Context) -> Option<PhoneLink> {
        let listener = (8090..8100).find_map(|p| TcpListener::bind(("0.0.0.0", p)).ok())?;
        let port = listener.local_addr().ok()?.port();
        let tok = token();
        let url = local_ip().map(|ip| format!("http://{ip}:{port}/{tok}"));
        let qr = url.as_ref().and_then(|u| qrcodegen::QrCode::encode_text(u, qrcodegen::QrCodeEcc::Medium).ok());
        let modules = qr.map(|qr| (0..qr.size()).map(|y| (0..qr.size()).map(|x| qr.get_module(x, y)).collect()).collect()).unwrap_or_default();
        let (tx, rx) = channel();
        let files: Arc<Mutex<Vec<String>>> = Arc::default();
        let (ctx, t2, f2) = (ctx.clone(), tok.clone(), files.clone());
        std::thread::Builder::new()
            .name("phone-link".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (t3, tx3, c3, f3) = (t2.clone(), tx.clone(), ctx.clone(), f2.clone());
                    // One thread per connection: a player streaming a recording must not block the form.
                    std::thread::spawn(move || {
                        let _ = serve(stream, &t3, &tx3, &c3, &f3);
                    });
                }
            })
            .ok()?;
        Some(PhoneLink { url, qr: modules, rx, port, tok, files })
    }

    /// A local address the TV's player app can stream a recording from (other apps cannot read
    /// this app's folders directly). Supports seeking (HTTP ranges).
    pub fn file_url(&self, path: &str) -> String {
        let mut f = self.files.lock().unwrap();
        let n = f.iter().position(|p| p == path).unwrap_or_else(|| {
            f.push(path.to_string());
            f.len() - 1
        });
        let ext = if is_mp4(path) { "mp4" } else { "ts" };
        format!("http://127.0.0.1:{}/{}/f/{n}.{ext}", self.port, self.tok)
    }
}

/// Recordings of fMP4 streams hold MP4 video (even though every recording is saved as .ts).
fn is_mp4(path: &str) -> bool {
    let mut b = [0u8; 8];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b[4..8] == b"ftyp"
}

/// Stream a recorded file, honouring `Range: bytes=a-b`.
fn send_file(s: &mut TcpStream, path: &str, range: Option<(u64, Option<u64>)>) -> std::io::Result<()> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let (start, end) = match range {
        // A backwards range (`bytes=100-50`) is ignored rather than underflowing the length.
        Some((a, b)) if a < size && b.is_none_or(|b| b >= a) => (a, b.unwrap_or(size - 1).min(size - 1)),
        _ => (0, size.saturating_sub(1)),
    };
    let len = if size == 0 { 0 } else { end - start + 1 };
    let ctype = if is_mp4(path) { "video/mp4" } else { "video/mp2t" };
    let partial = range.is_some_and(|(a, b)| a < size && b.is_none_or(|b| b >= a));
    let head = if partial && size > 0 {
        format!("HTTP/1.1 206 Partial Content\r\nContent-Type: {ctype}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{size}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
    } else {
        format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nAccept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n")
    };
    s.write_all(head.as_bytes())?;
    f.seek(SeekFrom::Start(start))?;
    std::io::copy(&mut f.take(len), s)?;
    Ok(())
}

fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local(),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
    }
}

fn serve(mut s: TcpStream, tok: &str, tx: &Sender<Submission>, ctx: &egui::Context, files: &Mutex<Vec<String>>) -> std::io::Result<()> {
    if !s.peer_addr().map(|a| private(a.ip())).unwrap_or(false) {
        return Ok(());
    }
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    // Headers, then the body (Content-Length), at most 64 KB.
    let head_end = loop {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        if buf.len() > 65536 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let header = |name: &str| head.lines().skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string());
    // Recording playback: /{tok}/f/{n}.ts
    if let Some(n) = path.strip_prefix(&format!("/{tok}/f/")).and_then(|r| r.trim_end_matches(".ts").trim_end_matches(".mp4").parse::<usize>().ok()) {
        let file = files.lock().unwrap().get(n).cloned();
        let range = header("range").and_then(|r| {
            let (a, b) = r.strip_prefix("bytes=")?.split_once('-')?;
            Some((a.trim().parse().ok()?, b.trim().parse().ok()))
        });
        return match file {
            Some(f) if method == "GET" || method == "HEAD" => send_file(&mut s, &f, range),
            _ => s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        };
    }
    let _ = lines;
    let len: usize = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0).min(65536);
    while buf.len() < head_end + len {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let ok_path = path.trim_end_matches('/') == format!("/{tok}");
    let (status, body) = match (method, ok_path) {
        ("GET", true) => ("200 OK", page(None)),
        ("POST", true) => {
            let form = String::from_utf8_lossy(&buf[head_end..(head_end + len).min(buf.len())]).to_string();
            let get = |k: &str| form.split('&').filter_map(|kv| kv.split_once('=')).find(|(a, _)| *a == k).map(|(_, v)| decode(v).trim().to_string()).unwrap_or_default();
            let kind_raw = get("kind");
            let location = get("loc");
            if location.is_empty() {
                ("200 OK", page(Some("Please enter the playlist address.")))
            } else if kind_raw == "stalker" && crate::stalker::normalize_mac(&get("user")).is_none() {
                ("200 OK", page(Some("Enter the 12-character MAC address from the portal.")))
            } else {
                let kind = match kind_raw.as_str() {
                    "xtream" => SourceKind::Xtream,
                    "stalker" => SourceKind::Stalker,
                    _ => SourceKind::M3u,
                };
                let username = if kind == SourceKind::Stalker {
                    crate::stalker::normalize_mac(&get("user")).unwrap_or_default()
                } else {
                    get("user")
                };
                let password = if kind == SourceKind::Xtream { get("pass") } else { String::new() };
                let sub = Submission { kind, name: get("name"), location, username, password, epg: get("epg") };
                let _ = tx.send(sub);
                ctx.request_repaint();
                ("200 OK", done_page())
            }
        }
        _ => ("404 Not Found", "<h1>Not found</h1>".to_string()),
    };
    let resp = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(resp.as_bytes())
}

/// application/x-www-form-urlencoded value → text.
fn decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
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
    String::from_utf8_lossy(&out).to_string()
}

const STYLE: &str = "*{box-sizing:border-box}body{margin:0;font:17px -apple-system,system-ui,sans-serif;background:#080f1a;color:#ecf0f4;padding:28px 20px}\
main{max-width:480px;margin:0 auto;background:#142433;border:1px solid rgba(255,255,255,.12);border-radius:14px;padding:24px 20px}\
h1{font-size:26px;font-weight:650;margin:0 0 6px}p{color:#a8b2be;margin:0 0 18px;line-height:1.4}\
label{display:block;font-size:13px;color:#a8b2be;margin:14px 0 6px}\
input[type=text],input[type=password],input[type=url]{width:100%;padding:12px 14px;border-radius:10px;border:1px solid rgba(255,255,255,.14);background:#0c1824;color:#fff;font-size:17px}\
.seg{display:flex;gap:8px}.seg label{flex:1;margin:0;text-align:center;padding:12px 8px;border-radius:10px;background:#0c1824;border:1px solid rgba(255,255,255,.14);color:#ecf0f4}\
.seg input{display:none}.seg input:checked+span{color:#fff;font-weight:650}.seg label:has(input:checked){background:#2196f3;border-color:#2196f3}\
button{margin-top:22px;width:100%;padding:14px;border:0;border-radius:10px;background:#2196f3;color:#fff;font-size:17px;font-weight:650}\
a{color:#90caf9}.x{display:none}.err{color:#ef9a9a}";

fn page(err: Option<&str>) -> String {
    format!(
        "<!doctype html><html><head><meta name=viewport content='width=device-width,initial-scale=1'><title>Add playlist</title><style>{STYLE}</style></head><body><main>\
<h1>Add a playlist</h1><p>It appears on your TV as soon as you tap Add.</p>{}\
<form method=post><div class=seg><label><input type=radio name=kind value=m3u checked onchange=t()><span>M3U link</span></label>\
<label><input type=radio name=kind value=xtream onchange=t()><span>Xtream</span></label>\
<label><input type=radio name=kind value=stalker onchange=t()><span>Stalker</span></label></div>\
<label>Name (optional)</label><input type=text name=name placeholder='My provider' autocomplete=off>\
<label id=ll>Playlist link</label><input type=url name=loc placeholder='https://…/playlist.m3u' autocapitalize=off autocorrect=off required>\
<div class=x id=userbox><label id=ul>Username</label><input type=text name=user autocapitalize=off autocorrect=off autocomplete=off></div>\
<div class=x id=passbox><label>Password</label><input type=password name=pass></div>\
<label>TV guide (EPG) link — optional</label><input type=url name=epg placeholder='https://…/guide.xml.gz' autocapitalize=off autocorrect=off>\
<button>Add to TV</button></form>\
<script>function t(){{var k=document.querySelector('input[name=kind]:checked').value;var xt=k==='xtream',st=k==='stalker';\
document.getElementById('userbox').style.display=(xt||st)?'block':'none';document.getElementById('passbox').style.display=xt?'block':'none';\
document.getElementById('ul').textContent=st?'MAC address':'Username';\
document.getElementById('ll').textContent=st?'Portal address':(xt?'Server address':'Playlist link');\
document.querySelector('input[name=loc]').placeholder=st?'http://server/stalker_portal/c/':(xt?'http://server:port':'https://…/playlist.m3u')}}</script>\
</main></body></html>",
        err.map(|e| format!("<p class=err>{e}</p>")).unwrap_or_default()
    )
}

fn done_page() -> String {
    format!(
        "<!doctype html><html><head><meta name=viewport content='width=device-width,initial-scale=1'><title>Added</title><style>{STYLE}</style></head><body><main>\
<h1>Sent to your TV</h1><p>The playlist is loading on the TV now. You can close this page.</p><a href=''>Add another</a></main></body></html>"
    )
}

impl App {
    /// Add playlists that arrived from the phone.
    pub fn phone_poll(&mut self, ctx: &egui::Context) {
        let Some(link) = self.phone.as_ref() else { return };
        let subs: Vec<Submission> = link.rx.try_iter().collect();
        if subs.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        for sub in subs {
            let id = self.s.next_id.max(1);
            self.s.next_id = id + 1;
            let name = if sub.name.is_empty() { format!("Playlist {}", self.s.playlists.len() + 1) } else { sub.name };
            self.s.playlists.push(PlaylistSource {
                id,
                name: name.clone(),
                kind: sub.kind,
                location: sub.location,
                username: sub.username,
                password: sub.password,
                enabled: true,
                epg: sub.epg.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                catchup: CatchupType::Auto,
            });
            self.toast(format!("“{name}” added from your phone — loading…"), now);
        }
        self.dirty = true;
        self.reload(ctx);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_form_values() {
        assert_eq!(super::decode("http%3A%2F%2Fa.b%2Fx.m3u%3Fu%3D1"), "http://a.b/x.m3u?u=1");
        assert_eq!(super::decode("My+list"), "My list");
        assert_eq!(super::decode("100%"), "100%");
    }
}
