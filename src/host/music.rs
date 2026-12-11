//! Background music between singers, from the operator's own music folders
//! (e.g. Bandcamp downloads): the folders are scanned and watched on a
//! thread of their own, and tracks are dealt out in shuffled order, each
//! once before any repeats.
//!
//! The fading in and out around karaoke songs lives in `night.rs`; playing
//! a track is `player::Player::music_*`.

use notify::{EventKind, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebounceEventResult};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Music file types played.
pub const MUSIC_EXTS: [&str; 9] = [
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "aiff",
];

/// How long after a change in a music folder the list is updated.
const DEBOUNCE: Duration = Duration::from_millis(800);
/// Rescanned now and then anyway (network drives, missed events).
pub const PERIODIC_RESCAN: Duration = Duration::from_secs(10 * 60);
/// Most files scanned per folder tree (a runaway folder can't stall it).
const MAX_TRACKS: usize = 200_000;

#[derive(Clone, Debug, Default)]
pub struct MusicIndex {
    pub tracks: Arc<Vec<PathBuf>>,
    /// Increases with every new list.
    pub generation: u64,
    pub scanning: bool,
    /// Folders that couldn't be read or watched, with why.
    pub problems: Vec<String>,
    /// Some folder is on a network share.
    pub network: bool,
}

fn is_music(p: &Path) -> bool {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| MUSIC_EXTS.contains(&e.as_str()))
}

/// Every music file under `roots` (hidden files and symlinks skipped, as
/// in the karaoke library), sorted.
pub fn scan(roots: &[PathBuf], problems: &mut Vec<String>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => {
                if roots.contains(&dir) {
                    problems.push(format!("{}: {e}", dir.display()));
                }
                continue;
            }
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(ft) = entry.file_type() else { continue };
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() && is_music(&path) && out.len() < MAX_TRACKS {
                out.push(path);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

enum Cmd {
    SetRoots(Vec<PathBuf>),
    Changed,
    Shutdown,
}

/// The music folders' track list, kept up to date by a background thread.
pub struct MusicLibrary {
    tx: Sender<Cmd>,
    index: Arc<Mutex<MusicIndex>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl MusicLibrary {
    pub fn start(roots: Vec<PathBuf>, repaint: Box<dyn Fn() + Send>) -> MusicLibrary {
        let (tx, rx) = channel();
        let index = Arc::new(Mutex::new(MusicIndex {
            scanning: true,
            ..Default::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (t_index, t_stop, t_tx) = (index.clone(), stop.clone(), tx.clone());
        let thread = std::thread::Builder::new()
            .name("host-music".into())
            .spawn(move || {
                let mut roots = roots;
                let mut watchers = Vec::new();
                // Every way round this loop rescans: a change, new folders,
                // or the periodic timer.
                loop {
                    if t_stop.load(Ordering::SeqCst) {
                        return;
                    }
                    {
                        let mut problems = Vec::new();
                        // (Re)watch whenever the folders change.
                        if watchers.is_empty() {
                            for r in &roots {
                                match watch(r, t_tx.clone()) {
                                    Ok(w) => watchers.push(w),
                                    Err(e) => problems.push(format!(
                                        "{}: not watching for changes ({e})",
                                        r.display()
                                    )),
                                }
                            }
                        }
                        let tracks = scan(&roots, &mut problems);
                        {
                            let mut ix = t_index.lock().unwrap_or_else(|e| e.into_inner());
                            if *ix.tracks != tracks {
                                ix.tracks = Arc::new(tracks);
                                ix.generation += 1;
                            }
                            ix.scanning = false;
                            ix.problems = problems;
                            ix.network = roots.iter().any(|r| super::netfs::is_network(r));
                        }
                        repaint();
                    }
                    match rx.recv_timeout(PERIODIC_RESCAN) {
                        Ok(Cmd::SetRoots(r)) => {
                            roots = r;
                            watchers.clear();
                        }
                        Ok(Cmd::Changed) => {
                            // Let a burst of changes (copying an album)
                            // settle. New folders sent meanwhile still count.
                            loop {
                                match rx.recv_timeout(DEBOUNCE) {
                                    Ok(Cmd::Changed) => {}
                                    Ok(Cmd::SetRoots(r)) => {
                                        roots = r;
                                        watchers.clear();
                                    }
                                    Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                                        return
                                    }
                                    Err(RecvTimeoutError::Timeout) => break,
                                }
                            }
                        }
                        Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                }
            })
            .ok();
        MusicLibrary {
            tx,
            index,
            stop,
            thread,
        }
    }

    pub fn index(&self) -> MusicIndex {
        self.index.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_roots(&self, roots: Vec<PathBuf>) {
        let _ = self.tx.send(Cmd::SetRoots(roots));
    }
}

impl Drop for MusicLibrary {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let until = Instant::now() + Duration::from_secs(3);
            while !t.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

type Watcher = notify_debouncer_full::Debouncer<
    notify::RecommendedWatcher,
    notify_debouncer_full::RecommendedCache,
>;

fn watch(root: &Path, tx: Sender<Cmd>) -> Result<Watcher, String> {
    let mut d = new_debouncer(DEBOUNCE, None, move |res: DebounceEventResult| {
        if let Ok(events) = res {
            if events
                .iter()
                .any(|e| !matches!(e.kind, EventKind::Access(_)))
            {
                let _ = tx.send(Cmd::Changed);
            }
        }
    })
    .map_err(|e| e.to_string())?;
    d.watch(root, RecursiveMode::Recursive)
        .map_err(|e| e.to_string())?;
    Ok(d)
}

/// Deals tracks in shuffled order: every track once before any repeats,
/// and never the same track twice in a row. Tracks added to the folders
/// join the current round at random places.
pub struct Shuffle {
    bag: Vec<PathBuf>,
    known: HashSet<PathBuf>,
    generation: u64,
    last: Option<PathBuf>,
    seed: u64,
}

impl Default for Shuffle {
    fn default() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            ^ (std::process::id() as u64).rotate_left(32);
        Shuffle::with_seed(seed)
    }
}

impl Shuffle {
    pub fn with_seed(seed: u64) -> Shuffle {
        Shuffle {
            bag: Vec::new(),
            known: HashSet::new(),
            generation: u64::MAX,
            last: None,
            seed: seed | 1,
        }
    }

    fn rand(&mut self, n: usize) -> usize {
        // xorshift64*: plenty for shuffling songs.
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        (self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
    }

    /// The next track to play from `index`, or `None` if there are none.
    pub fn next(&mut self, index: &MusicIndex) -> Option<PathBuf> {
        if index.generation != self.generation {
            self.generation = index.generation;
            let now: HashSet<PathBuf> = index.tracks.iter().cloned().collect();
            self.bag.retain(|p| now.contains(p));
            for p in index.tracks.iter() {
                if !self.known.contains(p) {
                    let at = self.rand(self.bag.len() + 1);
                    self.bag.insert(at, p.clone());
                }
            }
            self.known = now;
        }
        if index.tracks.is_empty() {
            return None;
        }
        if self.bag.is_empty() {
            self.bag = index.tracks.to_vec();
            for i in (1..self.bag.len()).rev() {
                let j = self.rand(i + 1);
                self.bag.swap(i, j);
            }
            // No repeat across rounds.
            if self.bag.len() > 1 && self.bag.last() == self.last.as_ref() {
                let n = self.bag.len();
                self.bag.swap(n - 1, 0);
            }
        }
        let t = self.bag.pop();
        self.last = t.clone();
        t
    }
}

/// "Artist - Title" from the file's tags, or its file name.
pub fn track_title(path: &Path) -> String {
    use symphonia::core::meta::{MetadataOptions, StandardTagKey};
    let fallback = || {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let Ok(file) = std::fs::File::open(path) else {
        return fallback();
    };
    let mss = symphonia::core::io::MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = symphonia::core::probe::Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let Ok(mut probed) = symphonia::default::get_probe().format(
        &hint,
        mss,
        &Default::default(),
        &MetadataOptions::default(),
    ) else {
        return fallback();
    };
    let (mut artist, mut title) = (None, None);
    let mut read = |rev: &symphonia::core::meta::MetadataRevision| {
        for tag in rev.tags() {
            match tag.std_key {
                Some(StandardTagKey::Artist) if artist.is_none() => {
                    artist = Some(tag.value.to_string())
                }
                Some(StandardTagKey::TrackTitle) if title.is_none() => {
                    title = Some(tag.value.to_string())
                }
                _ => {}
            }
        }
    };
    if let Some(m) = probed.metadata.get() {
        if let Some(rev) = m.current() {
            read(rev);
        }
    }
    if let Some(rev) = probed.format.metadata().current() {
        read(rev);
    }
    match (artist, title) {
        (Some(a), Some(t)) if !a.trim().is_empty() && !t.trim().is_empty() => {
            format!("{} - {}", a.trim(), t.trim())
        }
        (None, Some(t)) if !t.trim().is_empty() => t.trim().to_string(),
        _ => fallback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    fn index(paths: &[&str], generation: u64) -> MusicIndex {
        MusicIndex {
            tracks: Arc::new(paths.iter().map(PathBuf::from).collect()),
            generation,
            ..Default::default()
        }
    }

    #[test]
    fn scans_music_only() {
        let d = TempDir::new("music-scan");
        d.file("Artist/Album/01 One.flac", b"x");
        d.file("Artist/Album/cover.jpg", b"x");
        d.file("Loose.MP3", b"x");
        d.file(".hidden/secret.mp3", b"x");
        d.file("notes.txt", b"x");
        let mut problems = Vec::new();
        let found = scan(&[d.0.clone(), d.0.join("missing")], &mut problems);
        let names: Vec<String> = found
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(
            names.contains(&"01 One.flac".to_string()) && names.contains(&"Loose.MP3".to_string())
        );
        assert_eq!(problems.len(), 1, "the missing folder is reported");
    }

    #[test]
    fn shuffle_plays_everything_once_per_round_and_never_twice_in_a_row() {
        let ix = index(&["a", "b", "c", "d", "e"], 1);
        for seed in 1..50 {
            let mut sh = Shuffle::with_seed(seed);
            let mut last = None;
            for _round in 0..4 {
                let mut seen = HashSet::new();
                for _ in 0..5 {
                    let t = sh.next(&ix).unwrap();
                    assert_ne!(Some(&t), last.as_ref(), "seed {seed}: repeat");
                    assert!(seen.insert(t.clone()), "seed {seed}: twice in a round");
                    last = Some(t);
                }
            }
        }
    }

    #[test]
    fn shuffle_follows_folder_changes() {
        let mut sh = Shuffle::with_seed(7);
        assert_eq!(sh.next(&index(&[], 1)), None);
        let first = sh.next(&index(&["a", "b", "c"], 2)).unwrap();
        // "b" deleted, "z" added mid-round: the rest of the round is the
        // remaining old tracks plus "z" - never "b".
        let ix = index(&["a", "c", "z"], 3);
        let mut want: Vec<PathBuf> = ["a", "c", "z"]
            .iter()
            .map(PathBuf::from)
            .filter(|p| *p != first)
            .collect();
        let mut got: Vec<PathBuf> = (0..want.len()).map(|_| sh.next(&ix).unwrap()).collect();
        want.sort();
        got.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn titles_from_tags_or_file_name() {
        let fx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone-440hz-1s.mp3");
        let t = track_title(&fx);
        assert!(!t.is_empty());
        assert_eq!(
            track_title(Path::new("/nope/Band - Song.flac")),
            "Band - Song"
        );
    }

    #[test]
    fn library_thread_sees_new_files() {
        let d = TempDir::new("music-watch");
        d.file("a.mp3", b"x");
        let lib = MusicLibrary::start(vec![d.0.clone()], Box::new(|| {}));
        let wait_for = |n: usize| {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until {
                let ix = lib.index();
                if !ix.scanning && ix.tracks.len() == n {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        };
        assert!(wait_for(1));
        d.file("b.ogg", b"x");
        assert!(wait_for(2), "new file picked up");
        drop(lib);
    }
}
