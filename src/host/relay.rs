//! The desktop's connection to the relay: one WebSocket, out from this
//! computer (so no port forwarding or firewall prompt), on its own thread.
//!
//! It reconnects by itself with backoff when the internet drops, keeps the
//! link alive with pings, and hands everything the relay says to the Host
//! screen as [`LinkEvent`]s. It knows nothing about guests or songs:
//! `phones.rs` decides what to send.
//!
//! Playback never waits on it: losing the relay only pauses phone requests.

use super::protocol::{FromRelay, ToRelay, RELAY_PROTO};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// How long to wait for the relay to answer at all.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// Reads wake up this often to send what's waiting.
const POLL: Duration = Duration::from_millis(40);
/// A ping every so often keeps the connection (and NAT routers) alive...
const PING_EVERY: Duration = Duration::from_secs(25);
/// ...and a link that's said nothing for this long is treated as dead.
const SILENT_LIMIT: Duration = Duration::from_secs(70);
const BACKOFF_FIRST: Duration = Duration::from_millis(500);
const BACKOFF_MAX: Duration = Duration::from_secs(15);
/// After the relay refuses this room (wrong secret, other version), wait
/// longer before trying again.
const REFUSED_RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Connecting {
        /// Failed tries since the last good connection.
        attempt: u32,
        last_error: Option<String>,
    },
    Online,
    /// The relay said no (it will be tried again now and then).
    Refused(String),
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// Connected; these phones are already in the room.
    Online {
        guests: Vec<String>,
    },
    Offline,
    Join(String),
    Leave(String),
    Msg {
        conn: String,
        sealed: String,
    },
}

enum Out {
    Send(ToRelay),
    Stop,
}

/// A running connection to the relay. Dropping it stops the thread.
pub struct RelayLink {
    tx: Sender<Out>,
    events: Receiver<LinkEvent>,
    status: Arc<Mutex<LinkStatus>>,
}

/// The WebSocket URL for hosting `room` on the relay at `base`
/// (`https://relay.example` → `wss://relay.example/ws/<room>?role=host`).
pub fn host_url(base: &str, room: &str) -> Result<String, String> {
    let base = base.trim().trim_end_matches('/');
    let rest = if let Some(r) = base.strip_prefix("https://") {
        format!("wss://{r}")
    } else if let Some(r) = base.strip_prefix("http://") {
        format!("ws://{r}")
    } else {
        return Err("The relay address must start with https://".into());
    };
    Ok(format!("{rest}/ws/{room}?role=host"))
}

/// The link guests open (the QR code): the key is after `#`, which
/// browsers never send to the relay.
pub fn guest_link(base: &str, room: &str, key: &str) -> String {
    format!("{}/r/{room}#k={key}", base.trim().trim_end_matches('/'))
}

/// The KJ's remote code: the remote page, with the one-time pairing key
/// after `#` (`remote.rs`).
pub fn remote_link(base: &str, room: &str, pairing: &str) -> String {
    format!("{}/k/{room}#p={pairing}", base.trim().trim_end_matches('/'))
}

/// Which version of the remote page a relay serves (0: none, an older
/// relay). Blocking: run it off the UI thread.
pub fn remote_version(base: &str) -> Result<u64, String> {
    let base = base.trim().trim_end_matches('/');
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .get(format!("{base}/health"))
        .call()
        .map_err(|e| format!("Couldn't reach the relay ({e})"))?;
    let body = resp
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .unwrap_or_default();
    let health: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| "The relay didn't answer properly.".to_string())?;
    Ok(health["remote"].as_u64().unwrap_or(0))
}

/// The biggest message accepted from the relay. Phones' messages are at
/// most 16 KB; this only stops a misbehaving relay from wasting memory.
const MAX_FROM_RELAY: usize = 1024 * 1024;

fn ws_config() -> tungstenite::protocol::WebSocketConfig {
    tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_FROM_RELAY))
        .max_frame_size(Some(MAX_FROM_RELAY))
}

/// "Test connection": is there an Abyssal relay at `base` that this app
/// can use? Checks `/health`, then opens a phone-style WebSocket to a
/// throwaway room (so a proxy that breaks WebSockets is caught too).
/// Blocking: run it off the UI thread.
pub fn test_relay(base: &str) -> Result<String, String> {
    let base = base.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return Err("The address must start with https://".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .get(format!("{base}/health"))
        .call()
        .map_err(|e| format!("Couldn't reach it ({e})"))?;
    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .unwrap_or_default();
    let health: serde_json::Value = serde_json::from_str(&body).map_err(|_| {
        format!("Something answered (HTTP {status}), but it isn't an Abyssal relay.")
    })?;
    if health["app"] != "abyssal-relay" {
        return Err("Something answered, but it isn't an Abyssal relay.".into());
    }
    let proto = health["proto"].as_u64().unwrap_or(0);
    if proto != RELAY_PROTO as u64 {
        return Err(format!(
            "It's an Abyssal relay, but version {proto}; this app needs version {RELAY_PROTO}. Update the relay."
        ));
    }
    let room = super::e2e::room_id(&super::e2e::new_secret());
    let ws_url = host_url(base, &room)?.replace("?role=host", "?role=guest");
    let req = ws_url
        .as_str()
        .into_client_request()
        .map_err(|e| e.to_string())?;
    let uri = req.uri().clone();
    let host = uri.host().unwrap_or_default().to_string();
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or_else(|| format!("Can't find {host}"))?;
    let tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| e.to_string())?;
    let _ = tcp.set_read_timeout(Some(CONNECT_TIMEOUT));
    let (mut ws, _) = tungstenite::client_tls_with_config(req, tcp, Some(ws_config()), None)
        .map_err(|e| format!("The relay answered, but its live connections don't work ({e})"))?;
    let hello = ws
        .read()
        .map_err(|e| format!("The relay's live connections don't work ({e})"))?;
    let _ = ws.close(None);
    if !hello.to_text().unwrap_or("").contains("\"hello\"") {
        return Err("The relay's live connections don't answer as expected.".into());
    }
    Ok(if base.starts_with("http://") {
        "It works. (It isn't https, so phones can only use it on this computer.)".into()
    } else {
        "It works: phones can use this relay.".into()
    })
}

impl RelayLink {
    pub fn start(
        base: &str,
        room: &str,
        secret: &str,
        repaint: Option<Box<dyn Fn() + Send>>,
    ) -> RelayLink {
        let (tx, rx) = channel();
        let (etx, events) = channel();
        let status = Arc::new(Mutex::new(LinkStatus::Connecting {
            attempt: 0,
            last_error: None,
        }));
        let url = host_url(base, room);
        let secret = secret.to_string();
        let st = status.clone();
        std::thread::Builder::new()
            .name("host-relay".into())
            .spawn(move || {
                let ping: Box<dyn Fn() + Send> = repaint.unwrap_or_else(|| Box::new(|| {}));
                run(url, secret, rx, etx, st, ping)
            })
            .expect("couldn't start the relay thread");
        RelayLink { tx, events, status }
    }

    pub fn send(&self, msg: ToRelay) {
        let _ = self.tx.send(Out::Send(msg));
    }

    pub fn poll(&self) -> Vec<LinkEvent> {
        self.events.try_iter().collect()
    }

    pub fn status(&self) -> LinkStatus {
        self.status.lock().unwrap().clone()
    }
}

impl Drop for RelayLink {
    fn drop(&mut self) {
        let _ = self.tx.send(Out::Stop);
    }
}

type Ws = WebSocket<MaybeTlsStream<TcpStream>>;

fn set(status: &Mutex<LinkStatus>, s: LinkStatus, repaint: &dyn Fn()) {
    *status.lock().unwrap() = s;
    repaint();
}

/// Why a connection attempt failed, and whether to retry soon.
enum Failure {
    Retry(String),
    Refused(String),
}

fn connect(url: &str, secret: &str) -> Result<Ws, Failure> {
    let mut req = url
        .into_client_request()
        .map_err(|e| Failure::Refused(format!("Bad relay address ({e})")))?;
    req.headers_mut().insert(
        "X-Abyssal-Secret",
        secret
            .parse()
            .map_err(|_| Failure::Refused("Bad room secret".into()))?,
    );
    req.headers_mut().insert(
        "User-Agent",
        concat!("AbyssalCDG/", env!("CARGO_PKG_VERSION"))
            .parse()
            .expect("ASCII"),
    );
    let uri = req.uri().clone();
    let host = uri.host().unwrap_or_default().to_string();
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    let addrs: Vec<_> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| Failure::Retry(format!("Can't find {host} ({e})")))?
        .collect();
    let mut last = None;
    let mut tcp = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, CONNECT_TIMEOUT) {
            Ok(s) => {
                tcp = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let tcp = tcp.ok_or_else(|| {
        Failure::Retry(match last {
            Some(e) => format!("Can't reach {host} ({e})"),
            None => format!("Can't find {host}"),
        })
    })?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = tcp.set_write_timeout(Some(CONNECT_TIMEOUT));
    match tungstenite::client_tls_with_config(req, tcp, Some(ws_config()), None) {
        Ok((ws, _)) => {
            if let Some(s) = tcp_of(&ws) {
                let _ = s.set_read_timeout(Some(POLL));
            }
            Ok(ws)
        }
        Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(resp))) => {
            let code = resp.status().as_u16();
            let body = resp
                .body()
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).trim().to_string())
                .unwrap_or_default();
            let msg = format!(
                "The relay said {code}{}",
                if body.is_empty() {
                    String::new()
                } else {
                    format!(": {body}")
                }
            );
            if code == 403 || code == 404 || code == 400 || code == 426 {
                Err(Failure::Refused(msg))
            } else {
                Err(Failure::Retry(msg))
            }
        }
        Err(e) => Err(Failure::Retry(format!("Couldn't connect ({e})"))),
    }
}

fn tcp_of(ws: &Ws) -> Option<&TcpStream> {
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => Some(s),
        MaybeTlsStream::Rustls(s) => Some(s.get_ref()),
        #[allow(unreachable_patterns)]
        _ => None,
    }
}

fn run(
    url: Result<String, String>,
    secret: String,
    rx: Receiver<Out>,
    events: Sender<LinkEvent>,
    status: Arc<Mutex<LinkStatus>>,
    repaint: Box<dyn Fn() + Send>,
) {
    let url = match url {
        Ok(u) => u,
        Err(e) => {
            set(&status, LinkStatus::Refused(e), &*repaint);
            // Nothing to do until stopped.
            while !matches!(rx.recv(), Ok(Out::Stop) | Err(_)) {}
            set(&status, LinkStatus::Stopped, &*repaint);
            return;
        }
    };
    let mut attempt = 0u32;
    let mut backoff = BACKOFF_FIRST;
    // Messages queued while offline are dropped: on reconnecting, phones.rs
    // sends everyone a fresh state anyway.
    'outer: loop {
        match connect(&url, &secret) {
            Ok(mut ws) => {
                attempt = 0;
                backoff = BACKOFF_FIRST;
                let mut stop = false;
                let res = session(&mut ws, &rx, &events, &status, &*repaint, &mut stop);
                let _ = ws.close(None);
                let _ = ws.flush();
                let _ = events.send(LinkEvent::Offline);
                if stop {
                    break 'outer;
                }
                attempt += 1;
                set(
                    &status,
                    LinkStatus::Connecting {
                        attempt,
                        last_error: res.err(),
                    },
                    &*repaint,
                );
            }
            Err(Failure::Retry(e)) => {
                attempt += 1;
                set(
                    &status,
                    LinkStatus::Connecting {
                        attempt,
                        last_error: Some(e),
                    },
                    &*repaint,
                );
            }
            Err(Failure::Refused(e)) => {
                set(&status, LinkStatus::Refused(e), &*repaint);
                backoff = REFUSED_RETRY;
            }
        }
        // Wait before retrying (a little random, so many apps don't retry
        // in step), but stop at once if asked.
        let jitter = Duration::from_millis(getrandom::u64().unwrap_or(0) % 250);
        let until = Instant::now() + backoff + jitter;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(Out::Stop) | Err(RecvTimeoutError::Disconnected) => break 'outer,
                Ok(Out::Send(_)) => {} // offline: dropped (see above)
                Err(RecvTimeoutError::Timeout) => break,
            }
        }
        if backoff < REFUSED_RETRY {
            backoff = (backoff * 2).min(BACKOFF_MAX);
        }
    }
    set(&status, LinkStatus::Stopped, &*repaint);
}

/// One connected session; returns why it ended.
fn session(
    ws: &mut Ws,
    rx: &Receiver<Out>,
    events: &Sender<LinkEvent>,
    status: &Mutex<LinkStatus>,
    repaint: &dyn Fn(),
    stop: &mut bool,
) -> Result<(), String> {
    let mut heard = Instant::now();
    let mut pinged = Instant::now();
    let mut greeted = false;
    loop {
        // Send everything waiting.
        loop {
            match rx.try_recv() {
                Ok(Out::Send(m)) => {
                    let text = serde_json::to_string(&m).expect("envelopes serialize");
                    ws.write(Message::text(text)).map_err(|e| e.to_string())?;
                }
                Ok(Out::Stop) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    *stop = true;
                    return Ok(());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
            }
        }
        if pinged.elapsed() >= PING_EVERY {
            ws.write(Message::Ping(Vec::new().into()))
                .map_err(|e| e.to_string())?;
            pinged = Instant::now();
        }
        match ws.flush() {
            Ok(()) => {}
            Err(tungstenite::Error::Io(e)) if would_block(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
        if heard.elapsed() >= SILENT_LIMIT {
            return Err("The relay stopped answering".into());
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                heard = Instant::now();
                let Ok(m) = serde_json::from_str::<FromRelay>(t.as_str()) else {
                    continue;
                };
                let ev = match m {
                    FromRelay::Hello { proto, guests } => {
                        if proto != RELAY_PROTO {
                            set(
                                status,
                                LinkStatus::Refused(format!(
                                    "The relay speaks version {proto}; this app needs version {RELAY_PROTO}. Update the relay (or the app)."
                                )),
                                repaint,
                            );
                            return Err("relay version".into());
                        }
                        greeted = true;
                        set(status, LinkStatus::Online, repaint);
                        LinkEvent::Online { guests }
                    }
                    _ if !greeted => continue,
                    FromRelay::Join { c } => LinkEvent::Join(c),
                    FromRelay::Leave { c } => LinkEvent::Leave(c),
                    FromRelay::Msg { c, d } => LinkEvent::Msg { conn: c, sealed: d },
                    FromRelay::Unknown => continue,
                };
                if events.send(ev).is_err() {
                    *stop = true;
                    return Ok(());
                }
                repaint();
            }
            Ok(Message::Close(f)) => {
                return Err(match f {
                    Some(f) if !f.reason.is_empty() => {
                        format!("The relay closed the connection: {}", f.reason)
                    }
                    _ => "The relay closed the connection".into(),
                })
            }
            Ok(_) => heard = Instant::now(), // pong, ping, binary
            // Nothing arrived within POLL: back to the top to send what's
            // waiting.
            Err(tungstenite::Error::Io(e)) if would_block(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn would_block(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_addresses() {
        assert_eq!(
            host_url("https://relay.example.com/", "ROOM").unwrap(),
            "wss://relay.example.com/ws/ROOM?role=host"
        );
        assert_eq!(
            host_url(" http://127.0.0.1:8787 ", "R").unwrap(),
            "ws://127.0.0.1:8787/ws/R?role=host"
        );
        assert!(host_url("relay.example.com", "R").is_err());
        assert_eq!(
            guest_link("https://relay.example.com/", "R", "K"),
            "https://relay.example.com/r/R#k=K"
        );
    }

    #[test]
    fn an_unreachable_relay_keeps_retrying_and_stops_when_dropped() {
        // Port 9 on localhost: nothing listens there.
        let link = RelayLink::start("http://127.0.0.1:9", "R", &"s".repeat(43), None);
        let t = Instant::now();
        loop {
            if let LinkStatus::Connecting {
                attempt,
                last_error: Some(_),
            } = link.status()
            {
                assert!(attempt >= 1);
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", link.status());
            std::thread::sleep(Duration::from_millis(20));
        }
        let status = link.status.clone();
        drop(link);
        let t = Instant::now();
        while *status.lock().unwrap() != LinkStatus::Stopped {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Against a real relay: `relay/` running under `npx wrangler dev`.
    /// `ABYSSAL_TEST_RELAY=http://127.0.0.1:8787 cargo test real_relay -- --ignored`
    #[test]
    #[ignore]
    fn real_relay_routes_between_host_and_phones() {
        use super::super::e2e;
        let base = std::env::var("ABYSSAL_TEST_RELAY").expect("set ABYSSAL_TEST_RELAY");
        let wait = |step: u32, link: &RelayLink, want: &dyn Fn(&LinkEvent) -> bool| -> LinkEvent {
            let t = Instant::now();
            loop {
                for ev in link.poll() {
                    if want(&ev) {
                        return ev;
                    }
                }
                assert!(
                    t.elapsed() < Duration::from_secs(10),
                    "step {step} timed out: {:?}",
                    link.status()
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let secret = e2e::new_secret();
        let room = e2e::room_id(&secret);

        // Someone without the secret can't host the room.
        let thief = RelayLink::start(&base, &room, &e2e::new_secret(), None);
        let t = Instant::now();
        while !matches!(thief.status(), LinkStatus::Refused(ref m) if m.contains("403")) {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "{:?}",
                thief.status()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(thief);

        let host = RelayLink::start(&base, &room, &secret, None);
        wait(1, &host, &|e| matches!(e, LinkEvent::Online { .. }));
        assert_eq!(host.status(), LinkStatus::Online);

        // A phone joins; the relay gives it an ID and tells the host.
        let ws_base = base.replacen("http", "ws", 1);
        let (mut phone, _) =
            tungstenite::connect(format!("{ws_base}/ws/{room}?role=guest")).unwrap();
        let hello = phone.read().unwrap().into_text().unwrap();
        assert!(hello.contains(r#""host":true"#), "{hello}");
        let LinkEvent::Join(conn) = wait(2, &host, &|e| matches!(e, LinkEvent::Join(_))) else {
            unreachable!()
        };
        // Phone -> host.
        phone
            .send(Message::text(r#"{"d":"sealed-from-phone"}"#))
            .unwrap();
        let ev = wait(3, &host, &|e| matches!(e, LinkEvent::Msg { .. }));
        assert_eq!(
            ev,
            LinkEvent::Msg {
                conn: conn.clone(),
                sealed: "sealed-from-phone".into()
            }
        );
        // Host -> phone, in parts.
        for m in super::super::protocol::to_one(&conn, "y".repeat(300 * 1024)) {
            host.send(m);
        }
        let mut got = String::new();
        let mut parts = 0;
        while got.len() < 300 * 1024 {
            let t = phone.read().unwrap().into_text().unwrap();
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            assert_eq!(v["t"], "msg");
            assert_eq!(v["part"][1], 2);
            got.push_str(v["d"].as_str().unwrap());
            parts += 1;
        }
        assert_eq!(parts, 2);
        // A phone's message that's too big closes it.
        let (mut big, _) = tungstenite::connect(format!("{ws_base}/ws/{room}?role=guest")).unwrap();
        big.read().unwrap();
        let _ = big.send(Message::text(format!(
            r#"{{"d":"{}"}}"#,
            "z".repeat(20_000)
        )));
        loop {
            match big.read() {
                Ok(Message::Close(Some(f))) => {
                    assert_eq!(u16::from(f.code), 1009);
                    let _ = big.flush(); // answer the close, as browsers do
                    break;
                }
                Ok(_) => {}
                Err(e) => panic!("expected a close frame, got {e}"),
            }
        }
        // Kicked by the host.
        host.send(ToRelay::Kick { kick: conn.clone() });
        loop {
            match phone.read() {
                Ok(Message::Close(Some(f))) => {
                    assert_eq!(u16::from(f.code), 4003);
                    let _ = phone.flush();
                    break;
                }
                Ok(_) => {}
                Err(e) => panic!("expected a close frame, got {e}"),
            }
        }
        let LinkEvent::Leave(left) = wait(
            4,
            &host,
            &|e| matches!(e, LinkEvent::Leave(c) if *c == conn),
        ) else {
            unreachable!()
        };
        assert_eq!(left, conn);
        // The host goes; phones are told; it comes back with the room intact.
        let (mut p2, _) = tungstenite::connect(format!("{ws_base}/ws/{room}?role=guest")).unwrap();
        p2.read().unwrap();
        drop(host);
        loop {
            let t = p2.read().unwrap().into_text().unwrap();
            if t.contains(r#""t":"host","on":false"#) {
                break;
            }
        }
        let host = RelayLink::start(&base, &room, &secret, None);
        let LinkEvent::Online { guests } =
            wait(5, &host, &|e| matches!(e, LinkEvent::Online { .. }))
        else {
            unreachable!()
        };
        assert_eq!(guests.len(), 1, "the phone still connected is listed");
        loop {
            let t = p2.read().unwrap().into_text().unwrap();
            if t.contains(r#""t":"host","on":true"#) {
                break;
            }
        }
        // Closing the room disconnects every phone.
        host.send(ToRelay::Close { close: true });
        loop {
            match p2.read() {
                Ok(Message::Close(Some(f))) => {
                    assert_eq!(u16::from(f.code), 4001);
                    break;
                }
                Ok(_) => {}
                Err(e) => panic!("expected a close frame, got {e}"),
            }
        }
    }

    #[test]
    fn testing_an_address_that_isnt_a_relay() {
        assert!(test_relay("relay.example.com").is_err());
        let e = test_relay("http://127.0.0.1:9").unwrap_err();
        assert!(e.contains("Couldn't reach"), "{e}");
    }

    #[test]
    fn a_bad_address_is_refused_without_trying() {
        let link = RelayLink::start("ftp://x", "R", "s", None);
        let t = Instant::now();
        while !matches!(link.status(), LinkStatus::Refused(_)) {
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
