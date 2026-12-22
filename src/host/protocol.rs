//! The messages between the desktop and guests' phones.
//!
//! Two layers:
//! - the **envelope** the relay reads (`Envelope*`): who a message is for,
//!   and the sealed text (see `relay/src/worker.js` for the relay's side);
//! - the **messages** inside the sealed text ([`FromPhone`], [`ToPhone`]),
//!   which only the desktop and the phones can read (`e2e.rs`).
//!
//! Versioned: a phone says which version it speaks in [`FromPhone::Hello`],
//! and the desktop answers [`ToPhone::Refused`] with [`Why::Version`] if it
//! doesn't match, so an old app and a newer phone page fail clearly.
//! `relay/src/phone/phone.js` is the other end of everything here.

use serde::{Deserialize, Serialize};

/// Version of the messages inside the sealed text.
pub const VERSION: u32 = 1;
/// Version of the relay envelope this app speaks (`PROTO` in the relay).
pub const RELAY_PROTO: u32 = 1;

/// Longest name a guest can give, in characters (matches the rotation's).
pub use super::rotation::MAX_NAME_CHARS;

/// A request's ID, chosen by the phone so a retry isn't applied twice.
pub type ReqId = String;

/// From a phone (after opening the sealed text).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum FromPhone {
    /// First message on every connection. A returning guest sends their
    /// token; a new one sends the name they'd like.
    Hello {
        v: u32,
        #[serde(default)]
        token: Option<String>,
        #[serde(default)]
        name: Option<String>,
        /// This page can ask for another name ([`ToPhone::NameInUse`]).
        /// Added in 0.5.3, like `me`.
        #[serde(default)]
        pick: bool,
        /// "That's me!": I'm the one who already has that name here.
        #[serde(default)]
        me: bool,
    },
    /// Call me this from now on. Added in 0.5.3; the phone only sends it
    /// when [`ToPhone::You`] says `rename`.
    Rename { r: ReqId, name: String },
    /// I've sung here on another night, under this name: may I have my
    /// songs? The host is asked. Added in 0.5.3; the phone only sends it
    /// when [`ToPhone::You`]'s `before` says `maybe`.
    Before { r: ReqId },
    /// Queue a song (by its song number) for me. `note`: for the KJ
    /// ("key down 2"); added in 0.4.4, sent only when
    /// [`ToPhone::Rotation`] says `notes`. `with`: ask this guest (from
    /// [`ToPhone::Guests`]) to sing it with me; added in 0.4.8.
    Queue {
        r: ReqId,
        song: u32,
        #[serde(default)]
        note: String,
        #[serde(default)]
        with: Option<u32>,
        /// In the key and tempo I last sang it in ([`ToPhone::You`]'s
        /// `again`). Added in 0.5.3.
        #[serde(default)]
        again: bool,
    },
    /// Ask a guest (from [`ToPhone::Guests`]) to sing one of my songs with
    /// me, in place of anyone asked or singing it with me before. `None`:
    /// I'll sing it on my own. Added in 0.4.8; the phone only sends it once
    /// it has had a [`ToPhone::Guests`].
    Duet {
        r: ReqId,
        entry: u64,
        #[serde(default)]
        with: Option<u32>,
    },
    /// Yes or no to singing someone's song with them ([`ToPhone::You`]'s
    /// `invites`), or, with `yes` false, no longer singing one I'm in
    /// (`duets`). Added in 0.4.8.
    DuetAnswer { r: ReqId, entry: u64, yes: bool },
    /// Take one of my songs off.
    Remove { r: ReqId, entry: u64 },
    /// Move one of my songs earlier or later in my list.
    Move { r: ReqId, entry: u64, up: bool },
    /// I'm taking a break / I'm back.
    Away { r: ReqId, on: bool },
    /// Please get this song (it isn't in the library). `anonymous`: don't
    /// put my name on it. Added in 0.3.6; an older app ignores it.
    Ask {
        r: ReqId,
        #[serde(default)]
        artist: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        note: String,
        #[serde(default)]
        anonymous: bool,
    },
    /// My photo: a small square JPEG, base64 (standard alphabet). Empty
    /// takes my photo off. Added in 0.3.7; the phone only sends it when
    /// [`ToPhone::Rotation`] says `photos`.
    Photo {
        r: ReqId,
        #[serde(default)]
        jpeg: String,
    },
    /// Star a song (by number) for me, or take its star off. Added in
    /// 0.3.7; the phone only sends it when [`ToPhone::Rotation`] says
    /// `stars`.
    Star { r: ReqId, song: u32, on: bool },
    /// I've seen that a song I asked for is here now ([`AddedSong`]):
    /// stop telling me. Added in 0.4.6; the phone only sends it for a song
    /// [`ToPhone::You`] listed in `added`.
    AskSeen { r: ReqId, ask: u64 },
    /// Cheers for whoever is singing: how many taps of each since the last
    /// one (the phone sends at most one of these a second). Not answered.
    /// Added in 0.4.8; the phone only sends it when [`ToPhone::Rotation`]
    /// says `react`.
    React {
        #[serde(default)]
        clap: u8,
        #[serde(default)]
        fire: u8,
        #[serde(default)]
        heart: u8,
        #[serde(default)]
        laugh: u8,
        #[serde(default)]
        party: u8,
    },
    /// Send me the song list, unless mine (`have`) is current. `gzip`: the
    /// phone can unpack gzip.
    Library {
        #[serde(default)]
        have: Option<String>,
        #[serde(default)]
        gzip: bool,
    },
}

/// Why the desktop said no to a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// Different message version: update the app, or reload the page.
    Version,
    /// That name is already a phone guest's.
    NameTaken,
    /// Empty or unusable name.
    BadName,
    /// The host removed this guest.
    Kicked,
    /// The host turned this guest away.
    Declined,
    /// The host isn't taking new guests.
    Full,
    /// Not joined yet (send Hello first).
    NotJoined,
    /// Waiting for the host to let them in.
    Pending,
    /// The host has paused song requests.
    Paused,
    /// No song with that number.
    NoSuchSong,
    /// Not one of this guest's songs (or it's gone).
    NotYours,
    /// Their list is full (the host's limit).
    QueueFull,
    /// Too many requests too fast.
    Slow,
    /// The host isn't taking requests for songs they don't have.
    AsksOff,
    /// A song request with neither an artist nor a title.
    EmptyAsk,
    /// The host isn't taking guests' photos.
    PhotosOff,
    /// The host removed this guest's photo: they can't send another.
    PhotoBlocked,
    /// Not a photo this app can use (or too big).
    BadPhoto,
    /// They've starred as many songs as they can.
    TooManyStars,
    /// The host turned off asking guests for a duet.
    DuetsOff,
    /// That guest isn't in the room any more.
    NoSuchGuest,
    /// That guest already said no to this song.
    SaidNo,
    /// They're waiting for as many answers as they can.
    TooManyInvites,
    /// Nobody is asking them to sing that song (any more).
    InviteGone,
    /// Guests can't change their name (or the host chose this one's).
    RenameOff,
}

/// Whether a guest can have the songs they sang on other nights. Added in
/// 0.5.3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Before {
    /// Nobody by their name has sung here, or it's settled.
    #[default]
    No,
    /// Someone by their name has: they can say it was them.
    Maybe,
    /// The host has been asked.
    Asked,
}

fn is_no(b: &Before) -> bool {
    *b == Before::No
}

/// A song a guest sang before. Added in 0.5.3.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SungBefore {
    pub number: u32,
    /// "key +2, tempo 95%", if it wasn't as it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub adjust: String,
}

/// A guest's photo, as their phone is told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PhotoState {
    #[default]
    None,
    /// The host has it.
    Set,
    /// The host removed it: the phone forgets it and doesn't offer another.
    Blocked,
}

fn is_none_photo(p: &PhotoState) -> bool {
    *p == PhotoState::None
}

/// One of a guest's own songs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MySong {
    pub entry: u64,
    pub number: u32,
    pub artist: String,
    pub title: String,
    /// Their note for the KJ. Added in 0.4.4.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Who's singing it with them. Added in 0.4.8, like the two below.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub with: String,
    /// Who they've asked to, with no answer yet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asked: String,
    /// Who said no, last (and nobody has been asked since).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub no: String,
}

/// Someone else's song that a guest is asked to sing, or is singing, with
/// them. Added in 0.4.8.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuetSong {
    pub entry: u64,
    pub number: u32,
    pub artist: String,
    pub title: String,
    /// Whose song it is.
    pub from: String,
}

/// A guest another guest can ask for a duet. Added in 0.4.8.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestName {
    /// The guest (not their singer).
    pub id: u32,
    pub name: String,
}

/// A song the guest asked for (with [`FromPhone::Ask`]) that's in the
/// library now. Added in 0.4.6.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedSong {
    /// The request (for [`FromPhone::AskSeen`]).
    pub ask: u64,
    pub number: u32,
    pub artist: String,
    pub title: String,
}

/// Someone in the rotation, as every guest sees them (names only: guests
/// never see other people's songs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InLine {
    /// The singer whose turn it is.
    pub id: u32,
    /// Their name, or both ("Ann & Bo") for a duet.
    pub name: String,
    /// The second singer, for a duet. Added in 0.4.8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<u32>,
    /// The song they'll sing, unless the host keeps songs private. Added
    /// in 0.3.9.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub artist: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// About how many minutes until it starts, when the app can tell.
    /// Added in 0.3.9.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mins: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NowSinging {
    /// Both names for a duet.
    pub name: String,
    /// The singer, or both. Added in 0.4.8.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<u32>,
    pub artist: String,
    pub title: String,
}

/// To a phone (before sealing).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum ToPhone {
    /// Joined (or waiting to be let in, if `pending`). Keep `token`.
    Welcome {
        v: u32,
        token: String,
        name: String,
        pending: bool,
        /// The room's name (the songbook's title).
        room: String,
    },
    Refused {
        v: u32,
        why: Why,
    },
    /// That name is somebody's here: what should we call you? Not joined
    /// yet. Only sent to a page that said `pick`. Added in 0.5.3.
    NameInUse {
        name: String,
        /// Names to offer, free just now.
        ideas: Vec<String>,
        /// They can say it's them ([`FromPhone::Hello`]'s `me`).
        me: bool,
    },
    /// The rotation, the same for every guest.
    Rotation {
        now: Option<NowSinging>,
        /// The turns coming up, in order: the next one first, and a singer
        /// once for each song they have in line (before 0.3.9, each singer
        /// once). The song singing now isn't in it.
        up: Vec<InLine>,
        /// The host has paused song requests.
        paused: bool,
        /// Guests can ask for songs that aren't in the library (with
        /// `FromPhone::Ask`). Added in 0.3.6.
        #[serde(default, skip_serializing_if = "is_false")]
        ask: bool,
        /// Or the host's own song request page, to open instead (an
        /// `http(s)` address). Added in 0.3.6.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask_link: Option<String>,
        /// The host's tip page (an `http(s)` address) and the button's
        /// words. Added in 0.5.7.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tip_link: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tip_label: Option<String>,
        /// Guests can add a photo ([`FromPhone::Photo`]). Added in 0.3.7.
        #[serde(default, skip_serializing_if = "is_false")]
        photos: bool,
        /// Guests can star songs ([`FromPhone::Star`]): this app keeps
        /// them. Added in 0.3.7.
        #[serde(default, skip_serializing_if = "is_false")]
        stars: bool,
        /// A song request can carry a note for the KJ
        /// ([`FromPhone::Queue`]'s `note`). Added in 0.4.4.
        #[serde(default, skip_serializing_if = "is_false")]
        notes: bool,
        /// Popular tonight: song numbers, most sung (or asked for) first.
        /// Empty when the host turned it off. Added in 0.4.4.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        popular: Vec<u32>,
        /// Popular here: the songs sung most over all nights, most first.
        /// Empty when the host turned it off. Added in 0.5.3.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        popular_here: Vec<u32>,
        /// Guests can cheer ([`FromPhone::React`]) for this singer now.
        /// Added in 0.4.8.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        react: Option<String>,
        /// The singers that is (they can't cheer for themselves). Added
        /// in 0.4.8.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        react_ids: Vec<u32>,
    },
    /// The guests in the room, for asking one to sing a song together
    /// ([`FromPhone::Duet`]); empty when the host turned that off. Added in
    /// 0.4.8.
    Guests {
        list: Vec<GuestName>,
    },
    /// This guest's own state.
    You {
        singer: Option<u32>,
        name: String,
        away: bool,
        songs: Vec<MySong>,
        /// Most songs they can have queued, if the host set a limit.
        limit: Option<u32>,
        /// Their photo. Added in 0.3.7.
        #[serde(default, skip_serializing_if = "is_none_photo")]
        photo: PhotoState,
        /// The songs they starred (song numbers, newest first). Added in
        /// 0.3.7.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        stars: Vec<u32>,
        /// Songs they asked for that are in the library now, until they've
        /// seen them. Added in 0.4.6.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        added: Vec<AddedSong>,
        /// Which guest they are in [`ToPhone::Guests`]. Added in 0.4.8, like
        /// the two below.
        #[serde(default)]
        guest: u32,
        /// Songs others have asked them to sing together, unanswered.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        invites: Vec<DuetSong>,
        /// Others' songs in line that they're singing too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        duets: Vec<DuetSong>,
        /// They can change their name ([`FromPhone::Rename`]). Added in
        /// 0.5.3, like all below.
        #[serde(default, skip_serializing_if = "is_false")]
        rename: bool,
        /// They need another name: they aren't who they said they were.
        #[serde(default, skip_serializing_if = "is_false")]
        pick_name: bool,
        #[serde(default, skip_serializing_if = "is_no")]
        before: Before,
        /// Songs they sang before, the latest first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        again: Vec<SungBefore>,
    },
    /// The answer to a request.
    Ack {
        r: ReqId,
        ok: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<Why>,
    },
    /// The song list. `songs` is tab-separated lines
    /// (`number \t artist \t title \t disc ID`), gzipped and base64url'd if
    /// `gzip`.
    Library {
        ver: String,
        gzip: bool,
        count: usize,
        songs: String,
    },
    /// The phone's song list (`have`) is current.
    LibrarySame {
        ver: String,
    },
    /// The song list changed: ask again with `Library` when convenient.
    LibraryChanged {
        ver: String,
    },
    /// The host removed this guest, or closed the room.
    Bye {
        why: Why,
    },
}

// ---- the relay envelope ------------------------------------------------------

/// From the relay to the desktop.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "t", rename_all = "kebab-case")]
pub enum FromRelay {
    Hello {
        proto: u32,
        #[serde(default)]
        guests: Vec<String>,
    },
    Join {
        c: String,
    },
    Leave {
        c: String,
    },
    Msg {
        c: String,
        d: String,
    },
    /// Anything newer this app doesn't know.
    #[serde(other)]
    Unknown,
}

/// From the desktop to the relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ToRelay {
    To {
        to: String,
        d: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        part: Option<[usize; 2]>,
    },
    All {
        all: bool,
        d: String,
    },
    Kick {
        kick: String,
    },
    Close {
        close: bool,
    },
}

/// Biggest piece of sealed text in one relay message (the relay allows a
/// little under 1 MiB per message; this leaves room for the envelope).
pub const MAX_PART: usize = 256 * 1024;

/// Splits sealed text for one phone into relay messages.
pub fn to_one(conn: &str, sealed: String) -> Vec<ToRelay> {
    if sealed.len() <= MAX_PART {
        return vec![ToRelay::To {
            to: conn.to_string(),
            d: sealed,
            part: None,
        }];
    }
    // Base64url is ASCII, so byte offsets are character boundaries.
    let n = sealed.len().div_ceil(MAX_PART);
    (0..n)
        .map(|i| ToRelay::To {
            to: conn.to_string(),
            d: sealed[i * MAX_PART..((i + 1) * MAX_PART).min(sealed.len())].to_string(),
            part: Some([i, n]),
        })
        .collect()
}

/// Makes a name safe to show on the TV and to other guests: no control or
/// invisible formatting characters (which could reorder text or hide
/// things), spaces collapsed, at most [`MAX_NAME_CHARS`] characters. Can
/// return an empty string.
pub fn clean_name(name: &str) -> String {
    clean_text(name, MAX_NAME_CHARS)
}

/// [`clean_name`] with any length limit (for song requests).
pub fn clean_text(text: &str, max_chars: usize) -> String {
    let visible: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|&c| !is_invisible(c))
        .collect();
    let collapsed = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(max_chars).collect()
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// `link` if it's a web address a phone can safely open: `http://` or
/// `https://` with a host, no spaces or control characters, at most 500
/// characters. Anything else (`javascript:`, a bare word) is refused, so
/// the phone page never puts a script in a link.
pub fn web_link(link: &str) -> Option<String> {
    let link = link.trim();
    let lower = link.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let ok = link.len() <= 500
        && host_end > 0
        && !link.chars().any(|c| {
            c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>' || c == '\\'
        });
    ok.then(|| link.to_string())
}

/// Zero-width and text-direction characters, and other invisible
/// formatting.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{00AD}'
        | '\u{034F}'
        | '\u{061C}'
        | '\u{115F}' | '\u{1160}'
        | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF0}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E0FFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_look_like_the_phone_page_expects() {
        let m: FromPhone = serde_json::from_str(r#"{"t":"hello","v":1,"name":"Sam"}"#).unwrap();
        assert_eq!(
            m,
            FromPhone::Hello {
                v: 1,
                token: None,
                name: Some("Sam".into()),
                pick: false,
                me: false,
            }
        );
        let m: FromPhone = serde_json::from_str(r#"{"t":"queue","r":"a1","song":42}"#).unwrap();
        assert_eq!(
            m,
            FromPhone::Queue {
                r: "a1".into(),
                song: 42,
                note: String::new(),
                with: None,
                again: false,
            }
        );
        // With a note for the KJ (0.4.4).
        let m: FromPhone =
            serde_json::from_str(r#"{"t":"queue","r":"a1","song":42,"note":"key down 2"}"#)
                .unwrap();
        assert!(matches!(m, FromPhone::Queue { note, .. } if note == "key down 2"));
        let m: FromPhone =
            serde_json::from_str(r#"{"t":"move","r":"a2","entry":7,"up":true}"#).unwrap();
        assert!(matches!(
            m,
            FromPhone::Move {
                entry: 7,
                up: true,
                ..
            }
        ));
        assert!(serde_json::from_str::<FromPhone>(r#"{"t":"rm -rf"}"#).is_err());
        assert!(serde_json::from_str::<FromPhone>(r#"{"t":"queue","r":"x","song":-1}"#).is_err());

        let s = serde_json::to_string(&ToPhone::Ack {
            r: "a1".into(),
            ok: false,
            why: Some(Why::QueueFull),
        })
        .unwrap();
        assert_eq!(s, r#"{"t":"ack","r":"a1","ok":false,"why":"queue-full"}"#);
        let s = serde_json::to_string(&ToPhone::LibraryChanged { ver: "v".into() }).unwrap();
        assert_eq!(s, r#"{"t":"library-changed","ver":"v"}"#);
    }

    #[test]
    fn relay_envelopes() {
        let m: FromRelay = serde_json::from_str(r#"{"t":"msg","c":"abc","d":"xyz"}"#).unwrap();
        assert_eq!(
            m,
            FromRelay::Msg {
                c: "abc".into(),
                d: "xyz".into()
            }
        );
        let m: FromRelay = serde_json::from_str(r#"{"t":"something-new","x":1}"#).unwrap();
        assert_eq!(m, FromRelay::Unknown);
        let s = serde_json::to_string(&ToRelay::Kick { kick: "c1".into() }).unwrap();
        assert_eq!(s, r#"{"kick":"c1"}"#);
        let s = serde_json::to_string(&ToRelay::All {
            all: true,
            d: "x".into(),
        })
        .unwrap();
        assert_eq!(s, r#"{"all":true,"d":"x"}"#);
    }

    #[test]
    fn big_messages_are_split_and_join_back_up() {
        let small = to_one("c", "abc".into());
        assert_eq!(
            serde_json::to_string(&small[0]).unwrap(),
            r#"{"to":"c","d":"abc"}"#
        );
        let big: String = "x".repeat(MAX_PART * 2 + 5);
        let parts = to_one("c", big.clone());
        assert_eq!(parts.len(), 3);
        let mut joined = String::new();
        for (i, p) in parts.iter().enumerate() {
            let ToRelay::To { d, part, .. } = p else {
                panic!()
            };
            assert_eq!(*part, Some([i, 3]));
            joined.push_str(d);
        }
        assert_eq!(joined, big);
    }

    #[test]
    fn only_web_addresses_are_links() {
        assert_eq!(
            web_link(" https://example.com/req?x=1 ").as_deref(),
            Some("https://example.com/req?x=1")
        );
        assert!(web_link("HTTP://Example.com").is_some());
        for bad in [
            "javascript:alert(1)",
            "example.com",
            "https://",
            "https:///x",
            "https://exa mple.com",
            "https://x.com/\"onclick",
            "https://x.com/<b>",
            "data:text/html,hi",
            "",
        ] {
            assert_eq!(web_link(bad), None, "{bad}");
        }
        assert!(web_link(&format!("https://x.com/{}", "a".repeat(600))).is_none());
    }

    #[test]
    fn names_are_cleaned_for_the_tv() {
        assert_eq!(clean_name("  Sam   the\tMan "), "Sam the Man");
        assert_eq!(clean_name("Sam\u{202E}namreH"), "SamnamreH");
        assert_eq!(clean_name("a\u{200B}b\u{FEFF}c"), "abc");
        assert_eq!(clean_name("bell\u{7}\nnew"), "bell new");
        assert_eq!(clean_name("\u{200B}\u{200B}"), "");
        assert_eq!(clean_name("Zoë 🎤"), "Zoë 🎤");
        assert_eq!(clean_name(&"x".repeat(99)).chars().count(), MAX_NAME_CHARS);
    }
}
