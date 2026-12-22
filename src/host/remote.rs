//! The KJ's own phone as a remote for the show.
//!
//! Guests' phones all share the room key, so a remote can't use it: any
//! guest could then send what the remote sends. Instead:
//!
//! 1. **Pairing.** The KJ asks for a remote code, shown only on the laptop.
//!    Its link carries a one-time pairing key (after `#`, like the room
//!    key). The first phone to send a sealed `pair` with it uses it up;
//!    after [`PAIR_FOR`] it's no good either.
//! 2. **The OK.** The laptop asks "A phone wants to control the show.
//!    Allow it?". Only then does that phone get the remote's own key,
//!    sealed with the pairing key. A photo of the code is no use without
//!    that click.
//! 3. **Each connection proves itself.** A phone with the remote key says
//!    `hello`; the app answers with a fresh random challenge for that
//!    connection, and every command carries it and a rising number. A
//!    sealed message copied off the network and sent again, on that
//!    connection or another, is refused.
//!
//! One remote at a time: allowing a new one cuts off the old. The key
//! lives only in memory ("once a night": it's gone when the app closes,
//! the room closes or a new night starts) unless the KJ ticks "Remember my
//! phone", when `phones.rs` saves it with the room.
//!
//! No network here and no clock of its own (`now` is passed in), so all
//! of it is unit-tested. `phones.rs` feeds it the messages the room key
//! couldn't open, and sends what it returns.

use super::e2e::{self, Dir, RoomCrypto};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// How long a remote code works, unused.
pub const PAIR_FOR: Duration = Duration::from_secs(5 * 60);
/// Version of the remote's messages (the remote page's `PROTOCOL`).
pub const VERSION: u32 = 1;
/// Challenges kept at once (one per connection that said hello lately).
const MAX_CHALLENGES: usize = 4;
/// Longest device description shown to the KJ.
const MAX_DEVICE_CHARS: usize = 30;

/// From the remote page (inside the sealed text).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
enum FromRemote {
    /// Sealed with the pairing key: "let me be the remote".
    Pair {
        #[serde(default)]
        device: String,
    },
    /// Sealed with the remote key: a new connection.
    Hello { v: u32 },
    /// Sealed with the remote key: `s` is this connection's challenge,
    /// `n` rises with every command.
    Cmd { s: String, n: u64, c: Command },
}

/// What the remote asks the show to do. Values are checked where they're
/// applied (`night.rs`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Command {
    /// The page is ready (its first command on a connection).
    Ready,
    Pause,
    Resume,
    /// Stop this song (the page asks first).
    Stop,
    /// Start the next singer, ending this song if one is on (the page
    /// asks first then).
    Next,
    /// The main volume, in percent (0 to 150).
    Volume {
        v: u16,
    },
    /// This song's own volume, in dB.
    SongDb {
        db: i8,
    },
    /// Background music between singers on or off.
    Music {
        on: bool,
    },
    /// A singer one place up or down the rotation.
    Move {
        singer: u32,
        up: bool,
    },
    /// Play a sound board pad (added in 0.5.7).
    Pad {
        id: u32,
    },
    /// Stop the sound board's pads.
    PadsStop,
}

/// What the remote shows: sent when it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct State {
    /// The song on now.
    pub now: Option<Now>,
    /// Seconds until the next singer starts by themselves.
    pub countdown: Option<u32>,
    /// Someone is waiting to sing.
    pub can_start: bool,
    /// The main volume, in percent.
    pub volume: u16,
    /// This song's own volume in dB, and the most either way.
    pub song_db: Option<i8>,
    pub max_db: i8,
    /// Background music on (and set up).
    pub music: bool,
    /// The rotation, next up first; then singers with no song yet (no
    /// `title`), who can't be moved.
    pub up: Vec<Up>,
    /// The sound board's pads (none if it isn't on the remote).
    pub pads: Vec<Pad>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Pad {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Now {
    pub name: String,
    pub artist: String,
    pub title: String,
    pub paused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Up {
    pub id: u32,
    pub name: String,
    pub artist: String,
    pub title: String,
    pub away: bool,
}

/// To the remote page (inside the sealed text).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
enum ToRemote {
    /// Pairing key: the laptop is asking the KJ.
    PairWait,
    /// Pairing key: allowed; this is the remote's key.
    Paired { key: String },
    /// Pairing key: not allowed.
    PairNo,
    /// Remote key: prove each command with this.
    Challenge { s: String },
    /// Remote key: wrong version of the page.
    Old,
    /// Remote key: this phone isn't the remote any more.
    Off { why: OffWhy },
    /// Remote key: what's on, for its buttons.
    State(State),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OffWhy {
    /// The KJ pressed Disconnect.
    Host,
    /// Another phone was allowed.
    Replaced,
}

/// What the Phones window shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    None,
    /// The code is up, nobody has scanned it yet.
    Waiting {
        until: Instant,
    },
    /// A phone scanned it: allow it?
    Asking {
        device: String,
    },
    /// The remote is connected and working.
    Connected {
        device: String,
    },
    /// There is a remote, but its phone isn't connected right now.
    Away {
        device: String,
    },
}

/// What a message did, for `phones.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Not a remote's message (or not a valid one): nothing happened.
    Unreadable,
    /// Read and handled; nothing for the show.
    Handled,
    /// A phone scanned the code: the laptop should ask.
    Asking,
    /// A command from the remote, for the show.
    Command(Command),
}

/// A sealed message for one connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Send {
    pub conn: String,
    pub sealed: String,
}

/// The remote key as it's saved with "Remember my phone".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRemote {
    pub key: String,
    pub device: String,
}

struct Pairing {
    key: String,
    crypto: RoomCrypto,
    until: Instant,
    /// The phone that used it up, and what it said it is.
    asking: Option<(String, String)>,
}

struct Active {
    key: String,
    crypto: RoomCrypto,
    device: String,
    /// Challenges given out, newest last: (connection, challenge).
    challenges: Vec<(String, String)>,
    /// The connection that answered its challenge, and its last number.
    bound: Option<(String, String, u64)>,
    /// The state it was last sent (`None`: send it).
    sent: Option<State>,
}

#[derive(Default)]
pub struct Remote {
    room: String,
    pairing: Option<Pairing>,
    active: Option<Active>,
}

impl Remote {
    /// A remote for the room `room` (its ID), with a remembered one.
    pub fn new(room: &str, saved: Option<&SavedRemote>) -> Remote {
        let mut r = Remote {
            room: room.to_string(),
            ..Default::default()
        };
        if let Some(s) = saved {
            r.active = Active::new(room, &s.key, &s.device);
        }
        r
    }

    /// A new remote code: any earlier one stops working. The current
    /// remote carries on until a new one is allowed. Returns the pairing
    /// key, for the link.
    pub fn start_pairing(&mut self, now: Instant) -> String {
        let key = e2e::new_key();
        let crypto = RoomCrypto::new(&self.room, &key).expect("a new key is valid");
        self.pairing = Some(Pairing {
            key: key.clone(),
            crypto,
            until: now + PAIR_FOR,
            asking: None,
        });
        key
    }

    /// The pairing key while the code is up and unused (for its link).
    pub fn pairing_key(&self, now: Instant) -> Option<&str> {
        self.pairing
            .as_ref()
            .filter(|p| p.asking.is_none() && now < p.until)
            .map(|p| p.key.as_str())
    }

    /// Takes the code down (the window closed), unless a phone is asking.
    pub fn stop_pairing(&mut self) {
        if self.pairing.as_ref().is_some_and(|p| p.asking.is_none()) {
            self.pairing = None;
        }
    }

    pub fn status(&self, now: Instant) -> Status {
        if let Some(p) = &self.pairing {
            if let Some((_, device)) = &p.asking {
                return Status::Asking {
                    device: device.clone(),
                };
            }
            if now < p.until {
                return Status::Waiting { until: p.until };
            }
        }
        match &self.active {
            Some(a) if a.bound.is_some() => Status::Connected {
                device: a.device.clone(),
            },
            Some(a) => Status::Away {
                device: a.device.clone(),
            },
            None => Status::None,
        }
    }

    /// The remote to save with "Remember my phone".
    pub fn saved(&self) -> Option<SavedRemote> {
        self.active.as_ref().map(|a| SavedRemote {
            key: a.key.clone(),
            device: a.device.clone(),
        })
    }

    /// A message the room key couldn't open.
    pub fn handle(&mut self, conn: &str, sealed: &str, now: Instant) -> (Event, Vec<Send>) {
        let mut out = Vec::new();
        if let Some(a) = &mut self.active {
            if let Some(m) = open(&a.crypto, sealed) {
                let ev = a.handle(conn, m, &mut out);
                return (ev, out);
            }
        }
        if let Some(p) = &mut self.pairing {
            if p.asking.is_none() && now < p.until {
                if let Some(FromRemote::Pair { device }) = open(&p.crypto, sealed) {
                    p.asking = Some((conn.to_string(), clean_device(&device)));
                    out.push(seal(&p.crypto, conn, &ToRemote::PairWait));
                    return (Event::Asking, out);
                }
            }
        }
        (Event::Unreadable, out)
    }

    /// The KJ allowed the phone that scanned the code. It becomes the
    /// remote, and any earlier one is cut off.
    pub fn allow(&mut self) -> Vec<Send> {
        let mut out = Vec::new();
        let Some(p) = self.pairing.take() else {
            return out;
        };
        let Some((conn, device)) = p.asking else {
            self.pairing = Some(p);
            return out;
        };
        out.extend(self.off(OffWhy::Replaced));
        let key = e2e::new_key();
        self.active = Active::new(&self.room, &key, &device);
        out.push(seal(&p.crypto, &conn, &ToRemote::Paired { key }));
        out
    }

    /// The KJ said no: the code is used up, and nothing changes.
    pub fn deny(&mut self) -> Vec<Send> {
        let Some(p) = self.pairing.take() else {
            return Vec::new();
        };
        match p.asking {
            Some((conn, _)) => vec![seal(&p.crypto, &conn, &ToRemote::PairNo)],
            None => {
                self.pairing = Some(p);
                Vec::new()
            }
        }
    }

    /// Disconnect: the remote's key stops working.
    pub fn disconnect(&mut self) -> Vec<Send> {
        self.off(OffWhy::Host)
    }

    fn off(&mut self, why: OffWhy) -> Vec<Send> {
        let Some(a) = self.active.take() else {
            return Vec::new();
        };
        let mut conns: Vec<&String> = a.challenges.iter().map(|(c, _)| c).collect();
        if let Some((c, _, _)) = &a.bound {
            conns.push(c);
        }
        conns.sort();
        conns.dedup();
        conns
            .into_iter()
            .map(|c| seal(&a.crypto, c, &ToRemote::Off { why }))
            .collect()
    }

    /// Whether a remote is connected (worth making its state for).
    pub fn connected(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.bound.is_some())
    }

    /// The show's state, sent to the remote if it changed.
    pub fn send_state(&mut self, st: &State) -> Vec<Send> {
        let Some(a) = &mut self.active else {
            return Vec::new();
        };
        let Some((conn, _, _)) = &a.bound else {
            return Vec::new();
        };
        if a.sent.as_ref() == Some(st) {
            return Vec::new();
        }
        a.sent = Some(st.clone());
        vec![seal(&a.crypto, conn, &ToRemote::State(st.clone()))]
    }

    /// A phone's connection closed.
    pub fn left(&mut self, conn: &str) {
        if let Some(a) = &mut self.active {
            a.challenges.retain(|(c, _)| c != conn);
            if a.bound.as_ref().is_some_and(|(c, _, _)| c == conn) {
                a.bound = None;
            }
        }
        if let Some(p) = &mut self.pairing {
            if p.asking.as_ref().is_some_and(|(c, _)| c == conn) {
                // It can't be told the answer: it has to scan again.
                self.pairing = None;
            }
        }
    }

    /// Every connection is gone (the link to the phones dropped).
    pub fn reset_connections(&mut self) {
        if let Some(a) = &mut self.active {
            a.challenges.clear();
            a.bound = None;
        }
        if self.pairing.as_ref().is_some_and(|p| p.asking.is_some()) {
            self.pairing = None;
        }
    }

    /// Call now and then: an unused code that ran out goes, and so does a
    /// question nobody answered in time.
    pub fn expire(&mut self, now: Instant) {
        if self.pairing.as_ref().is_some_and(|p| {
            now >= p.until
                + if p.asking.is_some() {
                    PAIR_FOR
                } else {
                    Duration::ZERO
                }
        }) {
            self.pairing = None;
        }
    }
}

impl Active {
    fn new(room: &str, key: &str, device: &str) -> Option<Active> {
        Some(Active {
            key: key.to_string(),
            crypto: RoomCrypto::new(room, key)?,
            device: clean_device(device),
            challenges: Vec::new(),
            bound: None,
            sent: None,
        })
    }

    fn handle(&mut self, conn: &str, m: FromRemote, out: &mut Vec<Send>) -> Event {
        match m {
            FromRemote::Pair { .. } => Event::Unreadable,
            FromRemote::Hello { v } => {
                if v != VERSION {
                    out.push(seal(&self.crypto, conn, &ToRemote::Old));
                    return Event::Handled;
                }
                let s = e2e::random_b64(18);
                self.challenges.retain(|(c, _)| c != conn);
                self.challenges.push((conn.to_string(), s.clone()));
                if self.challenges.len() > MAX_CHALLENGES {
                    self.challenges.remove(0);
                }
                out.push(seal(&self.crypto, conn, &ToRemote::Challenge { s }));
                Event::Handled
            }
            FromRemote::Cmd { s, n, c } => {
                let given = self
                    .challenges
                    .iter()
                    .any(|(cc, ss)| cc == conn && *ss == s);
                if !given {
                    return Event::Unreadable;
                }
                match &mut self.bound {
                    Some((bc, bs, last)) if bc == conn && *bs == s => {
                        if n <= *last {
                            return Event::Unreadable;
                        }
                        *last = n;
                    }
                    // A new connection of the remote's (it reconnected).
                    _ => {
                        self.bound = Some((conn.to_string(), s, n));
                        self.sent = None;
                        // Earlier connections are done with: a command
                        // copied from one of them can't be sent again.
                        self.challenges.retain(|(c, _)| c == conn);
                    }
                }
                Event::Command(c)
            }
        }
    }
}

fn open(crypto: &RoomCrypto, sealed: &str) -> Option<FromRemote> {
    let plain = crypto.open(Dir::FromGuest, sealed).ok()?;
    serde_json::from_slice(&plain).ok()
}

fn seal(crypto: &RoomCrypto, conn: &str, m: &ToRemote) -> Send {
    let text = serde_json::to_vec(m).expect("messages serialize");
    Send {
        conn: conn.to_string(),
        sealed: crypto.seal(Dir::FromHost, &text),
    }
}

/// What a phone says it is ("iPhone"...), safe to show: letters, digits
/// and spaces, kept short.
fn clean_device(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .take(MAX_DEVICE_CHARS)
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        "A phone".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const ROOM: &str = "room-one-xxxxxxxxxxxxx";

    /// The remote page's side.
    struct Page {
        crypto: RoomCrypto,
        s: String,
        n: u64,
    }

    impl Page {
        fn with(key: &str) -> Page {
            Page {
                crypto: RoomCrypto::new(ROOM, key).unwrap(),
                s: String::new(),
                n: 0,
            }
        }
        fn seal(&self, v: Value) -> String {
            self.crypto.seal(Dir::FromGuest, v.to_string().as_bytes())
        }
        fn read(&self, s: &Send) -> Value {
            serde_json::from_slice(&self.crypto.open(Dir::FromHost, &s.sealed).unwrap()).unwrap()
        }
        fn cmd(&mut self) -> String {
            self.n += 1;
            self.seal(json!({"t": "cmd", "s": self.s, "n": self.n, "c": {"do": "ready"}}))
        }
    }

    /// Pairs a phone on `conn` and connects it: the remote's key.
    fn paired(r: &mut Remote, conn: &str, now: Instant) -> Page {
        let pk = r.start_pairing(now);
        let pairing = Page::with(&pk);
        let (ev, out) = r.handle(
            conn,
            &pairing.seal(json!({"t": "pair", "device": "iPhone"})),
            now,
        );
        assert_eq!(ev, Event::Asking);
        assert_eq!(pairing.read(&out[0])["t"], "pair-wait");
        let out = r.allow();
        let got = pairing.read(out.last().unwrap());
        assert_eq!(got["t"], "paired");
        let mut page = Page::with(got["key"].as_str().unwrap());
        connect(r, &mut page, conn, now);
        page
    }

    fn connect(r: &mut Remote, page: &mut Page, conn: &str, now: Instant) {
        let (ev, out) = r.handle(conn, &page.seal(json!({"t": "hello", "v": VERSION})), now);
        assert_eq!(ev, Event::Handled);
        let ch = page.read(&out[0]);
        assert_eq!(ch["t"], "challenge");
        page.s = ch["s"].as_str().unwrap().to_string();
        let (ev, _) = r.handle(conn, &page.cmd(), now);
        assert_eq!(ev, Event::Command(Command::Ready));
    }

    #[test]
    fn a_phone_becomes_the_remote_only_once_the_kj_allows_it() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        assert_eq!(r.status(now), Status::None);
        let pk = r.start_pairing(now);
        assert_eq!(r.pairing_key(now), Some(pk.as_str()));
        assert!(matches!(r.status(now), Status::Waiting { .. }));
        let pairing = Page::with(&pk);
        let (ev, _) = r.handle(
            "c1",
            &pairing.seal(json!({"t": "pair", "device": "iPhone <b>"})),
            now,
        );
        assert_eq!(ev, Event::Asking);
        assert_eq!(
            r.status(now),
            Status::Asking {
                device: "iPhone b".into()
            }
        );
        // The code is used up: a second phone (or the same message again)
        // gets nowhere.
        assert_eq!(r.pairing_key(now), None);
        let (ev, out) = r.handle(
            "c2",
            &pairing.seal(json!({"t": "pair", "device": "x"})),
            now,
        );
        assert_eq!((ev, out.len()), (Event::Unreadable, 0));
        // Until the OK, nothing it could send is a command.
        let mut out = r.allow();
        let paired = pairing.read(&out.pop().unwrap());
        let mut page = Page::with(paired["key"].as_str().unwrap());
        assert_eq!(
            r.status(now),
            Status::Away {
                device: "iPhone b".into()
            }
        );
        connect(&mut r, &mut page, "c1", now);
        assert_eq!(
            r.status(now),
            Status::Connected {
                device: "iPhone b".into()
            }
        );
        // The pairing key isn't the remote's key.
        let fake = pairing.seal(json!({"t": "hello", "v": VERSION}));
        assert_eq!(r.handle("c3", &fake, now).0, Event::Unreadable);
    }

    #[test]
    fn saying_no_uses_the_code_up_and_changes_nothing() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let mut page = paired(&mut r, "c1", now);
        let pk = r.start_pairing(now);
        let other = Page::with(&pk);
        r.handle(
            "c9",
            &other.seal(json!({"t": "pair", "device": "Android"})),
            now,
        );
        let out = r.deny();
        assert_eq!(other.read(&out[0])["t"], "pair-no");
        assert_eq!(
            r.status(now),
            Status::Connected {
                device: "iPhone".into()
            }
        );
        assert_eq!(
            r.handle("c1", &page.cmd(), now).0,
            Event::Command(Command::Ready)
        );
        assert_eq!(
            r.handle("c9", &other.seal(json!({"t": "pair"})), now).0,
            Event::Unreadable
        );
    }

    #[test]
    fn the_code_runs_out_and_an_unanswered_question_goes_too() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let pk = r.start_pairing(now);
        let later = now + PAIR_FOR;
        assert_eq!(r.pairing_key(later), None);
        let page = Page::with(&pk);
        assert_eq!(
            r.handle("c1", &page.seal(json!({"t": "pair"})), later).0,
            Event::Unreadable
        );
        r.expire(later);
        assert_eq!(r.status(later), Status::None);

        let pk = r.start_pairing(now);
        r.handle("c1", &Page::with(&pk).seal(json!({"t": "pair"})), now);
        r.expire(later);
        assert!(matches!(r.status(later), Status::Asking { .. }));
        r.expire(later + PAIR_FOR);
        assert_eq!(r.status(later), Status::None);
        assert!(r.allow().is_empty());
    }

    #[test]
    fn copied_messages_are_refused() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let mut page = paired(&mut r, "c1", now);
        let cmd = page.cmd();
        assert_eq!(r.handle("c1", &cmd, now).0, Event::Command(Command::Ready));
        // Again on the same connection, or on another one.
        assert_eq!(r.handle("c1", &cmd, now).0, Event::Unreadable);
        assert_eq!(r.handle("c2", &cmd, now).0, Event::Unreadable);
        // A copied hello gets a challenge, but it's sealed: the copier
        // can't read it, so it can't make a command with it.
        let hello = page.seal(json!({"t": "hello", "v": VERSION}));
        let (_, out) = r.handle("c2", &hello, now);
        assert_eq!(out.len(), 1);
        assert_eq!(r.handle("c2", &cmd, now).0, Event::Unreadable);
        // And the real remote isn't thrown off by it.
        assert_eq!(
            r.status(now),
            Status::Connected {
                device: "iPhone".into()
            }
        );
        assert_eq!(
            r.handle("c1", &page.cmd(), now).0,
            Event::Command(Command::Ready)
        );
    }

    #[test]
    fn a_command_from_an_earlier_connection_cant_be_sent_again() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let mut page = paired(&mut r, "c1", now);
        let old = page.cmd();
        assert_eq!(r.handle("c1", &old, now).0, Event::Command(Command::Ready));
        // The phone reconnects before "c1" is known to have left (a relay
        // could hold that back).
        page.n = 0;
        connect(&mut r, &mut page, "c2", now);
        assert_eq!(r.handle("c1", &old, now).0, Event::Unreadable);
        assert_eq!(
            r.handle("c2", &page.cmd(), now).0,
            Event::Command(Command::Ready)
        );
    }

    #[test]
    fn the_remote_comes_back_on_a_new_connection() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let mut page = paired(&mut r, "c1", now);
        r.left("c1");
        assert_eq!(
            r.status(now),
            Status::Away {
                device: "iPhone".into()
            }
        );
        page.n = 0;
        connect(&mut r, &mut page, "c7", now);
        assert_eq!(
            r.status(now),
            Status::Connected {
                device: "iPhone".into()
            }
        );
        r.reset_connections();
        assert_eq!(
            r.status(now),
            Status::Away {
                device: "iPhone".into()
            }
        );
    }

    #[test]
    fn the_remote_gets_the_state_when_it_changes_and_its_commands_arrive() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let st = State {
            volume: 100,
            ..Default::default()
        };
        assert!(r.send_state(&st).is_empty(), "no remote yet");
        let mut page = paired(&mut r, "c1", now);
        let out = r.send_state(&st);
        assert_eq!(page.read(&out[0])["t"], "state");
        assert_eq!(page.read(&out[0])["volume"], 100);
        assert!(r.send_state(&st).is_empty(), "unchanged");
        let louder = State {
            volume: 105,
            ..st.clone()
        };
        assert_eq!(r.send_state(&louder).len(), 1);
        // Back on a new connection, it's sent again.
        page.n = 0;
        connect(&mut r, &mut page, "c2", now);
        assert_eq!(r.send_state(&louder)[0].conn, "c2");
        for (c, want) in [
            (json!({"do": "pause"}), Command::Pause),
            (json!({"do": "next"}), Command::Next),
            (json!({"do": "volume", "v": 80}), Command::Volume { v: 80 }),
            (
                json!({"do": "song-db", "db": -3}),
                Command::SongDb { db: -3 },
            ),
            (
                json!({"do": "music", "on": true}),
                Command::Music { on: true },
            ),
            (
                json!({"do": "move", "singer": 4, "up": false}),
                Command::Move {
                    singer: 4,
                    up: false,
                },
            ),
        ] {
            page.n += 1;
            let m = page.seal(json!({"t": "cmd", "s": page.s, "n": page.n, "c": c}));
            assert_eq!(r.handle("c2", &m, now).0, Event::Command(want));
        }
        // Something it doesn't know is refused, not guessed at.
        page.n += 1;
        let m =
            page.seal(json!({"t": "cmd", "s": page.s, "n": page.n, "c": {"do": "format-disk"}}));
        assert_eq!(r.handle("c2", &m, now).0, Event::Unreadable);
    }

    #[test]
    fn a_new_remote_or_disconnect_cuts_the_old_one_off() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let mut old = paired(&mut r, "c1", now);
        let pk = r.start_pairing(now);
        let pairing = Page::with(&pk);
        r.handle(
            "c2",
            &pairing.seal(json!({"t": "pair", "device": "Android phone"})),
            now,
        );
        let out = r.allow();
        // The old phone is told, then the new one gets its key.
        assert_eq!(out[0].conn, "c1");
        assert_eq!(old.read(&out[0]), json!({"t": "off", "why": "replaced"}));
        assert_eq!(r.handle("c1", &old.cmd(), now).0, Event::Unreadable);
        let mut new = Page::with(pairing.read(&out[1])["key"].as_str().unwrap());
        connect(&mut r, &mut new, "c2", now);
        let out = r.disconnect();
        assert_eq!(new.read(&out[0]), json!({"t": "off", "why": "host"}));
        assert_eq!(r.status(now), Status::None);
        assert_eq!(r.handle("c2", &new.cmd(), now).0, Event::Unreadable);
    }

    #[test]
    fn a_remembered_remote_works_after_a_restart() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let mut page = paired(&mut r, "c1", now);
        let saved = r.saved().unwrap();
        let mut r = Remote::new(ROOM, Some(&saved));
        assert_eq!(
            r.status(now),
            Status::Away {
                device: "iPhone".into()
            }
        );
        page.n = 0;
        connect(&mut r, &mut page, "c5", now);
        // Not in another room, though.
        let mut other = Remote::new("room-two-xxxxxxxxxxxxx", Some(&saved));
        let hello = page.seal(json!({"t": "hello", "v": VERSION}));
        assert_eq!(other.handle("c5", &hello, now).0, Event::Unreadable);
    }

    #[test]
    fn an_old_page_is_told_and_guests_messages_are_not_the_remotes() {
        let now = Instant::now();
        let mut r = Remote::new(ROOM, None);
        let page = paired(&mut r, "c1", now);
        let (ev, out) = r.handle("c1", &page.seal(json!({"t": "hello", "v": 99})), now);
        assert_eq!(
            (ev, page.read(&out[0])),
            (Event::Handled, json!({"t": "old"}))
        );
        let guest = RoomCrypto::new(ROOM, &e2e::new_key()).unwrap();
        let sealed = guest.seal(Dir::FromGuest, br#"{"t":"hello","v":1}"#);
        assert_eq!(r.handle("c3", &sealed, now).0, Event::Unreadable);
        assert_eq!(r.handle("c3", "not even base64!", now).0, Event::Unreadable);
    }
}
