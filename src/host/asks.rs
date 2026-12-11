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
    ) {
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
        });
        while self.file.asks.len() > MAX_ASKS {
            let i = self.file.asks.iter().position(|a| a.done).unwrap_or(0);
            self.file.asks.remove(i);
        }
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
}
