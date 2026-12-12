//! Song requests: songs guests asked for that aren't in the library, sent
//! from the phone page ("Can't find your song? Ask for it"). The host sees
//! them in the 📝 Requests window, a record to work through after the
//! night (buy the track, make it), kept in `host-requests.json` until the
//! host deletes them.
//!
//! The phone side (rate limits, cleaning the text) is in `phones.rs`; this
//! is only the list.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const ASKS_FILENAME: &str = "host-requests.json";

/// Most requests kept: past this, the oldest done ones go first, then the
/// oldest.
pub const MAX_ASKS: usize = 1000;

/// Longest artist or title a guest can send, in characters.
pub const MAX_SONG_CHARS: usize = 100;
/// Longest note.
pub const MAX_NOTE_CHARS: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongAsk {
    pub id: u64,
    pub artist: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The guest's name, unless they chose not to give it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// When it came in (seconds since 1970).
    pub at: u64,
    #[serde(default)]
    pub done: bool,
    /// The song in the library that matches it (its number), once one
    /// does: the guest's phone is told. Added in 0.4.6.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<u32>,
}

/// A request that a song in the library now matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub ask: u64,
    pub number: u32,
    pub artist: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct AsksFile {
    #[serde(default)]
    asks: Vec<SongAsk>,
    #[serde(default)]
    next_id: u64,
}

/// The list, saved as it changes.
pub struct AskBook {
    file: AsksFile,
    saved: AsksFile,
    dir: Option<PathBuf>,
    /// Why the last save failed, until one works.
    pub save_error: Option<String>,
}

impl AskBook {
    /// The saved list (empty if there's none, or it can't be read).
    pub fn load(dir: Option<&Path>) -> AskBook {
        let file: AsksFile = dir
            .and_then(|d| std::fs::read(d.join(ASKS_FILENAME)).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        AskBook {
            saved: file.clone(),
            file,
            dir: dir.map(Path::to_path_buf),
            save_error: None,
        }
    }

    /// Newest first.
    pub fn list(&self) -> impl Iterator<Item = &SongAsk> {
        self.file.asks.iter().rev()
    }

    pub fn len(&self) -> usize {
        self.file.asks.len()
    }

    /// Requests not marked done yet.
    pub fn open_count(&self) -> usize {
        self.file.asks.iter().filter(|a| !a.done).count()
    }

    pub fn add(
        &mut self,
        artist: String,
        title: String,
        note: String,
        from: Option<String>,
        at: u64,
    ) -> u64 {
        let id = self.file.next_id;
        self.file.next_id += 1;
        self.file.asks.push(SongAsk {
            id,
            artist,
            title,
            note,
            from,
            at,
            done: false,
            found: None,
        });
        while self.file.asks.len() > MAX_ASKS {
            let i = self.file.asks.iter().position(|a| a.done).unwrap_or(0);
            self.file.asks.remove(i);
        }
        id
    }

    /// Open requests that a song in the library now matches: marked done,
    /// with the song's number, and returned (for the guests' phones).
    pub fn match_library(&mut self, index: &super::worker::LibraryIndex) -> Vec<Found> {
        use super::search::normalize;
        let open: Vec<usize> = (0..self.file.asks.len())
            .filter(|&i| {
                let a = &self.file.asks[i];
                !a.done && a.found.is_none() && !normalize(&a.title).is_empty()
            })
            .collect();
        if open.is_empty() {
            return Vec::new();
        }
        let songs: Vec<(String, String, &super::worker::Song)> = index
            .songs
            .iter()
            .filter(|s| s.files.playable() && s.listed())
            .map(|s| (artist_key(&s.artist), normalize(&s.title), s))
            .collect();
        let mut found = Vec::new();
        for i in open {
            let a = &self.file.asks[i];
            let (want_artist, want_title) = (artist_key(&a.artist), normalize(&a.title));
            let hit = songs
                .iter()
                .filter(|(artist, title, _)| {
                    title_matches(title, &want_title, !want_artist.is_empty())
                        && artist_matches(artist, &want_artist)
                })
                // The closest title first ("Rosanna" before "Rosanna (Live)").
                .min_by_key(|(_, title, s)| (title.len(), s.number));
            if let Some((_, _, s)) = hit {
                let a = &mut self.file.asks[i];
                a.found = Some(s.number);
                a.done = true;
                found.push(Found {
                    ask: a.id,
                    number: s.number,
                    artist: s.artist.clone(),
                    title: s.title.clone(),
                });
            }
        }
        found
    }

    pub fn set_done(&mut self, id: u64, done: bool) {
        if let Some(a) = self.file.asks.iter_mut().find(|a| a.id == id) {
            a.done = done;
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.file.asks.retain(|a| a.id != id);
    }

    pub fn remove_done(&mut self) {
        self.file.asks.retain(|a| !a.done);
    }

    /// The list as CSV (newest first), for a spreadsheet.
    pub fn csv(&self) -> String {
        fn field(s: &str) -> String {
            // Quoted, with quotes doubled; a leading = + - @ is defused so a
            // spreadsheet never runs a guest's text as a formula.
            let s = match s.chars().next() {
                Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{s}"),
                _ => s.to_string(),
            };
            format!("\"{}\"", s.replace('"', "\"\""))
        }
        let mut out = String::from("When,Artist,Title,Note,From,Done\r\n");
        for a in self.list() {
            out.push_str(
                &[
                    field(&when(a.at)),
                    field(&a.artist),
                    field(&a.title),
                    field(&a.note),
                    field(a.from.as_deref().unwrap_or("")),
                    field(if a.done { "yes" } else { "" }),
                ]
                .join(","),
            );
            out.push_str("\r\n");
        }
        out
    }

    pub fn save_if_changed(&mut self) {
        if self.file == self.saved {
            return;
        }
        if let Some(dir) = &self.dir {
            let text = serde_json::to_string_pretty(&self.file).expect("serializes");
            let tmp = dir.join(format!("{ASKS_FILENAME}.tmp"));
            let res = std::fs::create_dir_all(dir)
                .and_then(|_| std::fs::write(&tmp, text))
                .and_then(|_| std::fs::rename(&tmp, dir.join(ASKS_FILENAME)));
            if let Err(e) = res {
                self.save_error = Some(format!("Couldn't save the song requests: {e}"));
                return;
            }
        }
        self.save_error = None;
        self.saved = self.file.clone();
    }
}

/// `at` (seconds since 1970) as local date and time, "2026-12-11 21:05".
/// An artist, folded for matching, without a leading "the".
fn artist_key(artist: &str) -> String {
    let n = super::search::normalize(artist);
    n.strip_prefix("the ").map(str::to_string).unwrap_or(n)
}

/// `words` appears in `text` as whole words.
fn has_words(text: &str, words: &str) -> bool {
    format!(" {text} ").contains(&format!(" {words} "))
}

/// A song's title matches the one asked for. With an artist to go on, the
/// title can have more to it ("Rosanna (Karaoke Version)"); with only a
/// title, it must be the same, or every song called "Hello" would match.
fn title_matches(song: &str, wanted: &str, have_artist: bool) -> bool {
    song == wanted || (have_artist && has_words(song, wanted))
}

/// No artist asked for, the same one, or one with more to it ("Toto feat.
/// ...", or asked as "Toto feat. ..." and filed as "Toto").
fn artist_matches(song: &str, wanted: &str) -> bool {
    wanted.is_empty() || (!song.is_empty() && (has_words(song, wanted) || has_words(wanted, song)))
}

pub fn when(at: u64) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_opt(at as i64, 0).single() {
        Some(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    #[test]
    fn requests_are_kept_newest_first_and_saved() {
        let d = TempDir::new("asks");
        let mut b = AskBook::load(Some(&d.0));
        b.add(
            "Toto".into(),
            "Africa".into(),
            String::new(),
            Some("Sam".into()),
            10,
        );
        b.add("Abba".into(), "SOS".into(), "the live one".into(), None, 20);
        let titles: Vec<&str> = b.list().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["SOS", "Africa"]);
        assert_eq!(b.open_count(), 2);
        let first = b.list().last().unwrap().id;
        b.set_done(first, true);
        assert_eq!(b.open_count(), 1);
        b.save_if_changed();
        let back = AskBook::load(Some(&d.0));
        assert_eq!(
            back.list().collect::<Vec<_>>(),
            b.list().collect::<Vec<_>>()
        );
        b.remove_done();
        assert_eq!(b.len(), 1);
        let last = b.list().next().unwrap().id;
        b.remove(last);
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn the_oldest_done_requests_go_first_when_full() {
        let mut b = AskBook::load(None);
        for i in 0..MAX_ASKS as u64 {
            b.add("A".into(), format!("{i}"), String::new(), None, i);
        }
        b.set_done(5, true);
        b.add("A".into(), "new".into(), String::new(), None, 9999);
        assert_eq!(b.len(), MAX_ASKS);
        assert!(b.list().all(|a| a.title != "5"), "the done one went");
        b.add("A".into(), "newer".into(), String::new(), None, 9999);
        assert!(b.list().all(|a| a.title != "0"), "then the oldest");
    }

    #[test]
    fn csv_quotes_and_defuses_formulas() {
        let mut b = AskBook::load(None);
        b.add(
            "=HYPERLINK(\"x\")".into(),
            "Say \"hi\"".into(),
            "a, b".into(),
            None,
            0,
        );
        let csv = b.csv();
        let line = csv.lines().nth(1).unwrap();
        assert!(line.contains("\"'=HYPERLINK(\"\"x\"\")\""), "{line}");
        assert!(line.contains("\"Say \"\"hi\"\"\""), "{line}");
        assert!(line.contains("\"a, b\""), "{line}");
    }

    fn library(songs: &[(&str, &str)]) -> crate::host::worker::LibraryIndex {
        crate::host::worker::LibraryIndex {
            songs: songs
                .iter()
                .enumerate()
                .map(|(i, (a, t))| crate::host::phones::tests::song(i as u32 + 1, a, t))
                .collect(),
            skipped: Vec::new(),
            generation: 1,
        }
    }

    #[test]
    fn a_request_is_matched_when_the_song_arrives() {
        let mut book = AskBook::load(None);
        let rosanna = book.add("The Toto".into(), "rosanna!".into(), String::new(), None, 1);
        let hello = book.add(String::new(), "Hello".into(), String::new(), None, 2);
        let africa = book.add("Toto".into(), "Africa".into(), String::new(), None, 3);
        let typo = book.add(
            "Totto".into(),
            "Hold the Line".into(),
            String::new(),
            None,
            4,
        );
        book.set_done(africa, true);
        // Not there yet.
        assert!(book
            .match_library(&library(&[("Queen", "Hello Mary Lou")]))
            .is_empty());
        let lib = library(&[
            ("Queen", "Hello Mary Lou"),
            ("Toto", "Rosanna (Live)"),
            ("Toto", "Rosanna"),
            ("Adele", "Hello"),
            ("Toto", "Africa"),
            ("Toto", "Hold the Line"),
        ]);
        let found = book.match_library(&lib);
        // The closest title; "Hello" with no artist only exactly; a done
        // request isn't touched; a misspelt artist doesn't match.
        assert_eq!(
            found.iter().map(|f| (f.ask, f.number)).collect::<Vec<_>>(),
            vec![(rosanna, 3), (hello, 4)]
        );
        assert_eq!(found[0].title, "Rosanna");
        let get = |id| book.list().find(|a| a.id == id).unwrap().clone();
        assert!(get(rosanna).done && get(rosanna).found == Some(3));
        assert_eq!(get(africa).found, None);
        assert!(!get(typo).done);
        // Matched once.
        assert!(book.match_library(&lib).is_empty());
        // Saved files from before 0.4.6 still load.
        let old: SongAsk =
            serde_json::from_str(r#"{"id":1,"artist":"A","title":"B","at":5}"#).unwrap();
        assert_eq!(old.found, None);
    }
}
