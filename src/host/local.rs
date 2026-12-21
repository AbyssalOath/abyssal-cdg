//! Local-only mode: this app is the relay. It serves the phone page and
//! the phones' connections itself, on the local network, so phone requests
//! work at a party with no internet at all.
//!
//! Phones must be on the same Wi-Fi as this computer. They open
//! `http://<this computer's address>:<port>/r/<room>` and connect back with
//! a WebSocket, exactly as they would to the relay: [`LocalServer`] speaks
//! the relay's side of the envelope (`relay/src/worker.js`) to the phones
//! and hands the desktop the same [`LinkEvent`]s a [`super::relay::RelayLink`]
//! does, so `phones.rs` treats the two the same way.
//!
//! The difference: the page is plain `http://` (there's no certificate for
//! a home network address). Messages are still sealed with the room key, as
//! through a relay, but browsers only offer Web Crypto on `https` pages, so
//! the page does it with `gcm.js` (see `e2e.rs`). Anyone listening on the
//! Wi-Fi sees only sealed text; someone able to change the Wi-Fi's traffic
//! could change the page itself. SECURITY.md has the rest.
//!
//! The server is deliberately small: it answers `GET` for a handful of fixed
//! paths and nothing else, one thread per connection (a room has at most
//! [`MAX_GUESTS`] phones), with the WebSocket part from `tungstenite`.

use super::e2e;
use super::protocol::{ToRelay, RELAY_PROTO};
use super::relay::{LinkEvent, LinkStatus};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

/// The port phones connect to, unless the host picks another.
pub const DEFAULT_PORT: u16 = 8765;
/// Phones one room serves at once (the relay's limit too).
pub const MAX_GUESTS: usize = 150;
/// Connections of any kind at once (page loads as well as phones).
const MAX_CONNECTIONS: usize = 220;
/// The biggest request head accepted.
const MAX_HEAD: usize = 8 * 1024;
/// A browser sends its request at once; anything slower is dropped.
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);
/// The biggest message from a phone (they only send small requests).
const MAX_GUEST_MSG: usize = 16 * 1024;
/// A phone may send this many messages in a burst, refilled at
/// [`RATE_PER_S`] (as the relay does).
const BURST: f64 = 20.0;
const RATE_PER_S: f64 = 2.0;
const POLL: Duration = Duration::from_millis(40);
const PING_EVERY: Duration = Duration::from_secs(25);
const SILENT_LIMIT: Duration = Duration::from_secs(70);
/// How often to try again when the port can't be opened.
const BIND_RETRY: Duration = Duration::from_secs(2);

const PAGE_HTML: &str = include_str!("../../relay/src/phone/index.html");
const PHONE_JS: &str = include_str!("../../relay/src/phone/phone.js");
const PHONE_CSS: &str = include_str!("../../relay/src/phone/phone.css");
const GCM_JS: &str = include_str!("../../relay/src/phone/gcm.js");
const REMOTE_HTML: &str = include_str!("../../relay/src/phone/remote.html");
const REMOTE_JS: &str = include_str!("../../relay/src/phone/remote.js");
const SW_JS: &str = include_str!("../../relay/src/phone/sw.js");
const ICON_SVG: &str = include_str!("../../relay/src/phone/icon.svg");

const LANDING: &str = "<!doctype html><meta charset=utf-8>\
<meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>Karaoke</title>\
<style>body{font:18px/1.5 system-ui,sans-serif;max-width:30em;margin:3em auto;padding:0 1em}</style>\
<h1>Karaoke song requests</h1>\
<p>To join, scan the QR code on the karaoke screen.</p>";

const SECURITY_HEADERS: &[(&str, &str)] = &[
    ("X-Content-Type-Options", "nosniff"),
    ("Referrer-Policy", "no-referrer"),
    ("X-Frame-Options", "DENY"),
    (
        "Permissions-Policy",
        "camera=(), microphone=(), geolocation=()",
    ),
];

// ---- this computer's addresses ----------------------------------------------

/// One of this computer's network addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanAddress {
    pub ip: Ipv4Addr,
    /// The network adapter's name (`wlan0`, `en0`, `Wi-Fi`...).
    pub interface: String,
}

impl LanAddress {
    /// Virtual adapters (containers, virtual machines, VPNs): phones are
    /// almost never on those networks, so they're picked last.
    pub fn is_virtual(&self) -> bool {
        let n = self.interface.to_lowercase();
        [
            "docker",
            "br-",
            "virbr",
            "veth",
            "vmnet",
            "vboxnet",
            "vethernet",
            "tailscale",
            "zt",
            "tun",
            "utun",
            "wg",
            "podman",
            "lxc",
            "lxd",
        ]
        .iter()
        .any(|p| n.starts_with(p))
    }
}

/// This computer's IPv4 addresses that phones could reach: no loopback,
/// no link-local (169.254...) addresses. Home and venue networks first.
pub fn lan_addresses() -> Vec<LanAddress> {
    let mut list: Vec<LanAddress> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() => {
                Some(LanAddress {
                    ip,
                    interface: i.name,
                })
            }
            _ => None,
        })
        .collect();
    list.sort_by_key(|a| (a.is_virtual(), !a.ip.is_private(), a.ip));
    list.dedup_by_key(|a| a.ip);
    list
}

/// The address this computer would use to reach the wider network (the
/// usual answer when someone asks "what's my IP?"). Sends nothing: a UDP
/// "connect" only picks a route. `None` with no default route (a router
/// with no internet can still be a fine local network).
pub fn default_route_ip() -> Option<Ipv4Addr> {
    let s = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1: reserved for documentation, never a real host.
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// A private network address (home or office: 10.x, 172.16-31.x,
/// 192.168.x, link-local 169.254.x, or a carrier's shared 100.64-127.x), as
/// opposed to one the whole internet can reach.
pub fn is_private_address(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_link_local()
        || ip.is_loopback()
        || (a == 100 && (64..128).contains(&b))
}

/// Which address phones should use. `choice` is the host's pick (an
/// address as text), or empty for automatic. A pick that isn't on this
/// computer right now falls back to automatic, so the room keeps working.
/// Automatic prefers a private address: a public one would put the page on
/// the internet, not just the Wi-Fi.
pub fn pick_address(
    choice: &str,
    list: &[LanAddress],
    route: Option<Ipv4Addr>,
) -> Option<Ipv4Addr> {
    if let Ok(ip) = choice.trim().parse::<Ipv4Addr>() {
        if list.iter().any(|a| a.ip == ip) {
            return Some(ip);
        }
    }
    let usable =
        |a: &&LanAddress, private: bool| !a.is_virtual() && (!private || is_private_address(a.ip));
    for private in [true, false] {
        if let Some(r) = route {
            if list.iter().any(|a| a.ip == r && usable(&a, private)) {
                return Some(r);
            }
        }
        if let Some(a) = list.iter().find(|a| usable(a, private)) {
            return Some(a.ip);
        }
    }
    list.first().map(|a| a.ip)
}

/// Compares a room ID from a request with the real one in constant time
/// (for equal lengths), so response timing says nothing about how much of
/// a guess was right.
fn same_room(given: &str, room: &str) -> bool {
    let (a, b) = (given.as_bytes(), room.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The text of a "join this Wi-Fi" QR code, in the format phone cameras
/// understand (`WIFI:T:WPA;S:<name>;P:<password>;;`).
pub fn wifi_qr_text(name: &str, password: &str) -> String {
    fn esc(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if matches!(c, '\\' | ';' | ',' | ':' | '"') {
                out.push('\\');
            }
            out.push(c);
        }
        out
    }
    if password.is_empty() {
        format!("WIFI:T:nopass;S:{};;", esc(name))
    } else {
        format!("WIFI:T:WPA;S:{};P:{};;", esc(name), esc(password))
    }
}

/// The link guests open in local mode: `#local` tells the page so, and the
/// key follows as on a relay link.
pub fn guest_link(ip: Ipv4Addr, port: u16, room: &str, key: &str) -> String {
    format!("http://{ip}:{port}/r/{room}#local&k={key}")
}

/// The KJ's remote code in local mode: the remote page, with the one-time
/// pairing key (`remote.rs`).
pub fn remote_link(ip: Ipv4Addr, port: u16, room: &str, pairing: &str) -> String {
    format!("http://{ip}:{port}/k/{room}#local&p={pairing}")
}

// ---- the server -------------------------------------------------------------

type Repaint = Option<Arc<dyn Fn() + Send + Sync>>;

enum ToConn {
    Text(String),
    Close(u16, &'static str),
}

/// What the listener and every connection thread share.
struct Shared {
    room: String,
    ip: Ipv4Addr,
    /// The port asked for (0 means any free port: tests).
    want_port: u16,
    /// The port actually open, once it is.
    port: Mutex<Option<u16>>,
    conns: Mutex<HashMap<String, Sender<ToConn>>>,
    open: AtomicUsize,
    events: Sender<LinkEvent>,
    status: Mutex<LinkStatus>,
    /// The last phone (any other device) that loaded the page.
    reached: Mutex<Option<IpAddr>>,
    /// A phone opened a QR code printed before 0.5.5 (no key in it).
    old_code: AtomicBool,
    stop: AtomicBool,
    repaint: Repaint,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn repaint(&self) {
        if let Some(r) = &self.repaint {
            r();
        }
    }

    fn event(&self, ev: LinkEvent) {
        let _ = self.events.send(ev);
        self.repaint();
    }

    fn set_status(&self, s: LinkStatus) {
        let mut st = lock(&self.status);
        if *st != s {
            *st = s;
            drop(st);
            self.repaint();
        }
    }
}

/// The running local server. Dropping it stops it and disconnects phones
/// (they keep trying, and come back if it starts again).
pub struct LocalServer {
    sh: Arc<Shared>,
    events: Receiver<LinkEvent>,
    thread: Option<JoinHandle<()>>,
}

impl LocalServer {
    /// Serves `room` on `ip`:`port`, on its own thread.
    pub fn start(ip: Ipv4Addr, port: u16, room: &str, repaint: Repaint) -> LocalServer {
        let (tx, events) = channel();
        let sh = Arc::new(Shared {
            room: room.to_string(),
            ip,
            want_port: port,
            port: Mutex::new(None),
            conns: Mutex::new(HashMap::new()),
            open: AtomicUsize::new(0),
            events: tx,
            status: Mutex::new(LinkStatus::Connecting {
                attempt: 0,
                last_error: None,
            }),
            reached: Mutex::new(None),
            old_code: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            repaint,
        });
        let sh2 = sh.clone();
        let thread = std::thread::Builder::new()
            .name("host-local".into())
            .spawn(move || listen(&sh2))
            .ok();
        if thread.is_none() {
            *lock(&sh.status) = LinkStatus::Refused("Couldn't start the local server.".into());
        }
        LocalServer { sh, events, thread }
    }

    /// Sends an envelope to phones, as the relay would.
    pub fn send(&self, msg: ToRelay) {
        let conns = lock(&self.sh.conns);
        match msg {
            ToRelay::To { to, d, part } => {
                if let Some(tx) = conns.get(&to) {
                    let _ = tx.send(ToConn::Text(envelope(&d, part)));
                }
            }
            ToRelay::All { d, .. } => {
                let text = envelope(&d, None);
                for tx in conns.values() {
                    let _ = tx.send(ToConn::Text(text.clone()));
                }
            }
            ToRelay::Kick { kick } => {
                if let Some(tx) = conns.get(&kick) {
                    let _ = tx.send(ToConn::Close(4003, "removed by the host"));
                }
                drop(conns);
                // As the relay does: tell the desktop now (a second "leave"
                // when the phone's thread ends is harmless).
                self.sh.event(LinkEvent::Leave(kick));
            }
            ToRelay::Close { .. } => {
                for tx in conns.values() {
                    let _ = tx.send(ToConn::Text(r#"{"t":"closed"}"#.into()));
                    let _ = tx.send(ToConn::Close(4001, "room closed"));
                }
            }
        }
    }

    pub fn poll(&self) -> Vec<LinkEvent> {
        self.events.try_iter().collect()
    }

    pub fn status(&self) -> LinkStatus {
        lock(&self.sh.status).clone()
    }

    /// The port that's open (once it is).
    #[cfg(test)]
    pub fn port(&self) -> Option<u16> {
        *lock(&self.sh.port)
    }

    /// Another device (a phone, we hope) has loaded the page: the network
    /// and the firewall let phones through.
    pub fn phone_reached(&self) -> Option<IpAddr> {
        *lock(&self.sh.reached)
    }

    /// Whether a phone opened a QR code printed before 0.5.5 (the page
    /// says so to the server, and tells the guest it's out of date).
    pub fn old_code_seen(&self) -> bool {
        self.sh.old_code.load(Ordering::Relaxed)
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.sh.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            // Quick: the listener checks `stop` every few milliseconds, and
            // waiting means the port is free for a server started next.
            let _ = t.join();
        }
    }
}

fn envelope(d: &str, part: Option<[usize; 2]>) -> String {
    let mut m = serde_json::json!({ "t": "msg", "d": d });
    if let Some(p) = part {
        m["part"] = serde_json::json!(p);
    }
    m.to_string()
}

fn bind_error(sh: &Shared, e: &std::io::Error) -> String {
    let port = sh.want_port;
    match e.kind() {
        std::io::ErrorKind::AddrInUse => format!(
            "Port {port} is already in use by another program. Pick another port in Host settings > Phones."
        ),
        std::io::ErrorKind::AddrNotAvailable => format!(
            "This computer doesn't have the address {} any more. Check its Wi-Fi.",
            sh.ip
        ),
        std::io::ErrorKind::PermissionDenied => format!(
            "This computer doesn't allow the app to use port {port}. Pick a port above 1024 in Host settings > Phones."
        ),
        _ => format!("Couldn't open port {port} ({e})."),
    }
}

/// The listener thread: opens the port (trying again if it can't), then
/// accepts connections until stopped.
fn listen(sh: &Arc<Shared>) {
    let mut listener: Option<TcpListener> = None;
    let mut retry_at = Instant::now();
    let mut attempt = 0;
    while !sh.stop.load(Ordering::SeqCst) {
        let Some(l) = &listener else {
            if Instant::now() < retry_at {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            match TcpListener::bind((sh.ip, sh.want_port)) {
                Ok(l) => {
                    let _ = l.set_nonblocking(true);
                    *lock(&sh.port) = l.local_addr().ok().map(|a| a.port());
                    listener = Some(l);
                    sh.set_status(LinkStatus::Online);
                    sh.event(LinkEvent::Online { guests: Vec::new() });
                }
                Err(e) => {
                    attempt += 1;
                    let why = bind_error(sh, &e);
                    sh.set_status(if attempt >= 3 {
                        LinkStatus::Refused(why)
                    } else {
                        LinkStatus::Connecting {
                            attempt,
                            last_error: Some(why),
                        }
                    });
                    retry_at = Instant::now() + BIND_RETRY;
                }
            }
            continue;
        };
        match l.accept() {
            Ok((stream, peer)) => {
                if sh.open.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                    continue; // dropped: the phone tries again
                }
                sh.open.fetch_add(1, Ordering::SeqCst);
                let sh2 = sh.clone();
                let spawned = std::thread::Builder::new()
                    .name("host-local-conn".into())
                    .spawn(move || {
                        serve(stream, peer, &sh2);
                        sh2.open.fetch_sub(1, Ordering::SeqCst);
                    });
                if spawned.is_err() {
                    sh.open.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(30)),
        }
    }
    sh.set_status(LinkStatus::Stopped);
}

// ---- HTTP ---------------------------------------------------------------------

struct Request {
    method: String,
    target: String,
    /// Names in lower case.
    headers: Vec<(String, String)>,
}

impl Request {
    fn parse(head: &str) -> Option<Request> {
        let mut lines = head.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let method = first.next()?.to_string();
        let target = first.next()?.to_string();
        if !first.next()?.starts_with("HTTP/1.") || first.next().is_some() {
            return None;
        }
        let mut headers = Vec::new();
        for line in lines.filter(|l| !l.is_empty()) {
            let (name, value) = line.split_once(':')?;
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
            if headers.len() > 64 {
                return None;
            }
        }
        Some(Request {
            method,
            target,
            headers,
        })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Reads up to the end of the request head. Returns the head and any bytes
/// read after it.
fn read_head(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let deadline = Instant::now() + HEAD_TIMEOUT;
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = buf.split_off(end + 4);
            buf.truncate(end);
            return Some((String::from_utf8(buf).ok()?, rest));
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
    }
}

fn respond(stream: &mut TcpStream, status: u16, ctype: &str, body: &str, extra: &[(&str, String)]) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        426 => "Upgrade Required",
        429 => "Too Many Requests",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\
         Connection: close\r\nCache-Control: no-cache\r\n",
        body.len()
    );
    for (k, v) in SECURITY_HEADERS {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

fn text(stream: &mut TcpStream, status: u16, body: &str) {
    respond(stream, status, "text/plain; charset=utf-8", body, &[]);
}

/// A page load from somewhere other than this computer (so the network and
/// the firewall let phones through).
fn from_another_device(peer: IpAddr, own: Ipv4Addr) -> bool {
    peer != IpAddr::V4(own) && !peer.is_loopback()
}

/// One connection: a page, a file, or a phone's WebSocket.
fn serve(mut stream: TcpStream, peer: SocketAddr, sh: &Shared) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let Some((head, rest)) = read_head(&mut stream) else {
        return;
    };
    let Some(req) = Request::parse(&head) else {
        return text(&mut stream, 400, "bad request");
    };
    if req.method != "GET" {
        return text(&mut stream, 405, "method not allowed");
    }
    // Only requests for this server by its address, as the link has it: a
    // web page elsewhere that points its own name at this computer (DNS
    // rebinding) gets nothing, not even the landing page.
    let port = lock(&sh.port).unwrap_or(sh.want_port);
    let own = format!("{}:{port}", sh.ip);
    if !req
        .header("host")
        .is_some_and(|h| h.eq_ignore_ascii_case(&own))
    {
        return text(
            &mut stream,
            421,
            "Open this page from the room's link or QR code.",
        );
    }
    let (path, query) = match req.target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (req.target.as_str(), None),
    };
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => respond(&mut stream, 200, "text/html; charset=utf-8", LANDING, &[]),
        [which @ ("r" | "k"), room] if same_room(room, &sh.room) => {
            if from_another_device(peer.ip(), sh.ip) {
                *lock(&sh.reached) = Some(peer.ip());
                sh.repaint();
            }
            let csp = format!(
                "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
                 connect-src 'self' ws://{}:{port}; manifest-src 'self'; worker-src 'self'; \
                 base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
                sh.ip
            );
            respond(
                &mut stream,
                200,
                "text/html; charset=utf-8",
                if *which == "k" {
                    REMOTE_HTML
                } else {
                    PAGE_HTML
                },
                &[("Content-Security-Policy", csp)],
            );
        }
        ["r", room, "old-code"] if same_room(room, &sh.room) => {
            sh.old_code.store(true, Ordering::Relaxed);
            sh.repaint();
            text(&mut stream, 200, "ok")
        }
        ["r", _] => text(
            &mut stream,
            404,
            "This karaoke room isn't open on this computer. Scan the QR code on the screen again.",
        ),
        ["p", "phone.js"] => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            PHONE_JS,
            &[],
        ),
        ["p", "remote.js"] => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            REMOTE_JS,
            &[],
        ),
        ["p", "gcm.js"] => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            GCM_JS,
            &[],
        ),
        ["p", "phone.css"] => respond(&mut stream, 200, "text/css; charset=utf-8", PHONE_CSS, &[]),
        ["p", "icon.svg"] => respond(&mut stream, 200, "image/svg+xml", ICON_SVG, &[]),
        ["sw.js"] => respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            SW_JS,
            &[],
        ),
        ["ws", room] if same_room(room, &sh.room) && query == Some("role=guest") => {
            guest(stream, rest, &req, sh, &own)
        }
        _ => text(&mut stream, 404, "not found"),
    }
}

// ---- a phone's connection -----------------------------------------------------

struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens =
            (self.tokens + now.duration_since(self.at).as_secs_f64() * RATE_PER_S).min(BURST);
        self.at = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

fn would_block(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

fn guest(mut stream: TcpStream, rest: Vec<u8>, req: &Request, sh: &Shared, own: &str) {
    let upgrade = req
        .header("upgrade")
        .is_some_and(|u| u.eq_ignore_ascii_case("websocket"));
    let (Some(key), true, Some("13")) = (
        req.header("sec-websocket-key"),
        upgrade,
        req.header("sec-websocket-version"),
    ) else {
        return text(&mut stream, 426, "expected a WebSocket");
    };
    // Only from the page this server sent (browsers always say where a
    // WebSocket comes from), so another website a guest has open can't
    // connect on their behalf.
    let same_origin = match req.header("origin") {
        Some(origin) => origin.eq_ignore_ascii_case(&format!("http://{own}")),
        None => true, // not a browser: it could say anything anyway
    };
    if !same_origin {
        return text(&mut stream, 403, "not from this room's page");
    }
    let c = e2e::random_b64(12);
    let (tx, rx) = channel();
    {
        let mut conns = lock(&sh.conns);
        if conns.len() >= MAX_GUESTS {
            drop(conns);
            return text(&mut stream, 429, "room full");
        }
        conns.insert(c.clone(), tx);
    }
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let ok = stream
        .write_all(
            format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Accept: {accept}\r\n\r\n"
            )
            .as_bytes(),
        )
        .is_ok()
        && stream.set_read_timeout(Some(POLL)).is_ok();
    if ok {
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_GUEST_MSG))
            .max_frame_size(Some(MAX_GUEST_MSG));
        let mut ws = WebSocket::from_partially_read(stream, rest, Role::Server, Some(config));
        sh.event(LinkEvent::Join(c.clone()));
        let hello = serde_json::json!({ "t": "hello", "proto": RELAY_PROTO, "host": true });
        if ws.send(Message::text(hello.to_string())).is_ok() {
            guest_loop(&mut ws, &c, &rx, sh);
        }
        sh.event(LinkEvent::Leave(c.clone()));
    }
    lock(&sh.conns).remove(&c);
}

fn guest_loop(ws: &mut WebSocket<TcpStream>, c: &str, rx: &Receiver<ToConn>, sh: &Shared) {
    let mut bucket = Bucket {
        tokens: BURST,
        at: Instant::now(),
    };
    let mut heard = Instant::now();
    let mut pinged = Instant::now();
    let close = |ws: &mut WebSocket<TcpStream>, code: u16, why: &'static str| {
        let _ = ws.close(Some(CloseFrame {
            code: CloseCode::from(code),
            reason: why.into(),
        }));
        let _ = ws.flush();
    };
    loop {
        if sh.stop.load(Ordering::SeqCst) {
            return close(ws, 1001, "the karaoke app stopped");
        }
        loop {
            match rx.try_recv() {
                Ok(ToConn::Text(t)) => {
                    if ws.write(Message::text(t)).is_err() {
                        return;
                    }
                }
                Ok(ToConn::Close(code, why)) => return close(ws, code, why),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if pinged.elapsed() >= PING_EVERY {
            if ws.write(Message::Ping(Vec::new().into())).is_err() {
                return;
            }
            pinged = Instant::now();
        }
        match ws.flush() {
            Ok(()) => {}
            Err(tungstenite::Error::Io(e)) if would_block(&e) => {}
            Err(_) => return,
        }
        if heard.elapsed() >= SILENT_LIMIT {
            return;
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                heard = Instant::now();
                if !bucket.take() {
                    let _ = ws.write(Message::text(r#"{"t":"slow"}"#));
                    continue;
                }
                // The page checking its connection, as the relay answers it.
                if t.as_str() == "ping" {
                    let _ = ws.write(Message::text("pong"));
                    continue;
                }
                let Ok(m) = serde_json::from_str::<serde_json::Value>(t.as_str()) else {
                    continue;
                };
                if let Some(d) = m.get("d").and_then(|d| d.as_str()) {
                    sh.event(LinkEvent::Msg {
                        conn: c.to_string(),
                        sealed: d.to_string(),
                    });
                }
            }
            Ok(Message::Close(_)) => {
                let _ = ws.flush(); // tungstenite queued the reply
                return;
            }
            Ok(_) => heard = Instant::now(), // ping, pong, binary
            Err(tungstenite::Error::Io(e)) if would_block(&e) => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tungstenite::client::IntoClientRequest;

    const ROOM: &str = "abcdefghijklmnopqrstuv";

    fn server() -> (LocalServer, u16) {
        let s = LocalServer::start(Ipv4Addr::LOCALHOST, 0, ROOM, None);
        let t = Instant::now();
        while s.port().is_none() {
            assert!(t.elapsed() < Duration::from_secs(5), "never listened");
            std::thread::sleep(Duration::from_millis(10));
        }
        let port = s.port().unwrap();
        assert_eq!(s.poll(), vec![LinkEvent::Online { guests: vec![] }]);
        (s, port)
    }

    fn get(port: u16, path: &str) -> (u16, String) {
        get_as(port, path, &format!("127.0.0.1:{port}"))
    }

    /// A GET with any `Host` header.
    fn get_as(port: u16, path: &str, host: &str) -> (u16, String) {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes())
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let status = out[9..12].parse().unwrap();
        (status, out)
    }

    type Phone = WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>;

    fn phone(port: u16, origin: Option<String>) -> Result<Phone, tungstenite::Error> {
        let mut req = format!("ws://127.0.0.1:{port}/ws/{ROOM}?role=guest")
            .into_client_request()
            .unwrap();
        if let Some(o) = origin {
            req.headers_mut().insert("Origin", o.parse().unwrap());
        }
        let (mut ws, _) = tungstenite::connect(req)?;
        if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_mut() {
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        }
        Ok(ws)
    }

    fn next_text(ws: &mut Phone) -> serde_json::Value {
        loop {
            match ws.read().unwrap() {
                Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
                _ => continue,
            }
        }
    }

    fn wait_events(s: &LocalServer, n: usize) -> Vec<LinkEvent> {
        let t = Instant::now();
        let mut got = Vec::new();
        while got.len() < n {
            assert!(t.elapsed() < Duration::from_secs(5), "only got {got:?}");
            got.extend(s.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    #[test]
    fn serves_the_phone_page_only_for_its_own_room() {
        let (s, port) = server();
        let (status, page) = get(port, &format!("/r/{ROOM}"));
        assert_eq!(status, 200);
        assert!(page.contains("Content-Security-Policy: default-src 'none'"));
        assert!(page.contains(&format!("ws://127.0.0.1:{port}")));
        assert!(page.contains("/p/phone.js"));
        assert_eq!(get(port, "/r/zzzzzzzzzzzzzzzzzzzzzz").0, 404);
        assert_eq!(get(port, "/p/phone.js").0, 200);
        assert_eq!(get(port, "/p/../../etc/passwd").0, 404);
        assert_eq!(get(port, "/").0, 200);
        // This computer loading its own page doesn't count as a phone.
        assert_eq!(s.phone_reached(), None);
        // The encryption for plain http pages, and the old-code note.
        let (status, gcm) = get(port, "/p/gcm.js");
        assert!(status == 200 && gcm.contains("AbyssalGcm"));
        assert!(!s.old_code_seen());
        assert_eq!(get(port, "/r/zzzzzzzzzzzzzzzzzzzzzz/old-code").0, 404);
        assert!(!s.old_code_seen());
        assert_eq!(get(port, &format!("/r/{ROOM}/old-code")).0, 200);
        assert!(s.old_code_seen());
        // The KJ's remote page, for this room only.
        let (status, page) = get(port, &format!("/k/{ROOM}"));
        assert!(status == 200 && page.contains("/p/remote.js"), "{page}");
        assert!(page.contains("Content-Security-Policy: default-src 'none'"));
        assert_eq!(get(port, "/k/zzzzzzzzzzzzzzzzzzzzzz").0, 404);
        assert_eq!(get(port, "/p/remote.js").0, 200);
    }

    #[test]
    fn a_phone_talks_to_the_desktop_as_through_the_relay() {
        let (s, port) = server();
        let mut p = phone(port, Some(format!("http://127.0.0.1:{port}"))).unwrap();
        assert_eq!(next_text(&mut p)["t"], "hello");
        let LinkEvent::Join(c) = wait_events(&s, 1).remove(0) else {
            panic!("no join")
        };
        // Phone -> desktop.
        p.send(Message::text(r#"{"d":"from-phone"}"#)).unwrap();
        assert_eq!(
            wait_events(&s, 1),
            vec![LinkEvent::Msg {
                conn: c.clone(),
                sealed: "from-phone".into()
            }]
        );
        // Desktop -> one phone, and in parts.
        s.send(ToRelay::To {
            to: c.clone(),
            d: "to-phone".into(),
            part: Some([0, 2]),
        });
        let m = next_text(&mut p);
        assert_eq!(
            (m["t"].as_str(), m["d"].as_str()),
            (Some("msg"), Some("to-phone"))
        );
        assert_eq!(m["part"], serde_json::json!([0, 2]));
        // Everyone.
        s.send(ToRelay::All {
            all: true,
            d: "to-all".into(),
        });
        assert_eq!(next_text(&mut p)["d"], "to-all");
        // Removed by the host: closed with the code the page knows.
        s.send(ToRelay::Kick { kick: c.clone() });
        assert_eq!(wait_events(&s, 1), vec![LinkEvent::Leave(c.clone())]);
        let code = loop {
            match p.read() {
                Ok(Message::Close(Some(f))) => break u16::from(f.code),
                Ok(_) => continue,
                Err(e) => panic!("{e}"),
            }
        };
        assert_eq!(code, 4003);
    }

    #[test]
    fn answers_a_phone_checking_its_connection() {
        let (s, port) = server();
        let mut p = phone(port, None).unwrap();
        next_text(&mut p);
        wait_events(&s, 1);
        p.send(Message::text("ping")).unwrap();
        let answer = loop {
            match p.read().unwrap() {
                Message::Text(t) => break t.to_string(),
                _ => continue,
            }
        };
        assert_eq!(answer, "pong");
        // Between the phone and the server only: not passed to the desktop.
        assert!(s.poll().is_empty());
    }

    #[test]
    fn closing_the_room_tells_phones() {
        let (s, port) = server();
        let mut p = phone(port, None).unwrap();
        next_text(&mut p);
        wait_events(&s, 1);
        s.send(ToRelay::Close { close: true });
        assert_eq!(next_text(&mut p)["t"], "closed");
        match p.read() {
            Ok(Message::Close(Some(f))) => assert_eq!(u16::from(f.code), 4001),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn refuses_other_websites_rooms_and_floods() {
        let (s, port) = server();
        // Another website the guest has open.
        assert!(phone(port, Some("http://evil.example".into())).is_err());
        // Another room.
        let req = format!("ws://127.0.0.1:{port}/ws/zzzzzzzzzzzzzzzzzzzzzz?role=guest");
        assert!(tungstenite::connect(req).is_err());
        // A website that pointed its own name at this computer (DNS
        // rebinding): its requests say its name, so they get nothing.
        for path in ["/", &format!("/r/{ROOM}"), "/p/phone.js"] {
            let (status, _) = get_as(port, path, &format!("evil.example:{port}"));
            assert_eq!(status, 421, "{path}");
        }
        assert_eq!(get_as(port, "/", "127.0.0.1:1").0, 421, "another port");
        let mut req = format!("ws://127.0.0.1:{port}/ws/{ROOM}?role=guest")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("Host", format!("evil.example:{port}").parse().unwrap());
        req.headers_mut().insert(
            "Origin",
            format!("http://evil.example:{port}").parse().unwrap(),
        );
        assert!(tungstenite::connect(req).is_err());
        assert!(s.poll().is_empty());
        // Too many messages at once: told to slow down, not passed on.
        let mut p = phone(port, None).unwrap();
        next_text(&mut p);
        let LinkEvent::Join(c) = wait_events(&s, 1).remove(0) else {
            panic!("no join")
        };
        for _ in 0..25 {
            p.send(Message::text(r#"{"d":"x"}"#)).unwrap();
        }
        let mut slow = 0;
        while slow == 0 {
            if next_text(&mut p)["t"] == "slow" {
                slow += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        let msgs = s
            .poll()
            .into_iter()
            .filter(|e| matches!(e, LinkEvent::Msg { .. }))
            .count();
        assert!(msgs <= BURST as usize, "{msgs} passed");
        // Too big: the phone is disconnected.
        p.send(Message::text(format!(
            r#"{{"d":"{}"}}"#,
            "x".repeat(MAX_GUEST_MSG)
        )))
        .unwrap();
        let t = Instant::now();
        while !s.poll().contains(&LinkEvent::Leave(c.clone())) {
            assert!(t.elapsed() < Duration::from_secs(5), "not disconnected");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_busy_port_is_reported_and_retried() {
        let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let s = LocalServer::start(Ipv4Addr::LOCALHOST, port, ROOM, None);
        let t = Instant::now();
        loop {
            if let LinkStatus::Connecting {
                last_error: Some(e),
                ..
            } = s.status()
            {
                assert!(e.contains("already in use"), "{e}");
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(taken);
        while s.status() != LinkStatus::Online {
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", s.status());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn picks_the_address_phones_can_reach() {
        let a = |ip: [u8; 4], name: &str| LanAddress {
            ip: Ipv4Addr::from(ip),
            interface: name.into(),
        };
        let list = vec![
            a([192, 168, 1, 20], "wlan0"),
            a([10, 0, 0, 5], "eth0"),
            a([172, 17, 0, 1], "docker0"),
        ];
        // The host's pick, if it's here.
        assert_eq!(
            pick_address("10.0.0.5", &list, None),
            Some(Ipv4Addr::new(10, 0, 0, 5))
        );
        // Otherwise the one the computer uses to reach the network...
        assert_eq!(
            pick_address("192.168.9.9", &list, Some(Ipv4Addr::new(10, 0, 0, 5))),
            Some(Ipv4Addr::new(10, 0, 0, 5))
        );
        // ...unless that's a virtual adapter.
        assert_eq!(
            pick_address("", &list, Some(Ipv4Addr::new(172, 17, 0, 1))),
            Some(Ipv4Addr::new(192, 168, 1, 20))
        );
        assert_eq!(pick_address("", &[], None), None);
        assert!(list[2].is_virtual() && !list[0].is_virtual());
        // A public address is only used when there's nothing private (or
        // the host picks it).
        let public = vec![a([203, 0, 113, 7], "eth0"), a([192, 168, 1, 20], "wlan0")];
        let route = Some(Ipv4Addr::new(203, 0, 113, 7));
        assert_eq!(
            pick_address("", &public, route),
            Some(Ipv4Addr::new(192, 168, 1, 20))
        );
        assert_eq!(
            pick_address("203.0.113.7", &public, route),
            Some(Ipv4Addr::new(203, 0, 113, 7))
        );
        assert_eq!(
            pick_address("", &public[..1], route),
            Some(Ipv4Addr::new(203, 0, 113, 7))
        );
        for (ip, private) in [
            ([10, 1, 2, 3], true),
            ([172, 16, 0, 1], true),
            ([172, 32, 0, 1], false),
            ([192, 168, 0, 9], true),
            ([169, 254, 3, 4], true),
            ([100, 64, 0, 1], true),
            ([100, 128, 0, 1], false),
            ([8, 8, 8, 8], false),
        ] {
            assert_eq!(is_private_address(Ipv4Addr::from(ip)), private, "{ip:?}");
        }
    }

    #[test]
    fn room_ids_compare_exactly() {
        assert!(same_room(ROOM, ROOM));
        assert!(!same_room(&ROOM[..21], ROOM));
        let mut other = ROOM.to_string();
        other.replace_range(21.., "!");
        assert!(!same_room(&other, ROOM));
        assert!(!same_room("", ROOM));
    }

    #[test]
    fn only_other_devices_count_as_a_phone_getting_through() {
        let own = Ipv4Addr::new(192, 168, 1, 20);
        assert!(from_another_device(
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 31)),
            own
        ));
        assert!(!from_another_device(IpAddr::V4(own), own));
        assert!(!from_another_device(IpAddr::V4(Ipv4Addr::LOCALHOST), own));
        assert!(!from_another_device("::1".parse().unwrap(), own));
    }

    #[test]
    fn wifi_codes_escape_special_characters() {
        assert_eq!(
            wifi_qr_text("Bar; \"Main\"", "p:a,s\\s"),
            r#"WIFI:T:WPA;S:Bar\; \"Main\";P:p\:a\,s\\s;;"#
        );
        assert_eq!(wifi_qr_text("Open", ""), "WIFI:T:nopass;S:Open;;");
    }
}
