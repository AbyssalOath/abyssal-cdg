//! What the host library remembers between runs: each song's number, the
//! operator's name fixes, and per-folder "swap artist/title" choices.
//! Saved as `host-library.json` in the app's data folder.
//!
//! Songs are keyed by their id (folder + lowercase filename stem, see
//! `library::FoundSong::id`). When a song's file is renamed or moved, its
//! number and name fix follow it:
//! - from the file watcher's rename events ([`Store::rename`]), and
//! - as a fallback, by matching a "gone" song to a "new" one with the same
//!   file size, modification time (to the millisecond) and extension -
//!   renaming or moving a file doesn't change either. Hashing file contents
//!   was considered and rejected: the first scan of a 50,000-song library
//!   would read gigabytes.
//!
//! Songs that disappear (a USB drive unplugged) keep their entry, so they
//! get the same number back when they return. Entries unseen for
//! [`FORGET_AFTER_DAYS`] are dropped.

use super::library::{FoundSong, NameOverride};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const STORE_FILENAME: &str = "host-library.json";
pub const FORGET_AFTER_DAYS: u64 = 180;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub number: u32,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime_ms: u64,
    /// Lowercase extension of the primary file.
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub artist_override: Option<String>,
    #[serde(default)]
    pub title_override: Option<String>,
    /// Seconds since 1970 when last found on disk.
    #[serde(default)]
    pub last_seen: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    next_number: u32,
    #[serde(default)]
    songs: BTreeMap<String, Entry>,
    #[serde(default)]
    folder_swaps: BTreeSet<String>,
    /// When `reconcile` last ran: songs with `last_seen` at or after this
    /// were there last time; older ones have been missing for a while.
    #[serde(default)]
    last_reconcile_s: u64,
}

/// Takes the one entry with this size/time/type, if there's exactly one.
fn take_unique(
    gone: &mut HashMap<(u64, u64, String), Vec<String>>,
    sig: &(u64, u64, String),
) -> Option<String> {
    match gone.get_mut(sig) {
        Some(c) if c.len() == 1 && sig.0 > 0 => c.pop(),
        _ => None,
    }
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn primary_ext(s: &FoundSong) -> String {
    s.files
        .primary()
        .and_then(|p| p.extension())
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// A song's id from one of its file paths: folder + lowercase stem.
pub fn id_of_file(path: &Path) -> Option<PathBuf> {
    Some(
        path.parent()?
            .join(path.file_stem()?.to_string_lossy().to_lowercase()),
    )
}

impl Store {
    pub fn load(path: &Path) -> Store {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes atomically (temp file + rename), so a crash mid-write can't
    /// leave a half-written file behind. Errors are returned for logging;
    /// callers treat them as non-fatal.
    pub fn save(&mut self, path: &Path, now_s: u64) -> std::io::Result<()> {
        self.version = 1;
        let cutoff = now_s.saturating_sub(FORGET_AFTER_DAYS * 86_400);
        self.songs.retain(|_, e| e.last_seen >= cutoff);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_string(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }

    /// Assigns numbers to every currently found song (in `found` order),
    /// carrying numbers over for known and renamed songs and handing out new
    /// ones for new songs. Returns one number per song.
    pub fn reconcile(&mut self, found: &[&FoundSong], now_s: u64) -> Vec<u32> {
        let found_keys: HashSet<String> = found.iter().map(|s| key(&s.id)).collect();
        // Songs present last time vs. ones that have been missing longer.
        // (A store from before this was tracked counts everything as present.)
        let prev = self.last_reconcile_s;
        let was_present = |e: &Entry| prev == 0 || e.last_seen >= prev;
        // Known songs that weren't found this time, by (size, mtime, ext):
        // ones that just vanished, and older ghosts.
        let mut just_gone: HashMap<(u64, u64, String), Vec<String>> = HashMap::new();
        let mut long_gone: HashMap<(u64, u64, String), Vec<String>> = HashMap::new();
        for (k, e) in &self.songs {
            if !found_keys.contains(k) && e.size > 0 {
                let map = if was_present(e) {
                    &mut just_gone
                } else {
                    &mut long_gone
                };
                map.entry((e.size, e.mtime_ms, e.ext.clone()))
                    .or_default()
                    .push(k.clone());
            }
        }
        // Highest number ever given out: new songs count up from here.
        // (Worked out once - per new song it made a big first scan
        // quadratic: 4 s for 50,000 songs.)
        self.next_number = self.next_number.max(self.max_number());
        let mut numbers = Vec::with_capacity(found.len());
        for s in found {
            let k = key(&s.id);
            let ext = primary_ext(s);
            let sig = (s.size, s.mtime_ms, ext.clone());
            match self.songs.get(&k) {
                Some(e) if was_present(e) => {}
                Some(_) => {
                    // A remembered song's path is back. If a song that was
                    // here a moment ago just vanished and matches, it's that
                    // song moving here: it keeps its number (the old one
                    // is forgotten). Otherwise the old song came back.
                    if let Some(e) =
                        take_unique(&mut just_gone, &sig).and_then(|old| self.songs.remove(&old))
                    {
                        self.songs.insert(k.clone(), e);
                    }
                }
                None => {
                    // A renamed/moved song: exactly one gone song with the
                    // same size, time and type (one that just vanished
                    // first, else an older one coming back renamed).
                    let moved = take_unique(&mut just_gone, &sig)
                        .or_else(|| take_unique(&mut long_gone, &sig));
                    let entry = match moved.and_then(|old| self.songs.remove(&old)) {
                        Some(e) => e,
                        None => {
                            self.next_number += 1;
                            Entry {
                                number: self.next_number,
                                ..Default::default()
                            }
                        }
                    };
                    self.songs.insert(k.clone(), entry);
                }
            }
            let e = self.songs.get_mut(&k).expect("inserted above");
            e.size = s.size;
            e.mtime_ms = s.mtime_ms;
            e.ext = ext;
            e.last_seen = now_s;
            numbers.push(e.number);
        }
        self.last_reconcile_s = now_s;
        numbers
    }

    fn max_number(&self) -> u32 {
        self.songs.values().map(|e| e.number).max().unwrap_or(0)
    }

    /// A file or folder was renamed/moved from `old` to `new` (from a
    /// watcher event). Moves the matching song entries and folder swaps so
    /// numbers and name fixes follow - before the rescan sees the change.
    /// `new_is_dir` says whether it was a folder.
    pub fn rename(&mut self, old: &Path, new: &Path, new_is_dir: bool) {
        if new_is_dir {
            let (old_k, new_k) = (key(old), key(new));
            let sep = std::path::MAIN_SEPARATOR;
            let moved: Vec<String> = self
                .songs
                .keys()
                .filter(|k| k.starts_with(&format!("{old_k}{sep}")))
                .cloned()
                .collect();
            for k in moved {
                if let Some(e) = self.songs.remove(&k) {
                    self.songs
                        .insert(format!("{new_k}{}", &k[old_k.len()..]), e);
                }
            }
            let swaps: Vec<String> = self
                .folder_swaps
                .iter()
                .filter(|k| **k == old_k || k.starts_with(&format!("{old_k}{sep}")))
                .cloned()
                .collect();
            for k in swaps {
                self.folder_swaps.remove(&k);
                self.folder_swaps
                    .insert(format!("{new_k}{}", &k[old_k.len()..]));
            }
        } else if let (Some(o), Some(n)) = (id_of_file(old), id_of_file(new)) {
            let (ok, nk) = (key(&o), key(&n));
            if ok != nk && !self.songs.contains_key(&nk) {
                if let Some(e) = self.songs.remove(&ok) {
                    self.songs.insert(nk, e);
                }
            }
        }
    }

    pub fn name_override(&self, id: &Path) -> Option<NameOverride> {
        let e = self.songs.get(&key(id))?;
        Some(NameOverride {
            artist: e.artist_override.clone()?,
            title: e.title_override.clone()?,
        })
    }

    /// Sets (or with `None`, clears) the operator's name fix for a song.
    /// Returns false if the song isn't known.
    pub fn set_name_override(&mut self, id: &Path, o: Option<NameOverride>) -> bool {
        let Some(e) = self.songs.get_mut(&key(id)) else {
            return false;
        };
        e.artist_override = o.as_ref().map(|o| o.artist.clone());
        e.title_override = o.map(|o| o.title);
        true
    }

    pub fn folder_swapped(&self, folder: &Path) -> bool {
        self.folder_swaps.contains(&key(folder))
    }

    pub fn set_folder_swap(&mut self, folder: &Path, swap: bool) {
        if swap {
            self.folder_swaps.insert(key(folder));
        } else {
            self.folder_swaps.remove(&key(folder));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::SongFiles;

    fn song(path: &str, size: u64, mtime: u64) -> FoundSong {
        let p = PathBuf::from(path);
        FoundSong {
            id: id_of_file(&p).unwrap(),
            stem: p.file_stem().unwrap().to_string_lossy().to_string(),
            files: SongFiles {
                cdg: Some(p),
                ..Default::default()
            },
            size,
            mtime_ms: mtime,
        }
    }

    #[test]
    fn numbers_are_stable_and_never_reused() {
        let mut st = Store::default();
        let a = song("/lib/A - One.cdg", 10, 1);
        let b = song("/lib/B - Two.cdg", 20, 2);
        assert_eq!(st.reconcile(&[&a, &b], 100), vec![1, 2]);
        // Same songs, any order: same numbers.
        assert_eq!(st.reconcile(&[&b, &a], 101), vec![2, 1]);
        // A song deleted and a different new one added: a new number.
        let c = song("/lib/C - Three.cdg", 30, 3);
        assert_eq!(st.reconcile(&[&a, &c], 102), vec![1, 3]);
        // The deleted song comes back (USB drive plugged in again).
        assert_eq!(st.reconcile(&[&a, &b, &c], 103), vec![1, 2, 3]);
    }

    #[test]
    fn renamed_or_moved_files_keep_number_and_name_fix() {
        let mut st = Store::default();
        let a = song("/lib/Queen/Queen - One Vision.cdg", 1234, 555);
        st.reconcile(&[&a], 100);
        let fix = NameOverride {
            artist: "Queen".into(),
            title: "One Vision (fixed)".into(),
        };
        assert!(st.set_name_override(&a.id, Some(fix.clone())));
        // Moved to another folder and renamed, same size and time: matched
        // without any watcher event.
        let moved = song("/lib/Q/One Vision - Queen.cdg", 1234, 555);
        assert_eq!(st.reconcile(&[&moved], 101), vec![1]);
        assert_eq!(st.name_override(&moved.id), Some(fix));
        assert_eq!(st.name_override(&a.id), None);
    }

    /// Found on screen: a song moved onto a path where a long-deleted song
    /// used to be took the deleted song's old number instead of keeping
    /// its own - a number change mid-show.
    #[test]
    fn a_song_moving_onto_an_old_songs_path_keeps_its_own_number() {
        let mut st = Store::default();
        let old = song("/lib/Toto/Toto - Africa.cdg", 10, 10);
        assert_eq!(st.reconcile(&[&old], 1), vec![1]);
        st.reconcile(&[], 2); // deleted; its number is remembered
        let live = song("/lib/Toto - Africa.cdg", 20, 20);
        assert_eq!(st.reconcile(&[&live], 3), vec![2]);
        // Moved into Toto/ - the same path the deleted one had.
        let moved = song("/lib/Toto/Toto - Africa.cdg", 20, 20);
        assert_eq!(st.reconcile(&[&moved], 4), vec![2]);
        assert_eq!(st.reconcile(&[&moved], 5), vec![2], "and stays put");
    }

    #[test]
    fn a_song_coming_back_gets_its_old_number() {
        let mut st = Store::default();
        let a = song("/usb/A - One.cdg", 10, 10);
        let b = song("/lib/B - Two.cdg", 20, 20);
        assert_eq!(st.reconcile(&[&a, &b], 1), vec![1, 2]);
        st.reconcile(&[&b], 2); // drive unplugged
        st.reconcile(&[&b], 3);
        assert_eq!(st.reconcile(&[&a, &b], 4), vec![1, 2], "plugged back in");
    }

    #[test]
    fn ambiguous_matches_get_new_numbers() {
        let mut st = Store::default();
        // Two gone songs with identical size+time: can't tell which is which.
        let a = song("/lib/a.cdg", 5, 5);
        let b = song("/lib/b.cdg", 5, 5);
        st.reconcile(&[&a, &b], 1);
        let c = song("/lib/c.cdg", 5, 5);
        assert_eq!(st.reconcile(&[&c], 2), vec![3]);
    }

    #[test]
    fn watcher_renames_move_entries_and_folder_swaps() {
        let mut st = Store::default();
        let a = song("/lib/Old/X - Y.cdg", 1, 1);
        st.reconcile(&[&a], 1);
        st.set_folder_swap(Path::new("/lib/Old"), true);
        st.set_name_override(
            &a.id,
            Some(NameOverride {
                artist: "Y".into(),
                title: "X".into(),
            }),
        );
        st.rename(Path::new("/lib/Old"), Path::new("/lib/New"), true);
        let moved = song("/lib/New/X - Y.cdg", 99, 99); // size/time irrelevant now
        assert_eq!(st.reconcile(&[&moved], 2), vec![1]);
        assert!(st.folder_swapped(Path::new("/lib/New")));
        assert!(!st.folder_swapped(Path::new("/lib/Old")));
        assert!(st.name_override(&moved.id).is_some());
        // File rename.
        st.rename(
            Path::new("/lib/New/X - Y.cdg"),
            Path::new("/lib/New/Z - Y.cdg"),
            false,
        );
        let renamed = song("/lib/New/Z - Y.cdg", 7, 7);
        assert_eq!(st.reconcile(&[&renamed], 3), vec![1]);
    }

    #[test]
    fn save_load_round_trip_and_forgetting() {
        let dir =
            std::env::temp_dir().join(format!("abyssal-cdg-store-test-{}", std::process::id()));
        let path = dir.join(STORE_FILENAME);
        let mut st = Store::default();
        let a = song("/lib/a.cdg", 1, 1);
        let b = song("/lib/b.cdg", 2, 2);
        st.reconcile(&[&a], 1_000_000_000);
        st.reconcile(&[&b], 1_000_000_000 + FORGET_AFTER_DAYS * 86_400); // a now very old
        st.save(&path, 1_000_000_000 + FORGET_AFTER_DAYS * 86_400 + 1)
            .unwrap();
        let loaded = Store::load(&path);
        assert_eq!(loaded, st);
        assert!(loaded.songs.contains_key(&key(&b.id)));
        assert!(
            !loaded.songs.contains_key(&key(&a.id)),
            "unseen for too long"
        );
        // A new song after forgetting still never reuses number 1.
        let mut loaded = loaded;
        let c = song("/lib/c.cdg", 3, 3);
        assert_eq!(loaded.reconcile(&[&c], 1), vec![3]);
        // Missing or corrupt files load as empty, never an error.
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Store::load(&path), Store::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
