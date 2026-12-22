//! Song requests from guests' phones: the room, the guests, and every
//! check on what a phone may do.
//!
//! The desktop is the only authority. A phone can only ask; each request
//! is checked here and applied through the same rotation API the Host
//! screen uses (`rotation.rs`). A guest can:
//! - join with a name (let in at once, or after the host approves);
//! - queue songs by song number for themselves, take them off, reorder
//!   them, and say they're taking a break;
//! - see the rotation (names only) and their own songs.
//!
//! Never other guests' songs, file paths, or any host control.
//!
//! Two layers:
//! - [`RoomLogic`]: the rules, fed already-opened messages and returning
//!   what to send - no network, no crypto, so it's fully unit-tested;
//! - [`Phones`]: the room as the Host screen runs it - the link to the
//!   phones (through a relay, `relay.rs`, or this app's own local server,
//!   `local.rs`), sealing (`e2e.rs`), and saving the room and its guests
//!   (`host-phones.json`) so a restart keeps the same QR code and guests.

use super::e2e::{self, Dir, RoomCrypto};
use super::keyshift::Adjust;
use super::local::{self, LocalServer};
use super::names;
use super::photos::{self, Photo, Regulars};
use super::protocol::{
    clean_name, to_one, AddedSong, Before, DuetSong, FromPhone, GuestName, InLine, MySong,
    NowSinging, PhotoState, SungBefore, ToPhone, ToRelay, Why, VERSION,
};
use super::reactions::Reaction;
use super::relay::{self, guest_link, LinkEvent, LinkStatus, RelayLink};
use super::remote::{self, Remote, SavedRemote};
use super::rotation::{Entry, EntryId, Show, ShowError, SingerId};
use super::worker::LibraryIndex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const PHONES_FILENAME: &str = "host-phones.json";

/// The relay the Abyssal project runs for everyone. `None` until it's
/// online: hosts use their own relay meanwhile (Host settings → Phones).
pub const SHARED_RELAY: Option<&str> = None;

/// Most guests one room keeps.
pub const MAX_GUESTS: usize = 200;
/// Request IDs remembered per guest (so a phone's retry isn't applied
/// twice).
const REMEMBER_REQUESTS: usize = 64;
/// Messages a phone connection may send: a burst of this many...
const MSG_BURST: f64 = 20.0;
/// ...refilled at this rate per second.
const MSG_RATE: f64 = 2.0;
/// Songs a guest may queue in a burst, refilled at one per this long.
const QUEUE_BURST: f64 = 6.0;
const QUEUE_EVERY: Duration = Duration::from_secs(15);
/// A connection may ask for the song list at most this often.
const LIBRARY_EVERY: Duration = Duration::from_secs(10);
/// New guests one connection may create (a phone joins once; a reload
/// reconnects with its token).
const JOINS_PER_CONN: u32 = 3;
/// A guest may change their name a few times (typos), then one every few
/// minutes: it's on the screen.
const RENAME_BURST: f64 = 3.0;
const RENAME_EVERY: Duration = Duration::from_secs(180);
/// Rotation entries sent to phones.
const MAX_IN_LINE: usize = 100;
/// The most song requests remembered per guest (open, and arrived but not
/// seen yet).
const MAX_GUEST_ASKS: usize = 20;
/// The longest note a guest can put on a song request, in characters.
pub const MAX_QUEUE_NOTE_CHARS: usize = 80;
/// Unanswered duet invitations one guest can have out at a time.
pub const MAX_INVITES: usize = 2;
/// Duet invitations a guest can send: a few at once (a wrong tap, a change
/// of mind), then one every half minute, as each pops up on someone's phone.
const INVITE_BURST: f64 = 4.0;
const INVITE_EVERY: Duration = Duration::from_secs(30);
/// "No"s to duets remembered.
const MAX_TURNED_DOWN: usize = 500;
/// How many songs the phones' "Popular tonight" lists.
const MAX_POPULAR: usize = 10;

/// Popular tonight: song numbers, most often sung first (then the most
/// recent). Songs sung or singing now count, as everyone saw them on the
/// screen. Songs waiting in line count only when guests can see what
/// everyone is singing anyway (`lineup_songs`), so the list never tells
/// them more than the host chose to show.
fn popular(show: &Show, rules: Rules) -> Vec<u32> {
    let mut seen: HashMap<u32, (u32, u64)> = HashMap::new();
    let mut add = |number: u32, when: u64| {
        let e = seen.entry(number).or_insert((0, 0));
        e.0 += 1;
        e.1 = e.1.max(when);
    };
    for p in show.history() {
        add(p.song.number, p.started);
    }
    if let Some(c) = show.current() {
        add(c.entry.song.number, c.started);
    }
    if rules.lineup_songs {
        for s in show.singers() {
            for e in &s.queue {
                add(e.song.number, e.added);
            }
        }
    }
    let mut list: Vec<(u32, (u32, u64))> = seen.into_iter().filter(|&(n, _)| n != 0).collect();
    list.sort_by(|a, b| {
        b.1 .0
            .cmp(&a.1 .0)
            .then(b.1 .1.cmp(&a.1 .1))
            .then(a.0.cmp(&b.0))
    });
    list.into_iter().take(MAX_POPULAR).map(|(n, _)| n).collect()
}

pub type GuestId = u32;

/// Why a host decision about a guest couldn't be done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetError {
    NoSuchGuest,
    NoSuchSinger,
    BadName,
    NameTaken,
    /// That singer already has another phone linked.
    SingerHasPhone,
    /// A singer with this guest's name was added after they joined:
    /// letting them in would link the phone to that singer, so the host is
    /// asked to confirm (the guest now shows the usual "links to" note).
    WouldLink,
}

impl std::fmt::Display for SetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            SetError::NoSuchGuest => "That guest isn't in the room any more.",
            SetError::NoSuchSinger => "That singer isn't in the show any more.",
            SetError::BadName => "Type a name first.",
            SetError::NameTaken => "There's already a singer with that name.",
            SetError::SingerHasPhone => "That singer already has another phone linked.",
            SetError::WouldLink => "A singer with this name was added after this phone joined. Letting them in links the phone to that singer and their songs: click Let in again if that's right, or Turn away.",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum GuestState {
    /// Waiting for the host. `claims`: they gave the name of a singer the
    /// host added by hand, so letting them in links them to that singer.
    /// `returning`: they gave the name of a guest already here whose phone
    /// isn't connected (the same person back on a phone that forgot them,
    /// e.g. a private tab or a cleared browser): letting them in gives this
    /// phone that guest's place, songs, photo and favorites. Added in 0.4.2.
    Pending {
        #[serde(default)]
        claims: Option<SingerId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        returning: Option<GuestId>,
    },
    In,
    Declined,
    Kicked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guest {
    pub id: GuestId,
    /// SHA-256 of the guest's token (the phone keeps the token itself).
    pub token_hash: String,
    pub name: String,
    #[serde(default)]
    pub singer: Option<SingerId>,
    #[serde(flatten)]
    pub state: GuestState,
    /// The host removed their photo: they can't send another.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub photo_blocked: bool,
    /// They joined with a regular's name (see `photos.rs`): letting them
    /// in gives them that regular's photo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regular: Option<u64>,
    /// Songs they starred (song numbers, newest first).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stars: Vec<u32>,
    /// Their open song requests (ids in the host's list), to tell them
    /// when the song arrives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<u64>,
    /// Songs they asked for that are here now, until they've seen them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<AddedSong>,
    /// The name they gave, let in without waiting although someone here (or
    /// a regular) already has it: the host is asked whether they're the
    /// same person (see [`RoomLogic::questions`]) until they answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// The singer from earlier nights they are (in small letters, as in
    /// `people.rs`), once the host has said so: they get that singer's
    /// songs. Added in 0.5.3, like all below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knows: Option<String>,
    /// The name they say they sang under before, until the host answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The host said that wasn't them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_before: bool,
    /// The host chose their name: they can't change it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named_by_host: bool,
}

/// A guest got another name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    pub from: String,
    pub to: String,
    /// The singer from earlier nights who's called that from now on.
    pub person: Option<String>,
}

/// Someone a new guest may really be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// A guest already here (back on a phone that forgot them).
    Guest(GuestId),
    /// A singer without a phone, usually added by the host by hand.
    Singer(SingerId),
    /// The regular with their name.
    Regular,
    /// The singer from earlier nights with their name.
    Past,
}

/// "Ann 2 joined. Same person as Ann?", for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub guest: GuestId,
    pub name: String,
    /// Who they may be, the likeliest first, and whether that one's phone
    /// is connected now. Never empty.
    pub known: Vec<(Known, String, bool)>,
}

/// Adds favorites a guest doesn't have yet, up to the limit.
fn add_stars(stars: &mut Vec<u32>, more: &[u32]) {
    for &n in more {
        if stars.len() < MAX_STARS && !stars.contains(&n) {
            stars.push(n);
        }
    }
}

/// Moves a singer's songs and duets to another singer. The first goes from
/// the show too, unless they're singing now or have sung tonight.
fn merge_singer(from: SingerId, to: SingerId, show: &mut Show) {
    let Some(s) = show.singer(from) else { return };
    let entries: Vec<EntryId> = s.queue.iter().map(|e| e.id).collect();
    for e in entries {
        let _ = show.reassign_entry(e, to);
    }
    show.move_duets(from, to);
    let singing = show.current().is_some_and(|c| c.singer == from);
    if !singing && show.singer(from).is_some_and(|s| s.sung == 0) {
        let _ = show.remove_singer(from);
    }
}

/// A guest asked to sing someone's queued song with them, not answered yet.
/// The song is in line meanwhile, as a solo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    pub entry: EntryId,
    pub to: GuestId,
}

/// A "no" to a duet: final for that song, whatever entry it's in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnedDown {
    /// Who asked.
    from: GuestId,
    to: GuestId,
    song: PathBuf,
}

/// The rules' saved state: guests and the next guest number.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guests {
    #[serde(default)]
    pub list: Vec<Guest>,
    #[serde(default)]
    next_id: GuestId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invites: Vec<Invite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    turned_down: Vec<TurnedDown>,
}

impl Guests {
    /// The highest singer ID any guest refers to (linked or claimed).
    pub fn max_singer_id(&self) -> SingerId {
        self.list
            .iter()
            .flat_map(|g| {
                let claim = match g.state {
                    GuestState::Pending { claims, .. } => claims,
                    _ => None,
                };
                [g.singer, claim]
            })
            .flatten()
            .max()
            .unwrap_or(0)
    }

    pub fn get(&self, id: GuestId) -> Option<&Guest> {
        self.list.iter().find(|g| g.id == id)
    }

    fn get_mut(&mut self, id: GuestId) -> Option<&mut Guest> {
        self.list.iter_mut().find(|g| g.id == id)
    }

    /// The guest linked to this singer (an admitted one).
    pub fn for_singer(&self, singer: SingerId) -> Option<&Guest> {
        self.list
            .iter()
            .find(|g| g.singer == Some(singer) && g.state == GuestState::In)
    }

    /// Who has been asked to sing this queued song too, and hasn't answered.
    pub fn invited(&self, entry: EntryId) -> Option<&Guest> {
        let i = self.invites.iter().find(|i| i.entry == entry)?;
        self.get(i.to)
    }

    pub fn pending(&self) -> impl Iterator<Item = &Guest> {
        self.list
            .iter()
            .filter(|g| matches!(g.state, GuestState::Pending { .. }))
    }
}

/// What the host lets phones do (from the Host settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// New guests wait for the host to let them in.
    pub approve_new: bool,
    /// Song requests are open (the host can pause them).
    pub accepting: bool,
    /// Guests can ask for songs that aren't in the library.
    pub asks: bool,
    /// Guests can add a photo, shown in the rotation and on the singer
    /// screen.
    pub photos: bool,
    /// The phones' Line-up shows what everyone is singing (otherwise just
    /// their names).
    pub lineup_songs: bool,
    /// Phones show the songs popular tonight.
    pub popular: bool,
    /// Guests can ask each other to sing a song together.
    pub duets: bool,
    /// Guests can change their own name.
    pub renames: bool,
}

/// How long songs take, for the waits in the phones' Line-up. The night
/// sets it every frame (see `Night::line_timing`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    /// Seconds until the first turn in line starts: what's left of the
    /// song singing now (and the pause after it), or of the countdown.
    /// `None` when that's up to the host (no waits are given then).
    pub first_in: Option<u32>,
    /// How long each song in line takes, in seconds, by entry.
    pub secs: HashMap<EntryId, u32>,
    /// The pause between songs.
    pub gap: u32,
}

impl Timing {
    /// Every turn coming up and when it should start, in seconds from now
    /// (the songs before it, one after another), if that can be told. The
    /// phones and the host's singer list both use this, so they agree.
    pub fn starts<'a>(
        &'a self,
        show: &Show,
    ) -> impl Iterator<Item = (super::rotation::Turn, Option<u32>)> + 'a {
        let mut at = self.first_in;
        show.line_up().into_iter().map(move |t| {
            let len = self.secs.get(&t.entry).copied();
            let starts = at;
            at = at.map(|a| a + len.unwrap_or(DEFAULT_SONG_SECS) + self.gap);
            (t, starts)
        })
    }
}

/// A song's length when nothing better is known.
pub const DEFAULT_SONG_SECS: u32 = 4 * 60;

/// A song a guest asked for (not in the library), for the host's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewAsk {
    pub artist: String,
    pub title: String,
    pub note: String,
    /// The guest's name, unless they asked to stay anonymous.
    pub from: Option<String>,
    /// Who sent it (told on their phone when the song arrives, even if
    /// they didn't give their name).
    pub guest: GuestId,
}

/// Song requests (for songs not in the library) a guest can send: a few at
/// once, then one a minute.
const ASK_BURST: f64 = 3.0;
const ASK_EVERY: Duration = Duration::from_secs(60);
/// Photos a guest can send: a few at once (trying a few), then one every
/// half minute.
const PHOTO_BURST: f64 = 3.0;
const PHOTO_EVERY: Duration = Duration::from_secs(30);
/// Cheers that count from one guest: a quick burst, then this many a
/// second (tapping faster is fun, but one phone isn't a crowd).
const CHEER_BURST: f64 = 8.0;
const CHEERS_PER_SEC: f64 = 4.0;
/// Most songs a guest can star.
pub const MAX_STARS: usize = 300;

/// Who a message is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    Conn(String),
    /// Every phone in the room.
    All,
}

// A few at a time, sent at once: not worth a box each.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Send(To, ToPhone),
    /// Disconnect a phone.
    Kick(String),
}

/// A token bucket.
#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn full(n: f64, now: Instant) -> Bucket {
        Bucket { tokens: n, at: now }
    }

    fn take(&mut self, burst: f64, per_sec: f64, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + dt * per_sec).min(burst);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

struct Conn {
    guest: Option<GuestId>,
    msgs: Bucket,
    joins: u32,
    last_library: Option<Instant>,
}

/// The song list as phones get it, built when the library changes.
struct PhoneLibrary {
    generation: u64,
    ver: String,
    count: usize,
    tsv: String,
    gz: Option<String>,
    /// Song number -> index into the library's songs.
    by_number: HashMap<u32, usize>,
}

/// The rules (see the module docs). Feed it phone messages with
/// [`RoomLogic::handle`] and call [`RoomLogic::refresh`] after anything
/// changes; both return what to send.
pub struct RoomLogic {
    pub guests: Guests,
    conns: HashMap<String, Conn>,
    /// Recent request IDs per guest, with the answer given.
    seen: HashMap<GuestId, VecDeque<(String, bool, Option<Why>)>>,
    queue_buckets: HashMap<GuestId, Bucket>,
    sent_rotation: Option<ToPhone>,
    sent_guests: Option<ToPhone>,
    sent_you: HashMap<GuestId, ToPhone>,
    library: Option<PhoneLibrary>,
    /// The room's name, shown on phones.
    pub room_name: String,
    /// The host's own song request page (checked with
    /// `protocol::web_link`), which phones open instead of asking here.
    pub ask_link: Option<String>,
    /// The host's tip page and its button's words, for phones.
    pub tip: Option<(String, String)>,
    /// For the Line-up's waits.
    pub timing: Timing,
    ask_buckets: HashMap<GuestId, Bucket>,
    /// Song requests that came in, for the host's list (see
    /// [`RoomLogic::take_asks`]).
    asked: Vec<NewAsk>,
    /// Guests' photos (saved by [`Phones`] in `host-photos/`).
    pub photos: HashMap<GuestId, Photo>,
    photo_buckets: HashMap<GuestId, Bucket>,
    invite_buckets: HashMap<GuestId, Bucket>,
    /// Who guests can cheer for now (both, for a duet), if anyone (set by
    /// the night).
    pub cheer_for: Vec<SingerId>,
    cheer_buckets: HashMap<GuestId, Bucket>,
    /// Cheers that came in (see [`RoomLogic::take_cheers`]).
    cheers: Vec<Reaction>,
    /// Guests whose photo file needs writing or deleting.
    dirty_photos: BTreeSet<GuestId>,
    /// Guests kept from earlier rooms.
    pub regulars: Regulars,
    /// Everyone who sang on another night (in small letters), the songs of
    /// the guests who are one of them, and the songs popular here: set by
    /// the night.
    pub earlier: std::sync::Arc<HashSet<String>>,
    pub again: HashMap<GuestId, Vec<(u32, Adjust)>>,
    pub popular_here: Vec<u32>,
    /// [`Rules::renames`], as last seen.
    renames: bool,
    rename_buckets: HashMap<GuestId, Bucket>,
    /// See [`RoomLogic::take_renamed`].
    renamed: Vec<Renamed>,
}

fn ack(r: &str, res: Result<(), Why>) -> ToPhone {
    ToPhone::Ack {
        r: r.to_string(),
        ok: res.is_ok(),
        why: res.err(),
    }
}

impl RoomLogic {
    pub fn new(guests: Guests, room_name: &str) -> RoomLogic {
        RoomLogic {
            guests,
            conns: HashMap::new(),
            seen: HashMap::new(),
            queue_buckets: HashMap::new(),
            sent_rotation: None,
            sent_guests: None,
            sent_you: HashMap::new(),
            library: None,
            room_name: room_name.to_string(),
            ask_link: None,
            tip: None,
            timing: Timing::default(),
            ask_buckets: HashMap::new(),
            asked: Vec::new(),
            photos: HashMap::new(),
            photo_buckets: HashMap::new(),
            invite_buckets: HashMap::new(),
            cheer_for: Vec::new(),
            cheer_buckets: HashMap::new(),
            cheers: Vec::new(),
            dirty_photos: BTreeSet::new(),
            regulars: Regulars::default(),
            earlier: Default::default(),
            again: HashMap::new(),
            popular_here: Vec::new(),
            renames: false,
            rename_buckets: HashMap::new(),
            renamed: Vec::new(),
        }
    }

    pub fn online(&self, guest: GuestId) -> bool {
        self.conns.values().any(|c| c.guest == Some(guest))
    }

    /// How many guests' phones are here now.
    pub fn phones_here(&self) -> usize {
        let here: HashSet<GuestId> = self.conns.values().filter_map(|c| c.guest).collect();
        here.len()
    }

    fn conns_of(&self, guest: GuestId) -> Vec<String> {
        self.conns
            .iter()
            .filter(|(_, c)| c.guest == Some(guest))
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn joined(&mut self, conn: &str, now: Instant) {
        self.conns.insert(
            conn.to_string(),
            Conn {
                guest: None,
                msgs: Bucket::full(MSG_BURST, now),
                joins: 0,
                last_library: None,
            },
        );
    }

    pub fn left(&mut self, conn: &str) {
        self.conns.remove(conn);
    }

    /// The relay connection dropped or came back: every phone will say
    /// hello again.
    pub fn reset_connections(&mut self) {
        self.conns.clear();
        self.sent_rotation = None;
        self.sent_guests = None;
        self.sent_you.clear();
    }

    /// "New night": the room stays open (the QR codes on the tables keep
    /// working), but guests whose phones aren't connected right now are
    /// forgotten, so last week's names don't stay taken. Guests here now
    /// stay, without a singer until they next ask for a song.
    pub fn new_night(&mut self) {
        self.guests.invites.clear();
        self.guests.turned_down.clear();
        let here: HashSet<GuestId> = self.conns.values().filter_map(|c| c.guest).collect();
        self.guests.list.retain(|g| {
            here.contains(&g.id) && matches!(g.state, GuestState::In | GuestState::Pending { .. })
        });
        let gone: Vec<GuestId> = self
            .photos
            .keys()
            .filter(|id| self.guests.get(**id).is_none())
            .copied()
            .collect();
        for id in gone {
            self.photos.remove(&id);
            self.dirty_photos.insert(id);
        }
        for g in &mut self.guests.list {
            g.singer = None;
            if let GuestState::Pending { claims, returning } = &mut g.state {
                *claims = None;
                *returning = None;
            }
        }
        self.sent_rotation = None;
        self.sent_guests = None;
        self.sent_you.clear();
    }

    /// The song list changed: phones are told its new version.
    pub fn library_changed(&mut self, index: &LibraryIndex) -> Vec<Out> {
        let old = self.library.as_ref().map(|l| l.ver.clone());
        self.ensure_library(index);
        let ver = self.library.as_ref().map(|l| l.ver.clone());
        match ver {
            Some(v) if old.is_some() && old.as_ref() != Some(&v) => {
                vec![Out::Send(To::All, ToPhone::LibraryChanged { ver: v })]
            }
            _ => Vec::new(),
        }
    }

    fn ensure_library(&mut self, index: &LibraryIndex) {
        if self
            .library
            .as_ref()
            .is_some_and(|l| l.generation == index.generation)
        {
            return;
        }
        let mut tsv = String::new();
        let mut by_number = HashMap::new();
        let mut count = 0;
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        for (i, s) in index.songs.iter().enumerate() {
            // Duplicates are listed once (see `worker::mark_copies`).
            if !s.files.playable() || !s.listed() {
                continue;
            }
            by_number.insert(s.number, i);
            count += 1;
            tsv.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                s.number,
                clean(&s.artist),
                clean(&s.title),
                clean(s.disc_id.as_deref().unwrap_or(""))
            ));
        }
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(tsv.as_bytes());
        let ver: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        self.library = Some(PhoneLibrary {
            generation: index.generation,
            ver,
            count,
            tsv,
            gz: None,
            by_number,
        });
    }

    fn library_message(&mut self, gzip: bool) -> ToPhone {
        let lib = self.library.as_mut().expect("ensured");
        let songs = if gzip {
            lib.gz
                .get_or_insert_with(|| {
                    use base64::Engine;
                    use std::io::Write;
                    let mut enc =
                        flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                    enc.write_all(lib.tsv.as_bytes())
                        .expect("writing to memory");
                    base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .encode(enc.finish().expect("writing to memory"))
                })
                .clone()
        } else {
            lib.tsv.clone()
        };
        ToPhone::Library {
            ver: lib.ver.clone(),
            gzip,
            count: lib.count,
            songs,
        }
    }

    /// Handles one message from a phone. Returns what to send, and whether
    /// the show changed.
    pub fn handle(
        &mut self,
        conn: &str,
        msg: FromPhone,
        show: &mut Show,
        index: &LibraryIndex,
        rules: Rules,
        now: Instant,
    ) -> Vec<Out> {
        self.renames = rules.renames;
        let reply = |m: ToPhone| vec![Out::Send(To::Conn(conn.to_string()), m)];
        let Some(c) = self.conns.get_mut(conn) else {
            // A message from a phone the relay never announced: treat it
            // as just joined.
            self.joined(conn, now);
            return self.handle(conn, msg, show, index, rules, now);
        };
        if !c.msgs.take(MSG_BURST, MSG_RATE, now) {
            return match &msg {
                FromPhone::Queue { r, .. }
                | FromPhone::Remove { r, .. }
                | FromPhone::Move { r, .. }
                | FromPhone::Away { r, .. }
                | FromPhone::Ask { r, .. }
                | FromPhone::Photo { r, .. }
                | FromPhone::Star { r, .. }
                | FromPhone::Duet { r, .. }
                | FromPhone::DuetAnswer { r, .. }
                | FromPhone::Rename { r, .. }
                | FromPhone::Before { r }
                | FromPhone::AskSeen { r, .. } => reply(ack(r, Err(Why::Slow))),
                _ => Vec::new(),
            };
        }
        match msg {
            FromPhone::Hello {
                v,
                token,
                name,
                pick,
                me,
            } => {
                if v != VERSION {
                    return reply(ToPhone::Refused {
                        v: VERSION,
                        why: Why::Version,
                    });
                }
                self.hello(conn, token, name, (pick, me), show, rules)
            }
            FromPhone::Rename { r, name } => {
                if r.is_empty() || r.len() > 64 {
                    return Vec::new();
                }
                let res = self.rename_self(conn, &name, show, rules, now);
                let mut out = reply(ack(&r, res.as_ref().map(|_| ()).map_err(|w| *w)));
                out.extend(res.unwrap_or_default());
                out
            }
            FromPhone::Before { r } => {
                if r.is_empty() || r.len() > 64 {
                    return Vec::new();
                }
                let res = self.sung_before(conn, show);
                reply(ack(&r, res))
            }
            FromPhone::Library { have, gzip } => {
                self.ensure_library(index);
                let c = self.conns.get_mut(conn).expect("checked");
                let ver = self.library.as_ref().expect("ensured").ver.clone();
                if have.as_deref() == Some(ver.as_str()) {
                    return reply(ToPhone::LibrarySame { ver });
                }
                if c.last_library
                    .is_some_and(|t| now.saturating_duration_since(t) < LIBRARY_EVERY)
                {
                    return Vec::new();
                }
                c.last_library = Some(now);
                let m = self.library_message(gzip);
                reply(m)
            }
            FromPhone::Queue {
                r,
                song,
                note,
                with,
                again,
            } => {
                // The song is in line whether or not the invitation could
                // be sent: if not, the answer is yes, with the reason why.
                let mut not_asked = None;
                let mut out = self.request(
                    conn,
                    &r,
                    now,
                    |me, gid, sid, show| {
                        if !rules.accepting {
                            return Err(Why::Paused);
                        }
                        let bucket = me
                            .queue_buckets
                            .entry(gid)
                            .or_insert_with(|| Bucket::full(QUEUE_BURST, now));
                        if !bucket.take(QUEUE_BURST, 1.0 / QUEUE_EVERY.as_secs_f64(), now) {
                            return Err(Why::Slow);
                        }
                        me.ensure_library(index);
                        let lib = me.library.as_ref().expect("ensured");
                        let s = lib
                            .by_number
                            .get(&song)
                            .and_then(|&i| index.songs.get(i))
                            .ok_or(Why::NoSuchSong)?;
                        let entry = show
                            .queue_song(sid, super::night::song_ref(s), None, false)
                            .map_err(|e| match e {
                                ShowError::QueueFull(_) => Why::QueueFull,
                                _ => Why::NotYours,
                            })?;
                        let theirs = me.again.get(&gid).filter(|_| again);
                        let sung = theirs.and_then(|l| l.iter().find(|(n, _)| *n == song));
                        if let Some(&(_, adjust)) = sung {
                            show.set_adjust(sid, &s.id, adjust);
                        }
                        let note = super::protocol::clean_text(&note, MAX_QUEUE_NOTE_CHARS);
                        if !note.is_empty() {
                            let _ = show.set_note(entry, Some(note));
                        }
                        if with.is_some() {
                            not_asked = me.invite(gid, sid, entry, with, show, rules, now).err();
                        }
                        Ok(())
                    },
                    show,
                );
                for o in &mut out {
                    if let Out::Send(_, ToPhone::Ack { ok: true, why, .. }) = o {
                        *why = not_asked;
                    }
                }
                out
            }
            FromPhone::Duet { r, entry, with } => self.request(
                conn,
                &r,
                now,
                |me, gid, sid, show| me.invite(gid, sid, entry, with, show, rules, now),
                show,
            ),
            FromPhone::DuetAnswer { r, entry, yes } => self.request(
                conn,
                &r,
                now,
                |me, gid, sid, show| me.answer(gid, sid, entry, yes, show),
                show,
            ),
            FromPhone::Remove { r, entry } => self.request(
                conn,
                &r,
                now,
                |_, _, sid, show| match show.find_entry(entry) {
                    Some((owner, _)) if owner == sid => show
                        .remove_entry(entry)
                        .map(|_| ())
                        .map_err(|_| Why::NotYours),
                    _ => Err(Why::NotYours),
                },
                show,
            ),
            FromPhone::Move { r, entry, up } => self.request(
                conn,
                &r,
                now,
                |_, _, sid, show| match show.find_entry(entry) {
                    Some((owner, i)) if owner == sid => {
                        let to = if up { i.saturating_sub(1) } else { i + 1 };
                        show.move_entry(entry, to).map_err(|_| Why::NotYours)
                    }
                    _ => Err(Why::NotYours),
                },
                show,
            ),
            FromPhone::Away { r, on } => self.request(
                conn,
                &r,
                now,
                |_, _, sid, show| show.set_away(sid, on).map_err(|_| Why::NotYours),
                show,
            ),
            FromPhone::Ask {
                r,
                artist,
                title,
                note,
                anonymous,
            } => self.ask(conn, &r, artist, title, note, anonymous, rules, now),
            FromPhone::Photo { r, jpeg } => {
                if r.is_empty() || r.len() > 64 {
                    return Vec::new();
                }
                let res = self.photo(conn, &jpeg, rules, now);
                reply(ack(&r, res))
            }
            FromPhone::React {
                clap,
                fire,
                heart,
                laugh,
                party,
            } => {
                self.cheer(conn, [clap, fire, heart, laugh, party], now);
                Vec::new()
            }
            FromPhone::AskSeen { r, ask } => {
                if r.is_empty() || r.len() > 64 {
                    return Vec::new();
                }
                let gid = self.conns.get(conn).and_then(|c| c.guest);
                let res = match gid.and_then(|g| self.guests.get_mut(g)) {
                    Some(g) => {
                        g.added.retain(|a| a.ask != ask);
                        Ok(())
                    }
                    None => Err(Why::NotJoined),
                };
                reply(ack(&r, res))
            }
            FromPhone::Star { r, song, on } => {
                if r.is_empty() || r.len() > 64 {
                    return Vec::new();
                }
                let res = self.star(conn, song, on, index);
                reply(ack(&r, res))
            }
        }
    }

    /// Cheers from an admitted guest, for someone else's song.
    fn cheer(&mut self, conn: &str, taps: [u8; 5], now: Instant) {
        let Some(gid) = self.conns.get(conn).and_then(|c| c.guest) else {
            return;
        };
        let may = self.guests.get(gid).is_some_and(|g| {
            g.state == GuestState::In
                && !self.cheer_for.is_empty()
                && g.singer.is_none_or(|s| !self.cheer_for.contains(&s))
        });
        if !may {
            return;
        }
        let bucket = self
            .cheer_buckets
            .entry(gid)
            .or_insert_with(|| Bucket::full(CHEER_BURST, now));
        for (r, n) in Reaction::ALL.into_iter().zip(taps) {
            for _ in 0..n {
                if !bucket.take(CHEER_BURST, CHEERS_PER_SEC, now) {
                    return;
                }
                self.cheers.push(r);
            }
        }
    }

    /// The cheers since last time.
    pub fn take_cheers(&mut self) -> Vec<Reaction> {
        std::mem::take(&mut self.cheers)
    }

    /// Stars a song for a guest, or takes the star off. Like a photo, it
    /// never puts them in the rotation, and doing it twice is harmless.
    fn star(&mut self, conn: &str, song: u32, on: bool, index: &LibraryIndex) -> Result<(), Why> {
        let gid = self
            .conns
            .get(conn)
            .and_then(|c| c.guest)
            .ok_or(Why::NotJoined)?;
        match self.guests.get(gid).map(|g| &g.state) {
            Some(GuestState::In) => {}
            Some(GuestState::Pending { .. }) => return Err(Why::Pending),
            Some(GuestState::Kicked) => return Err(Why::Kicked),
            Some(GuestState::Declined) => return Err(Why::Declined),
            None => return Err(Why::NotJoined),
        }
        if on {
            self.ensure_library(index);
            let known = self
                .library
                .as_ref()
                .is_some_and(|l| l.by_number.contains_key(&song));
            if !known {
                return Err(Why::NoSuchSong);
            }
        }
        let g = self.guests.get_mut(gid).expect("checked");
        g.stars.retain(|&n| n != song);
        if on {
            if g.stars.len() >= MAX_STARS {
                return Err(Why::TooManyStars);
            }
            g.stars.insert(0, song);
        }
        Ok(())
    }

    /// A guest's photo (or, empty, taking theirs off). Never adds them to
    /// the rotation; sending the same photo again is harmless, so retries
    /// need no bookkeeping.
    fn photo(&mut self, conn: &str, jpeg: &str, rules: Rules, now: Instant) -> Result<(), Why> {
        let gid = self
            .conns
            .get(conn)
            .and_then(|c| c.guest)
            .ok_or(Why::NotJoined)?;
        let g = self.guests.get(gid).ok_or(Why::NotJoined)?;
        match g.state {
            GuestState::In => {}
            GuestState::Pending { .. } => return Err(Why::Pending),
            GuestState::Kicked => return Err(Why::Kicked),
            GuestState::Declined => return Err(Why::Declined),
        }
        if !rules.photos {
            return Err(Why::PhotosOff);
        }
        if g.photo_blocked {
            return Err(Why::PhotoBlocked);
        }
        let bucket = self
            .photo_buckets
            .entry(gid)
            .or_insert_with(|| Bucket::full(PHOTO_BURST, now));
        if !bucket.take(PHOTO_BURST, 1.0 / PHOTO_EVERY.as_secs_f64(), now) {
            return Err(Why::Slow);
        }
        if jpeg.is_empty() {
            self.photos.remove(&gid);
        } else {
            let p = photos::clean(jpeg).map_err(|_| Why::BadPhoto)?;
            self.photos.insert(gid, p);
        }
        self.dirty_photos.insert(gid);
        Ok(())
    }

    /// A request for a song that isn't in the library: from an admitted
    /// guest, cleaned like a name, rate limited, never recorded twice.
    #[allow(clippy::too_many_arguments)]
    fn ask(
        &mut self,
        conn: &str,
        r: &str,
        artist: String,
        title: String,
        note: String,
        anonymous: bool,
        rules: Rules,
        now: Instant,
    ) -> Vec<Out> {
        let to = To::Conn(conn.to_string());
        if r.is_empty() || r.len() > 64 {
            return Vec::new();
        }
        let Some(gid) = self.conns.get(conn).and_then(|c| c.guest) else {
            return vec![Out::Send(to, ack(r, Err(Why::NotJoined)))];
        };
        if let Some((_, ok, why)) = self
            .seen
            .get(&gid)
            .and_then(|q| q.iter().find(|(id, _, _)| id == r))
        {
            let res = if *ok {
                Ok(())
            } else {
                Err(why.unwrap_or(Why::EmptyAsk))
            };
            return vec![Out::Send(to, ack(r, res))];
        }
        let res = (|| {
            let g = self.guests.get(gid).ok_or(Why::NotJoined)?;
            match g.state {
                GuestState::In => {}
                GuestState::Pending { .. } => return Err(Why::Pending),
                GuestState::Kicked => return Err(Why::Kicked),
                GuestState::Declined => return Err(Why::Declined),
            }
            if !rules.asks || self.ask_link.is_some() {
                return Err(Why::AsksOff);
            }
            use super::asks::{MAX_NOTE_CHARS, MAX_SONG_CHARS};
            let artist = super::protocol::clean_text(&artist, MAX_SONG_CHARS);
            let title = super::protocol::clean_text(&title, MAX_SONG_CHARS);
            if artist.is_empty() && title.is_empty() {
                return Err(Why::EmptyAsk);
            }
            let from = (!anonymous).then(|| g.name.clone());
            let bucket = self
                .ask_buckets
                .entry(gid)
                .or_insert_with(|| Bucket::full(ASK_BURST, now));
            if !bucket.take(ASK_BURST, 1.0 / ASK_EVERY.as_secs_f64(), now) {
                return Err(Why::Slow);
            }
            self.asked.push(NewAsk {
                artist,
                title,
                note: super::protocol::clean_text(&note, MAX_NOTE_CHARS),
                from,
                guest: gid,
            });
            Ok(())
        })();
        let q = self.seen.entry(gid).or_default();
        q.push_back((r.to_string(), res.is_ok(), res.err()));
        while q.len() > REMEMBER_REQUESTS {
            q.pop_front();
        }
        vec![Out::Send(to, ack(r, res))]
    }

    /// The song requests that came in since last time.
    pub fn take_asks(&mut self) -> Vec<NewAsk> {
        std::mem::take(&mut self.asked)
    }

    /// The host's list took a guest's request as `ask`: remember it's
    /// theirs, to tell them when the song arrives.
    pub fn note_ask(&mut self, guest: GuestId, ask: u64) {
        if let Some(g) = self.guests.get_mut(guest) {
            g.asks.push(ask);
            // Plenty: a guest can only send a few an hour.
            if g.asks.len() > MAX_GUEST_ASKS {
                g.asks.remove(0);
            }
        }
    }

    /// A song in the library now matches request `song.ask`: the guest who
    /// sent it (if they're still a guest) is told on their phone, now or
    /// when they're next connected.
    pub fn ask_found(&mut self, song: AddedSong) -> bool {
        let Some(g) = self
            .guests
            .list
            .iter_mut()
            .find(|g| g.asks.contains(&song.ask))
        else {
            return false;
        };
        g.asks.retain(|&a| a != song.ask);
        g.added.retain(|a| a.ask != song.ask);
        g.added.push(song);
        if g.added.len() > MAX_GUEST_ASKS {
            g.added.remove(0);
        }
        true
    }

    /// A request that changes the show: only from an admitted guest, never
    /// applied twice (by request ID).
    fn request(
        &mut self,
        conn: &str,
        r: &str,
        _now: Instant,
        apply: impl FnOnce(&mut Self, GuestId, SingerId, &mut Show) -> Result<(), Why>,
        show: &mut Show,
    ) -> Vec<Out> {
        let to = To::Conn(conn.to_string());
        if r.is_empty() || r.len() > 64 {
            return Vec::new();
        }
        let Some(gid) = self.conns.get(conn).and_then(|c| c.guest) else {
            return vec![Out::Send(to, ack(r, Err(Why::NotJoined)))];
        };
        if let Some((_, ok, why)) = self
            .seen
            .get(&gid)
            .and_then(|q| q.iter().find(|(id, _, _)| id == r))
        {
            let res = if *ok {
                Ok(())
            } else {
                Err(why.unwrap_or(Why::NotYours))
            };
            return vec![Out::Send(to, ack(r, res))];
        }
        let res = match self.guests.get(gid).map(|g| g.state.clone()) {
            Some(GuestState::In) => match self.singer_for(gid, show) {
                Ok(sid) => apply(self, gid, sid, show),
                Err(w) => Err(w),
            },
            Some(GuestState::Pending { .. }) => Err(Why::Pending),
            Some(GuestState::Kicked) => Err(Why::Kicked),
            Some(GuestState::Declined) => Err(Why::Declined),
            None => Err(Why::NotJoined),
        };
        let q = self.seen.entry(gid).or_default();
        q.push_back((r.to_string(), res.is_ok(), res.err()));
        while q.len() > REMEMBER_REQUESTS {
            q.pop_front();
        }
        vec![Out::Send(to, ack(r, res))]
    }

    /// Asks guest `with` to sing `entry` (one of guest `gid`'s songs) too.
    /// Whoever was asked or singing it before is off it; `None` asks
    /// nobody, so it's a solo again.
    #[allow(clippy::too_many_arguments)]
    fn invite(
        &mut self,
        gid: GuestId,
        sid: SingerId,
        entry: EntryId,
        with: Option<GuestId>,
        show: &mut Show,
        rules: Rules,
        now: Instant,
    ) -> Result<(), Why> {
        if show.find_entry(entry).map(|(owner, _)| owner) != Some(sid) {
            return Err(Why::NotYours);
        }
        let e = show.entry(entry).expect("found");
        let (partner, song) = (e.duet_with, e.song.id.clone());
        let Some(to) = with else {
            self.guests.invites.retain(|i| i.entry != entry);
            return show.set_duet(entry, None).map_err(|_| Why::NotYours);
        };
        if !rules.duets {
            return Err(Why::DuetsOff);
        }
        let guest = self
            .guests
            .get(to)
            .filter(|g| g.state == GuestState::In && g.id != gid)
            .ok_or(Why::NoSuchGuest)?;
        let invite = Invite { entry, to };
        if (partner.is_some() && guest.singer == partner) || self.guests.invites.contains(&invite) {
            return Ok(());
        }
        let no = TurnedDown {
            from: gid,
            to,
            song,
        };
        if self.guests.turned_down.contains(&no) {
            return Err(Why::SaidNo);
        }
        let waiting = self.guests.invites.iter().filter(|i| {
            i.entry != entry && show.find_entry(i.entry).is_some_and(|(o, _)| o == sid)
        });
        if waiting.count() >= MAX_INVITES {
            return Err(Why::TooManyInvites);
        }
        let bucket = self
            .invite_buckets
            .entry(gid)
            .or_insert_with(|| Bucket::full(INVITE_BURST, now));
        if !bucket.take(INVITE_BURST, 1.0 / INVITE_EVERY.as_secs_f64(), now) {
            return Err(Why::Slow);
        }
        show.set_duet(entry, None).map_err(|_| Why::NotYours)?;
        self.guests.invites.retain(|i| i.entry != entry);
        self.guests.invites.push(invite);
        Ok(())
    }

    /// A guest's yes or no to singing someone's song with them, or their
    /// "not any more" to one they're in.
    fn answer(
        &mut self,
        gid: GuestId,
        sid: SingerId,
        entry: EntryId,
        yes: bool,
        show: &mut Show,
    ) -> Result<(), Why> {
        let (owner, _) = show.find_entry(entry).ok_or(Why::InviteGone)?;
        let e = show.entry(entry).expect("found");
        let singing = e.duet_with == Some(sid);
        let song = e.song.id.clone();
        let invite = Invite { entry, to: gid };
        if !singing && !self.guests.invites.contains(&invite) {
            return Err(Why::InviteGone);
        }
        if yes {
            if !singing {
                show.set_duet(entry, Some(sid))
                    .map_err(|_| Why::InviteGone)?;
            }
        } else {
            if singing {
                show.set_duet(entry, None).map_err(|_| Why::InviteGone)?;
            }
            if let Some(from) = self.guests.for_singer(owner).map(|g| g.id) {
                let down = &mut self.guests.turned_down;
                down.push(TurnedDown {
                    from,
                    to: gid,
                    song,
                });
                if down.len() > MAX_TURNED_DOWN {
                    down.remove(0);
                }
            }
        }
        self.guests.invites.retain(|i| *i != invite);
        Ok(())
    }

    /// Drops invitations that can't be answered any more: the song was
    /// sung or taken off, the host set a partner, or either guest is gone.
    /// (A song on stage keeps its own, in case it's put back.)
    fn prune_invites(&mut self, show: &Show, rules: Rules) {
        let mut invites = std::mem::take(&mut self.guests.invites);
        invites.retain(|i| {
            let (owner, entry) = match (show.find_entry(i.entry), show.current()) {
                (Some((owner, _)), _) => (owner, show.entry(i.entry).expect("found")),
                (None, Some(c)) if c.entry.id == i.entry => (c.singer, &c.entry),
                _ => return false,
            };
            let to = self.guests.get(i.to);
            rules.duets
                && entry.duet_with.is_none()
                && self.guests.for_singer(owner).is_some()
                && to.is_some_and(|g| g.state == GuestState::In && g.singer != Some(owner))
        });
        self.guests.invites = invites;
    }

    /// The admitted guest's singer, added again (under their name) if the
    /// host removed them from the show.
    fn singer_for(&mut self, gid: GuestId, show: &mut Show) -> Result<SingerId, Why> {
        let g = self.guests.get(gid).ok_or(Why::NotJoined)?;
        if let Some(sid) = g.singer.filter(|&s| show.singer(s).is_some()) {
            return Ok(sid);
        }
        let name = g.name.clone();
        let sid = show.add_singer(&name).map_err(|e| match e {
            ShowError::NameTaken(_) => Why::NameTaken,
            _ => Why::BadName,
        })?;
        self.guests.get_mut(gid).expect("found").singer = Some(sid);
        Ok(sid)
    }

    fn hello(
        &mut self,
        conn: &str,
        token: Option<String>,
        name: Option<String>,
        (pick, me): (bool, bool),
        show: &mut Show,
        rules: Rules,
    ) -> Vec<Out> {
        let to = To::Conn(conn.to_string());
        let refuse = |why| vec![Out::Send(to.clone(), ToPhone::Refused { v: VERSION, why })];
        // A returning guest.
        if let Some(token) = token.filter(|t| !t.is_empty() && t.len() <= 64) {
            let hash = e2e::token_hash(&token);
            if let Some(g) = self.guests.list.iter().find(|g| g.token_hash == hash) {
                match g.state {
                    GuestState::Kicked => return refuse(Why::Kicked),
                    GuestState::Declined => return refuse(Why::Declined),
                    _ => {}
                }
                let gid = g.id;
                self.conns.get_mut(conn).expect("checked").guest = Some(gid);
                let mut out = vec![Out::Send(
                    to,
                    ToPhone::Welcome {
                        v: VERSION,
                        token,
                        name: g.name.clone(),
                        pending: matches!(g.state, GuestState::Pending { .. }),
                        room: self.room_name.clone(),
                    },
                )];
                out.extend(self.state_for(gid, show, true));
                return out;
            }
            if name.is_none() {
                return refuse(Why::NotJoined);
            }
        }
        // A new guest.
        if self.conns.get(conn).expect("checked").joins >= JOINS_PER_CONN {
            return refuse(Why::Full);
        }
        let name = clean_name(name.as_deref().unwrap_or(""));
        if name.is_empty() {
            return refuse(Why::BadName);
        }
        let live = self
            .guests
            .list
            .iter()
            .filter(|g| matches!(g.state, GuestState::In | GuestState::Pending { .. }));
        if live.clone().count() >= MAX_GUESTS {
            return refuse(Why::Full);
        }
        let lower = name.to_lowercase();
        if pick {
            let theirs = live.clone().find(|g| g.name.to_lowercase() == lower);
            let in_use = theirs.is_some() || show.singer_named(&name).is_some();
            // (With approval on, a name is only shared while its guest's
            // phone is gone.)
            let can_be = !rules.approve_new
                || theirs.is_none_or(|g| g.state == GuestState::In && !self.online(g.id));
            if in_use && !(me && can_be) {
                return vec![Out::Send(
                    to,
                    ToPhone::NameInUse {
                        ideas: names::ideas(&name, |n| self.name_taken(n, None, show)),
                        name,
                        me: can_be,
                    },
                )];
            }
        }
        // Their own name, from a phone that forgot them: they wait for the
        // host to say it's really them. Taken only while that guest's phone
        // is connected (or they're still waiting themselves).
        let returning = match live.clone().find(|g| g.name.to_lowercase() == lower) {
            None => None,
            Some(g) if g.state == GuestState::In && !self.online(g.id) => Some(g.id),
            // (With approval off they get in under another name.)
            Some(_) if !rules.approve_new => None,
            Some(_) => return refuse(Why::NameTaken),
        };
        self.conns.get_mut(conn).expect("checked").joins += 1;
        // The name of a singer already in the show (the host added them by
        // hand, or a guest they kicked): only the host can link a phone to
        // them, or anyone could take over someone's songs.
        let existing = show.singer_named(&name);
        let regular = self.regulars.named(&name).map(|r| r.id);
        // With approval off, everyone waits only until `admit` just below.
        let state = GuestState::Pending {
            claims: existing.filter(|_| rules.approve_new && returning.is_none()),
            returning: returning.filter(|_| rules.approve_new),
        };
        let token = e2e::random_b64(24);
        self.guests.next_id += 1;
        let gid = self.guests.next_id;
        self.guests.list.push(Guest {
            id: gid,
            token_hash: e2e::token_hash(&token),
            name,
            singer: None,
            state,
            photo_blocked: false,
            regular,
            stars: Vec::new(),
            asks: Vec::new(),
            added: Vec::new(),
            asked: None,
            knows: None,
            before: None,
            not_before: false,
            named_by_host: false,
        });
        self.conns.get_mut(conn).expect("checked").guest = Some(gid);
        if !rules.approve_new {
            self.admit(gid, pick, show);
        }
        let g = self.guests.get(gid).expect("just added");
        let (name, pending) = (g.name.clone(), g.state != GuestState::In);
        let mut out = vec![Out::Send(
            to,
            ToPhone::Welcome {
                v: VERSION,
                token,
                name,
                pending,
                room: self.room_name.clone(),
            },
        )];
        out.extend(self.state_for(gid, show, true));
        out
    }

    /// What a guest's phone shows: the rotation, and their own songs.
    fn state_for(&mut self, gid: GuestId, show: &Show, force: bool) -> Vec<Out> {
        let mut out = Vec::new();
        let conns = self.conns_of(gid);
        if conns.is_empty() {
            return out;
        }
        let Some(g) = self.guests.get(gid) else {
            return out;
        };
        if g.state != GuestState::In {
            return out;
        }
        let you = self.you(g, show);
        if force || self.sent_you.get(&gid) != Some(&you) {
            for c in &conns {
                if force {
                    for m in [&self.sent_rotation, &self.sent_guests]
                        .into_iter()
                        .flatten()
                    {
                        out.push(Out::Send(To::Conn(c.clone()), m.clone()));
                    }
                }
                out.push(Out::Send(To::Conn(c.clone()), you.clone()));
            }
            self.sent_you.insert(gid, you);
        }
        out
    }

    /// A guest's name as everyone sees it: their singer's, if they have one
    /// (the host may have renamed it).
    fn shown_name(g: &Guest, show: &Show) -> String {
        g.singer
            .and_then(|s| show.singer(s))
            .map_or(&g.name, |s| &s.name)
            .clone()
    }

    /// Where one of a guest's own songs stands as a duet: who's singing it
    /// with them, else who was asked, else who said no last.
    fn duet_state(&self, g: &Guest, e: &Entry, show: &Show) -> (String, String, String) {
        let name = |id: GuestId| self.guests.get(id).map(|g| Self::shown_name(g, show));
        if let Some(p) = e.duet_with.and_then(|p| show.singer(p)) {
            return (p.name.clone(), String::new(), String::new());
        }
        if let Some(to) = self.guests.invited(e.id) {
            return (String::new(), Self::shown_name(to, show), String::new());
        }
        let no = self
            .guests
            .turned_down
            .iter()
            .rfind(|t| t.from == g.id && t.song == e.song.id)
            .and_then(|t| name(t.to));
        (String::new(), String::new(), no.unwrap_or_default())
    }

    fn you(&self, g: &Guest, show: &Show) -> ToPhone {
        let singer = g.singer.and_then(|s| show.singer(s));
        // Other people's songs, of those waiting in line.
        let others = |mine: &dyn Fn(&Entry) -> bool| -> Vec<DuetSong> {
            show.singers()
                .iter()
                .flat_map(|s| s.queue.iter().map(move |e| (s, e)))
                .filter(|(_, e)| mine(e))
                .map(|(s, e)| DuetSong {
                    entry: e.id,
                    number: e.song.number,
                    artist: e.song.artist.clone(),
                    title: e.song.title.clone(),
                    from: s.name.clone(),
                })
                .collect()
        };
        ToPhone::You {
            singer: singer.map(|s| s.id),
            name: Self::shown_name(g, show),
            away: singer.is_some_and(|s| s.away),
            songs: singer
                .map(|s| {
                    s.queue
                        .iter()
                        .map(|e| {
                            let (with, asked, no) = self.duet_state(g, e, show);
                            MySong {
                                entry: e.id,
                                number: e.song.number,
                                artist: e.song.artist.clone(),
                                title: e.song.title.clone(),
                                note: e.note.clone().unwrap_or_default(),
                                with,
                                asked,
                                no,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default(),
            limit: show.options.max_queued,
            photo: if g.photo_blocked {
                PhotoState::Blocked
            } else if self.photos.contains_key(&g.id) {
                PhotoState::Set
            } else {
                PhotoState::None
            },
            stars: g.stars.clone(),
            added: g.added.clone(),
            guest: g.id,
            invites: others(&|e| {
                let mine = Invite {
                    entry: e.id,
                    to: g.id,
                };
                self.guests.invites.contains(&mine)
            }),
            duets: others(&|e| singer.is_some_and(|s| e.duet_with == Some(s.id))),
            rename: self.can_rename(g, show, self.renames),
            pick_name: Self::needs_name(g),
            before: self.before(g, show),
            again: self
                .again
                .get(&g.id)
                .into_iter()
                .flatten()
                .map(|&(number, adjust)| SungBefore {
                    number,
                    adjust: super::people_ui::adjust_text(adjust),
                })
                .collect(),
        }
    }

    // ---- names, and singers from earlier nights ---------------------------

    /// Is this someone's name here, other than guest `but`'s?
    fn name_taken(&self, name: &str, but: Option<GuestId>, show: &Show) -> bool {
        let own = but.and_then(|b| self.guests.get(b)).and_then(|g| g.singer);
        let lower = name.to_lowercase();
        show.singer_named(name).is_some_and(|s| Some(s) != own)
            || self.guests.list.iter().any(|g| {
                Some(g.id) != but
                    && matches!(g.state, GuestState::In | GuestState::Pending { .. })
                    && (g.name.to_lowercase() == lower
                        || Self::shown_name(g, show).to_lowercase() == lower)
            })
    }

    /// They said they were someone here, and the host said they aren't.
    fn needs_name(g: &Guest) -> bool {
        names::is_new_phone(&g.name) && g.asked.is_none()
    }

    /// A name the host gave them (here, or in the singer list) stays.
    fn can_rename(&self, g: &Guest, show: &Show, allowed: bool) -> bool {
        Self::needs_name(g) || allowed && !g.named_by_host && Self::shown_name(g, show) == g.name
    }

    /// Has someone else been told they're this singer from earlier nights?
    fn is_someone(&self, person: &str, but: GuestId) -> bool {
        self.guests
            .list
            .iter()
            .any(|g| g.id != but && g.knows.as_deref() == Some(person))
    }

    /// Can they have the songs of the singer from earlier nights with
    /// their name?
    fn before(&self, g: &Guest, show: &Show) -> Before {
        let open = |name: &str| {
            let name = name.to_lowercase();
            self.earlier.contains(&name) && !self.is_someone(&name, g.id)
        };
        if g.knows.is_some() || g.not_before {
            Before::No
        } else if g.before.as_deref().is_some_and(open) {
            Before::Asked
        } else if open(&Self::shown_name(g, show)) {
            Before::Maybe
        } else {
            Before::No
        }
    }

    /// "I've sung here before": the host is asked.
    fn sung_before(&mut self, conn: &str, show: &Show) -> Result<(), Why> {
        let gid = self.admitted(conn)?;
        let g = self.guests.get(gid).expect("checked");
        if self.before(g, show) == Before::Maybe {
            let name = Self::shown_name(g, show);
            self.guests.get_mut(gid).expect("checked").before = Some(name);
        }
        Ok(())
    }

    /// The guest on this connection, if they've been let in.
    fn admitted(&self, conn: &str) -> Result<GuestId, Why> {
        let gid = self.conns.get(conn).and_then(|c| c.guest);
        let g = gid.and_then(|g| self.guests.get(g)).ok_or(Why::NotJoined)?;
        match g.state {
            GuestState::In => Ok(g.id),
            GuestState::Pending { .. } => Err(Why::Pending),
            GuestState::Kicked => Err(Why::Kicked),
            GuestState::Declined => Err(Why::Declined),
        }
    }

    /// A guest changes their own name. It never makes them anyone else: a
    /// name in use is refused, and with a regular's or an earlier singer's
    /// name the host is asked, as for someone who joins with it.
    fn rename_self(
        &mut self,
        conn: &str,
        name: &str,
        show: &mut Show,
        rules: Rules,
        now: Instant,
    ) -> Result<Vec<Out>, Why> {
        let gid = self.admitted(conn)?;
        let g = self.guests.get(gid).expect("checked");
        if !self.can_rename(g, show, rules.renames) {
            return Err(Why::RenameOff);
        }
        let name = clean_name(name);
        if name.is_empty() || names::is_new_phone(&name) {
            return Err(Why::BadName);
        }
        if name == g.name {
            return Ok(Vec::new());
        }
        if self.name_taken(&name, Some(gid), show) {
            return Err(Why::NameTaken);
        }
        let singer = g.singer.filter(|&s| show.singer(s).is_some());
        let bucket = self
            .rename_buckets
            .entry(gid)
            .or_insert_with(|| Bucket::full(RENAME_BURST, now));
        if !bucket.take(RENAME_BURST, 1.0 / RENAME_EVERY.as_secs_f64(), now) {
            return Err(Why::Slow);
        }
        if let Some(sid) = singer {
            show.rename_singer(sid, &name).map_err(|_| Why::NameTaken)?;
        }
        let regular = self.regulars.named(&name).map(|r| r.id);
        let saved = regular.is_some_and(|r| self.regular_saved(r));
        let g = self.guests.get_mut(gid).expect("checked");
        // Asked about the name they give up (not one they say is theirs):
        // no need any more.
        if g.asked.as_ref() == Some(&g.name) {
            g.asked = None;
            g.regular = None;
        }
        if regular.is_some() && regular != g.regular {
            g.regular = regular;
            g.asked = saved.then(|| name.clone());
        }
        self.renamed_to(gid, name);
        Ok(self.rewelcome(gid, show))
    }

    /// Notes a guest's new name. A singer from earlier nights is called
    /// that from now on too, unless someone else was.
    fn renamed_to(&mut self, gid: GuestId, name: String) {
        let lower = name.to_lowercase();
        let known = self.earlier.contains(&lower);
        let g = self.guests.get_mut(gid).expect("caller checked");
        let from = std::mem::replace(&mut g.name, name.clone());
        let person = g.knows.clone().filter(|k| !known && *k != lower);
        if person.is_some() {
            g.knows = Some(lower);
        }
        self.renamed.push(Renamed {
            from,
            to: name,
            person,
        });
    }

    /// The names changed since last time.
    pub fn take_renamed(&mut self) -> Vec<Renamed> {
        std::mem::take(&mut self.renamed)
    }

    /// Who can be asked for a duet: everyone in the room, by name.
    fn guest_names(&self, show: &Show, rules: Rules) -> ToPhone {
        let mut list: Vec<GuestName> = self
            .guests
            .list
            .iter()
            .filter(|g| rules.duets && g.state == GuestState::In)
            .map(|g| GuestName {
                id: g.id,
                name: Self::shown_name(g, show),
            })
            .collect();
        list.sort_by_key(|g| g.name.to_lowercase());
        ToPhone::Guests { list }
    }

    fn rotation(&self, show: &Show, rules: Rules) -> ToPhone {
        let now = show.current().map(|c| NowSinging {
            name: show.current_names(),
            ids: [Some(c.singer), c.partner].into_iter().flatten().collect(),
            artist: c.entry.song.artist.clone(),
            title: c.entry.song.title.clone(),
        });
        // Every turn coming up, each with its song and when it should
        // start: the songs before it, one after another.
        let mut up: Vec<InLine> = Vec::new();
        for (t, at) in self.timing.starts(show) {
            let (Some(s), Some(e)) = (show.singer(t.singer), show.entry(t.entry)) else {
                continue;
            };
            let (artist, title) = if rules.lineup_songs {
                (e.song.artist.clone(), e.song.title.clone())
            } else {
                Default::default()
            };
            let with = show.partner(e);
            up.push(InLine {
                id: s.id,
                name: show.names(s.id, with),
                with,
                artist,
                title,
                mins: at.map(|secs| secs.div_ceil(60)),
            });
            if up.len() >= MAX_IN_LINE {
                break;
            }
        }
        ToPhone::Rotation {
            now,
            up,
            paused: !rules.accepting,
            ask: rules.asks && self.ask_link.is_none(),
            ask_link: self.ask_link.clone().filter(|_| rules.asks),
            tip_link: self.tip.as_ref().map(|t| t.0.clone()),
            tip_label: self.tip.as_ref().map(|t| t.1.clone()),
            photos: rules.photos,
            stars: true,
            notes: true,
            popular: if rules.popular {
                popular(show, rules)
            } else {
                Vec::new()
            },
            popular_here: self.popular_here.clone(),
            react: self
                .cheer_for
                .split_first()
                .map(|(&a, b)| show.names(a, b.first().copied()))
                .filter(|n| !n.is_empty()),
            react_ids: self.cheer_for.clone(),
        }
    }

    /// Sends what changed since last time: the rotation to everyone, and
    /// each guest's own songs to them.
    pub fn refresh(&mut self, show: &Show, rules: Rules) -> Vec<Out> {
        let mut out = Vec::new();
        self.renames = rules.renames;
        self.prune_invites(show, rules);
        if self.conns.is_empty() {
            self.sent_rotation = None;
            self.sent_guests = None;
            return out;
        }
        let rot = self.rotation(show, rules);
        if self.sent_rotation.as_ref() != Some(&rot) {
            out.push(Out::Send(To::All, rot.clone()));
            self.sent_rotation = Some(rot);
        }
        let names = self.guest_names(show, rules);
        if self.sent_guests.as_ref() != Some(&names) {
            out.push(Out::Send(To::All, names.clone()));
            self.sent_guests = Some(names);
        }
        let ids: Vec<GuestId> = self
            .conns
            .values()
            .filter_map(|c| c.guest)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for gid in ids {
            out.extend(self.state_for(gid, show, false));
        }
        out
    }

    // ---- the host's decisions ---------------------------------------------

    /// Lets a waiting guest in (linked to the singer they named, if any).
    pub fn approve(&mut self, gid: GuestId, show: &mut Show) -> Result<Vec<Out>, SetError> {
        let g = self.guests.get(gid).ok_or(SetError::NoSuchGuest)?;
        let GuestState::Pending { claims, returning } = g.state else {
            return Ok(Vec::new());
        };
        if let Some(old) = returning.filter(|&o| {
            self.guests
                .get(o)
                .is_some_and(|o| o.state == GuestState::In)
        }) {
            return Ok(self.take_over(gid, old, show));
        }
        let name = g.name.clone();
        let sid = match claims.filter(|&s| show.singer(s).is_some()) {
            Some(s) => s,
            None => match show.add_singer(&name) {
                Ok(s) => s,
                Err(ShowError::NameTaken(s)) => {
                    // Never link to an existing singer without the host
                    // seeing it: mark the claim, and ask again.
                    let g = self.guests.get_mut(gid).expect("found");
                    g.state = GuestState::Pending {
                        claims: Some(s),
                        returning: None,
                    };
                    return Err(SetError::WouldLink);
                }
                Err(_) => return Err(SetError::BadName),
            },
        };
        if self.guests.for_singer(sid).is_some_and(|o| o.id != gid) {
            return Err(SetError::SingerHasPhone);
        }
        let g = self.guests.get_mut(gid).expect("found");
        g.singer = Some(sid);
        g.state = GuestState::In;
        self.give_regular(gid);
        Ok(self.rewelcome(gid, show))
    }

    /// Lets a guest in without asking the host. If their name is in use
    /// (or was a guest's before), they get a number: only the host can give
    /// someone another singer's songs, or anyone could take them by typing
    /// a name. The host is asked whether they're the same person instead.
    /// `me`: they said they are, so they're "Ann (new phone)" meanwhile.
    fn admit(&mut self, gid: GuestId, me: bool, show: &mut Show) {
        let Some(g) = self.guests.get(gid) else {
            return;
        };
        let (typed, regular) = (g.name.clone(), g.regular);
        let taken = |n: &str| {
            let lower = n.to_lowercase();
            show.singer_named(n).is_some()
                || self.guests.list.iter().any(|g| {
                    g.id != gid && g.state == GuestState::In && g.name.to_lowercase() == lower
                })
        };
        let in_use = taken(&typed);
        let name = if in_use && me {
            names::new_phone(&typed, taken)
        } else if in_use {
            names::numbered(&typed, taken)
        } else {
            typed.clone()
        };
        let Ok(sid) = show.add_singer(&name) else {
            return;
        };
        let asked = (in_use || regular.is_some_and(|r| self.regular_saved(r))).then_some(typed);
        let g = self.guests.get_mut(gid).expect("found");
        g.name = name;
        g.singer = Some(sid);
        g.state = GuestState::In;
        g.asked = asked;
    }

    /// Approval is off: guests still waiting from when it was on (or from
    /// 0.5.0, which made some wait anyway) are let in.
    pub fn admit_waiting(&mut self, show: &mut Show) -> Vec<Out> {
        let waiting: Vec<GuestId> = self.guests.pending().map(|g| g.id).collect();
        let mut out = Vec::new();
        for gid in waiting {
            self.admit(gid, false, show);
            if self
                .guests
                .get(gid)
                .is_some_and(|g| g.state == GuestState::In)
            {
                out.extend(self.rewelcome(gid, show));
            }
        }
        out
    }

    /// Does this regular have anything to give back?
    fn regular_saved(&self, regular: u64) -> bool {
        self.regulars.photo(regular).is_some() || !self.regulars.stars(regular).is_empty()
    }

    /// Gives a guest the photo and favorites kept for their regular.
    fn give_regular(&mut self, gid: GuestId) {
        let Some(g) = self.guests.get(gid) else {
            return;
        };
        let (Some(r), blocked) = (g.regular, g.photo_blocked) else {
            return;
        };
        // The host has said who they are.
        let person = self.regulars.list().iter().find(|x| x.id == r);
        let person = person.map(|x| x.name.to_lowercase());
        let person = person.filter(|p| !self.is_someone(p, gid));
        let g = self.guests.get_mut(gid).expect("found");
        g.knows = person.or(g.knows.take());
        g.before = None;
        if let Some(p) = self.regulars.photo(r) {
            if !blocked && !self.photos.contains_key(&gid) {
                self.photos.insert(gid, p.clone());
                self.dirty_photos.insert(gid);
            }
        }
        let stars = self.regulars.stars(r).to_vec();
        add_stars(&mut self.guests.get_mut(gid).expect("found").stars, &stars);
    }

    /// Guests let in under a name someone already has, for the host to say
    /// who they are. Only people here before them count, and a question
    /// goes by itself when nobody is left to ask about.
    pub fn questions(&self, show: &Show) -> Vec<Question> {
        let mut out = Vec::new();
        for g in &self.guests.list {
            if g.state != GuestState::In {
                continue;
            }
            let past = (self.before(g, show) == Before::Asked)
                .then(|| (Known::Past, g.before.clone().unwrap_or_default(), false));
            let Some(asked) = &g.asked else {
                out.extend(past.map(|p| Question {
                    guest: g.id,
                    name: Self::shown_name(g, show),
                    known: vec![p],
                }));
                continue;
            };
            let name = Self::shown_name(g, show);
            let mut known: Vec<(Known, String, bool)> = self
                .guests
                .list
                .iter()
                .filter(|o| o.id < g.id && o.state == GuestState::In)
                .map(|o| {
                    (
                        Known::Guest(o.id),
                        Self::shown_name(o, show),
                        self.online(o.id),
                    )
                })
                .collect();
            known.extend(
                show.singers()
                    .iter()
                    .filter(|s| g.singer.is_none_or(|own| s.id < own))
                    .filter(|s| self.guests.for_singer(s.id).is_none())
                    .map(|s| (Known::Singer(s.id), s.name.clone(), false)),
            );
            known.retain(|(_, n, _)| names::same_name(n, asked));
            // Someone whose phone is gone is the likeliest.
            known.sort_by_key(|(_, _, online)| *online);
            if known.is_empty() && g.regular.is_some_and(|r| self.regular_saved(r)) {
                known.push((Known::Regular, asked.clone(), false));
            } else {
                known.extend(past);
            }
            if !known.is_empty() {
                out.push(Question {
                    guest: g.id,
                    name,
                    known,
                });
            }
        }
        out
    }

    /// The [`questions`](Self::questions) with only one likely answer: one
    /// person it can be, whose phone is gone, and nobody else asked about
    /// that person.
    pub fn clear_answers(&self, show: &Show) -> Vec<(GuestId, Known)> {
        let all = self.questions(show);
        all.iter()
            .filter_map(|q| match q.known.as_slice() {
                [(who, _, false)] => Some((q.guest, *who)),
                _ => None,
            })
            .filter(|(gid, who)| {
                matches!(who, Known::Regular | Known::Past)
                    || !all
                        .iter()
                        .any(|q| q.guest != *gid && q.known.iter().any(|(w, ..)| w == who))
            })
            .collect()
    }

    /// The host's answer to a [`Question`]: this guest is `who`. The phone
    /// becomes them, and what was queued on it meanwhile moves over.
    pub fn same_person(
        &mut self,
        gid: GuestId,
        who: Known,
        show: &mut Show,
    ) -> Result<Vec<Out>, SetError> {
        self.guests.get(gid).ok_or(SetError::NoSuchGuest)?;
        match who {
            Known::Guest(old) => {
                if old == gid
                    || self
                        .guests
                        .get(old)
                        .is_none_or(|o| o.state != GuestState::In)
                {
                    return Err(SetError::NoSuchGuest);
                }
                Ok(self.merge_guest(gid, old, show))
            }
            Known::Singer(sid) => {
                self.link(gid, sid, show)?;
                self.give_regular(gid);
                self.guests.get_mut(gid).expect("found").asked = None;
                Ok(self.rewelcome(gid, show))
            }
            Known::Regular => {
                self.give_regular(gid);
                self.guests.get_mut(gid).expect("found").asked = None;
                Ok(self.rewelcome(gid, show))
            }
            Known::Past => {
                let g = self.guests.get_mut(gid).expect("checked");
                g.knows = g.before.take().map(|n| n.to_lowercase());
                Ok(self.rewelcome(gid, show))
            }
        }
    }

    /// The host's answer to a [`Question`]: nobody we know.
    pub fn someone_else(&mut self, gid: GuestId) {
        if let Some(g) = self.guests.get_mut(gid) {
            g.asked = None;
            g.regular = None;
            g.not_before |= g.before.take().is_some();
        }
    }

    /// Two guests who are one person: `gid`'s phone becomes `old`, bringing
    /// what it did since it joined.
    fn merge_guest(&mut self, gid: GuestId, old: GuestId, show: &mut Show) -> Vec<Out> {
        let singer = |g: Option<&Guest>| {
            g.and_then(|g| g.singer)
                .filter(|&s| show.singer(s).is_some())
        };
        match (singer(self.guests.get(gid)), singer(self.guests.get(old))) {
            (Some(new), Some(theirs)) => merge_singer(new, theirs, show),
            // The host took theirs out of the show: they carry on as the
            // new one, under their own name.
            (Some(new), None) => {
                let o = self.guests.get_mut(old).expect("checked");
                o.singer = Some(new);
                if show.rename_singer(new, &o.name).is_err() {
                    o.name = show.singer(new).expect("found").name.clone();
                }
            }
            (None, _) => {}
        }
        let new = self.guests.get(gid).expect("checked").clone();
        let o = self.guests.get_mut(old).expect("checked");
        add_stars(&mut o.stars, &new.stars);
        o.asks.extend(new.asks);
        o.added.extend(new.added);
        o.photo_blocked |= new.photo_blocked;
        o.knows = o.knows.take().or(new.knows);
        for i in &mut self.guests.invites {
            if i.to == gid {
                i.to = old;
            }
        }
        for t in &mut self.guests.turned_down {
            for id in [&mut t.from, &mut t.to] {
                if *id == gid {
                    *id = old;
                }
            }
        }
        // A request the phone sends again isn't applied twice.
        if let Some(seen) = self.seen.remove(&gid) {
            self.seen.entry(old).or_default().extend(seen);
        }
        self.take_over(gid, old, show)
    }

    fn rewelcome(&mut self, gid: GuestId, show: &Show) -> Vec<Out> {
        let mut out = Vec::new();
        let g = self.guests.get(gid).expect("caller checked").clone();
        for c in self.conns_of(gid) {
            // The token isn't known here (only its hash): an empty token
            // tells the phone to keep the one it has.
            out.push(Out::Send(
                To::Conn(c),
                ToPhone::Welcome {
                    v: VERSION,
                    token: String::new(),
                    name: g.name.clone(),
                    pending: !matches!(g.state, GuestState::In),
                    room: self.room_name.clone(),
                },
            ));
        }
        self.sent_you.remove(&gid);
        out.extend(self.state_for(gid, show, true));
        out
    }

    /// A guest back on a phone that forgot them (see
    /// `GuestState::Pending::returning`), let in: the phone becomes `old`,
    /// keeping their place, singer, songs, photo and favorites, and the
    /// waiting entry goes. Its token now opens `old`, so a phone `old` had
    /// before can't come back with its own (only one phone per guest).
    fn take_over(&mut self, gid: GuestId, old: GuestId, show: &Show) -> Vec<Out> {
        let Some(hash) = self.guests.get(gid).map(|g| g.token_hash.clone()) else {
            return Vec::new();
        };
        self.guests.list.retain(|g| g.id != gid);
        if let Some(o) = self.guests.get_mut(old) {
            o.token_hash = hash;
        }
        for c in self.conns.values_mut() {
            if c.guest == Some(gid) {
                c.guest = Some(old);
            }
        }
        if let Some(p) = self.photos.remove(&gid) {
            self.dirty_photos.insert(gid);
            let blocked = self.guests.get(old).is_some_and(|o| o.photo_blocked);
            if !blocked && !self.photos.contains_key(&old) {
                self.photos.insert(old, p);
                self.dirty_photos.insert(old);
            }
        }
        self.sent_you.remove(&gid);
        self.rewelcome(old, show)
    }

    /// Turns a waiting guest away.
    pub fn decline(&mut self, gid: GuestId) -> Vec<Out> {
        self.remove_guest(gid, GuestState::Declined, Why::Declined)
    }

    /// Removes a guest: their phone is disconnected and can't come back
    /// with the same token. Their singer and songs stay in the show.
    pub fn kick(&mut self, gid: GuestId) -> Vec<Out> {
        self.remove_guest(gid, GuestState::Kicked, Why::Kicked)
    }

    fn remove_guest(&mut self, gid: GuestId, state: GuestState, why: Why) -> Vec<Out> {
        let Some(g) = self.guests.get_mut(gid) else {
            return Vec::new();
        };
        g.state = state;
        if self.photos.remove(&gid).is_some() {
            self.dirty_photos.insert(gid);
        }
        let mut out = Vec::new();
        for c in self.conns_of(gid) {
            out.push(Out::Send(To::Conn(c.clone()), ToPhone::Bye { why }));
            out.push(Out::Kick(c.clone()));
            self.conns.remove(&c);
        }
        self.sent_you.remove(&gid);
        out
    }

    /// Renames a guest (and their singer).
    pub fn rename(
        &mut self,
        gid: GuestId,
        name: &str,
        show: &mut Show,
    ) -> Result<Vec<Out>, SetError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(SetError::BadName);
        }
        let g = self.guests.get(gid).ok_or(SetError::NoSuchGuest)?;
        if let Some(sid) = g.singer.filter(|&s| show.singer(s).is_some()) {
            show.rename_singer(sid, &name).map_err(|e| match e {
                ShowError::NameTaken(_) => SetError::NameTaken,
                _ => SetError::BadName,
            })?;
        }
        // The host says who they are, so there's nothing left to ask.
        let regular = self.regulars.named(&name).map(|r| r.id);
        let person = name.to_lowercase();
        let known = self.earlier.contains(&person) && !self.is_someone(&person, gid);
        let g = self.guests.get_mut(gid).expect("found");
        g.regular = regular;
        g.asked = None;
        g.named_by_host = true;
        if known {
            g.knows = Some(person);
        }
        self.renamed_to(gid, name);
        Ok(self.rewelcome(gid, show))
    }

    /// Links a guest's phone to a singer already in the show (someone the
    /// host added by hand). Songs the guest queued under their own singer
    /// move over, and that singer goes if it's left empty.
    pub fn link(
        &mut self,
        gid: GuestId,
        to: SingerId,
        show: &mut Show,
    ) -> Result<Vec<Out>, SetError> {
        show.singer(to).ok_or(SetError::NoSuchSinger)?;
        let g = self.guests.get(gid).ok_or(SetError::NoSuchGuest)?;
        if self.guests.for_singer(to).is_some_and(|o| o.id != gid) {
            return Err(SetError::SingerHasPhone);
        }
        if let Some(old) = g.singer.filter(|&s| s != to) {
            merge_singer(old, to, show);
        }
        let name = show.singer(to).map(|s| s.name.clone()).unwrap_or_default();
        let g = self.guests.get_mut(gid).expect("found");
        g.singer = Some(to);
        g.state = GuestState::In;
        g.name = name;
        Ok(self.rewelcome(gid, show))
    }

    /// Takes a guest's photo off (the screen is public) and stops them
    /// sending another. Their phone is told with the next refresh.
    pub fn remove_photo(&mut self, gid: GuestId) {
        if let Some(g) = self.guests.get_mut(gid) {
            g.photo_blocked = true;
        }
        if self.photos.remove(&gid).is_some() {
            self.dirty_photos.insert(gid);
        }
    }

    /// Lets a guest whose photo was removed send one again.
    pub fn allow_photo(&mut self, gid: GuestId) {
        if let Some(g) = self.guests.get_mut(gid) {
            g.photo_blocked = false;
        }
    }

    /// The photo of the guest whose phone is this singer, if any.
    pub fn photo_of_singer(&self, singer: SingerId) -> Option<&Photo> {
        let g = self.guests.for_singer(singer)?;
        self.photos.get(&g.id)
    }

    /// Keeps the guests here now as regulars (with their photos), for
    /// "Close the room" with "Keep guests as regulars".
    pub fn keep_regulars(&mut self, today: &str) {
        for g in &self.guests.list {
            // Someone else with a regular's name (or the host hasn't said):
            // that regular's own photo and favorites stay as they are.
            let theirs = self.regulars.named(&g.name).map(|r| r.id);
            let unsure = theirs.is_some_and(|r| {
                self.regular_saved(r) && (g.regular != Some(r) || g.asked.is_some())
            });
            if g.state == GuestState::In && !unsure {
                let id =
                    self.regulars
                        .keep(&g.name, self.photos.get(&g.id), g.photo_blocked, today);
                self.regulars.set_stars(id, &g.stars);
            }
        }
    }

    /// Forgets every guest and their photos (the files go with
    /// [`Phones`]'s next save).
    fn forget_guests(&mut self) {
        self.guests = Guests::default();
        self.dirty_photos.extend(self.photos.keys().copied());
        self.photos.clear();
        self.photo_buckets.clear();
        self.reset_connections();
    }

    /// The room is closing: every phone is told and disconnected.
    pub fn close(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        for c in self.conns.keys() {
            out.push(Out::Send(
                To::Conn(c.clone()),
                ToPhone::Bye { why: Why::Kicked },
            ));
        }
        self.reset_connections();
        out
    }
}

// ---- the room as the Host screen runs it ------------------------------------

/// The room's lasting identity: a restart reopens the same room, so the QR
/// codes on the tables keep working.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedRoom {
    /// The relay's address (`https://...`). Empty in local mode.
    #[serde(default)]
    pub relay: String,
    /// Local-only mode: this app serves the phones itself, on this port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_port: Option<u16>,
    /// Proves to the relay that this desktop hosts the room. Never shown.
    pub secret: String,
    /// The end-to-end key (in the QR link after `#`).
    pub key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct PhonesFile {
    #[serde(default)]
    room: Option<SavedRoom>,
    #[serde(default)]
    guests: Guests,
    /// The relay room, kept while the host switched to local mode during
    /// an internet outage: switching back reopens it, so the code on the
    /// tables works again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay_room: Option<SavedRoom>,
    /// The KJ's remote, with "Remember my phone" on (for `room`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remote: Option<SavedRemote>,
}

/// How the desktop reaches the phones.
enum Link {
    Relay(RelayLink),
    Local(LocalServer),
}

impl Link {
    fn send(&self, msg: ToRelay) {
        match self {
            Link::Relay(l) => l.send(msg),
            Link::Local(l) => l.send(msg),
        }
    }

    fn poll(&self) -> Vec<LinkEvent> {
        match self {
            Link::Relay(l) => l.poll(),
            Link::Local(l) => l.poll(),
        }
    }

    fn status(&self) -> LinkStatus {
        match self {
            Link::Relay(l) => l.status(),
            Link::Local(l) => l.status(),
        }
    }
}

/// How often this computer's addresses are looked at again (they change
/// when it joins another network).
const LAN_RECHECK: Duration = Duration::from_secs(10);

pub struct Phones {
    data_dir: Option<PathBuf>,
    saved: PhonesFile,
    pub room: Option<SavedRoom>,
    relay_room: Option<SavedRoom>,
    pub logic: RoomLogic,
    link: Option<Link>,
    crypto: Option<RoomCrypto>,
    /// Local mode: the address phones use (the host's pick, or automatic).
    lan_ip: Option<Ipv4Addr>,
    lan_choice: Option<String>,
    lan_checked: Option<Instant>,
    room_id: String,
    library_generation: u64,
    /// The last problem worth showing the host (bad messages etc.).
    pub note: Option<String>,
    /// The KJ's phone as a remote (`remote.rs`).
    remote: Remote,
    /// "Remember my phone"; `None` until the settings say.
    remember_remote: Option<bool>,
    /// The remote as loaded, kept until the settings say.
    remote_loaded: Option<SavedRemote>,
    /// What the remote asked for, for the show.
    remote_commands: Vec<remote::Command>,
    repaint: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
}

impl Phones {
    pub fn load(data_dir: Option<&Path>, room_name: &str) -> Phones {
        let file: PhonesFile = data_dir
            .and_then(|d| std::fs::read_to_string(d.join(PHONES_FILENAME)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Phones {
            data_dir: data_dir.map(Path::to_path_buf),
            saved: file.clone(),
            room: file.room.clone(),
            relay_room: file.relay_room.clone(),
            logic: {
                let mut logic = RoomLogic::new(file.guests, room_name);
                if let Some(dir) = data_dir {
                    for g in &logic.guests.list {
                        if let Some(p) = photos::load(dir, photos::Key::Guest(g.id)) {
                            logic.photos.insert(g.id, p);
                        }
                    }
                }
                logic.regulars = Regulars::load(data_dir);
                logic
            },
            link: None,
            crypto: None,
            lan_ip: None,
            lan_choice: None,
            lan_checked: None,
            room_id: String::new(),
            library_generation: 0,
            note: None,
            remote: Remote::new(
                &file
                    .room
                    .as_ref()
                    .map(|r| e2e::room_id(&r.secret))
                    .unwrap_or_default(),
                file.remote.as_ref(),
            ),
            remember_remote: None,
            remote_loaded: file.remote.clone(),
            remote_commands: Vec::new(),
            repaint: None,
        }
    }

    /// A new room has no remote.
    fn reset_remote(&mut self) {
        let id = self
            .room
            .as_ref()
            .map(|r| e2e::room_id(&r.secret))
            .unwrap_or_default();
        self.remote = Remote::new(&id, None);
        self.remote_loaded = None;
    }

    /// "Remember my phone", from the settings (every frame).
    pub fn set_remember_remote(&mut self, on: bool) {
        self.remember_remote = Some(on);
    }

    /// The remote's state, for the Phones window.
    pub fn remote_status(&self) -> remote::Status {
        self.remote.status(Instant::now())
    }

    /// A new remote code; returns its link (`None` with no room open, or
    /// in local mode before the address is known).
    pub fn remote_start(&mut self) -> Option<String> {
        self.room.as_ref()?;
        self.remote.start_pairing(Instant::now());
        self.remote_link()
    }

    /// The remote code's link while it's up and unused.
    pub fn remote_link(&self) -> Option<String> {
        let r = self.room.as_ref()?;
        let key = self.remote.pairing_key(Instant::now())?;
        let room = e2e::room_id(&r.secret);
        Some(match r.local_port {
            Some(port) => local::remote_link(self.lan_ip?, port, &room, key),
            None => relay::remote_link(&r.relay, &room, key),
        })
    }

    /// The remote code is taken down (its window closed unused).
    pub fn remote_stop(&mut self) {
        self.remote.stop_pairing();
    }

    pub fn remote_allow(&mut self) {
        let out = self.remote.allow();
        self.send_remote(out);
    }

    pub fn remote_deny(&mut self) {
        let out = self.remote.deny();
        self.send_remote(out);
    }

    pub fn remote_disconnect(&mut self) {
        let out = self.remote.disconnect();
        self.send_remote(out);
        self.save_if_changed();
    }

    /// A new night: a remote that isn't remembered stops working.
    pub fn remote_new_night(&mut self) {
        if self.remember_remote != Some(true) {
            self.remote_disconnect();
        }
    }

    /// Whether the remote is connected (so its state is worth making).
    pub fn remote_connected(&self) -> bool {
        self.remote.connected()
    }

    /// The show as the remote shows it; sent if it changed.
    pub fn send_remote_state(&mut self, st: &remote::State) {
        let out = self.remote.send_state(st);
        self.send_remote(out);
    }

    /// What the remote asked for since the last call.
    pub fn take_remote_commands(&mut self) -> Vec<remote::Command> {
        std::mem::take(&mut self.remote_commands)
    }

    fn send_remote(&self, out: Vec<remote::Send>) {
        let Some(link) = &self.link else { return };
        for s in out {
            link.send(ToRelay::To {
                to: s.conn,
                d: s.sealed,
                part: None,
            });
        }
    }

    pub fn set_repaint(&mut self, f: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.repaint = Some(f);
    }

    pub fn is_open(&self) -> bool {
        self.room.is_some()
    }

    /// The room is open in local-only mode.
    pub fn is_local(&self) -> bool {
        self.room.as_ref().is_some_and(|r| r.local_port.is_some())
    }

    /// Local mode, switched to from a relay room that can come back.
    pub fn relay_room_waiting(&self) -> bool {
        self.relay_room.is_some()
    }

    /// The link guests scan.
    pub fn guest_link(&self) -> Option<String> {
        let r = self.room.as_ref()?;
        let room = e2e::room_id(&r.secret);
        match r.local_port {
            Some(port) => Some(local::guest_link(self.lan_ip?, port, &room, &r.key)),
            None => Some(guest_link(&r.relay, &room, &r.key)),
        }
    }

    pub fn status(&self) -> Option<LinkStatus> {
        self.link.as_ref().map(|l| l.status())
    }

    /// Local mode: the address phones use, if this computer has one.
    pub fn lan_ip(&self) -> Option<Ipv4Addr> {
        self.lan_ip
    }

    /// Local mode: the last other device that opened the page (so the
    /// host knows phones get through the Wi-Fi and the firewall).
    pub fn phone_reached(&self) -> Option<std::net::IpAddr> {
        match &self.link {
            Some(Link::Local(l)) => l.phone_reached(),
            _ => None,
        }
    }

    /// Local mode: a phone opened a QR code printed before 0.5.5, which has
    /// no key, so the KJ should print the new one.
    pub fn old_code_seen(&self) -> bool {
        matches!(&self.link, Some(Link::Local(l)) if l.old_code_seen())
    }

    /// Local mode: which address to serve on. `choice` is the host's pick
    /// (empty for automatic). Call every frame; it looks again now and then,
    /// and restarts the server if the address changed.
    pub fn update_lan(&mut self, choice: &str) {
        if !self.is_local() {
            return;
        }
        let due = self.lan_choice.as_deref() != Some(choice)
            || self.lan_checked.is_none_or(|t| t.elapsed() >= LAN_RECHECK);
        if !due {
            return;
        }
        self.lan_choice = Some(choice.to_string());
        self.lan_checked = Some(Instant::now());
        let ip = local::pick_address(choice, &local::lan_addresses(), local::default_route_ip());
        if ip != self.lan_ip {
            self.lan_ip = ip;
            if matches!(self.link, Some(Link::Local(_))) {
                self.link = None; // started again on the new address
            }
        }
    }

    fn new_room(relay: &str, local_port: Option<u16>) -> SavedRoom {
        SavedRoom {
            relay: relay.trim().trim_end_matches('/').to_string(),
            local_port,
            secret: e2e::new_secret(),
            key: e2e::new_key(),
        }
    }

    /// Opens a new room on `relay` (new QR code; earlier guests are
    /// forgotten).
    pub fn open(&mut self, relay: &str) {
        self.close();
        self.room = Some(Self::new_room(relay, None));
        self.reset_remote();
        self.save();
    }

    /// Opens a new room in local-only mode, served by this app on `port`.
    pub fn open_local(&mut self, port: u16) {
        self.close();
        self.room = Some(Self::new_room("", Some(port)));
        self.reset_remote();
        self.lan_checked = None;
        self.save();
    }

    /// The relay can't be reached: carry on in local mode. The relay room
    /// is kept (phones on it see "the host is offline"), so
    /// [`Phones::back_to_relay`] brings back the same code. Guests join
    /// again on the new code; their singers and songs stay, and the host
    /// lets each one back in.
    pub fn switch_to_local(&mut self, port: u16) {
        if self.is_local() || self.room.is_none() {
            return;
        }
        // No "room closed" to the relay: the room is coming back.
        self.link = None;
        self.crypto = None;
        self.relay_room = self.room.take();
        self.room = Some(Self::new_room("", Some(port)));
        self.reset_remote();
        self.forget_guests();
        self.lan_checked = None;
        self.save();
    }

    /// Back from local mode to the relay room kept by
    /// [`Phones::switch_to_local`]: its code works again. Phones on the
    /// local code are told the room closed.
    pub fn back_to_relay(&mut self) {
        let Some(relay) = self.relay_room.take() else {
            return;
        };
        self.close_link();
        self.room = Some(relay);
        self.reset_remote();
        self.forget_guests();
        self.save();
    }

    fn forget_guests(&mut self) {
        self.logic.forget_guests();
        self.logic.dirty_photos.clear();
        if let Some(dir) = &self.data_dir {
            photos::remove_guest_files(dir);
        }
    }

    /// Writes photo files and the regulars that changed.
    fn save_photos(&mut self) {
        let Some(dir) = self.data_dir.clone() else {
            self.logic.dirty_photos.clear();
            return;
        };
        for gid in std::mem::take(&mut self.logic.dirty_photos) {
            let p = self.logic.photos.get(&gid);
            if let Err(e) = photos::store(&dir, photos::Key::Guest(gid), p) {
                self.note = Some(format!("Couldn't save a guest's photo ({e})."));
            }
        }
        if let Some(problem) = self.logic.regulars.save(Some(&dir)) {
            self.note = Some(problem);
        }
    }

    /// Tells every phone the room closed, and drops the link.
    fn close_link(&mut self) {
        if let Some(link) = &self.link {
            for o in self.logic.close() {
                self.send_out(o);
            }
            link.send(ToRelay::Close { close: true });
            // Give the thread a moment to send it before it's dropped.
            std::thread::sleep(Duration::from_millis(100));
        }
        self.link = None;
        self.crypto = None;
    }

    /// Closes the room: phones are disconnected and the QR code stops
    /// working. Singers and their songs stay in the show.
    pub fn close(&mut self) {
        let out = self.remote.disconnect();
        self.send_remote(out);
        self.close_link();
        self.room = None;
        self.relay_room = None;
        self.reset_remote();
        self.forget_guests();
        self.save();
        self.save_photos();
    }

    /// [`Phones::close`], keeping the guests here as regulars first.
    pub fn close_keeping_regulars(&mut self) {
        self.logic.keep_regulars(&photos::today());
        self.close();
    }

    /// Keeps the link to the relay running while a room is open.
    fn ensure_link(&mut self) {
        let Some(room) = &self.room else {
            self.link = None;
            return;
        };
        if self.link.is_some() {
            return;
        }
        self.room_id = e2e::room_id(&room.secret);
        let repaint = self.repaint.clone();
        if let Some(port) = room.local_port {
            // Waits for this computer to have a network address.
            let Some(ip) = self.lan_ip else { return };
            self.crypto = RoomCrypto::new(&self.room_id, &room.key);
            self.link = Some(Link::Local(LocalServer::start(
                ip,
                port,
                &self.room_id,
                repaint,
            )));
        } else {
            self.crypto = RoomCrypto::new(&self.room_id, &room.key);
            self.link = Some(Link::Relay(RelayLink::start(
                &room.relay,
                &self.room_id,
                &room.secret,
                repaint.map(|r| Box::new(move || r()) as Box<dyn Fn() + Send>),
            )));
        }
    }

    fn send_out(&self, o: Out) {
        let (Some(link), Some(crypto)) = (&self.link, &self.crypto) else {
            return;
        };
        match o {
            Out::Kick(c) => link.send(ToRelay::Kick { kick: c }),
            Out::Send(to, msg) => {
                let text = serde_json::to_vec(&msg).expect("messages serialize");
                let sealed = crypto.seal(Dir::FromHost, &text);
                match to {
                    To::All => link.send(ToRelay::All {
                        all: true,
                        d: sealed,
                    }),
                    To::Conn(c) => {
                        for m in to_one(&c, sealed) {
                            link.send(m);
                        }
                    }
                }
            }
        }
    }

    pub fn send_all(&self, outs: Vec<Out>) {
        for o in outs {
            self.send_out(o);
        }
    }

    /// Call every frame: handles what phones sent and sends what changed.
    pub fn tick(&mut self, show: &mut Show, index: &LibraryIndex, rules: Rules) {
        self.save_photos();
        self.ensure_link();
        let Some(link) = &self.link else { return };
        let now = Instant::now();
        let mut outs = Vec::new();
        let mut remote_out = Vec::new();
        self.remote.expire(now);
        for ev in link.poll() {
            match ev {
                LinkEvent::Online { guests } => {
                    self.logic.reset_connections();
                    self.remote.reset_connections();
                    for c in guests {
                        self.logic.joined(&c, now);
                    }
                }
                LinkEvent::Offline => {
                    self.logic.reset_connections();
                    self.remote.reset_connections();
                }
                LinkEvent::Join(c) => self.logic.joined(&c, now),
                LinkEvent::Leave(c) => {
                    self.logic.left(&c);
                    self.remote.left(&c);
                }
                LinkEvent::Msg { conn, sealed } => {
                    let Some(crypto) = &self.crypto else { continue };
                    let msg = crypto
                        .open(Dir::FromGuest, &sealed)
                        .ok()
                        .and_then(|plain| serde_json::from_slice::<FromPhone>(&plain).ok());
                    // Not the room key's: maybe the KJ's remote.
                    let remote = match msg {
                        Some(_) => remote::Event::Unreadable,
                        None => {
                            let (ev, out) = self.remote.handle(&conn, &sealed, now);
                            remote_out.extend(out);
                            ev
                        }
                    };
                    match (msg, remote) {
                        (Some(m), _) => {
                            outs.extend(self.logic.handle(&conn, m, show, index, rules, now))
                        }
                        (None, remote::Event::Command(c)) => self.remote_commands.push(c),
                        (None, remote::Event::Asking | remote::Event::Handled) => {}
                        (None, remote::Event::Unreadable) => {
                            // Wrong key, damaged, or not a message this
                            // version knows: ignored.
                            self.note = Some("A phone sent something this app couldn't read (an old page, or not from the QR code).".into());
                        }
                    }
                }
            }
        }
        if index.generation != self.library_generation {
            self.library_generation = index.generation;
            outs.extend(self.logic.library_changed(index));
        }
        if !rules.approve_new {
            outs.extend(self.logic.admit_waiting(show));
        }
        outs.extend(self.logic.refresh(show, rules));
        self.send_all(outs);
        self.send_remote(remote_out);
        self.save_if_changed();
    }

    fn file(&self) -> PhonesFile {
        PhonesFile {
            room: self.room.clone(),
            guests: self.logic.guests.clone(),
            relay_room: self.relay_room.clone(),
            remote: match self.remember_remote {
                Some(true) => self.remote.saved(),
                Some(false) => None,
                None => self.remote_loaded.clone(),
            },
        }
    }

    fn save_if_changed(&mut self) {
        if self.file() != self.saved {
            self.save();
        }
    }

    fn save(&mut self) {
        let file = self.file();
        if let Some(dir) = &self.data_dir {
            let text = serde_json::to_string_pretty(&file).expect("serializes");
            let tmp = dir.join(format!("{PHONES_FILENAME}.tmp"));
            let ok = std::fs::create_dir_all(dir).is_ok()
                && std::fs::write(&tmp, text).is_ok()
                && std::fs::rename(&tmp, dir.join(PHONES_FILENAME)).is_ok();
            if !ok {
                self.note = Some("Couldn't save the phone room. It keeps working, but a restart would need a new QR code.".into());
            }
        }
        self.saved = file;
    }
}

impl Drop for Phones {
    fn drop(&mut self) {
        // The room stays open (it's saved): phones see "the host is
        // offline" until the app is back.
        self.link = None;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::host::library::SongFiles;
    use crate::host::worker::Song;

    pub(crate) fn song(number: u32, artist: &str, title: &str) -> Song {
        Song {
            number,
            artist: artist.into(),
            title: title.into(),
            disc_id: None,
            files: SongFiles {
                video: Some(PathBuf::from(format!("/k/{number}.mp4"))),
                ..Default::default()
            },
            id: PathBuf::from(format!("/k/{number}.mp4")),
            folder: PathBuf::from("/k"),
            folder_label: String::new(),
            root: 0,
            overridden: false,
            folder_swapped: false,
            search_key: String::new(),
            sort_artist: String::new(),
            sort_title: String::new(),
            copies: 1,
            copy_of: None,
        }
    }

    fn index() -> LibraryIndex {
        LibraryIndex {
            songs: vec![
                song(1, "Queen", "Bohemian Rhapsody"),
                song(2, "Toto", "Africa"),
                song(3, "ABBA", "Dancing Queen"),
            ],
            skipped: Vec::new(),
            generation: 1,
        }
    }

    const OPEN: Rules = Rules {
        approve_new: false,
        accepting: true,
        asks: true,
        photos: true,
        lineup_songs: true,
        popular: true,
        duets: true,
        renames: true,
    };

    struct T {
        logic: RoomLogic,
        show: Show,
        index: LibraryIndex,
        now: Instant,
        rules: Rules,
    }

    impl T {
        fn new() -> T {
            T {
                logic: RoomLogic::new(Guests::default(), "Friday Karaoke"),
                show: Show::default(),
                index: index(),
                now: Instant::now(),
                rules: OPEN,
            }
        }

        fn send(&mut self, conn: &str, json: &str) -> Vec<Out> {
            self.now += Duration::from_millis(600);
            let msg: FromPhone = serde_json::from_str(json).unwrap();
            self.logic
                .handle(conn, msg, &mut self.show, &self.index, self.rules, self.now)
        }

        /// Joins a phone as `name`; returns its token.
        fn join(&mut self, conn: &str, name: &str) -> String {
            self.logic.joined(conn, self.now);
            let out = self.send(conn, &format!(r#"{{"t":"hello","v":1,"name":"{name}"}}"#));
            match &out[0] {
                Out::Send(_, ToPhone::Welcome { token, .. }) => token.clone(),
                other => panic!("{other:?}"),
            }
        }

        fn singer(&self, name: &str) -> SingerId {
            self.show.singer_named(name).expect(name)
        }

        fn songs_of(&self, name: &str) -> Vec<u32> {
            self.show
                .singer(self.singer(name))
                .unwrap()
                .queue
                .iter()
                .map(|e| e.song.number)
                .collect()
        }
    }

    fn acks(out: &[Out]) -> Vec<(bool, Option<Why>)> {
        out.iter()
            .filter_map(|o| match o {
                Out::Send(_, ToPhone::Ack { ok, why, .. }) => Some((*ok, *why)),
                _ => None,
            })
            .collect()
    }

    fn refused(out: &[Out]) -> Option<Why> {
        out.iter().find_map(|o| match o {
            Out::Send(_, ToPhone::Refused { why, .. }) => Some(*why),
            _ => None,
        })
    }

    /// A song request can carry a note for the KJ: cleaned, cut to
    /// length, kept on the entry and shown back on the guest's own list.
    #[test]
    fn a_note_for_the_kj_rides_along_with_a_song() {
        let mut t = T::new();
        t.join("a", "Ann");
        let out = t.send(
            "a",
            r#"{"t":"queue","r":"q1","song":2,"note":"  key down 2\n please\u202e "}"#,
        );
        assert_eq!(acks(&out), vec![(true, None)]);
        let ann = t.singer("Ann");
        let q = &t.show.singer(ann).unwrap().queue;
        assert_eq!(q[0].note.as_deref(), Some("key down 2 please"));
        // Too long: cut. Empty (or only spaces): no note at all.
        let long = "x".repeat(300);
        t.send(
            "a",
            &format!(r#"{{"t":"queue","r":"q2","song":3,"note":"{long}"}}"#),
        );
        t.send("a", r#"{"t":"queue","r":"q3","song":1,"note":"   "}"#);
        let q = &t.show.singer(ann).unwrap().queue;
        assert_eq!(
            q[1].note.as_ref().map(|n| n.chars().count()),
            Some(MAX_QUEUE_NOTE_CHARS)
        );
        assert_eq!(q[2].note, None);
        // Ann sees her note; phones are told notes are welcome.
        let g = t.logic.guests.list[0].clone();
        let ToPhone::You { songs, .. } = t.logic.you(&g, &t.show) else {
            panic!()
        };
        assert_eq!(songs[0].note, "key down 2 please");
        assert_eq!(songs[2].note, "");
        assert!(matches!(
            t.logic.rotation(&t.show, t.rules),
            ToPhone::Rotation { notes: true, .. }
        ));
    }

    #[test]
    fn guests_cheer_for_someone_elses_song() {
        let mut t = T::new();
        for (c, name) in [("a", "Ann"), ("b", "Bo")] {
            t.join(c, name);
            t.send(c, r#"{"t":"queue","r":"q","song":2}"#);
        }
        let claps = r#"{"t":"react","clap":2,"party":1}"#;
        // Nobody's singing.
        assert!(t.send("b", claps).is_empty());
        assert!(t.logic.take_cheers().is_empty());
        let ann = t.singer("Ann");
        t.logic.cheer_for = vec![ann];
        assert!(matches!(
            t.logic.rotation(&t.show, t.rules),
            ToPhone::Rotation { react: Some(n), .. } if n == "Ann"
        ));
        assert!(t.send("b", claps).is_empty(), "not answered");
        assert_eq!(
            t.logic.take_cheers(),
            [Reaction::Clap, Reaction::Clap, Reaction::Party]
        );
        // Not for your own song, nor before joining.
        t.send("a", claps);
        t.logic.joined("x", t.now);
        t.send("x", claps);
        assert!(t.logic.take_cheers().is_empty());
        // One phone isn't a crowd.
        t.now += Duration::from_secs(60);
        for _ in 0..5 {
            t.send("b", r#"{"t":"react","fire":255}"#);
        }
        let n = t.logic.take_cheers().len();
        assert!((8..=20).contains(&n), "{n} counted");
        assert_eq!(t.logic.phones_here(), 2);
    }

    impl T {
        /// A request ID of its own.
        fn new_id(&self) -> String {
            format!("id-{}", e2e::random_b64(9))
        }

        fn guest(&self, name: &str) -> GuestId {
            let mut all = self.logic.guests.list.iter();
            all.find(|g| g.name == name).expect(name).id
        }

        fn entry(&self, name: &str, i: usize) -> EntryId {
            self.show.singer(self.singer(name)).unwrap().queue[i].id
        }

        /// (own songs, invites, duets) as the guest's phone is told.
        fn duets(&self, name: &str) -> (Vec<MySong>, Vec<DuetSong>, Vec<DuetSong>) {
            let g = self.logic.guests.get(self.guest(name)).unwrap();
            match self.logic.you(g, &self.show) {
                ToPhone::You {
                    songs,
                    invites,
                    duets,
                    ..
                } => (songs, invites, duets),
                other => panic!("{other:?}"),
            }
        }

        fn queue_with(&mut self, conn: &str, song: u32, with: &str) -> Vec<(bool, Option<Why>)> {
            let (with, r) = (self.guest(with), self.new_id());
            let json = format!(r#"{{"t":"queue","r":"{r}","song":{song},"with":{with}}}"#);
            acks(&self.send(conn, &json))
        }

        fn ask(&mut self, conn: &str, entry: EntryId, with: &str) -> Vec<(bool, Option<Why>)> {
            let (with, r) = (self.guest(with), self.new_id());
            let json = format!(r#"{{"t":"duet","r":"{r}","entry":{entry},"with":{with}}}"#);
            acks(&self.send(conn, &json))
        }

        fn reply(&mut self, conn: &str, entry: EntryId, yes: bool) -> Vec<(bool, Option<Why>)> {
            let r = self.new_id();
            let json = format!(r#"{{"t":"duet-answer","r":"{r}","entry":{entry},"yes":{yes}}}"#);
            acks(&self.send(conn, &json))
        }
    }

    const OK: (bool, Option<Why>) = (true, None);

    #[test]
    fn a_guest_asks_another_to_sing_with_them() {
        let mut t = T::new();
        for (c, n) in [("a", "Ann"), ("b", "Bo"), ("c", "Cy")] {
            t.join(c, n);
        }
        let out = t.logic.refresh(&t.show, t.rules);
        let list = out.iter().find_map(|o| match o {
            Out::Send(To::All, ToPhone::Guests { list }) => Some(list.clone()),
            _ => None,
        });
        let names: Vec<String> = list.unwrap().into_iter().map(|g| g.name).collect();
        assert_eq!(names, ["Ann", "Bo", "Cy"]);
        // In line at once, as a solo.
        assert_eq!(t.queue_with("a", 2, "Bo"), [OK]);
        let e = t.entry("Ann", 0);
        let line = |t: &T| match t.logic.rotation(&t.show, t.rules) {
            ToPhone::Rotation { up, .. } => (up[0].name.clone(), up[0].with),
            other => panic!("{other:?}"),
        };
        assert_eq!(line(&t), ("Ann".into(), None));
        assert_eq!(t.duets("Ann").0[0].asked, "Bo");
        let (_, invites, duets) = t.duets("Bo");
        assert_eq!((invites[0].entry, invites[0].from.as_str()), (e, "Ann"));
        assert!(duets.is_empty() && t.duets("Cy").1.is_empty());
        // Only Bo can answer.
        assert_eq!(t.reply("c", e, true), [(false, Some(Why::InviteGone))]);
        assert_eq!(t.reply("b", e, true), [OK]);
        assert_eq!(line(&t), ("Ann & Bo".into(), Some(t.singer("Bo"))));
        assert_eq!(t.duets("Ann").0[0].with, "Bo");
        let (_, invites, duets) = t.duets("Bo");
        assert!(invites.is_empty());
        assert_eq!(duets[0].from, "Ann");
        // It isn't Bo's to take off or reorder.
        let out = t.send("b", &format!(r#"{{"t":"remove","r":"x","entry":{e}}}"#));
        assert_eq!(acks(&out), [(false, Some(Why::NotYours))]);
        // On stage: both, and neither cheers for themselves.
        t.show.start_next();
        match t.logic.rotation(&t.show, t.rules) {
            ToPhone::Rotation { now: Some(n), .. } => {
                assert_eq!(n.name, "Ann & Bo");
                assert_eq!(n.ids, [t.singer("Ann"), t.singer("Bo")]);
            }
            other => panic!("{other:?}"),
        }
        t.logic.cheer_for = vec![t.singer("Ann"), t.singer("Bo")];
        for c in ["a", "b", "c"] {
            t.send(c, r#"{"t":"react","clap":1}"#);
        }
        assert_eq!(t.logic.take_cheers().len(), 1, "only Cy's");
    }

    #[test]
    fn no_to_a_duet_is_final_for_that_song() {
        let mut t = T::new();
        for (c, n) in [("a", "Ann"), ("b", "Bo"), ("c", "Cy")] {
            t.join(c, n);
        }
        t.queue_with("a", 2, "Bo");
        let e = t.entry("Ann", 0);
        assert_eq!(t.reply("b", e, false), [OK]);
        assert_eq!(t.duets("Ann").0[0].no, "Bo");
        assert!(t.duets("Bo").1.is_empty());
        assert_eq!(t.ask("a", e, "Bo"), [(false, Some(Why::SaidNo))]);
        // Nor by asking for the song again: it's in line, Bo isn't asked.
        t.send("a", &format!(r#"{{"t":"remove","r":"r","entry":{e}}}"#));
        assert_eq!(t.queue_with("a", 2, "Bo"), [(true, Some(Why::SaidNo))]);
        assert_eq!(t.songs_of("Ann"), [2]);
        assert!(t.duets("Bo").1.is_empty());
        // Someone else can be asked, or Bo for another song.
        let e = t.entry("Ann", 0);
        assert_eq!(t.ask("a", e, "Cy"), [OK]);
        assert_eq!(t.duets("Ann").0[0].asked, "Cy");
        assert_eq!(t.queue_with("a", 3, "Bo"), [OK]);
        // Yes, then changed their mind: off it, and that's a no too.
        let e = t.entry("Ann", 1);
        t.reply("b", e, true);
        assert_eq!(t.reply("b", e, false), [OK]);
        assert!(t.duets("Bo").2.is_empty());
        assert_eq!(t.ask("a", e, "Bo"), [(false, Some(Why::SaidNo))]);
        // Forgotten with the night.
        t.logic.new_night();
        assert!(t.logic.guests.turned_down.is_empty() && t.logic.guests.invites.is_empty());
    }

    #[test]
    fn duet_invitations_are_limited_and_tidied() {
        let mut t = T::new();
        for (c, n) in [("a", "Ann"), ("b", "Bo"), ("c", "Cy")] {
            t.join(c, n);
        }
        assert_eq!(t.queue_with("a", 1, "Bo"), [OK]);
        assert_eq!(t.queue_with("a", 2, "Bo"), [OK]);
        // A third waits for an answer, but the song is in.
        let third = t.queue_with("a", 3, "Cy");
        assert_eq!(third, [(true, Some(Why::TooManyInvites))]);
        assert_eq!(t.songs_of("Ann"), [1, 2, 3]);
        // Asking Cy instead of Bo takes Bo's question away. Asking the
        // same person twice isn't a second question.
        let e = t.entry("Ann", 0);
        assert_eq!(t.ask("a", e, "Cy"), [OK]);
        assert_eq!(t.ask("a", e, "Cy"), [OK]);
        assert_eq!(t.duets("Bo").1.len(), 1);
        assert_eq!(t.reply("b", e, true), [(false, Some(Why::InviteGone))]);
        // Back and forth between them: not for long.
        assert_eq!(t.ask("a", e, "Bo"), [OK]);
        let last = t.ask("a", e, "Cy");
        assert_eq!(last, [(false, Some(Why::Slow))]);
        // Not yourself, not a stranger, not someone else's song.
        assert_eq!(t.ask("a", e, "Ann"), [(false, Some(Why::NoSuchGuest))]);
        assert_eq!(t.ask("b", e, "Cy"), [(false, Some(Why::NotYours))]);
        // A solo after all.
        let solo = format!(r#"{{"t":"duet","r":"solo","entry":{e}}}"#);
        assert_eq!(acks(&t.send("a", &solo)), [OK]);
        t.logic.refresh(&t.show, t.rules);
        assert_eq!(t.logic.guests.invites.len(), 1);
        // On stage with no answer: too late, but still asked if it's put
        // back. Sung: gone.
        let e = t.entry("Ann", 1);
        t.show.start_entry(e);
        t.logic.refresh(&t.show, t.rules);
        assert!(t.duets("Bo").1.is_empty());
        assert_eq!(t.reply("b", e, true), [(false, Some(Why::InviteGone))]);
        t.show.cancel_current();
        assert_eq!(t.duets("Bo").1.len(), 1);
        t.show.start_entry(e);
        t.show.finish_current(true);
        t.logic.refresh(&t.show, t.rules);
        assert!(t.logic.guests.invites.is_empty());
        // The host removes a guest who was asked, or turns duets off.
        t.now += Duration::from_secs(300);
        let e = t.entry("Ann", 0);
        assert_eq!(t.ask("a", e, "Bo"), [OK]);
        t.logic.kick(t.guest("Bo"));
        t.logic.refresh(&t.show, t.rules);
        assert!(t.logic.guests.invites.is_empty());
        assert_eq!(t.ask("a", e, "Bo"), [(false, Some(Why::NoSuchGuest))]);
        assert_eq!(t.ask("a", e, "Cy"), [OK]);
        t.rules.duets = false;
        let out = t.logic.refresh(&t.show, t.rules);
        assert!(t.logic.guests.invites.is_empty());
        assert!(out.contains(&Out::Send(To::All, ToPhone::Guests { list: vec![] })));
        assert_eq!(t.ask("a", e, "Cy"), [(false, Some(Why::DuetsOff))]);
    }

    /// Popular tonight: most often first, then the most recent. Songs
    /// waiting in line count only when the line-up shows songs anyway.
    #[test]
    fn popular_tonight_never_shows_more_than_the_host_does() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bo");
        t.send("a", r#"{"t":"queue","r":"q1","song":2}"#);
        t.send("b", r#"{"t":"queue","r":"q2","song":3}"#);
        t.send("b", r#"{"t":"queue","r":"q3","song":2}"#);
        let popular = |t: &T| match t.logic.rotation(&t.show, t.rules) {
            ToPhone::Rotation { popular, .. } => popular,
            other => panic!("{other:?}"),
        };
        assert_eq!(popular(&t), vec![2, 3]);
        // Names only on the phones: nothing sung yet, so nothing to show.
        t.rules.lineup_songs = false;
        assert_eq!(popular(&t), Vec::<u32>::new());
        // Singing now: everyone sees it on the screen anyway.
        let first = t.show.next().unwrap().entry;
        t.show.start_entry(first).expect("started");
        let singing = t.show.current().unwrap().entry.song.number;
        assert_eq!(popular(&t), vec![singing]);
        // The host turned it off.
        t.rules.lineup_songs = true;
        t.rules.popular = false;
        assert_eq!(popular(&t), Vec::<u32>::new());
    }

    /// A guest whose phone forgot them (a private tab, a cleared browser)
    /// types their own name again: they wait for the host, and letting
    /// them in gives the new phone their place, songs and favorites, with
    /// no second singer. While their old phone is connected, the name is
    /// taken.
    #[test]
    fn a_guest_back_on_a_phone_that_forgot_them_gets_their_place_back() {
        let mut t = T::new();
        let old_token = t.join("a", "Ann");
        let ann = t.logic.guests.list[0].id;
        let out = t.send("a", r#"{"t":"queue","r":"q1","song":2}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        t.send("a", r#"{"t":"star","r":"s1","song":3,"on":true}"#);
        // Still connected: someone else can't take the name.
        t.rules.approve_new = true;
        t.logic.joined("b", t.now);
        let out = t.send("b", r#"{"t":"hello","v":1,"name":"ann"}"#);
        assert_eq!(refused(&out), Some(Why::NameTaken));
        // Ann's phone goes; she's back on a phone with no token.
        t.logic.left("a");
        let out = t.send("b", r#"{"t":"hello","v":1,"name":"Ann"}"#);
        let Out::Send(_, ToPhone::Welcome { pending, token, .. }) = &out[0] else {
            panic!("{out:?}")
        };
        assert!(*pending, "waits for the host");
        let new_token = token.clone();
        let waiting = t.logic.guests.pending().next().unwrap().id;
        assert!(matches!(
            t.logic.guests.get(waiting).unwrap().state,
            GuestState::Pending {
                returning: Some(r),
                ..
            } if r == ann
        ));
        // Waiting, she can't queue as Ann.
        let out = t.send("b", r#"{"t":"queue","r":"q2","song":3}"#);
        assert_eq!(acks(&out), vec![(false, Some(Why::Pending))]);
        // Let in: the same guest, singer, songs and favorites.
        let out = t.logic.approve(waiting, &mut t.show).unwrap();
        assert!(out
            .iter()
            .any(|o| matches!(o, Out::Send(To::Conn(c), ToPhone::Welcome { pending: false, .. }) if c == "b")));
        assert_eq!(t.logic.guests.list.len(), 1, "no second guest");
        assert_eq!(t.show.singers().len(), 1, "no second singer");
        assert_eq!(t.songs_of("Ann"), vec![2]);
        assert_eq!(t.logic.guests.get(ann).unwrap().stars, vec![3]);
        let out = t.send("b", r#"{"t":"queue","r":"q3","song":3}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!(t.songs_of("Ann"), vec![2, 3]);
        // The new phone's token opens Ann next time; the old one doesn't.
        t.logic.left("b");
        t.logic.joined("c", t.now);
        let out = t.send(
            "c",
            &format!(r#"{{"t":"hello","v":1,"token":"{new_token}"}}"#),
        );
        assert!(
            matches!(&out[0], Out::Send(_, ToPhone::Welcome { name, pending: false, .. }) if name == "Ann")
        );
        t.logic.joined("d", t.now);
        let out = t.send(
            "d",
            &format!(r#"{{"t":"hello","v":1,"token":"{old_token}"}}"#),
        );
        assert_eq!(refused(&out), Some(Why::NotJoined));
    }

    #[test]
    fn a_guest_joins_queues_songs_and_sees_the_rotation() {
        let mut t = T::new();
        t.logic.joined("c1", t.now);
        let out = t.send("c1", r#"{"t":"hello","v":1,"name":"  Sam  "}"#);
        let Out::Send(
            To::Conn(c),
            ToPhone::Welcome {
                name,
                pending,
                token,
                room,
                ..
            },
        ) = &out[0]
        else {
            panic!("{out:?}")
        };
        assert_eq!((c.as_str(), name.as_str(), *pending), ("c1", "Sam", false));
        assert_eq!(room, "Friday Karaoke");
        assert!(token.len() >= 32);
        // The token is stored only as a hash.
        assert_ne!(t.logic.guests.list[0].token_hash, *token);
        assert!(out
            .iter()
            .any(|o| matches!(o, Out::Send(_, ToPhone::You { songs, .. }) if songs.is_empty())));

        let out = t.send("c1", r#"{"t":"queue","r":"q1","song":2}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!(t.songs_of("Sam"), vec![2]);

        // The refresh tells everyone the rotation and Sam their songs.
        let out = t.logic.refresh(&t.show, t.rules);
        assert!(out.iter().any(|o| matches!(o,
            Out::Send(To::All, ToPhone::Rotation { up, paused: false, .. })
                if up.len() == 1 && up[0].name == "Sam")));
        assert!(out.iter().any(|o| matches!(o,
            Out::Send(To::Conn(c), ToPhone::You { songs, .. })
                if c == "c1" && songs.len() == 1 && songs[0].title == "Africa")));
        // Nothing changed: nothing sent.
        assert!(t.logic.refresh(&t.show, t.rules).is_empty());
    }

    fn line_of(out: &[Out]) -> Vec<InLine> {
        out.iter()
            .find_map(|o| match o {
                Out::Send(To::All, ToPhone::Rotation { up, .. }) => Some(up.clone()),
                _ => None,
            })
            .expect("a rotation")
    }

    #[test]
    fn the_line_up_shows_every_turn_with_its_song_and_wait() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bo");
        for (c, r, n) in [("a", "1", 1), ("a", "2", 2), ("b", "3", 3)] {
            let out = t.send(c, &format!(r#"{{"t":"queue","r":"{r}","song":{n}}}"#));
            assert_eq!(acks(&out), vec![(true, None)]);
        }
        // Nothing to go by yet (the host starts the first singer): songs,
        // but no waits.
        let up = line_of(&t.logic.refresh(&t.show, t.rules));
        let got: Vec<(&str, &str, Option<u32>)> = up
            .iter()
            .map(|l| (l.name.as_str(), l.title.as_str(), l.mins))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Ann", "Bohemian Rhapsody", None),
                ("Bo", "Dancing Queen", None),
                ("Ann", "Africa", None),
            ]
        );
        // Ann's song starts in 30 s; Bohemian Rhapsody takes 6 minutes,
        // Dancing Queen is unknown (4 minutes), with 10 s between songs.
        let first = t.show.line_up()[0].entry;
        t.logic.timing = Timing {
            first_in: Some(30),
            secs: [(first, 360)].into_iter().collect(),
            gap: 10,
        };
        let mins: Vec<Option<u32>> = line_of(&t.logic.refresh(&t.show, t.rules))
            .iter()
            .map(|l| l.mins)
            .collect();
        // 30 s -> 1 min; 30+360+10 = 400 s -> 7; 400+240+10 = 650 s -> 11.
        assert_eq!(mins, vec![Some(1), Some(7), Some(11)]);
        // The host can keep songs private: names only.
        t.rules.lineup_songs = false;
        let up = line_of(&t.logic.refresh(&t.show, t.rules));
        assert!(up.iter().all(|l| l.title.is_empty() && l.artist.is_empty()));
        assert_eq!(up.len(), 3);
    }

    fn photo_msg(r: &str, w: u32) -> String {
        format!(
            r#"{{"t":"photo","r":"{r}","jpeg":"{}"}}"#,
            crate::host::photos::tests::phone_photo(w, w)
        )
    }

    fn photo_state(out: &[Out]) -> Option<PhotoState> {
        out.iter().rev().find_map(|o| match o {
            Out::Send(_, ToPhone::You { photo, .. }) => Some(*photo),
            _ => None,
        })
    }

    #[test]
    fn guests_add_photos_and_the_host_can_take_them_off() {
        let mut t = T::new();
        t.join("a", "Ann");
        let ann = t.singer("Ann");
        let gid = t.logic.guests.list[0].id;
        assert!(t.logic.refresh(&t.show, t.rules).iter().any(|o| matches!(
            o,
            Out::Send(To::All, ToPhone::Rotation { photos: true, .. })
        )));
        assert_eq!(
            acks(&t.send("a", &photo_msg("p1", 120))),
            vec![(true, None)]
        );
        assert!(t.logic.photo_of_singer(ann).is_some());
        assert_eq!(
            photo_state(&t.logic.refresh(&t.show, t.rules)),
            Some(PhotoState::Set)
        );
        // Not a photo.
        assert_eq!(
            acks(&t.send("a", r#"{"t":"photo","r":"p2","jpeg":"aGVsbG8="}"#)),
            vec![(false, Some(Why::BadPhoto))]
        );
        assert!(t.logic.photo_of_singer(ann).is_some(), "the old one stays");
        // The host takes it off: the phone is told, and can't send another.
        t.logic.remove_photo(gid);
        assert!(t.logic.photo_of_singer(ann).is_none());
        assert_eq!(
            photo_state(&t.logic.refresh(&t.show, t.rules)),
            Some(PhotoState::Blocked)
        );
        t.now += PHOTO_EVERY;
        assert_eq!(
            acks(&t.send("a", &photo_msg("p3", 120))),
            vec![(false, Some(Why::PhotoBlocked))]
        );
        t.logic.allow_photo(gid);
        assert_eq!(
            acks(&t.send("a", &photo_msg("p4", 120))),
            vec![(true, None)]
        );
        // The guest takes it off themselves.
        t.now += PHOTO_EVERY;
        assert_eq!(
            acks(&t.send("a", r#"{"t":"photo","r":"p5","jpeg":""}"#)),
            vec![(true, None)]
        );
        assert!(t.logic.photo_of_singer(ann).is_none());
        // Too many too fast.
        let mut slow = false;
        for i in 0..5 {
            slow |= acks(&t.send("a", &photo_msg(&format!("s{i}"), 64)))[0].1 == Some(Why::Slow);
        }
        assert!(slow);
        // Photos off: none taken, and phones aren't offered it.
        t.rules.photos = false;
        t.now += PHOTO_EVERY * 4;
        assert_eq!(
            acks(&t.send("a", &photo_msg("p6", 120))),
            vec![(false, Some(Why::PhotosOff))]
        );
        assert!(t.logic.refresh(&t.show, t.rules).iter().any(|o| matches!(
            o,
            Out::Send(To::All, ToPhone::Rotation { photos: false, .. })
        )));
        // A photo never puts anyone in the rotation, and a guest still
        // waiting can't send one yet.
        t.rules = Rules {
            approve_new: true,
            ..OPEN
        };
        t.join("b", "Bo");
        assert_eq!(
            acks(&t.send("b", &photo_msg("b1", 120))),
            vec![(false, Some(Why::Pending))]
        );
        assert!(t.show.singer_named("Bo").is_none());
    }

    fn stars_of(out: &[Out]) -> Option<Vec<u32>> {
        out.iter().rev().find_map(|o| match o {
            Out::Send(_, ToPhone::You { stars, .. }) => Some(stars.clone()),
            _ => None,
        })
    }

    impl T {
        /// Joins as a page that can ask for another name.
        fn hello(&mut self, conn: &str, name: &str, me: bool) -> Vec<Out> {
            self.logic.joined(conn, self.now);
            let json = format!(r#"{{"t":"hello","v":1,"name":"{name}","pick":true,"me":{me}}}"#);
            self.send(conn, &json)
        }

        fn call_me(&mut self, conn: &str, name: &str) -> (bool, Option<Why>) {
            let r = self.new_id();
            let json = format!(r#"{{"t":"rename","r":"{r}","name":"{name}"}}"#);
            acks(&self.send(conn, &json))[0]
        }

        /// (rename, pick_name, before, again) as the guest's phone is told.
        fn told(&self, name: &str) -> (bool, bool, Before, Vec<SungBefore>) {
            let g = self.logic.guests.get(self.guest(name)).unwrap();
            match self.logic.you(g, &self.show) {
                ToPhone::You {
                    rename,
                    pick_name,
                    before,
                    again,
                    ..
                } => (rename, pick_name, before, again),
                other => panic!("{other:?}"),
            }
        }
    }

    fn in_use(out: &[Out]) -> Option<(Vec<String>, bool)> {
        out.iter().find_map(|o| match o {
            Out::Send(_, ToPhone::NameInUse { ideas, me, .. }) => Some((ideas.clone(), *me)),
            _ => None,
        })
    }

    #[test]
    fn someone_with_a_taken_name_chooses_another() {
        let mut t = T::new();
        t.join("a", "Amy");
        t.show.add_singer("Walk Up").unwrap();
        let (ideas, me) = in_use(&t.hello("b", "AMY", false)).unwrap();
        assert!(me && ideas.contains(&"DJ AMY".to_string()));
        assert!(in_use(&t.hello("b", "walk up", false)).is_some());
        // Nothing was made of them yet.
        assert_eq!((t.logic.guests.list.len(), t.show.singers().len()), (1, 2));
        assert!(in_use(&t.hello("b", "DJ AMY", false)).is_none());
        assert!(t.logic.questions(&t.show).is_empty(), "nothing to ask");
        // "That's me!" gets in, with none of Amy's songs, and is asked about.
        t.send("a", r#"{"t":"queue","r":"1","song":2}"#);
        assert!(in_use(&t.hello("c", "Amy", true)).is_none());
        let q = t.logic.questions(&t.show);
        assert_eq!(q[0].name, "Amy (new phone)");
        assert_eq!(q[0].known.len(), 1);
        assert!(t.songs_of("Amy (new phone)").is_empty());
        assert!(!t.told("Amy (new phone)").1);
        // It isn't: they're asked for a name, also with renaming off.
        t.logic.someone_else(q[0].guest);
        t.rules.renames = false;
        t.logic.refresh(&t.show, t.rules);
        let (rename, pick, ..) = t.told("Amy (new phone)");
        assert!(rename && pick);
        assert_eq!(t.call_me("c", "amy"), (false, Some(Why::NameTaken)));
        assert_eq!(t.call_me("c", "Big Amy"), OK);
        assert!(!t.told("Big Amy").0);
        assert_eq!(t.call_me("c", "Bigger Amy"), (false, Some(Why::RenameOff)));
        // It is: the same as before 0.5.3.
        t.logic.left("a");
        t.hello("d", "Amy", true);
        let (amy, new) = (t.guest("Amy"), t.guest("Amy (new phone)"));
        t.logic
            .same_person(new, Known::Guest(amy), &mut t.show)
            .unwrap();
        assert!(t.logic.online(amy) && t.show.singer_named("Amy (new phone)").is_none());
        assert_eq!(t.songs_of("Amy"), [2]);
    }

    #[test]
    fn with_approval_on_a_taken_name_is_shared_only_while_that_phone_is_gone() {
        let mut t = T::new();
        t.join("a", "Amy");
        t.rules.approve_new = true;
        assert!(!in_use(&t.hello("b", "Amy", true)).unwrap().1);
        t.logic.left("a");
        assert!(in_use(&t.hello("b", "Amy", false)).unwrap().1);
        t.hello("b", "Amy", true);
        let g = t.logic.guests.list.last().unwrap();
        let returning = Some(t.logic.guests.list[0].id);
        assert_eq!(
            g.state,
            GuestState::Pending {
                claims: None,
                returning
            }
        );
        assert_eq!(t.call_me("b", "Bo"), (false, Some(Why::Pending)));
    }

    #[test]
    fn guests_change_their_name_and_never_become_someone_else() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bo");
        t.show.add_singer("Walk Up").unwrap();
        t.send("a", r#"{"t":"queue","r":"1","song":2}"#);
        let sid = t.singer("Ann");
        for taken in ["bo", "Walk up"] {
            assert_eq!(t.call_me("a", taken), (false, Some(Why::NameTaken)));
        }
        assert_eq!(t.call_me("a", " \u{202e} "), (false, Some(Why::BadName)));
        assert_eq!(t.call_me("a", "Annie"), OK);
        assert_eq!((t.singer("Annie"), t.songs_of("Annie")), (sid, vec![2]));
        assert_eq!(t.logic.take_renamed()[0].from, "Ann");
        // A regular's name: nothing of theirs without the host.
        let r = t.logic.regulars.keep("Kim", None, false, "2026-12-01");
        t.logic.regulars.set_stars(r, &[3]);
        t.logic.earlier = std::sync::Arc::new(["kim".to_string()].into());
        assert_eq!(t.call_me("a", "Kim"), OK);
        let kim = t.guest("Kim");
        let g = t.logic.guests.get(kim).unwrap();
        assert!(g.stars.is_empty() && g.knows.is_none());
        assert_eq!(t.logic.questions(&t.show)[0].known[0].0, Known::Regular);
        // Not over and over.
        assert_eq!(t.call_me("a", "Kay"), OK);
        assert!(t.logic.questions(&t.show).is_empty(), "not Kim now");
        assert_eq!(t.call_me("a", "Kat"), (false, Some(Why::Slow)));
        t.now += RENAME_EVERY;
        assert_eq!(t.call_me("a", "Kat"), OK);
        // A name from the host stays, wherever they changed it.
        let kat = t.guest("Kat");
        t.logic.rename(kat, "Nice Name", &mut t.show).unwrap();
        assert_eq!(t.call_me("a", "Rude"), (false, Some(Why::RenameOff)));
        let bo = t.singer("Bo");
        t.show.rename_singer(bo, "Bob").unwrap();
        assert_eq!(t.call_me("b", "Rude"), (false, Some(Why::RenameOff)));
    }

    #[test]
    fn a_singer_from_earlier_nights_gets_their_songs_once_the_host_agrees() {
        let mut t = T::new();
        t.logic.earlier = std::sync::Arc::new(["ann".to_string(), "bo".into()].into());
        t.join("a", "Ann");
        assert_eq!(t.told("Ann").2, Before::Maybe);
        assert!(t.logic.questions(&t.show).is_empty(), "not asked for");
        assert_eq!(acks(&t.send("a", r#"{"t":"before","r":"b1"}"#)), [OK]);
        assert_eq!(t.told("Ann").2, Before::Asked);
        let ann = t.guest("Ann");
        let up = Adjust { key: 2, tempo: 100 };
        assert_eq!(t.logic.clear_answers(&t.show), [(ann, Known::Past)]);
        t.logic.same_person(ann, Known::Past, &mut t.show).unwrap();
        assert_eq!(
            t.logic.guests.get(ann).unwrap().knows.as_deref(),
            Some("ann")
        );
        assert_eq!(t.told("Ann").2, Before::No);
        // As the night fills it in. Asked for as before, it's in their key.
        t.logic.again.insert(ann, vec![(2, up)]);
        assert_eq!(t.told("Ann").3[0].adjust, "key +2");
        t.send("a", r#"{"t":"queue","r":"1","song":2,"again":true}"#);
        t.send("a", r#"{"t":"queue","r":"2","song":3,"again":true}"#);
        let sid = t.singer("Ann");
        let key = |t: &T, i: usize| t.show.adjust_for(sid, &t.index.songs[i].id).key;
        assert_eq!((key(&t, 1), key(&t, 2)), (2, 0));
        // Another name: they're still who they were.
        assert_eq!(t.call_me("a", "Annie"), OK);
        assert_eq!(t.logic.take_renamed()[0].person.as_deref(), Some("ann"));
        assert_eq!(
            t.logic.guests.get(ann).unwrap().knows.as_deref(),
            Some("annie")
        );
        // Bo isn't that Bo, and isn't asked again.
        t.join("b", "Bo");
        t.send("b", r#"{"t":"before","r":"b1"}"#);
        let bo = t.guest("Bo");
        t.logic.someone_else(bo);
        t.send("b", r#"{"t":"before","r":"b2"}"#);
        assert_eq!(t.told("Bo").2, Before::No);
        assert!(t.logic.questions(&t.show).is_empty());
        // Nobody gets songs by saying "again".
        t.send("b", r#"{"t":"queue","r":"1","song":2,"again":true}"#);
        let bo = t.singer("Bo");
        assert!(t.show.adjust_for(bo, &t.index.songs[1].id).is_none());
    }

    #[test]
    fn guests_star_songs_and_regulars_get_them_back() {
        let mut t = T::new();
        t.join("a", "Ann");
        assert!(t
            .logic
            .refresh(&t.show, t.rules)
            .iter()
            .any(|o| matches!(o, Out::Send(To::All, ToPhone::Rotation { stars: true, .. }))));
        let star = |t: &mut T, r: &str, song: u32, on: bool| {
            acks(&t.send(
                "a",
                &format!(r#"{{"t":"star","r":"{r}","song":{song},"on":{on}}}"#),
            ))
        };
        assert_eq!(star(&mut t, "s1", 2, true), vec![(true, None)]);
        assert_eq!(star(&mut t, "s2", 3, true), vec![(true, None)]);
        assert_eq!(star(&mut t, "s3", 1, true), vec![(true, None)]);
        assert_eq!(
            stars_of(&t.logic.refresh(&t.show, t.rules)),
            Some(vec![1, 3, 2])
        );
        // Starring again moves it to the front; unstarring takes it off.
        assert_eq!(star(&mut t, "s4", 2, true), vec![(true, None)]);
        assert_eq!(star(&mut t, "s5", 3, false), vec![(true, None)]);
        assert_eq!(
            stars_of(&t.logic.refresh(&t.show, t.rules)),
            Some(vec![2, 1])
        );
        assert_eq!(
            star(&mut t, "s6", 999, true),
            vec![(false, Some(Why::NoSuchSong))]
        );
        // Starring never queues anything.
        assert!(t.songs_of("Ann").is_empty());
        // There's a limit.
        t.logic.guests.list[0].stars = (10_000..10_000 + MAX_STARS as u32).collect();
        assert_eq!(
            star(&mut t, "s7", 3, true),
            vec![(false, Some(Why::TooManyStars))]
        );
        t.logic.guests.list[0].stars = vec![2, 1];

        // Kept as a regular, Ann's stars come back on another night, once
        // the host says it's her (nobody waits for that).
        t.logic.keep_regulars("2026-12-11");
        let mut next = T::new();
        next.logic.regulars = std::mem::take(&mut t.logic.regulars);
        next.join("b", "ANN");
        let g = next.logic.guests.list[0].clone();
        assert_eq!(g.state, GuestState::In);
        assert!(g.stars.is_empty());
        let out = next.send("b", r#"{"t":"star","r":"p1","song":3,"on":true}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        next.logic
            .same_person(g.id, Known::Regular, &mut next.show)
            .unwrap();
        // Hers from before, after the one she has just starred.
        assert_eq!(next.logic.guests.list[0].stars, vec![3, 2, 1]);
    }

    #[test]
    fn a_removed_or_forgotten_guests_photo_goes_with_them() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bo");
        t.send("a", &photo_msg("p1", 100));
        t.send("b", &photo_msg("p1", 100));
        assert_eq!(t.logic.photos.len(), 2);
        let ann = t.logic.guests.list[0].id;
        t.logic.kick(ann);
        assert_eq!(t.logic.photos.len(), 1);
        // A new night forgets guests who've gone, and their photos.
        t.logic.left("b");
        t.logic.new_night();
        assert!(t.logic.photos.is_empty());
        assert!(
            t.logic.dirty_photos.len() >= 2,
            "their files are deleted too"
        );
    }

    #[test]
    fn regulars_get_their_photo_back_once_the_host_says_its_them() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bo");
        t.join("k", "Kim");
        t.send("a", &photo_msg("p1", 100));
        t.send("k", &photo_msg("p1", 100));
        t.logic.remove_photo(t.logic.guests.list[2].id);
        t.logic.keep_regulars("2026-12-11");
        t.logic.forget_guests();
        assert!(t.logic.photos.is_empty());
        assert_eq!(t.logic.regulars.list().len(), 3);
        assert!(t
            .logic
            .regulars
            .photo(t.logic.regulars.named("Kim").unwrap().id)
            .is_none());

        // Next time: both walk in, but Ann without the photo until the host
        // says it's her. There's nothing to ask about Bo (no photo).
        let mut next = T::new();
        next.logic.regulars = std::mem::take(&mut t.logic.regulars);
        next.join("b2", "Bo");
        next.join("a2", "ann");
        let g = next.logic.guests.list.last().unwrap().clone();
        assert_eq!((g.state, g.name.as_str()), (GuestState::In, "ann"));
        assert!(!next.logic.photos.contains_key(&g.id));
        let q = next.logic.questions(&next.show);
        assert_eq!(q.len(), 1);
        assert_eq!((q[0].guest, &q[0].known[0].0), (g.id, &Known::Regular));
        // Not answered: closing the room leaves the regular's photo alone.
        next.send("a2", &photo_msg("p2", 60));
        let kept = |t: &T| {
            let r = &t.logic.regulars;
            r.photo(r.named("Ann").unwrap().id).cloned()
        };
        let before = kept(&next);
        next.logic.keep_regulars("2026-12-19");
        assert!(kept(&next) == before);
        next.logic.photos.remove(&g.id);
        next.logic
            .same_person(g.id, Known::Regular, &mut next.show)
            .unwrap();
        assert!(next.logic.photo_of_singer(next.singer("ann")).is_some());
        assert!(next.logic.questions(&next.show).is_empty());
    }

    /// With approval off nobody waits. A name in use gets a number, and
    /// the host is asked if it's the same person.
    #[test]
    fn a_taken_name_gets_a_number_and_the_host_is_asked() {
        let mut t = T::new();
        t.join("a", "Ann");
        let ann = t.logic.guests.list[0].id;
        t.send("a", r#"{"t":"queue","r":"q1","song":2}"#);
        t.send("a", r#"{"t":"star","r":"s1","song":3,"on":true}"#);
        // Connected or not makes no difference.
        t.join("b", "ann");
        t.logic.left("a");
        t.join("c", "Ann");
        let names: Vec<&str> = t.show.singers().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Ann", "ann 2", "Ann 3"]);
        assert!(t
            .logic
            .guests
            .list
            .iter()
            .all(|g| g.state == GuestState::In));
        // In at once, but with nothing of Ann's.
        let out = t.send("c", r#"{"t":"queue","r":"q2","song":1}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!((t.songs_of("Ann"), t.songs_of("Ann 3")), (vec![2], vec![1]));
        // Ann first: her phone is gone.
        let q = t.logic.questions(&t.show);
        assert_eq!(q.len(), 2);
        let known: Vec<(&str, bool)> = q[1]
            .known
            .iter()
            .map(|(_, n, on)| (n.as_str(), *on))
            .collect();
        assert_eq!(known, [("Ann", false), ("ann 2", true)]);
        t.logic.someone_else(q[0].guest);
        // The same person: one guest, one singer, everything kept.
        let out = t
            .logic
            .same_person(q[1].guest, q[1].known[0].0, &mut t.show)
            .unwrap();
        assert!(out.iter().any(|o| matches!(o,
            Out::Send(To::Conn(c), ToPhone::Welcome { name, pending: false, .. }) if c == "c" && name == "Ann")));
        assert!(t.logic.questions(&t.show).is_empty());
        assert_eq!(t.logic.guests.list.len(), 2);
        assert!(t.show.singer_named("Ann 3").is_none());
        assert_eq!(t.songs_of("Ann"), vec![2, 1]);
        assert_eq!(t.logic.guests.get(ann).unwrap().stars, vec![3]);
        // A request sent again after that isn't applied twice.
        t.send("c", r#"{"t":"queue","r":"q2","song":1}"#);
        assert_eq!(t.songs_of("Ann"), vec![2, 1]);
    }

    #[test]
    fn a_singer_added_by_hand_can_be_the_same_person_too() {
        let mut t = T::new();
        let sam = t.show.add_singer("Sam").unwrap();
        t.join("x", "Sam");
        t.send("x", r#"{"t":"queue","r":"1","song":1}"#);
        assert_eq!(t.songs_of("Sam 2"), vec![1]);
        let q = t.logic.questions(&t.show).remove(0);
        assert_eq!(q.known, [(Known::Singer(sam), "Sam".into(), false)]);
        t.logic
            .same_person(q.guest, Known::Singer(sam), &mut t.show)
            .unwrap();
        assert_eq!(t.songs_of("Sam"), vec![1]);
        assert_eq!(t.show.singers().len(), 1);
        assert!(t.logic.questions(&t.show).is_empty());
        // The question goes with the singer it's about.
        t.show.add_singer("Kit").unwrap();
        t.join("y", "Kit");
        assert_eq!(t.logic.questions(&t.show).len(), 1);
        t.show.remove_singer(t.singer("Kit")).unwrap();
        assert!(t.logic.questions(&t.show).is_empty());
    }

    /// Everyone scans a new code: one click gives them all their places
    /// back, but not where it isn't clear who's who.
    #[test]
    fn everyone_back_on_a_new_code_is_matched_at_once() {
        let mut t = T::new();
        for n in ["Ann", "Bo", "Cy", "Di"] {
            t.join(n, n);
        }
        for n in ["Ann", "Bo", "Cy"] {
            t.logic.left(n);
        }
        for (c, n) in [
            ("a", "Ann"),
            ("b", "Bo"),
            ("c", "Cy"),
            ("c2", "Cy"),
            ("d", "Di"),
        ] {
            t.join(c, n);
        }
        // Not Cy (two phones say so), nor Di (her phone is still here).
        let sure = t.logic.clear_answers(&t.show);
        assert_eq!(sure.len(), 2);
        for (gid, who) in sure {
            t.logic.same_person(gid, who, &mut t.show).unwrap();
        }
        let names: Vec<&str> = t.show.singers().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Ann", "Bo", "Cy", "Di", "Cy 2", "Cy 3", "Di 2"]);
    }

    #[test]
    fn turning_approval_off_lets_in_everyone_waiting() {
        let mut t = T::new();
        t.rules.approve_new = true;
        t.show.add_singer("Sam").unwrap();
        for (c, n) in [("a", "Ann"), ("b", "Sam")] {
            t.join(c, n);
        }
        assert_eq!(t.logic.guests.pending().count(), 2);
        let out = t.logic.admit_waiting(&mut t.show);
        assert_eq!(t.logic.guests.pending().count(), 0);
        let told: Vec<&str> = out
            .iter()
            .filter_map(|o| match o {
                Out::Send(
                    _,
                    ToPhone::Welcome {
                        name,
                        pending: false,
                        ..
                    },
                ) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(told, ["Ann", "Sam 2"]);
        assert_eq!(t.logic.questions(&t.show).len(), 1);
    }

    #[test]
    fn numbered_names() {
        assert_eq!(names::numbered("Ann", |n| n == "Ann 2"), "Ann 3");
        assert_eq!(names::numbered("Table 7", |_| false), "Table 7 (2)");
        let long = names::numbered(&"x".repeat(40), |_| false);
        assert_eq!(long.chars().count(), 40);
        for (n, asked) in [
            ("Ann", "ann"),
            ("ann 12", "Ann"),
            ("Table 7 (2)", "Table 7"),
            (long.as_str(), &"x".repeat(40)),
        ] {
            assert!(names::same_name(n, asked), "{n}");
        }
        for (n, asked) in [
            ("Anna", "Ann"),
            ("Ann B", "Ann"),
            ("Ann 1", "Ann"),
            ("Bo 2", "Ann"),
        ] {
            assert!(!names::same_name(n, asked), "{n}");
        }
    }

    /// Pairs a remote the way its page would; its connection is `c1`.
    fn pair_remote(p: &mut Phones) {
        let now = Instant::now();
        let room = e2e::room_id(&p.room.as_ref().unwrap().secret);
        p.remote_start().unwrap();
        let key = p.remote.pairing_key(now).unwrap().to_string();
        let pairing = RoomCrypto::new(&room, &key).unwrap();
        let (ev, _) = p.remote.handle(
            "c1",
            &pairing.seal(Dir::FromGuest, br#"{"t":"pair","device":"iPhone"}"#),
            now,
        );
        assert_eq!(ev, remote::Event::Asking);
        p.remote_allow();
        assert!(matches!(p.remote_status(), remote::Status::Away { .. }));
    }

    #[test]
    fn the_remote_lasts_the_night_unless_remembered() {
        let d = crate::host::library::tests::TempDir::new("phones-remote");
        let mut p = Phones::load(Some(&d.0), "Night");
        p.open("https://relay.example.com");
        p.set_remember_remote(false);
        pair_remote(&mut p);
        // Once a night: never saved, gone after a restart or a new night.
        p.save();
        assert!(Phones::load(Some(&d.0), "Night").saved.remote.is_none());
        p.remote_new_night();
        assert_eq!(p.remote_status(), remote::Status::None);

        // Remembered: saved, back after a restart, kept at a new night.
        p.set_remember_remote(true);
        pair_remote(&mut p);
        p.save();
        let mut p = Phones::load(Some(&d.0), "Night");
        assert!(matches!(p.remote_status(), remote::Status::Away { .. }));
        // Kept on disk until the settings are known.
        p.save();
        assert!(Phones::load(Some(&d.0), "Night").saved.remote.is_some());
        p.set_remember_remote(true);
        p.remote_new_night();
        assert!(matches!(p.remote_status(), remote::Status::Away { .. }));
        // Turning "Remember" off forgets it on disk, not for tonight.
        p.set_remember_remote(false);
        p.save();
        assert!(Phones::load(Some(&d.0), "Night").saved.remote.is_none());
        assert!(matches!(p.remote_status(), remote::Status::Away { .. }));
        // Disconnect, or a closed room, ends it.
        p.set_remember_remote(true);
        p.remote_disconnect();
        assert_eq!(p.remote_status(), remote::Status::None);
        pair_remote(&mut p);
        p.close();
        assert_eq!(p.remote_status(), remote::Status::None);
        assert!(Phones::load(Some(&d.0), "Night").saved.remote.is_none());
        // A new room starts with none, and its code has the new room in it.
        p.open("https://relay.example.com");
        assert_eq!(p.remote_status(), remote::Status::None);
        let link = p.remote_start().unwrap();
        let room = e2e::room_id(&p.room.as_ref().unwrap().secret);
        assert!(
            link.starts_with(&format!("https://relay.example.com/k/{room}#p=")),
            "{link}"
        );
    }

    #[test]
    fn closing_the_room_keeps_regulars_on_disk_and_deletes_guests_photos() {
        let d = crate::host::library::tests::TempDir::new("phones-photos");
        let mut p = Phones::load(Some(&d.0), "Night");
        let mut show = Show::default();
        p.logic.joined("a", Instant::now());
        p.logic.handle(
            "a",
            serde_json::from_str(r#"{"t":"hello","v":1,"name":"Ann"}"#).unwrap(),
            &mut show,
            &index(),
            OPEN,
            Instant::now(),
        );
        p.logic.handle(
            "a",
            serde_json::from_str(&photo_msg("p1", 100)).unwrap(),
            &mut show,
            &index(),
            OPEN,
            Instant::now(),
        );
        p.save();
        p.save_photos();
        let photos = d.0.join(crate::host::photos::PHOTOS_DIR);
        assert!(photos.join("guest-1.jpg").exists());
        // A restart keeps the guest's photo.
        drop(p);
        let mut p = Phones::load(Some(&d.0), "Night");
        assert_eq!(p.logic.photos.len(), 1);
        p.close_keeping_regulars();
        assert!(!photos.join("guest-1.jpg").exists());
        let p = Phones::load(Some(&d.0), "Night");
        assert!(p.logic.photos.is_empty());
        let ann = p.logic.regulars.named("Ann").unwrap();
        assert!(p.logic.regulars.photo(ann.id).is_some());
    }

    #[test]
    fn a_new_night_forgets_guests_who_have_gone_but_keeps_those_here() {
        let mut t = T::new();
        let gone = t.join("c1", "Sam");
        t.join("c2", "Ana");
        assert_eq!(
            acks(&t.send("c2", r#"{"t":"queue","r":"q1","song":2}"#)),
            vec![(true, None)]
        );
        t.logic.left("c1");
        t.show.new_night();
        t.logic.new_night();
        assert_eq!(
            t.logic
                .guests
                .list
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Ana"]
        );
        // Sam's name is free again; Sam's old phone is asked to join again.
        t.join("c3", "Sam");
        t.logic.joined("c1", t.now);
        let out = t.send("c1", &format!(r#"{{"t":"hello","v":1,"token":"{gone}"}}"#));
        assert_eq!(refused(&out), Some(Why::NotJoined));
        // Ana is back in the rotation when she next asks for a song.
        assert!(t.show.singer_named("Ana").is_none());
        assert_eq!(
            acks(&t.send("c2", r#"{"t":"queue","r":"q2","song":3}"#)),
            vec![(true, None)]
        );
        assert_eq!(t.songs_of("Ana"), vec![3]);
    }

    #[test]
    fn a_lost_show_never_gives_a_phones_singer_id_to_someone_else() {
        let mut t = T::new();
        t.join("c1", "Sam");
        t.send("c1", r#"{"t":"queue","r":"a","song":1}"#);
        let old_sam = t.singer("Sam");
        // The show file is lost (or an older backup is loaded) while the
        // phone room's file survives.
        t.show = Show::default();
        t.show.reserve_singer_ids(t.logic.guests.max_singer_id());
        let alex = t.show.add_singer("Alex").unwrap();
        assert_ne!(alex, old_sam);
        // Sam's phone adds a song: it goes to Sam, not to Alex.
        let out = t.send("c1", r#"{"t":"queue","r":"b","song":2}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!(t.songs_of("Sam"), vec![2]);
        assert_eq!(t.songs_of("Alex"), Vec::<u32>::new());
    }

    #[test]
    fn letting_in_a_guest_whose_name_was_taken_meanwhile_asks_first() {
        let mut t = T::new();
        t.rules.approve_new = true;
        t.join("c1", "Sam");
        let gid = t.logic.guests.list[0].id;
        assert_eq!(
            t.logic.guests.list[0].state,
            GuestState::Pending {
                claims: None,
                returning: None
            }
        );
        // The host adds a singer called Sam by hand while the phone waits.
        let sam = t.show.add_singer("Sam").unwrap();
        // First click: not linked, the claim is shown instead.
        assert_eq!(
            t.logic.approve(gid, &mut t.show).unwrap_err(),
            SetError::WouldLink
        );
        assert_eq!(
            t.logic.guests.list[0].state,
            GuestState::Pending {
                claims: Some(sam),
                returning: None
            }
        );
        assert_eq!(t.logic.guests.list[0].singer, None);
        // Second click, now that the host has seen it: linked.
        t.logic.approve(gid, &mut t.show).unwrap();
        assert_eq!(t.logic.guests.list[0].state, GuestState::In);
        assert_eq!(t.logic.guests.list[0].singer, Some(sam));
    }

    #[test]
    fn a_retried_request_is_answered_again_but_applied_once() {
        let mut t = T::new();
        t.join("c1", "Sam");
        assert_eq!(
            acks(&t.send("c1", r#"{"t":"queue","r":"q1","song":2}"#)),
            vec![(true, None)]
        );
        assert_eq!(
            acks(&t.send("c1", r#"{"t":"queue","r":"q1","song":2}"#)),
            vec![(true, None)]
        );
        assert_eq!(t.songs_of("Sam"), vec![2]);
    }

    #[test]
    fn guests_can_only_touch_their_own_songs() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bob");
        t.send("a", r#"{"t":"queue","r":"1","song":1}"#);
        t.send("a", r#"{"t":"queue","r":"2","song":2}"#);
        let anns = t.show.singer(t.singer("Ann")).unwrap().queue.clone();
        // Bob can't remove or move Ann's songs.
        let out = t.send(
            "b",
            &format!(r#"{{"t":"remove","r":"x","entry":{}}}"#, anns[0].id),
        );
        assert_eq!(acks(&out), vec![(false, Some(Why::NotYours))]);
        let out = t.send(
            "b",
            &format!(r#"{{"t":"move","r":"y","entry":{},"up":true}}"#, anns[1].id),
        );
        assert_eq!(acks(&out), vec![(false, Some(Why::NotYours))]);
        assert_eq!(t.songs_of("Ann"), vec![1, 2]);
        // Ann can.
        let out = t.send(
            "a",
            &format!(r#"{{"t":"move","r":"m","entry":{},"up":true}}"#, anns[1].id),
        );
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!(t.songs_of("Ann"), vec![2, 1]);
        let out = t.send(
            "a",
            &format!(r#"{{"t":"remove","r":"r","entry":{}}}"#, anns[0].id),
        );
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!(t.songs_of("Ann"), vec![2]);
        // Songs that don't exist, a phone that never said hello.
        let out = t.send("a", r#"{"t":"queue","r":"n","song":999}"#);
        assert_eq!(acks(&out), vec![(false, Some(Why::NoSuchSong))]);
        t.logic.joined("z", t.now);
        let out = t.send("z", r#"{"t":"queue","r":"n","song":1}"#);
        assert_eq!(acks(&out), vec![(false, Some(Why::NotJoined))]);
        // Away is their own.
        let out = t.send("b", r#"{"t":"away","r":"w","on":true}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert!(t.show.singer(t.singer("Bob")).unwrap().away);
        assert!(!t.show.singer(t.singer("Ann")).unwrap().away);
    }

    #[test]
    fn the_hosts_limits_and_pause_apply() {
        let mut t = T::new();
        t.show.options.max_queued = Some(1);
        t.join("a", "Ann");
        assert_eq!(
            acks(&t.send("a", r#"{"t":"queue","r":"1","song":1}"#)),
            vec![(true, None)]
        );
        assert_eq!(
            acks(&t.send("a", r#"{"t":"queue","r":"2","song":2}"#)),
            vec![(false, Some(Why::QueueFull))]
        );
        t.rules.accepting = false;
        t.show.options.max_queued = None;
        assert_eq!(
            acks(&t.send("a", r#"{"t":"queue","r":"3","song":2}"#)),
            vec![(false, Some(Why::Paused))]
        );
        let out = t.logic.refresh(&t.show, t.rules);
        assert!(out.iter().any(|o| matches!(
            o,
            Out::Send(To::All, ToPhone::Rotation { paused: true, .. })
        )));
    }

    #[test]
    fn guests_ask_for_songs_that_arent_in_the_library() {
        let mut t = T::new();
        // Phones learn they can ask (and nothing else) from the rotation.
        t.join("a", "Ann");
        let rot = t.logic.refresh(&t.show, t.rules);
        assert!(rot.iter().any(|o| matches!(
            o,
            Out::Send(
                To::All,
                ToPhone::Rotation {
                    ask: true,
                    ask_link: None,
                    ..
                }
            )
        )));
        // A request, cleaned, with the guest's name.
        let out = t.send(
            "a",
            r#"{"t":"ask","r":"k1","artist":"  Toto\u202e ","title":"Rosanna","note":"live\nplease"}"#,
        );
        assert_eq!(acks(&out), vec![(true, None)]);
        // The same request again (a retry): answered, not recorded twice.
        let again = t.send(
            "a",
            r#"{"t":"ask","r":"k1","artist":"Toto","title":"Rosanna"}"#,
        );
        assert_eq!(acks(&again), vec![(true, None)]);
        // Anonymous, and empty.
        t.send(
            "a",
            r#"{"t":"ask","r":"k2","title":"Hold the Line","anonymous":true}"#,
        );
        let empty = t.send("a", r#"{"t":"ask","r":"k3","artist":" ","title":"\u200b"}"#);
        assert_eq!(acks(&empty), vec![(false, Some(Why::EmptyAsk))]);
        let asked = t.logic.take_asks();
        assert_eq!(
            asked,
            vec![
                NewAsk {
                    artist: "Toto".into(),
                    title: "Rosanna".into(),
                    note: "live please".into(),
                    from: Some("Ann".into()),
                    guest: asked[0].guest,
                },
                NewAsk {
                    artist: String::new(),
                    title: "Hold the Line".into(),
                    note: String::new(),
                    from: None,
                    guest: asked[0].guest,
                },
            ]
        );
        assert!(t.logic.take_asks().is_empty());
        // Long text is cut short.
        let long = "x".repeat(500);
        t.now += Duration::from_secs(120);
        t.send(
            "a",
            &format!(r#"{{"t":"ask","r":"k4","artist":"{long}","note":"{long}"}}"#),
        );
        let a = t.logic.take_asks().remove(0);
        assert_eq!(a.artist.chars().count(), super::super::asks::MAX_SONG_CHARS);
        assert_eq!(a.note.chars().count(), super::super::asks::MAX_NOTE_CHARS);
        // A few at once, then one a minute.
        let mut ok = 0;
        for i in 0..6 {
            let out = t.send("a", &format!(r#"{{"t":"ask","r":"f{i}","title":"S{i}"}}"#));
            if acks(&out)[0].0 {
                ok += 1;
            } else {
                assert_eq!(acks(&out)[0].1, Some(Why::Slow));
            }
        }
        assert_eq!(ok, 2, "3 in the burst, one used above");
        // Not before being let in.
        t.rules.approve_new = true;
        t.join("b", "Bo");
        let out = t.send("b", r#"{"t":"ask","r":"p1","title":"X"}"#);
        assert_eq!(acks(&out), vec![(false, Some(Why::Pending))]);
        // Turned off, or the host has their own page: phones are told, and
        // asking here is refused.
        t.rules.asks = false;
        let out = t.send("a", r#"{"t":"ask","r":"o1","title":"X"}"#);
        assert_eq!(acks(&out), vec![(false, Some(Why::AsksOff))]);
        t.rules.asks = true;
        t.logic.tip = Some(("https://example.com/tip".into(), "Tip me".into()));
        t.logic.ask_link = Some("https://example.com/req".into());
        let rot = t.logic.refresh(&t.show, t.rules);
        assert!(rot.iter().any(|o| matches!(o,
            Out::Send(To::All, ToPhone::Rotation { ask: false, ask_link: Some(l), tip_link: Some(tl), tip_label: Some(tw), .. })
                if l == "https://example.com/req" && tl == "https://example.com/tip" && tw == "Tip me")));
        let out = t.send("a", r#"{"t":"ask","r":"o2","title":"X"}"#);
        assert_eq!(acks(&out), vec![(false, Some(Why::AsksOff))]);
    }

    #[test]
    fn too_many_messages_or_songs_too_fast_are_turned_down() {
        let mut t = T::new();
        t.join("a", "Ann");
        // Six songs in a burst, then one every 15 seconds.
        let mut ok = 0;
        for i in 0..10 {
            let out = t.send("a", &format!(r#"{{"t":"queue","r":"q{i}","song":1}}"#));
            if acks(&out)[0].0 {
                ok += 1;
            } else {
                assert_eq!(acks(&out)[0].1, Some(Why::Slow));
            }
        }
        assert_eq!(ok, 6);
        // A flood of messages (no time between them).
        let mut slow = 0;
        for i in 0..40 {
            let msg: FromPhone =
                serde_json::from_str(&format!(r#"{{"t":"away","r":"w{i}","on":false}}"#)).unwrap();
            let out = t
                .logic
                .handle("a", msg, &mut t.show, &t.index, t.rules, t.now);
            if acks(&out)[0].1 == Some(Why::Slow) {
                slow += 1;
            }
        }
        assert!(slow >= 20, "{slow}");
    }

    #[test]
    fn with_approval_on_guests_wait_until_the_host_lets_them_in() {
        let mut t = T::new();
        t.rules.approve_new = true;
        t.logic.joined("a", t.now);
        let out = t.send("a", r#"{"t":"hello","v":1,"name":"Ann"}"#);
        assert!(matches!(
            &out[0],
            Out::Send(_, ToPhone::Welcome { pending: true, .. })
        ));
        assert!(t.show.singer_named("Ann").is_none());
        assert_eq!(
            acks(&t.send("a", r#"{"t":"queue","r":"1","song":1}"#)),
            vec![(false, Some(Why::Pending))]
        );
        let gid = t.logic.guests.pending().next().unwrap().id;
        let out = t.logic.approve(gid, &mut t.show).unwrap();
        assert!(
            matches!(&out[0], Out::Send(_, ToPhone::Welcome { pending: false, token, .. }) if token.is_empty())
        );
        assert!(t.show.singer_named("Ann").is_some());
        assert_eq!(
            acks(&t.send("a", r#"{"t":"queue","r":"2","song":1}"#)),
            vec![(true, None)]
        );

        // Turned away: told, disconnected, and can't come back.
        t.logic.joined("b", t.now);
        let out = t.send("b", r#"{"t":"hello","v":1,"name":"Troll"}"#);
        let Out::Send(_, ToPhone::Welcome { token, .. }) = &out[0] else {
            panic!()
        };
        let token = token.clone();
        let gid = t.logic.guests.pending().next().unwrap().id;
        let out = t.logic.decline(gid);
        assert!(out.contains(&Out::Kick("b".into())));
        t.logic.joined("b2", t.now);
        let out = t.send("b2", &format!(r#"{{"t":"hello","v":1,"token":"{token}"}}"#));
        assert_eq!(refused(&out), Some(Why::Declined));
    }

    #[test]
    fn a_name_the_host_already_added_needs_the_hosts_ok() {
        let mut t = T::new();
        t.rules.approve_new = true;
        let sam = t.show.add_singer("Sam").unwrap();
        t.show
            .queue_song(
                sam,
                crate::host::night::song_ref(&t.index.songs[0]),
                None,
                false,
            )
            .unwrap();
        t.logic.joined("x", t.now);
        let out = t.send("x", r#"{"t":"hello","v":1,"name":"Sam"}"#);
        // Not let in by itself, anyone could type
        // "Sam" and take over Sam's songs.
        assert!(matches!(
            &out[0],
            Out::Send(_, ToPhone::Welcome { pending: true, .. })
        ));
        assert_eq!(
            acks(&t.send("x", r#"{"t":"remove","r":"1","entry":1}"#)),
            vec![(false, Some(Why::Pending))]
        );
        let gid = t.logic.guests.pending().next().unwrap().id;
        let out = t.logic.approve(gid, &mut t.show).unwrap();
        // Now they're Sam, with Sam's songs (sent straight away).
        assert_eq!(t.logic.guests.get(gid).unwrap().singer, Some(sam));
        assert!(out.iter().any(|o| matches!(o,
            Out::Send(_, ToPhone::You { songs, singer: Some(s), .. }) if *s == sam && songs.len() == 1)));
    }

    #[test]
    fn names_tokens_kicks_and_versions() {
        let mut t = T::new();
        let token = t.join("a", "Ann");
        // With approval on, another phone can't take a guest's name (any
        // case).
        t.rules.approve_new = true;
        t.logic.joined("b", t.now);
        assert_eq!(
            refused(&t.send("b", r#"{"t":"hello","v":1,"name":"ANN"}"#)),
            Some(Why::NameTaken)
        );
        t.rules.approve_new = false;
        assert_eq!(
            refused(&t.send("b", "{\"t\":\"hello\",\"v\":1,\"name\":\"\u{200b} \"}")),
            Some(Why::BadName)
        );
        assert_eq!(
            refused(&t.send("b", r#"{"t":"hello","v":2,"name":"Bo"}"#)),
            Some(Why::Version)
        );
        // An unknown token, no name: asked to join.
        assert_eq!(
            refused(&t.send("b", r#"{"t":"hello","v":1,"token":"nope"}"#)),
            Some(Why::NotJoined)
        );
        // Ann's phone reconnects (page reloaded, screen unlocked).
        t.logic.left("a");
        t.logic.joined("a2", t.now);
        let out = t.send("a2", &format!(r#"{{"t":"hello","v":1,"token":"{token}"}}"#));
        assert!(matches!(&out[0], Out::Send(_, ToPhone::Welcome { name, .. }) if name == "Ann"));
        assert_eq!(t.logic.guests.list.len(), 1);
        assert_eq!(
            acks(&t.send("a2", r#"{"t":"queue","r":"1","song":3}"#)),
            vec![(true, None)]
        );
        // Kicked: told, disconnected, and the token stops working. Their
        // songs stay (the host decides about those).
        let gid = t.logic.guests.list[0].id;
        let out = t.logic.kick(gid);
        assert!(out.contains(&Out::Send(
            To::Conn("a2".into()),
            ToPhone::Bye { why: Why::Kicked }
        )));
        assert!(out.contains(&Out::Kick("a2".into())));
        t.logic.joined("a3", t.now);
        let out = t.send("a3", &format!(r#"{{"t":"hello","v":1,"token":"{token}"}}"#));
        assert_eq!(refused(&out), Some(Why::Kicked));
        assert_eq!(t.songs_of("Ann"), vec![3]);
        // One connection can't create guests endlessly.
        t.logic.joined("spam", t.now);
        for i in 0..JOINS_PER_CONN {
            t.send("spam", &format!(r#"{{"t":"hello","v":1,"name":"S{i}"}}"#));
        }
        assert_eq!(
            refused(&t.send("spam", r#"{"t":"hello","v":1,"name":"Again"}"#)),
            Some(Why::Full)
        );
    }

    #[test]
    fn phones_get_the_song_list_only_when_theirs_is_out_of_date() {
        let mut t = T::new();
        t.join("a", "Ann");
        let out = t.send("a", r#"{"t":"library","gzip":true}"#);
        let Out::Send(
            _,
            ToPhone::Library {
                ver,
                gzip: true,
                count,
                songs,
            },
        ) = &out[0]
        else {
            panic!("{out:?}")
        };
        assert_eq!(*count, 3);
        use base64::Engine;
        use std::io::Read;
        let gz = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(songs)
            .unwrap();
        let mut tsv = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut tsv)
            .unwrap();
        assert!(tsv.contains("2\tToto\tAfrica\t\n"), "{tsv}");
        assert!(!tsv.contains("/k/"), "file paths never go to phones");
        let ver = ver.clone();
        // Current: just "same".
        let out = t.send("a", &format!(r#"{{"t":"library","have":"{ver}"}}"#));
        assert_eq!(
            out,
            vec![Out::Send(
                To::Conn("a".into()),
                ToPhone::LibrarySame { ver: ver.clone() }
            )]
        );
        // Asking again at once for the whole list: ignored.
        assert!(t.send("a", r#"{"t":"library","gzip":false}"#).is_empty());
        t.now += LIBRARY_EVERY;
        let out = t.send("a", r#"{"t":"library","gzip":false}"#);
        assert!(
            matches!(&out[0], Out::Send(_, ToPhone::Library { gzip: false, songs, .. }) if songs.contains("Africa"))
        );
        // The library changes: everyone hears the new version.
        t.index.songs.push(song(4, "Adele", "Hello"));
        t.index.generation += 1;
        let out = t.logic.library_changed(&t.index);
        assert!(
            matches!(&out[..], [Out::Send(To::All, ToPhone::LibraryChanged { ver: v })] if *v != ver)
        );
    }

    #[test]
    fn the_host_can_link_a_phone_to_a_walk_up_singer_and_rename_guests() {
        let mut t = T::new();
        let sam = t.show.add_singer("Sam").unwrap();
        t.join("p", "Samuel");
        t.send("p", r#"{"t":"queue","r":"1","song":2}"#);
        let gid = t.logic.guests.list[0].id;
        t.logic.link(gid, sam, &mut t.show).unwrap();
        assert!(
            t.show.singer_named("Samuel").is_none(),
            "the empty singer is gone"
        );
        assert_eq!(t.songs_of("Sam"), vec![2]);
        assert_eq!(t.logic.guests.get(gid).unwrap().name, "Sam");
        // A second phone can't be linked to the same singer.
        t.join("q", "Other");
        let other = t.logic.guests.list[1].id;
        assert_eq!(
            t.logic.link(other, sam, &mut t.show),
            Err(SetError::SingerHasPhone)
        );
        // Renaming a guest renames their singer.
        t.logic.rename(gid, "Sammy", &mut t.show).unwrap();
        assert_eq!(t.show.singer(sam).unwrap().name, "Sammy");
        assert_eq!(
            t.logic.rename(gid, "Other", &mut t.show),
            Err(SetError::NameTaken)
        );
        // The host removed the singer: the guest's next song brings them back.
        t.show.remove_singer(sam).unwrap();
        assert_eq!(
            acks(&t.send("p", r#"{"t":"queue","r":"2","song":1}"#)),
            vec![(true, None)]
        );
        assert_eq!(t.songs_of("Sammy"), vec![1]);
    }

    #[test]
    fn local_mode_during_an_outage_keeps_the_relay_room_for_later() {
        let dir =
            std::env::temp_dir().join(format!("abyssal-phones-switch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Phones::load(Some(&dir), "Room");
        p.open("https://relay.example.com");
        let relay_link = p.guest_link().unwrap();
        // Sam joined over the relay and has a song.
        let (mut show, ix) = (Show::default(), index());
        let now = Instant::now();
        p.logic.joined("c1", now);
        let hello = serde_json::from_str(r#"{"t":"hello","v":1,"name":"Sam"}"#).unwrap();
        p.logic.handle("c1", hello, &mut show, &ix, OPEN, now);
        let queue = serde_json::from_str(r#"{"t":"queue","r":"a","song":1}"#).unwrap();
        p.logic.handle(
            "c1",
            queue,
            &mut show,
            &ix,
            OPEN,
            now + Duration::from_secs(1),
        );
        // The internet goes: local mode, with a new code.
        p.switch_to_local(8765);
        assert!(p.is_local() && p.relay_room_waiting());
        assert!(p.logic.guests.list.is_empty(), "guests join again");
        let sam = show.singer_named("Sam").unwrap();
        assert_eq!(show.singer(sam).unwrap().queue.len(), 1, "songs stay");
        // A restart in the middle keeps both.
        drop(p);
        let mut p = Phones::load(Some(&dir), "Room");
        assert!(p.is_local() && p.relay_room_waiting());
        // The local link: plain http, with its own key after `#`.
        p.lan_ip = Some(Ipv4Addr::new(192, 168, 1, 20));
        let l = p.guest_link().unwrap();
        let key = &p.room.as_ref().unwrap().key;
        assert!(
            l.starts_with("http://192.168.1.20:8765/r/") && l.ends_with(&format!("#local&k={key}")),
            "{l}"
        );
        assert_ne!(l, relay_link);
        // The internet is back: the code on the tables works again.
        p.back_to_relay();
        assert!(!p.is_local() && !p.relay_room_waiting());
        assert_eq!(p.guest_link().unwrap(), relay_link);
        // Closing the room forgets the kept one too.
        p.switch_to_local(8765);
        p.close();
        assert!(!p.is_open() && !p.relay_room_waiting());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_room_and_guests_are_saved() {
        let dir = std::env::temp_dir().join(format!("abyssal-phones-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut p = Phones::load(Some(&dir), "Room");
        assert!(!p.is_open());
        p.open("https://relay.example.com/");
        let link = p.guest_link().unwrap();
        assert!(link.starts_with("https://relay.example.com/r/"), "{link}");
        assert!(link.contains("#k="));
        let secret = p.room.as_ref().unwrap().secret.clone();
        assert!(!link.contains(&secret), "the secret is never in the link");
        let mut show = Show::default();
        p.logic.joined("c", Instant::now());
        let msg = serde_json::from_str(r#"{"t":"hello","v":1,"name":"Ann"}"#).unwrap();
        p.logic
            .handle("c", msg, &mut show, &index(), OPEN, Instant::now());
        p.save_if_changed();
        drop(p);
        let p = Phones::load(Some(&dir), "Room");
        assert_eq!(p.guest_link().unwrap(), link);
        assert_eq!(p.logic.guests.list.len(), 1);
        let text = std::fs::read_to_string(dir.join(PHONES_FILENAME)).unwrap();
        assert!(!text.contains("\"token\""), "only token hashes are saved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Hosts a real room on a local relay for a browser test to join
    /// (`relay/test/phone-e2e.mjs` drives it). With `ABYSSAL_TEST_RELAY=local`
    /// it's a local-only room instead, on port 8765 of `ABYSSAL_TEST_ADDRESS`
    /// (or the automatic address). Writes the guest link to
    /// `ABYSSAL_TEST_LINK_FILE`, runs `ABYSSAL_TEST_SECONDS`, then writes
    /// the show's singers and songs to `ABYSSAL_TEST_RESULT_FILE`.
    #[test]
    #[ignore]
    fn host_a_room_for_a_browser_test() {
        let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("set {k}"));
        let relay = env("ABYSSAL_TEST_RELAY");
        let secs: u64 = env("ABYSSAL_TEST_SECONDS").parse().unwrap();
        let mut p = Phones::load(None, "Test Night");
        let mut show = Show::default();
        let lan = std::env::var("ABYSSAL_TEST_ADDRESS").unwrap_or_default();
        if relay == "local" {
            // Local-only mode: this test serves the page itself.
            p.open_local(local::DEFAULT_PORT);
            p.update_lan(&lan);
            // Listening before the browser opens the link.
            let t = Instant::now();
            while p.status() != Some(LinkStatus::Online) {
                assert!(t.elapsed() < Duration::from_secs(10), "{:?}", p.status());
                // An empty library: the real one below then counts as a
                // change, as it would in the app.
                let empty = LibraryIndex {
                    songs: Vec::new(),
                    skipped: Vec::new(),
                    generation: 0,
                };
                p.tick(&mut show, &empty, OPEN);
                std::thread::sleep(Duration::from_millis(20));
            }
        } else {
            p.open(&relay);
        }
        std::fs::write(env("ABYSSAL_TEST_LINK_FILE"), p.guest_link().unwrap()).unwrap();
        // The KJ's remote code, for the browser's "KJ" phone.
        std::fs::write(
            format!("{}.remote", env("ABYSSAL_TEST_LINK_FILE")),
            p.remote_start().unwrap(),
        )
        .unwrap();
        let (mut remote_asked, mut remote_ready, mut remote_twice) = (None, 0, None);
        let (mut remote_volume, mut remote_paused, mut remote_cmds) = (100, false, Vec::new());
        // A walk-up singer the host added by hand, with a song.
        let walk_up = show.add_singer("Walk Up").unwrap();
        let mut ix = index();
        ix.songs.push(song(4, "Beyoncé", "Halo"));
        ix.songs.push(song(5, "The Beatles", "Hey Jude"));
        for n in 6..2000 {
            ix.songs.push(song(
                n,
                &format!("Artist {}", n % 97),
                &format!("Song number {n}"),
            ));
        }
        let e = show
            .queue_song(
                walk_up,
                crate::host::night::song_ref(&ix.songs[2]),
                None,
                false,
            )
            .unwrap();
        // They're singing when the guest arrives.
        show.start_entry(e);
        let rules = Rules {
            approve_new: false,
            accepting: true,
            asks: true,
            photos: true,
            lineup_songs: true,
            popular: true,
            duets: true,
            renames: true,
        };
        let t = Instant::now();
        let mut asks = Vec::new();
        let (mut asked, mut said_me) = (None::<Instant>, None::<Instant>);
        let mut cheers = crate::host::reactions::Tally::default();
        let mut book = crate::host::asks::AskBook::load(None);
        // The walk-up's song has 5 minutes left; songs take 4 by default.
        p.logic.timing = Timing {
            first_in: Some(300),
            ..Timing::default()
        };
        // The browser says when it's done, so nobody waits for the rest.
        let done = PathBuf::from(format!("{}.done", env("ABYSSAL_TEST_RESULT_FILE")));
        while t.elapsed() < Duration::from_secs(secs) && !done.exists() {
            p.update_lan(&lan);
            p.tick(&mut show, &ix, rules);
            // The KJ allows the remote (once), a moment after it asks.
            if let remote::Status::Asking { device } = p.remote_status() {
                if remote_asked.is_none() {
                    remote_asked = Some(device);
                    std::thread::sleep(Duration::from_millis(500));
                    p.remote_allow();
                }
            }
            // The remote's buttons, as the night would answer them: the
            // volume it sets comes back in what it's shown.
            for c in p.take_remote_commands() {
                match c {
                    remote::Command::Ready => remote_ready += 1,
                    remote::Command::Volume { v } => remote_volume = v,
                    remote::Command::Pause => remote_paused = true,
                    _ => {}
                }
                remote_cmds.push(format!("{c:?}"));
            }
            if p.remote_connected() {
                let st = remote::State {
                    now: Some(remote::Now {
                        name: "Walk Up".into(),
                        artist: "The Beatles".into(),
                        title: "Hey Jude".into(),
                        paused: remote_paused,
                    }),
                    volume: remote_volume,
                    song_db: Some(0),
                    max_db: 12,
                    pads: vec![
                        remote::Pad {
                            id: 3,
                            name: "Applause".into(),
                        },
                        remote::Pad {
                            id: 4,
                            name: "Air horn".into(),
                        },
                    ],
                    up: vec![
                        remote::Up {
                            id: 7,
                            name: "Zoë".into(),
                            title: "Halo".into(),
                            ..Default::default()
                        },
                        remote::Up {
                            id: 8,
                            name: "Bo".into(),
                            title: "Africa".into(),
                            away: true,
                            ..Default::default()
                        },
                        remote::Up {
                            id: 9,
                            name: "Cy".into(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                };
                p.send_remote_state(&st);
            }
            // Two seconds after its second connection, the KJ presses
            // Disconnect.
            if remote_ready == 2 && p.remote_status() != remote::Status::None {
                let at = *remote_twice.get_or_insert_with(Instant::now);
                if at.elapsed() > Duration::from_secs(2) {
                    p.remote_disconnect();
                }
            }
            p.logic.cheer_for = show.current().map(|c| c.singer).into_iter().collect();
            p.logic.tip = Some(("https://example.com/tip?kj=1".into(), "Tip the KJ!".into()));
            // As the night would: Bo sang Africa here before, two up. The
            // KJ says yes to that, and no to anyone who says they're Zoë.
            p.logic.earlier = std::sync::Arc::new(["bo".to_string()].into());
            p.logic.popular_here = vec![5, 2];
            let up = Adjust { key: 2, tempo: 100 };
            let who = p.logic.guests.list.iter().filter(|g| g.knows.is_some());
            p.logic.again = who.map(|g| (g.id, vec![(2, up)])).collect();
            for q in p.logic.questions(&show) {
                if q.known[0].0 == Known::Past {
                    if *asked.get_or_insert_with(Instant::now) + Duration::from_secs(2)
                        < Instant::now()
                    {
                        let outs = p
                            .logic
                            .same_person(q.guest, Known::Past, &mut show)
                            .unwrap();
                        p.send_all(outs);
                    }
                } else if *said_me.get_or_insert_with(Instant::now) + Duration::from_secs(3)
                    < Instant::now()
                {
                    p.logic.someone_else(q.guest);
                }
            }
            for r in p.logic.take_cheers() {
                cheers.add(r);
            }
            for a in p.logic.take_asks() {
                asks.push(serde_json::json!({"artist": a.artist, "title": a.title, "note": a.note, "from": a.from}));
                // The KJ gets the song a minute later: the library
                // changes, and the guest who asked is told (as in the app).
                let id = book.add(a.artist, a.title, a.note, a.from, 0);
                p.logic.note_ask(a.guest, id);
                ix.songs.push(song(2000, "Toto", "Rosanna"));
                ix.generation += 1;
                for f in book.match_library(&ix) {
                    p.logic.ask_found(AddedSong {
                        ask: f.ask,
                        number: f.number,
                        artist: f.artist,
                        title: f.title,
                    });
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let summary: Vec<serde_json::Value> = show
            .singers()
            .iter()
            .map(|s| {
                serde_json::json!({
                    "name": s.name,
                    "away": s.away,
                    "songs": s.queue.iter().map(|e| e.song.number).collect::<Vec<_>>(),
                    "keys": s.adjusts.iter().map(|a| a.adjust.key).collect::<Vec<_>>(),
                    "with": s.queue.iter().map(|e| e.duet_with.and_then(|d| show.singer(d)).map(|d| &d.name)).collect::<Vec<_>>(),
                })
            })
            .collect();
        std::fs::write(
            env("ABYSSAL_TEST_RESULT_FILE"),
            serde_json::to_string_pretty(&serde_json::json!({
                "singers": summary,
                "guests": p.logic.guests.list.iter().map(|g| &g.name).collect::<Vec<_>>(),
                "photos": p.logic.guests.list.iter().filter(|g| p.logic.photos.contains_key(&g.id)).map(|g| &g.name).collect::<Vec<_>>(),
                "stars": p.logic.guests.list.iter().filter(|g| !g.stars.is_empty()).map(|g| (g.name.clone(), g.stars.clone())).collect::<std::collections::BTreeMap<_, _>>(),
                "asks": asks,
                "cheers": cheers.0,
                "added": p.logic.guests.list.iter().map(|g| g.added.len()).sum::<usize>(),
                "old_code": p.old_code_seen(),
                "remote_asked": remote_asked,
                "remote_ready": remote_ready,
                "remote_cmds": remote_cmds,
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn a_guest_hears_when_the_song_they_asked_for_arrives() {
        let mut t = T::new();
        t.join("a", "Ann");
        t.join("b", "Bob");
        t.send(
            "a",
            r#"{"t":"ask","r":"k1","title":"Rosanna","anonymous":true}"#,
        );
        let ask = t.logic.take_asks().remove(0);
        assert_eq!(ask.from, None);
        t.logic.note_ask(ask.guest, 7);
        // Nobody asked for request 8.
        let other = AddedSong {
            ask: 8,
            number: 4,
            artist: "Toto".into(),
            title: "Hold the Line".into(),
        };
        assert!(!t.logic.ask_found(other));
        let rosanna = AddedSong {
            ask: 7,
            number: 5,
            artist: "Toto".into(),
            title: "Rosanna".into(),
        };
        assert!(t.logic.ask_found(rosanna.clone()));
        let added_for = |out: &[Out], conn: &str| {
            out.iter().find_map(|o| match o {
                Out::Send(To::Conn(c), ToPhone::You { added, .. }) if c == conn => {
                    Some(added.clone())
                }
                _ => None,
            })
        };
        // Told to Ann (anonymous or not: it's her phone), not to Bob.
        let out = t.logic.refresh(&t.show, t.rules);
        assert_eq!(added_for(&out, "a"), Some(vec![rosanna.clone()]));
        assert_eq!(added_for(&out, "b"), None);
        // Still there for a phone that comes back.
        let g = t.logic.guests.list[0].clone();
        let ToPhone::You { added, .. } = t.logic.you(&g, &t.show) else {
            panic!()
        };
        assert_eq!(added, vec![rosanna]);
        // Seen: gone. Bob can't clear Ann's.
        let out = t.send("b", r#"{"t":"ask-seen","r":"s0","ask":7}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert_eq!(t.logic.guests.list[0].added.len(), 1);
        let out = t.send("a", r#"{"t":"ask-seen","r":"s1","ask":7}"#);
        assert_eq!(acks(&out), vec![(true, None)]);
        assert!(t.logic.guests.list[0].added.is_empty());
        let out = t.logic.refresh(&t.show, t.rules);
        assert_eq!(added_for(&out, "a"), Some(vec![]));
        // Found only once.
        assert!(!t.logic.ask_found(AddedSong {
            ask: 7,
            number: 5,
            artist: "Toto".into(),
            title: "Rosanna".into(),
        }));
    }
}
