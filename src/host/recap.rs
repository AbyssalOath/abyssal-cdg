//! The night's recap: what was sung, by whom, the crowd's favorites, the
//! longest wait, and the songs guests asked for that aren't in the library.
//!
//! Worked out from the show's history (`rotation.rs`), which is saved after
//! every change, so a crash loses nothing. A host who never presses "New
//! night" has several nights in one history: a long gap between songs
//! starts another. "New night" clears the history, so its recaps are kept
//! first, one small file each in `host-nights/`.

use super::asks::{AskBook, SongAsk};
use super::keyshift::Adjust;
use super::reactions::Tally;
use super::rotation::{Played, SingerId, Who};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const NIGHTS_DIR: &str = "host-nights";
/// No song for this long: the next one is another night.
pub(super) const GAP: u64 = 8 * 3600;
/// A song that seems to have run longer than this was left open (the app
/// closed in the middle of it).
const LONGEST_SONG: u64 = 30 * 60;
/// A song stopped before this doesn't count as sung.
const SHORTEST_SONG: u32 = 60;
/// Requests this long before the first song or after the last are the
/// night's too. (Less than [`GAP`] together, so they're in one night only.)
const ASKS_BEFORE: u64 = 2 * 3600;
const ASKS_AFTER: u64 = 5 * 3600;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecapSong {
    /// When it started, in seconds since 1970 (0: not known).
    #[serde(default)]
    pub at: u64,
    /// How long it ran, in seconds (0: not known).
    #[serde(default)]
    pub secs: u32,
    /// The singer, or both.
    pub who: Vec<Who>,
    pub artist: String,
    pub title: String,
    pub number: u32,
    /// Sung to the end.
    pub completed: bool,
    #[serde(default)]
    pub cheers: [u32; 5],
    /// How long they waited for it, in seconds.
    #[serde(default)]
    pub waited: Option<u32>,
    /// The library's id for it, and the key and tempo it was sung in: for
    /// `people.rs`, not kept with the recap.
    #[serde(skip)]
    pub id: Option<PathBuf>,
    #[serde(skip)]
    pub adjust: Adjust,
}

impl RecapSong {
    pub fn names(&self) -> String {
        let names: Vec<&str> = self.who.iter().map(|w| w.name.as_str()).collect();
        names.join(" & ")
    }

    pub fn cheer_count(&self) -> u32 {
        Tally(self.cheers).total()
    }

    /// Really sung: to the end, or most of the way (the host moves on
    /// during a long outro), not a false start.
    pub fn sung(&self) -> bool {
        self.completed || self.secs >= SHORTEST_SONG
    }
}

/// One night.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recap {
    /// The first song's start and the last one's end (0: not known).
    #[serde(default)]
    pub start: u64,
    #[serde(default)]
    pub end: u64,
    pub songs: Vec<RecapSong>,
}

/// The nights in a show's history, oldest first. `name_of`: a singer's name
/// now, if they're still in the show (they may have been renamed since).
pub fn nights(history: &[Played], name_of: impl Fn(SingerId) -> Option<String>) -> Vec<Recap> {
    let mut out: Vec<Recap> = Vec::new();
    for p in history {
        let ran = p.ended.saturating_sub(p.at);
        let secs = if p.at > 0 && ran <= LONGEST_SONG {
            ran as u32
        } else {
            0
        };
        let mut who = if p.who.is_empty() {
            // Sung before 0.4.8.
            vec![Who {
                id: p.singer,
                name: p.singer_name.clone(),
            }]
        } else {
            p.who.clone()
        };
        for w in &mut who {
            if let Some(name) = name_of(w.id) {
                w.name = name;
            }
        }
        let another = out
            .last()
            .is_none_or(|n| n.end > 0 && p.at >= n.end.saturating_add(GAP));
        if another {
            out.push(Recap::default());
        }
        let night = out.last_mut().expect("just added");
        if p.at > 0 {
            if night.start == 0 {
                night.start = p.at;
            }
            night.end = night.end.max(p.at + secs as u64);
        }
        night.songs.push(RecapSong {
            at: p.at,
            secs,
            who,
            artist: p.song.artist.clone(),
            title: p.song.title.clone(),
            number: p.song.number,
            completed: p.completed,
            cheers: p.cheers,
            waited: p.waited,
            id: Some(p.song.id.clone()),
            adjust: p.adjust.unwrap_or_default(),
        });
    }
    out
}

/// What the recap says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub songs: usize,
    pub singers: usize,
    pub duets: usize,
    pub cheers: u32,
    /// Who sang the most (more than one song), most first.
    pub most_songs: Vec<(String, usize)>,
    /// Songs sung more than once: "Title - Artist", most first.
    pub repeats: Vec<(String, usize)>,
    /// The songs (indexes into [`Recap::songs`]) with the most cheers.
    pub favorites: Vec<usize>,
    /// The longest wait: who, and how many seconds.
    pub longest_wait: Option<(String, u32)>,
}

impl Recap {
    pub fn sung(&self) -> impl Iterator<Item = &RecapSong> {
        self.songs.iter().filter(|s| s.sung())
    }

    /// Going on now, or only just over.
    pub fn is_tonight(&self, now: u64) -> bool {
        self.end == 0 || now < self.end.saturating_add(GAP)
    }

    pub fn stats(&self) -> Stats {
        /// Counted, the most first; equal ones in the order they came.
        fn most<K: PartialEq, T>(counts: Vec<(K, T, usize)>) -> Vec<(T, usize)> {
            let mut v: Vec<(T, usize)> = counts
                .into_iter()
                .filter(|c| c.2 > 1)
                .map(|(_, t, n)| (t, n))
                .collect();
            v.sort_by_key(|c| std::cmp::Reverse(c.1));
            v
        }
        fn count<K: PartialEq>(counts: &mut Vec<(K, String, usize)>, key: K, text: String) {
            match counts.iter_mut().find(|c| c.0 == key) {
                Some(c) => c.2 += 1,
                None => counts.push((key, text, 1)),
            }
        }
        let mut s = Stats::default();
        let mut people = Vec::new();
        let mut titles = Vec::new();
        for x in self.sung() {
            s.songs += 1;
            s.duets += usize::from(x.who.len() > 1);
            for w in &x.who {
                count(&mut people, w.id, w.name.clone());
            }
            // By name, not number: the library may have two copies.
            let key = (x.title.to_lowercase(), x.artist.to_lowercase());
            count(&mut titles, key, format!("{} - {}", x.title, x.artist));
        }
        s.singers = people.len();
        s.most_songs = most(people);
        s.repeats = most(titles);
        s.cheers = self.songs.iter().map(RecapSong::cheer_count).sum();
        s.favorites = (0..self.songs.len())
            .filter(|&i| self.songs[i].cheer_count() > 0)
            .collect();
        s.favorites
            .sort_by_key(|&i| std::cmp::Reverse(self.songs[i].cheer_count()));
        for x in &self.songs {
            if let Some(w) = x.waited {
                if s.longest_wait.as_ref().is_none_or(|l| w > l.1) {
                    s.longest_wait = Some((x.names(), w));
                }
            }
        }
        s
    }

    /// Songs guests asked for that night that the library still doesn't
    /// have, oldest first, each once.
    pub fn missing<'a>(&self, book: &'a AskBook) -> Vec<&'a SongAsk> {
        if self.start == 0 {
            return Vec::new();
        }
        let night = self.start.saturating_sub(ASKS_BEFORE)..self.end.saturating_add(ASKS_AFTER);
        let mut asks: Vec<&SongAsk> = book
            .list()
            .filter(|a| !a.done && night.contains(&a.at))
            .collect();
        asks.sort_by_key(|a| a.at);
        let mut seen = HashSet::new();
        asks.retain(|a| seen.insert((a.artist.to_lowercase(), a.title.to_lowercase())));
        asks
    }

    /// "Wednesday 16 December 2026" (empty if it isn't known).
    pub fn date(&self) -> String {
        local(self.start)
            .map(|t| t.format("%A %-d %B %Y").to_string())
            .unwrap_or_default()
    }

    /// The recap as plain text, for a message or a post.
    pub fn text(&self, heading: &str, names: bool) -> String {
        let s = self.stats();
        let mut out = format!("{heading}\n");
        let date = self.date();
        if !date.is_empty() {
            out.push_str(&format!("{date}\n"));
        }
        out.push_str(&format!(
            "\n{}, {}",
            count_of(s.songs, "song"),
            count_of(s.singers, "singer")
        ));
        if s.cheers > 0 {
            out.push_str(&format!(", {}", count_of(s.cheers as usize, "cheer")));
        }
        out.push_str("\n\n");
        for x in self.sung() {
            if names {
                out.push_str(&format!("{}: ", x.names()));
            }
            out.push_str(&format!("{} - {}\n", x.title, x.artist));
        }
        out
    }
}

/// "1 song", "3 songs".
pub fn count_of(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Seconds since 1970 as local time, if known.
pub fn local(at: u64) -> Option<chrono::DateTime<chrono::Local>> {
    use chrono::{Local, TimeZone};
    (at > 0)
        .then(|| Local.timestamp_opt(at as i64, 0).single())
        .flatten()
}

/// A song that was asked for, as listed.
pub fn ask_text(a: &SongAsk) -> String {
    match (a.artist.is_empty(), a.title.is_empty()) {
        (false, false) => format!("{} - {}", a.artist, a.title),
        (true, _) => a.title.clone(),
        (_, true) => a.artist.clone(),
    }
}

// ---- nights that are over ------------------------------------------------

/// Keeps a night that's about to be cleared. `now` dates one whose songs
/// weren't (from before 0.4.8).
pub fn keep(dir: &Path, night: &Recap, now: u64) -> std::io::Result<()> {
    let mut night = night.clone();
    if night.start == 0 {
        (night.start, night.end) = (now, now);
    }
    let dir = dir.join(NIGHTS_DIR);
    std::fs::create_dir_all(&dir)?;
    let name = local(night.start)
        .map(|t| t.format("%Y-%m-%d-%H%M").to_string())
        .unwrap_or_else(|| night.start.to_string());
    // Never over another night's.
    let path = (1..)
        .map(|i| match i {
            1 => dir.join(format!("{name}.json")),
            _ => dir.join(format!("{name}-{i}.json")),
        })
        .find(|p| !p.exists())
        .expect("some name is free");
    let tmp = path.with_extension("tmp");
    let json = serde_json::to_vec_pretty(&night).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, &path)
}

/// The nights kept, newest first.
pub fn kept(dir: &Path) -> Vec<(PathBuf, Recap)> {
    let Ok(files) = std::fs::read_dir(dir.join(NIGHTS_DIR)) else {
        return Vec::new();
    };
    let mut out: Vec<(PathBuf, Recap)> = files
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| {
            let night = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
            Some((p, night))
        })
        .collect();
    out.sort_by_key(|(_, n)| std::cmp::Reverse(n.start));
    out
}

/// Deletes every kept night (part of "remove Host data").
pub fn remove_all(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join(NIGHTS_DIR));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use crate::host::rotation::{Show, SongRef};

    pub const NINE_PM: u64 = 1_781_643_600;

    fn song(title: &str) -> SongRef {
        SongRef {
            id: PathBuf::from(title),
            number: 1,
            artist: "Artist".into(),
            title: title.into(),
        }
    }

    /// Sings the next song from `at` for `secs`.
    fn sing(sh: &mut Show, at: u64, secs: u64, completed: bool) {
        sh.start_next().expect("someone up");
        sh.stamp(at);
        sh.finish_current(completed);
        sh.stamp(at + secs);
    }

    fn recaps(sh: &Show) -> Vec<Recap> {
        nights(sh.history(), |id| sh.singer(id).map(|s| s.name.clone()))
    }

    #[test]
    fn adds_up_the_night() {
        let mut sh = Show::default();
        let ann = sh.add_singer("Ann").unwrap();
        let bo = sh.add_singer("Bo").unwrap();
        let t = NINE_PM;
        sh.stamp(t);
        sh.queue_song(ann, song("Islands"), Some(bo), false)
            .unwrap();
        sh.queue_song(bo, song("Africa"), None, false).unwrap();
        sh.queue_song(ann, song("africa"), None, false).unwrap();
        sh.queue_song(bo, song("Oops"), None, false).unwrap();
        sh.stamp(t);
        sing(&mut sh, t + 60, 200, true);
        let started = sh.history()[0].started;
        sh.set_cheers(started, [3, 0, 1, 0, 0]);
        // Skipped during the outro: still sung.
        sing(&mut sh, t + 300, 180, false);
        sing(&mut sh, t + 600, 200, true);
        // A false start: not.
        sing(&mut sh, t + 900, 5, false);
        sh.rename_singer(ann, "Annie").unwrap();
        let n = recaps(&sh);
        assert_eq!(n.len(), 1);
        assert_eq!((n[0].start, n[0].end), (t + 60, t + 905));
        let s = n[0].stats();
        assert_eq!((s.songs, s.singers, s.duets, s.cheers), (3, 2, 1, 4));
        // Under the name she has now; equal ones in the order they sang.
        assert_eq!(s.most_songs, [("Annie".into(), 2), ("Bo".into(), 2)]);
        assert_eq!(s.repeats, [("Africa - Artist".into(), 2)]);
        assert_eq!(s.favorites, [0]);
        // Bo's second song: waiting since his first ended, not since it
        // was queued. Annie's: since the duet ended.
        let waits: Vec<_> = n[0].songs.iter().map(|x| x.waited).collect();
        assert_eq!(waits, [Some(60), Some(40), Some(340), Some(420)]);
        assert_eq!(s.longest_wait, Some(("Bo".into(), 420)));
        let text = n[0].text("Friday Karaoke", true);
        assert!(text.contains("3 songs, 2 singers, 4 cheers"), "{text}");
        assert!(text.contains("Annie & Bo: Islands - Artist"), "{text}");
        assert!(!text.contains("Oops"));
        assert!(!n[0].text("x", false).contains("Bo"));
    }

    #[test]
    fn a_break_isnt_a_wait() {
        let mut sh = Show::default();
        let ann = sh.add_singer("Ann").unwrap();
        sh.queue_song(ann, song("A"), None, false).unwrap();
        sh.stamp(NINE_PM);
        sh.set_away(ann, true).unwrap();
        sh.stamp(NINE_PM + 1000);
        sh.set_away(ann, false).unwrap();
        sh.stamp(NINE_PM + 3000);
        sing(&mut sh, NINE_PM + 3100, 200, true);
        assert_eq!(recaps(&sh)[0].songs[0].waited, Some(100));
    }

    #[test]
    fn a_long_gap_is_another_night() {
        let mut sh = Show::default();
        let ann = sh.add_singer("Ann").unwrap();
        for s in ["A", "B", "C", "D"] {
            sh.queue_song(ann, song(s), None, false).unwrap();
        }
        // Before 0.4.8 songs had no times.
        sh.start_next();
        sh.finish_current(true);
        sing(&mut sh, NINE_PM, 200, true);
        // Past midnight is the same night; the app closing mid-song doesn't
        // make it a song of days.
        sing(&mut sh, NINE_PM + 5 * 3600, 3 * 86400, true);
        sing(&mut sh, NINE_PM + 7 * 86400, 200, true);
        let n = recaps(&sh);
        let songs: Vec<usize> = n.iter().map(|r| r.songs.len()).collect();
        assert_eq!(songs, [3, 1]);
        assert_eq!(n[0].end, NINE_PM + 5 * 3600);
        assert!(!n[0].is_tonight(NINE_PM + 7 * 86400));
        assert!(n[1].is_tonight(NINE_PM + 7 * 86400 + 300));
        assert!(nights(&[], |_| None).is_empty());
    }

    #[test]
    fn lists_what_guests_asked_for_that_night() {
        let night = Recap {
            start: NINE_PM,
            end: NINE_PM + 3 * 3600,
            songs: Vec::new(),
        };
        let mut b = AskBook::load(None);
        for (title, at) in [
            ("Last week", NINE_PM - 7 * 86400),
            ("Early", NINE_PM - 600),
            ("Rosanna", NINE_PM + 60),
            ("rosanna", NINE_PM + 90),
            ("Got it", NINE_PM + 120),
        ] {
            b.add("Toto".into(), title.into(), String::new(), None, at);
        }
        let got = b.list().find(|a| a.title == "Got it").unwrap().id;
        b.set_done(got, true);
        let titles: Vec<String> = night.missing(&b).into_iter().map(ask_text).collect();
        assert_eq!(titles, ["Toto - Early", "Toto - Rosanna"]);
    }

    #[test]
    fn nights_are_kept_and_never_overwritten() {
        let d = TempDir::new("nights");
        assert!(kept(&d.0).is_empty());
        let night = |start| Recap {
            start,
            end: start,
            songs: Vec::new(),
        };
        keep(&d.0, &night(NINE_PM), 0).unwrap();
        keep(&d.0, &night(NINE_PM), 0).unwrap();
        // No times: dated when it's kept.
        keep(&d.0, &night(0), NINE_PM + 86400).unwrap();
        let k = kept(&d.0);
        let starts: Vec<u64> = k.iter().map(|(_, n)| n.start).collect();
        assert_eq!(starts, [NINE_PM + 86400, NINE_PM, NINE_PM]);
        remove_all(&d.0);
        assert!(kept(&d.0).is_empty() && d.0.exists());
    }
}
