//! The singer rotation: singers, their song queues, and who sings next.
//!
//! Pure logic - no egui, no files, no clock (time is a counter that ticks
//! on every change, so tests are exact). The operator screen, guests'
//! phones (`phones.rs`) and the saved show all go through the methods on [`Show`].
//!
//! Styles ([`Style`]):
//! - **Round robin with fair-play entry** (default): a fixed cycle, one
//!   song per turn. A new singer goes right after the current song instead
//!   of waiting a lap; several newcomers interleave with the regulars (new,
//!   regular, new, regular...), so a crowd arriving can't stall everyone
//!   who's already waiting. Example: cycle A B C D, A singing, E and F
//!   join -> next up E, B, F, C, D, then A.
//! - **Round robin**: newcomers join at the end (or right after the
//!   current singer - an option).
//! - **Fair play**: whoever has sung least tonight; ties go to whoever has
//!   waited longest.
//! - **First come, first served**: songs in the order they were added.
//! - **Manual**: nothing is automatic - the operator picks each song.
//!
//! In every style: singers who are away or have nothing queued are
//! skipped and keep their place; "bump to next" puts a song up next.
//!
//! A singer enters the cycle when they queue their first song, not when
//! their name is added - someone who takes ten minutes to pick a song
//! shouldn't find their newcomer slot already gone by.

use super::keyshift::Adjust;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub type SingerId = u32;
pub type EntryId = u64;

/// Longest singer name, in characters.
pub const MAX_NAME_CHARS: usize = 40;

/// A song as the show remembers it: enough to show and find it even if the
/// library changes during the night.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongRef {
    /// The library's id for it (`library::FoundSong::id`).
    pub id: PathBuf,
    pub number: u32,
    pub artist: String,
    pub title: String,
}

/// One queued song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: EntryId,
    pub song: SongRef,
    /// A second singer for a duet ([`Show::set_duet`]). It's still the
    /// owner's song and turn; a partner on a break is left out
    /// ([`Show::partner`]).
    #[serde(default)]
    pub duet_with: Option<SingerId>,
    /// When it was queued (show clock).
    pub added: u64,
    /// The singer's note for the KJ ("key down 2"), from their phone.
    /// Added in 0.4.4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Since when its singer has been waiting to sing it, in seconds since
    /// 1970: from when it was queued, their last song ended or they came
    /// back from a break, whichever is last. 0: not known (see
    /// [`Show::stamp`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    waiting_since: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Singer {
    pub id: SingerId,
    pub name: String,
    pub queue: Vec<Entry>,
    /// Stays in the rotation but is skipped until back.
    #[serde(default)]
    pub away: bool,
    /// Turns taken tonight.
    #[serde(default)]
    pub sung: u32,
    /// When their last turn started (show clock).
    #[serde(default)]
    pub last_turn: Option<u64>,
    /// When they were added (show clock).
    pub joined: u64,
    /// The key and tempo they sing songs in, where not the original.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjusts: Vec<SongAdjust>,
    /// Something to celebrate on their "Up next" screen (the host's
    /// choice, for tonight). Added in 0.5.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub celebrate: Option<Celebrate>,
}

/// What the singer screen celebrates when someone's up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Celebrate {
    /// Every turn tonight.
    Birthday,
    /// Their first turn only.
    FirstTime,
}

/// A singer's key and tempo for one song.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongAdjust {
    /// The library's id for the song.
    pub song: PathBuf,
    pub adjust: Adjust,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    #[default]
    RoundRobinFairEntry,
    RoundRobin,
    FairPlay,
    FirstCome,
    Manual,
}

impl Style {
    pub const ALL: [Style; 5] = [
        Style::RoundRobinFairEntry,
        Style::RoundRobin,
        Style::FairPlay,
        Style::FirstCome,
        Style::Manual,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Style::RoundRobinFairEntry => "Round robin, newcomers up next",
            Style::RoundRobin => "Round robin",
            Style::FairPlay => "Fair play (fewest songs first)",
            Style::FirstCome => "First come, first served",
            Style::Manual => "Manual",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Style::RoundRobinFairEntry => {
                "Everyone takes turns in a fixed order. A new singer goes right after the \
                 current song instead of waiting a whole lap; several newcomers take turns \
                 with the regulars."
            }
            Style::RoundRobin => "Everyone takes turns in a fixed order. New singers join the end.",
            Style::FairPlay => {
                "Whoever has sung the fewest songs tonight goes next; ties go to whoever has \
                 waited longest."
            }
            Style::FirstCome => "Songs play in the order they were added, whoever added them.",
            Style::Manual => "Nothing is automatic: you pick every song with \"Play next\".",
        }
    }

    /// Styles that use the singer cycle.
    fn is_cycle(self) -> bool {
        matches!(self, Style::RoundRobinFairEntry | Style::RoundRobin)
    }
}

/// Where a newcomer goes in the default style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewcomerSlot {
    /// Right after the current song.
    #[default]
    Next,
    /// After one more regular.
    AfterOne,
}

/// Where a new singer goes in plain round robin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinAt {
    #[default]
    End,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    #[serde(default)]
    pub newcomer_slot: NewcomerSlot,
    #[serde(default)]
    pub join_at: JoinAt,
    /// 1, or 2 for two songs in a row per turn (round robin styles).
    #[serde(default = "one")]
    pub songs_per_turn: u8,
    /// Most songs one singer can have queued (`None` = no limit). The
    /// operator can always go over it.
    #[serde(default)]
    pub max_queued: Option<u32>,
    /// Start the next song by itself after this many seconds of "Up next"
    /// (`None` = wait for the operator). On for a new night; a night saved
    /// before 0.3.6 keeps what it had.
    #[serde(default)]
    pub auto_advance_secs: Option<u32>,
    /// The delay auto-advance uses when it's turned on, kept while it's
    /// off so the quick on/off switch doesn't forget it.
    #[serde(default = "default_delay")]
    pub auto_advance_delay: u32,
    /// With auto-advance on, how long the singer screen shows who's up
    /// (their name and song, counting down) between one song ending and
    /// the next starting, when someone is already up (0: straight on).
    /// The countdown above is for the first singer of the night, or the
    /// first after a break with nobody up. Added in 0.4.0, in place of
    /// 0.3.9's `gap_secs` (0 by default, which skipped the singer's
    /// introduction): a night saved by 0.3.9 gets the new default.
    #[serde(default = "default_intro")]
    pub intro_secs: u32,
    /// Warn when a song was already sung tonight.
    #[serde(default = "yes")]
    pub warn_repeats: bool,
    /// A duet counts as a song for both singers (fair play).
    #[serde(default)]
    pub duet_counts_for_both: bool,
    /// About how long until each singer is up, in the host's singer list.
    /// Added in 0.4.9.
    #[serde(default = "yes")]
    pub show_waits: bool,
}

fn one() -> u8 {
    1
}
/// Seconds of "Up next" before auto-advance starts the song.
pub const DEFAULT_AUTO_ADVANCE_SECS: u32 = 30;
fn default_delay() -> u32 {
    DEFAULT_AUTO_ADVANCE_SECS
}
/// Seconds the singer screen shows who's up between two songs.
pub const DEFAULT_INTRO_SECS: u32 = 5;
fn default_intro() -> u32 {
    DEFAULT_INTRO_SECS
}
fn yes() -> bool {
    true
}

impl Default for Options {
    fn default() -> Self {
        Options {
            newcomer_slot: NewcomerSlot::Next,
            join_at: JoinAt::End,
            songs_per_turn: 1,
            max_queued: None,
            auto_advance_secs: Some(DEFAULT_AUTO_ADVANCE_SECS),
            auto_advance_delay: DEFAULT_AUTO_ADVANCE_SECS,
            intro_secs: DEFAULT_INTRO_SECS,
            warn_repeats: true,
            show_waits: true,
            duet_counts_for_both: false,
        }
    }
}

/// Someone who sang a song: their name is kept in case they leave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    pub id: SingerId,
    pub name: String,
}

/// A song that was played (or started) tonight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    pub singer: SingerId,
    /// As shown: both names for a duet.
    pub singer_name: String,
    pub song: SongRef,
    pub started: u64,
    /// Played to the end (or the operator moved on normally), as opposed
    /// to skipped.
    pub completed: bool,
    /// The singer, or both. Added in 0.4.8, like all below.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub who: Vec<Who>,
    /// When it started and ended, in seconds since 1970 (0: not known).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ended: u64,
    /// How many seconds they waited for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waited: Option<u32>,
    /// The crowd's cheers for it, in `Reaction::ALL`'s order.
    #[serde(default)]
    pub cheers: [u32; 5],
    /// The key and tempo it was sung in. Added in 0.5.3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjust: Option<Adjust>,
}

/// Who sings what, upcoming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub singer: SingerId,
    pub entry: EntryId,
}

/// The song being sung now. Keeps what's needed to undo starting it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Current {
    pub singer: SingerId,
    pub entry: Entry,
    /// Who's singing it with them: the entry's partner, unless they were
    /// on a break when it started.
    #[serde(default)]
    pub partner: Option<SingerId>,
    pub started: u64,
    /// In seconds since 1970 (0: not known).
    #[serde(default)]
    at: u64,
    prev_last_turn: Option<u64>,
    prev_after: Option<SingerId>,
    prev_turn_left: Option<(SingerId, u8)>,
    duet_counted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShowError {
    EmptyName,
    NameTaken(SingerId),
    NoSuchSinger,
    NoSuchEntry,
    /// The singer already has this many songs queued (`Options::max_queued`).
    QueueFull(u32),
}

impl std::fmt::Display for ShowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShowError::EmptyName => write!(f, "Type a name first."),
            ShowError::NameTaken(_) => write!(f, "There's already a singer with that name."),
            ShowError::NoSuchSinger => write!(f, "That singer isn't in the show any more."),
            ShowError::NoSuchEntry => write!(f, "That song isn't queued any more."),
            ShowError::QueueFull(n) => write!(f, "They already have {n} songs queued (the limit)."),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Show {
    #[serde(default)]
    pub style: Style,
    #[serde(default)]
    pub options: Options,
    /// Everyone, in the order they were added.
    #[serde(default)]
    singers: Vec<Singer>,
    /// The rotation order (round robin styles). A singer is added when they
    /// first queue a song.
    #[serde(default)]
    cycle: Vec<SingerId>,
    /// The singer who took the last turn: the cycle continues after them.
    #[serde(default)]
    after: Option<SingerId>,
    #[serde(default)]
    current: Option<Current>,
    /// The operator's "play next" pick (styles without a cycle).
    #[serde(default)]
    picked: Option<EntryId>,
    /// (singer, songs left in their turn) when `songs_per_turn` is 2.
    #[serde(default)]
    turn_left: Option<(SingerId, u8)>,
    #[serde(default)]
    history: Vec<Played>,
    #[serde(default)]
    next_singer_id: SingerId,
    #[serde(default)]
    next_entry_id: EntryId,
    #[serde(default)]
    clock: u64,
}

/// Names show on the TV: no control or invisible characters, spaces
/// collapsed, at most [`MAX_NAME_CHARS`] (the same cleaning as names typed
/// on phones).
fn clean_name(name: &str) -> String {
    super::protocol::clean_name(name)
}

impl Show {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    // ---- reading ----------------------------------------------------------

    pub fn singers(&self) -> &[Singer] {
        &self.singers
    }

    pub fn singer(&self, id: SingerId) -> Option<&Singer> {
        self.singers.iter().find(|s| s.id == id)
    }

    fn singer_mut(&mut self, id: SingerId) -> Option<&mut Singer> {
        self.singers.iter_mut().find(|s| s.id == id)
    }

    /// The singer with this name (case and spacing ignored).
    pub fn singer_named(&self, name: &str) -> Option<SingerId> {
        let name = clean_name(name).to_lowercase();
        self.singers
            .iter()
            .find(|s| s.name.to_lowercase() == name)
            .map(|s| s.id)
    }

    pub fn current(&self) -> Option<&Current> {
        self.current.as_ref()
    }

    /// Who will sing this queued song with its singer: its duet partner,
    /// unless they're on a break (the song then goes ahead without them).
    pub fn partner(&self, e: &Entry) -> Option<SingerId> {
        let p = self.singer(e.duet_with?)?;
        (!p.away).then_some(p.id)
    }

    /// "Ann", or "Ann & Bo" for a duet.
    pub fn names(&self, singer: SingerId, partner: Option<SingerId>) -> String {
        [Some(singer), partner]
            .into_iter()
            .flatten()
            .filter_map(|id| self.singer(id).map(|s| s.name.as_str()))
            .collect::<Vec<_>>()
            .join(" & ")
    }

    /// Who sings an upcoming turn (see [`Self::names`]).
    pub fn turn_names(&self, t: &Turn) -> String {
        self.names(t.singer, self.entry(t.entry).and_then(|e| self.partner(e)))
    }

    /// Who is singing now (see [`Self::names`]); empty if nobody is.
    pub fn current_names(&self) -> String {
        self.current
            .as_ref()
            .map(|c| self.names(c.singer, c.partner))
            .unwrap_or_default()
    }

    /// Sets (or, `None`, clears) who sings a queued song with its singer.
    pub fn set_duet(&mut self, entry: EntryId, with: Option<SingerId>) -> Result<(), ShowError> {
        let (owner, i) = self.find_entry(entry).ok_or(ShowError::NoSuchEntry)?;
        if with.is_some_and(|w| w == owner || self.singer(w).is_none()) {
            return Err(ShowError::NoSuchSinger);
        }
        self.singer_mut(owner).expect("found").queue[i].duet_with = with;
        self.tick();
        Ok(())
    }

    /// Duets with `from` become duets with `to` (the same person, under
    /// another singer).
    pub fn move_duets(&mut self, from: SingerId, to: SingerId) {
        for s in &mut self.singers {
            let owner = s.id;
            for e in &mut s.queue {
                if e.duet_with == Some(from) {
                    e.duet_with = Some(to).filter(|&t| t != owner);
                }
            }
        }
    }

    /// Sets (or, `None`, clears) the note on a queued song.
    pub fn set_note(&mut self, entry: EntryId, note: Option<String>) -> Result<(), ShowError> {
        for s in &mut self.singers {
            if let Some(e) = s.queue.iter_mut().find(|e| e.id == entry) {
                e.note = note.filter(|n| !n.is_empty());
                return Ok(());
            }
        }
        Err(ShowError::NoSuchEntry)
    }

    /// Notes the real time (seconds since 1970) of what has just happened:
    /// songs queued, started and ended since the last call. Everything else
    /// here runs on the show clock; this is for the recap. Call it often.
    /// It changes nothing when nothing has happened.
    pub fn stamp(&mut self, now: u64) {
        for s in self.singers.iter_mut().filter(|s| !s.away) {
            for e in s.queue.iter_mut().filter(|e| e.waiting_since == 0) {
                e.waiting_since = now;
            }
        }
        if let Some(c) = self.current.as_mut().filter(|c| c.at == 0) {
            c.at = now;
        }
        if let Some(p) = self.history.last_mut() {
            if p.at > 0 && p.ended == 0 {
                p.ended = now;
            }
        }
    }

    /// A singer's wait for their songs starts over (with the next
    /// [`Self::stamp`]).
    fn restart_wait(&mut self, id: SingerId) {
        if let Some(s) = self.singer_mut(id) {
            for e in &mut s.queue {
                e.waiting_since = 0;
            }
        }
    }

    /// The crowd's cheers for the song that `started` then, once it's in
    /// the history (they can still come in for a few seconds after it).
    pub fn set_cheers(&mut self, started: u64, cheers: [u32; 5]) {
        let mut recent = self.history.iter_mut().rev();
        if let Some(p) = recent.find(|p| p.started == started) {
            p.cheers = cheers;
        }
    }

    /// Goes up with every change to singers, queues or history.
    pub fn clock(&self) -> u64 {
        self.clock
    }

    pub fn history(&self) -> &[Played] {
        &self.history
    }

    /// Singers in rotation order: the cycle starting after the last turn,
    /// then anyone not in it yet (no song queued) in the order they came.
    pub fn rotation_order(&self) -> Vec<SingerId> {
        let mut order = if self.style.is_cycle() {
            self.cycle_from_after()
        } else {
            Vec::new()
        };
        for s in &self.singers {
            if !order.contains(&s.id) {
                order.push(s.id);
            }
        }
        order
    }

    /// Finds a queued song: (singer, its index in their queue).
    pub fn find_entry(&self, entry: EntryId) -> Option<(SingerId, usize)> {
        self.singers.iter().find_map(|s| {
            s.queue
                .iter()
                .position(|e| e.id == entry)
                .map(|i| (s.id, i))
        })
    }

    pub fn entry(&self, entry: EntryId) -> Option<&Entry> {
        let (s, i) = self.find_entry(entry)?;
        self.singer(s).map(|s| &s.queue[i])
    }

    /// Was this song already sung (or started) tonight?
    pub fn sung_tonight(&self, song: &SongRef) -> bool {
        self.history.iter().any(|p| p.song.id == song.id)
            || self
                .current
                .as_ref()
                .is_some_and(|c| c.entry.song.id == song.id)
    }

    #[cfg(test)]
    fn eligible(&self, s: &Singer) -> bool {
        !s.away && !s.queue.is_empty()
    }

    /// The cycle in turn order: starting after `after`, ending with it.
    fn cycle_from_after(&self) -> Vec<SingerId> {
        let start = self
            .after
            .and_then(|a| self.cycle.iter().position(|&x| x == a))
            .map(|i| i + 1)
            .unwrap_or(0);
        let mut v = self.cycle[start..].to_vec();
        v.extend_from_slice(&self.cycle[..start]);
        v
    }

    /// A singer who hasn't sung tonight (and isn't singing now).
    fn is_newcomer(&self, id: SingerId) -> bool {
        self.singer(id).is_some_and(|s| s.sung == 0)
    }

    /// The upcoming turns, in order, as far as can be told now: a full lap
    /// for the round robin styles, every queued song otherwise.
    pub fn upcoming(&self) -> Vec<Turn> {
        let mut used: Vec<EntryId> = Vec::new();
        let mut out = Vec::new();
        // The operator's pick goes first, in any style.
        if let Some(e) = self.picked {
            if let Some((s, _)) = self.find_entry(e) {
                if self.singer(s).is_some_and(|s| !s.away) {
                    out.push(Turn {
                        singer: s,
                        entry: e,
                    });
                    used.push(e);
                }
            }
        }
        let next_unused = |s: &Singer, used: &[EntryId]| {
            s.queue.iter().find(|e| !used.contains(&e.id)).map(|e| e.id)
        };
        match self.style {
            Style::RoundRobinFairEntry | Style::RoundRobin => {
                // Second song of a two-song turn.
                if let Some((sid, left)) = self.turn_left {
                    if left > 0 {
                        if let Some(s) = self.singer(sid).filter(|s| !s.away) {
                            if let Some(e) = next_unused(s, &used) {
                                out.push(Turn {
                                    singer: sid,
                                    entry: e,
                                });
                                used.push(e);
                            }
                        }
                    }
                }
                let per_turn = self.options.songs_per_turn.clamp(1, 2);
                for sid in self.cycle_from_after() {
                    let Some(s) = self.singer(sid) else { continue };
                    if s.away {
                        continue;
                    }
                    for _ in 0..per_turn {
                        if let Some(e) = next_unused(s, &used) {
                            out.push(Turn {
                                singer: sid,
                                entry: e,
                            });
                            used.push(e);
                        }
                    }
                }
            }
            Style::FairPlay => {
                // Simulate: each step, the eligible singer with the fewest
                // songs, then the longest wait, then who came first.
                let mut sim: Vec<(SingerId, u32, u64, u64)> = self
                    .singers
                    .iter()
                    .filter(|s| !s.away)
                    .map(|s| (s.id, s.sung, s.last_turn.unwrap_or(0), s.joined))
                    .collect();
                // Count the pick (already placed first) as a turn.
                if let Some(t) = out.first() {
                    if let Some(x) = sim.iter_mut().find(|x| x.0 == t.singer) {
                        x.1 += 1;
                        x.2 = u64::MAX;
                    }
                }
                let mut fake_clock = u64::MAX / 2;
                loop {
                    let best = sim
                        .iter_mut()
                        .filter(|x| {
                            self.singer(x.0)
                                .is_some_and(|s| next_unused(s, &used).is_some())
                        })
                        .min_by_key(|x| (x.1, x.2, x.3));
                    let Some(best) = best else { break };
                    let s = self.singer(best.0).expect("filtered above");
                    let e = next_unused(s, &used).expect("filtered above");
                    out.push(Turn {
                        singer: best.0,
                        entry: e,
                    });
                    used.push(e);
                    best.1 += 1;
                    fake_clock += 1;
                    best.2 = fake_clock;
                }
            }
            Style::FirstCome | Style::Manual => {
                let mut all: Vec<(&Entry, SingerId)> = self
                    .singers
                    .iter()
                    .filter(|s| !s.away)
                    .flat_map(|s| s.queue.iter().map(move |e| (e, s.id)))
                    .filter(|(e, _)| !used.contains(&e.id))
                    .collect();
                all.sort_by_key(|(e, _)| e.added);
                out.extend(all.into_iter().map(|(e, s)| Turn {
                    singer: s,
                    entry: e.id,
                }));
            }
        }
        out
    }

    /// Every queued song in the order it should come up: [`Show::upcoming`]
    /// (the next round), then, in round-robin styles, further rounds the
    /// same way round until everyone's songs are placed. Away singers'
    /// songs aren't in it. For the phones' Line-up.
    pub fn line_up(&self) -> Vec<Turn> {
        let mut out = self.upcoming();
        if !matches!(self.style, Style::RoundRobinFairEntry | Style::RoundRobin) {
            return out;
        }
        let per_turn = self.options.songs_per_turn.clamp(1, 2);
        let mut used: Vec<EntryId> = out.iter().map(|t| t.entry).collect();
        loop {
            let before = out.len();
            for sid in self.cycle_from_after() {
                let Some(s) = self.singer(sid).filter(|s| !s.away) else {
                    continue;
                };
                for _ in 0..per_turn {
                    if let Some(e) = s.queue.iter().find(|e| !used.contains(&e.id)) {
                        out.push(Turn {
                            singer: sid,
                            entry: e.id,
                        });
                        used.push(e.id);
                    }
                }
            }
            if out.len() == before {
                return out;
            }
        }
    }

    /// What starts when the operator presses "Start next" (`None` in
    /// Manual style until a song is picked).
    pub fn next(&self) -> Option<Turn> {
        if self.style == Style::Manual && self.picked.is_none() {
            return None;
        }
        self.upcoming().into_iter().next()
    }

    // ---- singers ----------------------------------------------------------

    /// Makes sure singers added from now on get IDs above `used`. Other
    /// saved data (guests' phones) refers to singers by ID: if this show
    /// was lost, or came back from the older backup, a new singer could
    /// otherwise get an ID some phone still points to, and that phone
    /// would control someone else's songs.
    pub fn reserve_singer_ids(&mut self, used: SingerId) {
        self.next_singer_id = self.next_singer_id.max(used);
    }

    pub fn add_singer(&mut self, name: &str) -> Result<SingerId, ShowError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(ShowError::EmptyName);
        }
        if let Some(id) = self.singer_named(&name) {
            return Err(ShowError::NameTaken(id));
        }
        let joined = self.tick();
        self.next_singer_id += 1;
        let id = self.next_singer_id;
        self.singers.push(Singer {
            id,
            name,
            queue: Vec::new(),
            away: false,
            sung: 0,
            last_turn: None,
            joined,
            adjusts: Vec::new(),
            celebrate: None,
        });
        Ok(id)
    }

    /// The singer with this name, added if there isn't one.
    pub fn singer_or_add(&mut self, name: &str) -> Result<SingerId, ShowError> {
        match self.add_singer(name) {
            Err(ShowError::NameTaken(id)) => Ok(id),
            other => other,
        }
    }

    pub fn rename_singer(&mut self, id: SingerId, name: &str) -> Result<(), ShowError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(ShowError::EmptyName);
        }
        if let Some(other) = self.singer_named(&name).filter(|&o| o != id) {
            return Err(ShowError::NameTaken(other));
        }
        self.singer_mut(id).ok_or(ShowError::NoSuchSinger)?.name = name;
        self.tick();
        Ok(())
    }

    /// Removes a singer and their queue. If they're singing now, the song
    /// carries on.
    pub fn remove_singer(&mut self, id: SingerId) -> Result<(), ShowError> {
        let idx = self
            .singers
            .iter()
            .position(|s| s.id == id)
            .ok_or(ShowError::NoSuchSinger)?;
        if let Some(pos) = self.cycle.iter().position(|&x| x == id) {
            if self.after == Some(id) {
                // Keep the same person next: continue after whoever was
                // before them.
                self.after = if self.cycle.len() > 1 {
                    Some(self.cycle[(pos + self.cycle.len() - 1) % self.cycle.len()])
                } else {
                    None
                };
            }
            self.cycle.remove(pos);
        }
        let removed = self.singers.remove(idx);
        if self
            .picked
            .is_some_and(|e| removed.queue.iter().any(|q| q.id == e))
        {
            self.picked = None;
        }
        if self.turn_left.is_some_and(|(s, _)| s == id) {
            self.turn_left = None;
        }
        for s in &mut self.singers {
            for e in &mut s.queue {
                if e.duet_with == Some(id) {
                    e.duet_with = None;
                }
            }
        }
        self.tick();
        Ok(())
    }

    /// The key and tempo `singer` sings `song` in (the original if they
    /// never changed it).
    pub fn adjust_for(&self, singer: SingerId, song: &Path) -> Adjust {
        self.singer(singer)
            .and_then(|s| s.adjusts.iter().find(|a| a.song == song))
            .map(|a| a.adjust)
            .unwrap_or_default()
    }

    /// Songs sung before 0.5.3 didn't note their key and tempo: the ones
    /// remembered for their singers.
    pub fn fill_in_adjusts(&mut self) {
        for i in 0..self.history.len() {
            let p = &self.history[i];
            if p.adjust.is_none() {
                self.history[i].adjust = Some(self.adjust_for(p.singer, &p.song.id));
            }
        }
    }

    /// Remembers the key and tempo `singer` sings `song` in, for the rest
    /// of the night (and the next time the show is reopened).
    pub fn set_adjust(&mut self, singer: SingerId, song: &Path, adjust: Adjust) {
        let Some(s) = self.singer_mut(singer) else {
            return;
        };
        s.adjusts.retain(|a| a.song != song);
        if !adjust.is_none() {
            s.adjusts.push(SongAdjust {
                song: song.to_path_buf(),
                adjust,
            });
        }
    }

    pub fn set_away(&mut self, id: SingerId, away: bool) -> Result<(), ShowError> {
        self.singer_mut(id).ok_or(ShowError::NoSuchSinger)?.away = away;
        self.restart_wait(id);
        self.tick();
        Ok(())
    }

    /// Marks a singer's birthday or first time, or clears it. Doesn't
    /// change their place.
    pub fn set_celebrate(
        &mut self,
        id: SingerId,
        celebrate: Option<Celebrate>,
    ) -> Result<(), ShowError> {
        self.singer_mut(id)
            .ok_or(ShowError::NoSuchSinger)?
            .celebrate = celebrate;
        self.tick();
        Ok(())
    }

    /// Moves a singer to position `to` in the rotation as shown by
    /// [`Self::rotation_order`] (0 = next up).
    pub fn move_singer(&mut self, id: SingerId, to: usize) -> Result<(), ShowError> {
        if !self.cycle.contains(&id) {
            return Err(ShowError::NoSuchSinger);
        }
        let mut order = self.cycle_from_after();
        // The singer who just sang stays last (the cycle continues after
        // them) unless they're the one being moved.
        let anchor = self.after.filter(|&a| a != id && order.last() == Some(&a));
        if anchor.is_some() {
            order.pop();
        }
        order.retain(|&x| x != id);
        order.insert(to.min(order.len()), id);
        if let Some(a) = anchor {
            order.push(a);
        } else if self.after == Some(id) {
            // Moving the last singer: continue from whoever is now before
            // the first in line.
            self.after = order
                .last()
                .copied()
                .filter(|&x| x != order[0])
                .or(self.after);
        }
        self.cycle = order;
        if self.after.is_some_and(|a| !self.cycle.contains(&a)) {
            self.after = None;
        }
        self.tick();
        Ok(())
    }

    // ---- songs ------------------------------------------------------------

    /// Queues a song for a singer. `force` goes over the per-singer limit.
    pub fn queue_song(
        &mut self,
        singer: SingerId,
        song: SongRef,
        duet_with: Option<SingerId>,
        force: bool,
    ) -> Result<EntryId, ShowError> {
        let limit = self.options.max_queued;
        let s = self.singer(singer).ok_or(ShowError::NoSuchSinger)?;
        if let Some(max) = limit {
            if !force && s.queue.len() as u32 >= max {
                return Err(ShowError::QueueFull(max));
            }
        }
        let duet_with = duet_with.filter(|&d| d != singer && self.singer(d).is_some());
        let added = self.tick();
        self.next_entry_id += 1;
        let id = self.next_entry_id;
        self.singer_mut(singer)
            .expect("checked above")
            .queue
            .push(Entry {
                id,
                song,
                duet_with,
                added,
                note: None,
                waiting_since: 0,
            });
        if !self.cycle.contains(&singer) {
            self.place_in_cycle(singer);
        }
        Ok(id)
    }

    pub fn remove_entry(&mut self, entry: EntryId) -> Result<Entry, ShowError> {
        let (sid, i) = self.find_entry(entry).ok_or(ShowError::NoSuchEntry)?;
        if self.picked == Some(entry) {
            self.picked = None;
        }
        self.tick();
        Ok(self.singer_mut(sid).expect("found").queue.remove(i))
    }

    /// Moves a song within its singer's queue.
    pub fn move_entry(&mut self, entry: EntryId, to: usize) -> Result<(), ShowError> {
        let (sid, i) = self.find_entry(entry).ok_or(ShowError::NoSuchEntry)?;
        let q = &mut self.singer_mut(sid).expect("found").queue;
        let e = q.remove(i);
        q.insert(to.min(q.len()), e);
        self.tick();
        Ok(())
    }

    /// Hands a queued song to another singer (e.g. queued under the wrong
    /// name).
    pub fn reassign_entry(&mut self, entry: EntryId, to: SingerId) -> Result<(), ShowError> {
        self.singer(to).ok_or(ShowError::NoSuchSinger)?;
        let (sid, i) = self.find_entry(entry).ok_or(ShowError::NoSuchEntry)?;
        if sid == to {
            return Ok(());
        }
        let mut e = self.singer_mut(sid).expect("found").queue.remove(i);
        if e.duet_with == Some(to) {
            e.duet_with = None;
        }
        self.singer_mut(to).expect("checked").queue.push(e);
        if !self.cycle.contains(&to) {
            self.place_in_cycle(to);
        }
        self.tick();
        Ok(())
    }

    /// "Play next": this song starts next. In the round robin styles the
    /// singer moves up to next in the rotation and it carries on from
    /// them; otherwise just this song jumps the line.
    pub fn play_next(&mut self, entry: EntryId) -> Result<(), ShowError> {
        let (sid, _) = self.find_entry(entry).ok_or(ShowError::NoSuchEntry)?;
        self.move_entry(entry, 0)?;
        if self.style.is_cycle() {
            if self.turn_left.is_some_and(|(s, _)| s != sid) {
                self.turn_left = None;
            }
            self.move_singer(sid, 0)?;
            self.picked = None;
        } else {
            self.picked = Some(entry);
        }
        if let Some(s) = self.singer_mut(sid) {
            s.away = false;
        }
        Ok(())
    }

    /// Puts a singer who just queued their first song into the cycle.
    fn place_in_cycle(&mut self, id: SingerId) {
        let order = self.cycle_from_after();
        // Turn order without the singer who just sang (they're last).
        let ahead: Vec<SingerId> = order
            .iter()
            .copied()
            .filter(|&x| Some(x) != self.after)
            .collect();
        let k = match self.style {
            Style::RoundRobinFairEntry if self.is_newcomer(id) => self.fair_entry_offset(&ahead),
            Style::RoundRobin if self.options.join_at == JoinAt::Next => 0,
            _ => ahead.len(),
        };
        // Insert before ahead[k].
        let at = match ahead.get(k) {
            Some(x) => self.cycle.iter().position(|c| c == x).expect("in cycle"),
            // Last in the lap: just before the singer who sang last, so the
            // cycle still continues after them.
            None => self
                .after
                .and_then(|a| self.cycle.iter().position(|&c| c == a))
                .unwrap_or(self.cycle.len()),
        };
        self.cycle.insert(at, id);
    }

    /// How many upcoming singers a newcomer goes after: past each newcomer
    /// still waiting for their first song, plus one regular per such
    /// newcomer (so it goes new, regular, new, regular).
    fn fair_entry_offset(&self, ahead: &[SingerId]) -> usize {
        let mut pos = 0;
        let mut regulars_to_skip =
            usize::from(self.options.newcomer_slot == NewcomerSlot::AfterOne);
        while pos < ahead.len() {
            if self.is_newcomer(ahead[pos]) {
                pos += 1;
                regulars_to_skip = 1;
            } else if regulars_to_skip > 0 {
                pos += 1;
                regulars_to_skip -= 1;
            } else {
                break;
            }
        }
        pos
    }

    // ---- playing ----------------------------------------------------------

    /// Starts the next turn: takes the song off the singer's queue and
    /// makes it current. Returns it, or `None` if nothing's up.
    pub fn start_next(&mut self) -> Option<&Current> {
        let turn = self.next()?;
        self.start(turn)
    }

    /// Starts a specific queued song now (the operator's choice).
    pub fn start_entry(&mut self, entry: EntryId) -> Option<&Current> {
        let (singer, _) = self.find_entry(entry)?;
        self.start(Turn { singer, entry })
    }

    fn start(&mut self, turn: Turn) -> Option<&Current> {
        let (sid, i) = self.find_entry(turn.entry)?;
        let partner = self.entry(turn.entry).and_then(|e| self.partner(e));
        let now = self.tick();
        let prev_after = self.after;
        let prev_turn_left = self.turn_left;
        let s = self.singer_mut(sid)?;
        let entry = s.queue.remove(i);
        let prev_last_turn = s.last_turn;
        // The second song of a two-song turn doesn't count as another turn.
        let continuing = prev_turn_left.is_some_and(|(t, left)| t == sid && left > 0);
        if !continuing {
            s.sung += 1;
        }
        s.last_turn = Some(now);
        s.away = false;
        let mut duet_counted = false;
        if self.options.duet_counts_for_both && !continuing {
            if let Some(d) = partner.and_then(|d| self.singer_mut(d)) {
                d.sung += 1;
                duet_counted = true;
            }
        }
        if self.picked == Some(entry.id) {
            self.picked = None;
        }
        if self.style.is_cycle() {
            if !self.cycle.contains(&sid) {
                self.place_in_cycle(sid);
            }
            self.after = Some(sid);
        }
        self.turn_left = if self.options.songs_per_turn >= 2 && !continuing {
            Some((sid, self.options.songs_per_turn.clamp(1, 2) - 1))
        } else {
            None
        };
        self.current = Some(Current {
            singer: sid,
            entry,
            partner,
            started: now,
            at: 0,
            prev_last_turn,
            prev_after,
            prev_turn_left,
            duet_counted,
        });
        self.current.as_ref()
    }

    /// The current song ended (`completed`) or was skipped: it goes into
    /// tonight's history.
    pub fn finish_current(&mut self, completed: bool) -> Option<Played> {
        let c = self.current.take()?;
        let adjust = self.adjust_for(c.singer, &c.entry.song.id);
        let played = Played {
            singer: c.singer,
            singer_name: self.names(c.singer, c.partner),
            song: c.entry.song,
            started: c.started,
            completed,
            who: [Some(c.singer), c.partner]
                .into_iter()
                .flatten()
                .filter_map(|id| self.singer(id))
                .map(|s| Who {
                    id: s.id,
                    name: s.name.clone(),
                })
                .collect(),
            at: c.at,
            ended: 0,
            waited: (c.at > 0 && c.entry.waiting_since > 0)
                .then(|| c.at.saturating_sub(c.entry.waiting_since) as u32),
            cheers: [0; 5],
            adjust: Some(adjust),
        };
        // Their next songs' waits start now.
        for id in [Some(c.singer), c.partner].into_iter().flatten() {
            self.restart_wait(id);
        }
        self.history.push(played.clone());
        self.tick();
        Some(played)
    }

    /// Undoes starting the current song (wrong song, wrong singer, file
    /// won't play): it goes back to the front of their queue and the
    /// rotation is as it was.
    pub fn cancel_current(&mut self) -> bool {
        let Some(c) = self.current.take() else {
            return false;
        };
        let continuing = c
            .prev_turn_left
            .is_some_and(|(t, left)| t == c.singer && left > 0);
        if let Some(d) = c
            .partner
            .filter(|_| c.duet_counted)
            .and_then(|d| self.singer_mut(d))
        {
            d.sung = d.sung.saturating_sub(1);
        }
        match self.singer_mut(c.singer) {
            Some(s) => {
                if !continuing {
                    s.sung = s.sung.saturating_sub(1);
                }
                s.last_turn = c.prev_last_turn;
                s.queue.insert(0, c.entry);
            }
            None => return true, // they were removed meanwhile; drop it
        }
        self.after = c.prev_after;
        self.turn_left = c.prev_turn_left;
        self.tick();
        true
    }

    /// Changes style. Everyone with songs queued is put in the cycle (in
    /// the order they came) so round robin works after switching back.
    pub fn set_style(&mut self, style: Style) {
        self.style = style;
        self.picked = None;
        let waiting: Vec<SingerId> = self
            .singers
            .iter()
            .filter(|s| !s.queue.is_empty() && !self.cycle.contains(&s.id))
            .map(|s| s.id)
            .collect();
        self.cycle.extend(waiting);
        self.tick();
    }

    /// Clears the night: singers, queues and history. Style and options
    /// stay.
    pub fn new_night(&mut self) {
        *self = Show {
            style: self.style,
            options: self.options.clone(),
            next_singer_id: self.next_singer_id,
            next_entry_id: self.next_entry_id,
            clock: self.clock + 1,
            ..Default::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: u32) -> SongRef {
        SongRef {
            id: PathBuf::from(format!("/lib/song{n}")),
            number: n,
            artist: format!("Artist {n}"),
            title: format!("Song {n}"),
        }
    }

    #[test]
    fn a_singers_key_is_remembered_per_song() {
        let (mut show, ids) = show_with(Style::RoundRobin, &["Ann", "Bob"], 2);
        let (a, b) = (ids[0], ids[1]);
        let one = song(1).id;
        let up = Adjust { key: 2, tempo: 100 };
        assert!(show.adjust_for(a, &one).is_none());
        show.set_adjust(a, &one, up);
        assert_eq!(show.adjust_for(a, &one), up);
        // Only for that singer and that song.
        assert!(show.adjust_for(b, &one).is_none());
        assert!(show.adjust_for(a, &song(2).id).is_none());
        // Changed again, then back to the original: nothing left stored.
        show.set_adjust(a, &one, Adjust { key: -1, tempo: 90 });
        assert_eq!(show.adjust_for(a, &one).key, -1);
        show.set_adjust(a, &one, Adjust::default());
        assert!(show.singer(a).unwrap().adjusts.is_empty());
        // Saved with the show.
        show.set_adjust(b, &one, up);
        let json = serde_json::to_string(&show).unwrap();
        let back: Show = serde_json::from_str(&json).unwrap();
        assert_eq!(back.adjust_for(b, &one), up);
        // An unknown singer is ignored.
        show.set_adjust(999, &one, up);
    }

    /// Adds singers with `songs` songs each; returns their ids by name.
    fn show_with(style: Style, names: &[&str], songs: u32) -> (Show, Vec<SingerId>) {
        let mut sh = Show {
            style,
            ..Default::default()
        };
        let mut ids = Vec::new();
        let mut n = 0;
        for name in names {
            let id = sh.add_singer(name).unwrap();
            for _ in 0..songs {
                n += 1;
                sh.queue_song(id, song(n), None, false).unwrap();
            }
            ids.push(id);
        }
        (sh, ids)
    }

    fn add(sh: &mut Show, name: &str, songs: u32) -> SingerId {
        let id = sh.add_singer(name).unwrap();
        for i in 0..songs {
            sh.queue_song(id, song(900 + id * 10 + i), None, false)
                .unwrap();
        }
        id
    }

    fn names(sh: &Show, turns: &[Turn]) -> Vec<String> {
        turns
            .iter()
            .map(|t| sh.singer(t.singer).unwrap().name.clone())
            .collect()
    }

    fn upcoming(sh: &Show) -> Vec<String> {
        names(sh, &sh.upcoming())
    }

    /// Plays the next song to the end; returns who sang.
    fn sing(sh: &mut Show) -> String {
        let who = sh.start_next().map(|c| c.singer).expect("someone is up");
        sh.finish_current(true);
        sh.singer(who).unwrap().name.clone()
    }

    #[test]
    fn the_line_up_goes_round_until_every_song_is_placed() {
        let (mut sh, ids) = show_with(Style::RoundRobin, &["A", "B", "C"], 2);
        add(&mut sh, "D", 3);
        assert_eq!(upcoming(&sh), ["A", "B", "C", "D"]);
        assert_eq!(
            names(&sh, &sh.line_up()),
            ["A", "B", "C", "D", "A", "B", "C", "D", "D"]
        );
        // Each song once, in each singer's own order.
        let line = sh.line_up();
        let mut seen: Vec<EntryId> = line.iter().map(|t| t.entry).collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 9);
        // Two songs a turn.
        sh.options.songs_per_turn = 2;
        assert_eq!(
            names(&sh, &sh.line_up()),
            ["A", "A", "B", "B", "C", "C", "D", "D", "D"]
        );
        // Someone on a break isn't in it.
        sh.singers.iter_mut().find(|s| s.id == ids[1]).unwrap().away = true;
        assert!(!names(&sh, &sh.line_up()).contains(&"B".to_string()));
    }

    #[test]
    fn the_plans_example_newcomers_interleave() {
        // Cycle A B C D, A is singing, then E and F join.
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C", "D"], 4);
        for _ in 0..4 {
            sing(&mut sh); // a full lap, so everyone has sung once
        }
        sh.start_next(); // A sings
        assert_eq!(sh.singer(sh.current().unwrap().singer).unwrap().name, "A");
        add(&mut sh, "E", 2);
        add(&mut sh, "F", 2);
        assert_eq!(upcoming(&sh), ["E", "B", "F", "C", "D", "A"]);
        sh.finish_current(true);
        // After their first song, newcomers keep the spot they entered at.
        let order: Vec<String> = (0..12).map(|_| sing(&mut sh)).collect();
        assert_eq!(
            order,
            ["E", "B", "F", "C", "D", "A", "E", "B", "F", "C", "D", "A"]
        );
    }

    #[test]
    fn many_newcomers_alternate_with_regulars() {
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C"], 3);
        for _ in 0..3 {
            sing(&mut sh);
        }
        sh.start_next(); // A
        for n in ["N1", "N2", "N3", "N4"] {
            add(&mut sh, n, 1);
        }
        // No regular waits more than one song per newcomer ahead of them,
        // and once regulars run out the rest go in arrival order.
        assert_eq!(upcoming(&sh), ["N1", "B", "N2", "C", "N3", "N4", "A"]);
    }

    #[test]
    fn at_the_start_of_the_night_everyone_goes_in_arrival_order() {
        let (sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C"], 1);
        assert_eq!(upcoming(&sh), ["A", "B", "C"]);
    }

    #[test]
    fn newcomers_wrap_around_the_end_of_the_cycle() {
        // The last singer of the cycle is singing; newcomers still go next
        // and interleave with the start of the next lap.
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C"], 3);
        for _ in 0..5 {
            sing(&mut sh); // A B C A B
        }
        sh.start_next(); // C sings (last in the cycle)
        add(&mut sh, "E", 1);
        add(&mut sh, "F", 1);
        assert_eq!(upcoming(&sh), ["E", "A", "F", "B", "C"]);
    }

    #[test]
    fn newcomer_after_one_more_singer_option() {
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C", "D"], 3);
        sh.options.newcomer_slot = NewcomerSlot::AfterOne;
        for _ in 0..4 {
            sing(&mut sh);
        }
        sh.start_next(); // A
        add(&mut sh, "E", 1);
        assert_eq!(upcoming(&sh), ["B", "E", "C", "D", "A"]);
        add(&mut sh, "F", 1);
        assert_eq!(upcoming(&sh), ["B", "E", "C", "F", "D", "A"]);
    }

    #[test]
    fn a_singer_enters_when_they_queue_their_first_song() {
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C", "D"], 3);
        for _ in 0..4 {
            sing(&mut sh);
        }
        let e = sh.add_singer("E").unwrap(); // added while A... nobody singing
        sing(&mut sh); // A
        sing(&mut sh); // B
        sh.start_next(); // C sings
                         // E only now picks a song: goes right after C, not where they'd
                         // have gone back when their name was added.
        sh.queue_song(e, song(500), None, false).unwrap();
        assert_eq!(upcoming(&sh), ["E", "D", "A", "B", "C"]);
    }

    #[test]
    fn away_singers_are_skipped_and_come_back_to_their_spot() {
        let (mut sh, ids) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C", "D"], 5);
        sh.set_away(ids[1], true).unwrap();
        assert_eq!(sing(&mut sh), "A");
        assert_eq!(sing(&mut sh), "C");
        sh.set_away(ids[1], false).unwrap();
        // B is back but doesn't get a catch-up turn: the lap carries on.
        assert_eq!(upcoming(&sh), ["D", "A", "B", "C"]);
    }

    #[test]
    fn empty_queues_are_skipped() {
        let (mut sh, ids) = show_with(Style::RoundRobin, &["A", "B", "C"], 1);
        sing(&mut sh); // A, now empty
        assert_eq!(upcoming(&sh), ["B", "C"]);
        sh.queue_song(ids[0], song(77), None, false).unwrap();
        assert_eq!(upcoming(&sh), ["B", "C", "A"]);
    }

    #[test]
    fn a_newcomer_leaving_before_their_first_song() {
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C", "D"], 3);
        for _ in 0..4 {
            sing(&mut sh);
        }
        sh.start_next(); // A
        let e = add(&mut sh, "E", 1);
        add(&mut sh, "F", 1);
        sh.remove_singer(e).unwrap();
        assert_eq!(upcoming(&sh), ["B", "F", "C", "D", "A"]);
        // A later newcomer slots in as if E was never there.
        add(&mut sh, "G", 1);
        assert_eq!(upcoming(&sh), ["G", "B", "F", "C", "D", "A"]);
    }

    #[test]
    fn removing_the_singer_who_just_sang_keeps_the_same_person_next() {
        let (mut sh, ids) = show_with(Style::RoundRobin, &["A", "B", "C"], 3);
        sing(&mut sh); // A
        sh.remove_singer(ids[0]).unwrap();
        assert_eq!(upcoming(&sh), ["B", "C"]);
        assert_eq!(sing(&mut sh), "B");
    }

    #[test]
    fn plain_round_robin_newcomers_join_the_end_or_go_next() {
        let (mut sh, _) = show_with(Style::RoundRobin, &["A", "B", "C"], 3);
        sh.start_next(); // A
        add(&mut sh, "E", 1);
        assert_eq!(upcoming(&sh), ["B", "C", "E", "A"]);
        sh.options.join_at = JoinAt::Next;
        add(&mut sh, "F", 1);
        assert_eq!(upcoming(&sh), ["F", "B", "C", "E", "A"]);
    }

    #[test]
    fn fair_play_fewest_songs_then_longest_wait() {
        let (mut sh, _) = show_with(Style::FairPlay, &["A", "B"], 5);
        assert_eq!(sing(&mut sh), "A");
        assert_eq!(sing(&mut sh), "B");
        add(&mut sh, "C", 3); // late: has sung 0, goes first
        assert_eq!(upcoming(&sh)[0], "C");
        assert_eq!(sing(&mut sh), "C");
        // Everyone on 1: A has waited longest.
        assert_eq!(upcoming(&sh)[..3], ["A", "B", "C"]);
    }

    #[test]
    fn first_come_first_served_is_queue_order() {
        let mut sh = Show {
            style: Style::FirstCome,
            ..Default::default()
        };
        let a = sh.add_singer("A").unwrap();
        let b = sh.add_singer("B").unwrap();
        sh.queue_song(a, song(1), None, false).unwrap();
        sh.queue_song(a, song(2), None, false).unwrap();
        sh.queue_song(b, song(3), None, false).unwrap();
        sh.queue_song(a, song(4), None, false).unwrap();
        let songs: Vec<u32> = sh
            .upcoming()
            .iter()
            .map(|t| sh.entry(t.entry).unwrap().song.number)
            .collect();
        assert_eq!(songs, [1, 2, 3, 4]);
    }

    #[test]
    fn manual_waits_for_the_operator() {
        let (mut sh, _) = show_with(Style::Manual, &["A", "B"], 2);
        assert!(sh.next().is_none());
        assert!(sh.start_next().is_none());
        let e = sh.upcoming()[3].entry;
        sh.play_next(e).unwrap();
        assert_eq!(sh.next().unwrap().entry, e);
        assert_eq!(sh.start_next().unwrap().entry.id, e);
        assert!(sh.next().is_none(), "and waits again");
    }

    #[test]
    fn two_songs_per_turn() {
        let (mut sh, _) = show_with(Style::RoundRobin, &["A", "B"], 3);
        sh.options.songs_per_turn = 2;
        assert_eq!(upcoming(&sh), ["A", "A", "B", "B"]);
        let order: Vec<String> = (0..4).map(|_| sing(&mut sh)).collect();
        assert_eq!(order, ["A", "A", "B", "B"]);
        assert_eq!(sh.singer(1).unwrap().sung, 1, "two songs, one turn");
        assert_eq!(upcoming(&sh), ["A", "B"]);
    }

    #[test]
    fn queue_limit_with_operator_override() {
        let (mut sh, ids) = show_with(Style::RoundRobin, &["A"], 2);
        sh.options.max_queued = Some(2);
        assert_eq!(
            sh.queue_song(ids[0], song(50), None, false),
            Err(ShowError::QueueFull(2))
        );
        assert!(sh.queue_song(ids[0], song(50), None, true).is_ok());
    }

    #[test]
    fn play_next_moves_the_singer_up_and_the_rotation_follows() {
        let (mut sh, ids) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C", "D"], 3);
        for _ in 0..4 {
            sing(&mut sh);
        }
        let d_song = sh.singer(ids[3]).unwrap().queue[1].id;
        sh.play_next(d_song).unwrap();
        assert_eq!(upcoming(&sh), ["D", "A", "B", "C"]);
        assert_eq!(
            sh.next().unwrap().entry,
            d_song,
            "the chosen song, not their first"
        );
    }

    #[test]
    fn cancelling_the_current_song_undoes_starting_it() {
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B", "C"], 2);
        sing(&mut sh);
        let before = sh.clone();
        sh.start_next();
        assert!(sh.cancel_current());
        // Identical apart from the clock.
        let mut after = sh.clone();
        after.clock = before.clock;
        assert_eq!(after, before);
    }

    #[test]
    fn duets_can_count_for_both() {
        let (mut sh, ids) = show_with(Style::FairPlay, &["A", "B", "C"], 0);
        sh.options.duet_counts_for_both = true;
        sh.queue_song(ids[0], song(1), Some(ids[1]), false).unwrap();
        sh.queue_song(ids[1], song(2), None, false).unwrap();
        sh.queue_song(ids[2], song(3), None, false).unwrap();
        assert_eq!(sing(&mut sh), "A"); // with B
        assert_eq!(sh.singer(ids[1]).unwrap().sung, 1);
        assert_eq!(upcoming(&sh), ["C", "B"]);
    }

    #[test]
    fn a_duet_goes_ahead_without_a_partner_on_a_break() {
        let (mut sh, ids) = show_with(Style::FairPlay, &["Ann", "Bo"], 0);
        let (ann, bo) = (ids[0], ids[1]);
        sh.options.duet_counts_for_both = true;
        let e = sh.queue_song(ann, song(1), None, false).unwrap();
        assert_eq!(sh.set_duet(e, Some(ann)), Err(ShowError::NoSuchSinger));
        assert_eq!(sh.set_duet(e, Some(99)), Err(ShowError::NoSuchSinger));
        sh.set_duet(e, Some(bo)).unwrap();
        let names = |sh: &Show| sh.turn_names(&sh.next().unwrap());
        assert_eq!(names(&sh), "Ann & Bo");
        sh.set_away(bo, true).unwrap();
        assert_eq!(names(&sh), "Ann");
        sh.start_next();
        assert_eq!(sh.current_names(), "Ann");
        assert_eq!(sh.singer(bo).unwrap().sung, 0, "Bo didn't sing");
        // Put back: still a duet once Bo's back.
        sh.cancel_current();
        sh.set_away(bo, false).unwrap();
        sh.start_next();
        assert_eq!(sh.current_names(), "Ann & Bo");
        assert_eq!(sh.singer(bo).unwrap().sung, 1);
        sh.cancel_current();
        assert_eq!(sh.singer(bo).unwrap().sung, 0);
        sh.start_next();
        assert_eq!(sh.finish_current(true).unwrap().singer_name, "Ann & Bo");
        // Gone from the show: the song stays, as a solo.
        let e = sh.queue_song(ann, song(2), Some(bo), false).unwrap();
        sh.remove_singer(bo).unwrap();
        assert_eq!(sh.entry(e).unwrap().duet_with, None);
        assert_eq!(names(&sh), "Ann");
    }

    #[test]
    fn repeats_and_names() {
        let (mut sh, ids) = show_with(Style::RoundRobin, &["Sam"], 1);
        assert_eq!(sh.add_singer("  sam "), Err(ShowError::NameTaken(ids[0])));
        assert_eq!(sh.singer_or_add("SAM"), Ok(ids[0]));
        assert_eq!(sh.add_singer("   "), Err(ShowError::EmptyName));
        let long = sh.add_singer(&"x".repeat(99)).unwrap();
        assert_eq!(sh.singer(long).unwrap().name.len(), MAX_NAME_CHARS);
        let s = sh.singer(ids[0]).unwrap().queue[0].song.clone();
        assert!(!sh.sung_tonight(&s));
        sing(&mut sh);
        assert!(sh.sung_tonight(&s));
    }

    #[test]
    fn a_night_saved_before_auto_advance_was_on_by_default_keeps_its_setting() {
        let mut v = serde_json::to_value(Options::default()).unwrap();
        let o = v.as_object_mut().unwrap();
        o.remove("auto_advance_delay");
        o.insert("auto_advance_secs".into(), serde_json::Value::Null);
        let old: Options = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(old.auto_advance_secs, None);
        assert_eq!(old.auto_advance_delay, DEFAULT_AUTO_ADVANCE_SECS);
        v.as_object_mut()
            .unwrap()
            .insert("auto_advance_secs".into(), 45.into());
        let on: Options = serde_json::from_value(v).unwrap();
        assert_eq!(on.auto_advance_secs, Some(45));
    }

    /// 0.3.9 saved `gap_secs: 0`, which went straight from one song into
    /// the next with no introduction. A night saved then gets the new
    /// "show who's up" intro.
    #[test]
    fn a_night_saved_by_0_3_9_gets_the_singer_introduction() {
        let mut v = serde_json::to_value(Options::default()).unwrap();
        let o = v.as_object_mut().unwrap();
        o.remove("intro_secs");
        o.insert("gap_secs".into(), 0.into());
        let old: Options = serde_json::from_value(v).unwrap();
        assert_eq!(old.intro_secs, DEFAULT_INTRO_SECS);
        assert!((3..=5).contains(&DEFAULT_INTRO_SECS));
    }

    #[test]
    fn saves_and_loads() {
        let (mut sh, _) = show_with(Style::RoundRobinFairEntry, &["A", "B"], 2);
        sh.start_next();
        let json = serde_json::to_string(&sh).unwrap();
        let back: Show = serde_json::from_str(&json).unwrap();
        assert_eq!(back, sh);
        // Old or partial files still load.
        let partial: Show = serde_json::from_str("{}").unwrap();
        assert_eq!(partial, Show::default());
    }

    #[test]
    fn switching_style_keeps_everyone() {
        let (mut sh, _) = show_with(Style::FirstCome, &["A", "B"], 1);
        sh.set_style(Style::RoundRobin);
        assert_eq!(upcoming(&sh), ["A", "B"]);
    }

    /// A long random night: whatever happens, the rotation stays sound.
    #[test]
    fn random_nights_keep_the_rotation_consistent() {
        let mut seed: u64 = 0x2545F4914F6CDD1D;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n.max(1)
        };
        for style in Style::ALL {
            let mut sh = Show {
                style,
                ..Default::default()
            };
            let mut n = 0;
            for _ in 0..2000 {
                let ids: Vec<SingerId> = sh.singers().iter().map(|s| s.id).collect();
                let pick = |r: u64| ids.get(r as usize).copied();
                match rnd(10) {
                    0 => {
                        let _ = sh.add_singer(&format!("S{}", rnd(40)));
                    }
                    1..=3 => {
                        if let Some(id) = pick(rnd(ids.len() as u64)) {
                            n += 1;
                            let _ = sh.queue_song(id, song(n), None, false);
                        }
                    }
                    4 | 5 => {
                        if sh.current().is_some() {
                            sh.finish_current(rnd(4) > 0);
                        } else {
                            let expected = sh.next();
                            let got = sh.start_next().map(|c| (c.singer, c.entry.id));
                            assert_eq!(got, expected.map(|t| (t.singer, t.entry)), "{style:?}");
                        }
                    }
                    6 => {
                        if let Some(id) = pick(rnd(ids.len() as u64)) {
                            let _ = sh.set_away(id, rnd(2) == 0);
                        }
                    }
                    7 => {
                        if rnd(4) == 0 {
                            if let Some(id) = pick(rnd(ids.len() as u64)) {
                                let _ = sh.remove_singer(id);
                            }
                        } else {
                            sh.cancel_current();
                        }
                    }
                    8 => {
                        let up = sh.upcoming();
                        if !up.is_empty() {
                            let _ = sh.play_next(up[rnd(up.len() as u64) as usize].entry);
                        }
                    }
                    _ => {
                        if let Some(id) = pick(rnd(ids.len() as u64)) {
                            let _ = sh.move_singer(id, rnd(6) as usize);
                        }
                    }
                }
                // Invariants.
                let mut seen = std::collections::HashSet::new();
                for c in &sh.cycle {
                    assert!(seen.insert(*c), "{style:?}: duplicate in cycle");
                    assert!(
                        sh.singer(*c).is_some(),
                        "{style:?}: removed singer in cycle"
                    );
                }
                if let Some(a) = sh.after {
                    assert!(
                        sh.cycle.contains(&a) || !style.is_cycle(),
                        "{style:?}: after not in cycle"
                    );
                }
                let up = sh.upcoming();
                let mut entries = std::collections::HashSet::new();
                for t in &up {
                    assert!(
                        entries.insert(t.entry),
                        "{style:?}: a song twice in upcoming"
                    );
                    assert_eq!(sh.find_entry(t.entry).map(|x| x.0), Some(t.singer));
                    assert!(!sh.singer(t.singer).unwrap().away || sh.picked == Some(t.entry));
                }
                if style.is_cycle() && sh.options.songs_per_turn == 1 {
                    // Every singer who can sing appears exactly once in a lap
                    // (plus at most one picked/turn-left extra).
                    for s in sh.singers() {
                        if sh.eligible(s) {
                            let count = up.iter().filter(|t| t.singer == s.id).count();
                            assert!(
                                (1..=2).contains(&count),
                                "{style:?}: {} appears {count} times",
                                s.name
                            );
                        }
                    }
                }
            }
        }
    }
}
