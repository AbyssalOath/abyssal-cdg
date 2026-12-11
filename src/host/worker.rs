//! The library thread: owns all disk work for the host library.
//!
//! - Scans the library roots (recursively) and builds a [`LibraryIndex`].
//! - Watches the roots (`notify` + `notify-debouncer-full`) and rescans just
//!   the folders that changed, about half a second after a change.
//! - Rescans everything every [`PERIODIC_RESCAN`] as a fallback - file
//!   watching misses changes on network shares (made by other machines) and
//!   can fail outright (too many folders for the OS's watch limit).
//! - Remembers song numbers and name fixes in the [`Store`].
//!
//! The UI never waits on this thread: it reads the latest finished index
//! through [`Library::snapshot`] (an `Arc` swapped in whole), and sends
//! commands over a channel. The thread body runs under `catch_unwind` and
//! restarts itself if it ever panics, so a bug here degrades to "library not
//! updating" (shown in the status) instead of crashing the app.

use super::library::{self, FolderScan, NameOverride, Skipped, SongFiles};
use super::naming::NameOrder;
use super::search;
use super::store::Store;
use notify::{EventKind, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebounceEventResult};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Rescan interval (the watcher's fallback). A quick one: folders whose
/// modified time hasn't changed aren't listed again.
pub const PERIODIC_RESCAN: Duration = Duration::from_secs(5 * 60);
/// Every so often the periodic rescan reads everything instead (a file
/// replaced in place doesn't change its folder's time).
const DEEP_RESCAN: Duration = Duration::from_secs(60 * 60);
/// At most this often, the library cache is written to disk.
const CACHE_SAVE_EVERY: Duration = Duration::from_secs(30);
/// How long the watcher waits for changes to settle before reporting them.
const DEBOUNCE: Duration = Duration::from_millis(500);
/// At most this often, the store is written to disk.
const SAVE_EVERY: Duration = Duration::from_secs(5);
/// During a long scan, publish partial results this often, so a big first
/// scan shows songs as it goes.
const PUBLISH_EVERY: Duration = Duration::from_secs(2);
/// Restarts after a panic before giving up.
const MAX_RESTARTS: u32 = 5;

/// One library folder the user added, and how its songs are named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootConfig {
    pub path: PathBuf,
    pub order: NameOrder,
}

/// A song in the library, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// Short, stable song number (kept across rescans and renames).
    pub number: u32,
    pub artist: String,
    pub title: String,
    pub disc_id: Option<String>,
    pub files: SongFiles,
    /// See `library::FoundSong::id`.
    pub id: PathBuf,
    /// The song's folder.
    pub folder: PathBuf,
    /// Folder shown in the table, relative to its library root.
    pub folder_label: String,
    pub root: usize,
    /// The operator fixed this song's artist/title by hand.
    pub overridden: bool,
    /// The operator swapped artist/title for this song's whole folder.
    pub folder_swapped: bool,
    pub search_key: String,
    /// Artist and title folded for sorting (see `search::normalize`).
    pub sort_artist: String,
    pub sort_title: String,
    /// How many songs in the library have this artist and title (folded
    /// the same way as for sorting): 1 for most.
    pub copies: u32,
    /// For a duplicate that isn't the copy guests see, that copy's song
    /// number. `None` for a song that's listed in the songbook and on
    /// phones.
    pub copy_of: Option<u32>,
}

impl Song {
    /// Listed in the songbook and on phones (duplicates are listed once).
    pub fn listed(&self) -> bool {
        self.copy_of.is_none()
    }
}

/// Finds songs that are in the library more than once (same artist and
/// title, folded as for sorting: case, accents, punctuation), and picks the
/// copy guests see: one that plays, a video before a zip before a `.cdg`,
/// then the lowest song number. `songs` must be sorted by artist and title,
/// so copies are next to each other.
pub fn mark_copies(songs: &mut [Song]) {
    fn rank(s: &Song) -> (bool, u8, u32) {
        let f = &s.files;
        let format = if f.video.is_some() {
            0
        } else if f.zip.is_some() {
            1
        } else if f.cdg.is_some() {
            2
        } else {
            3
        };
        (!f.playable(), format, s.number)
    }
    let mut start = 0;
    while start < songs.len() {
        let key = (&songs[start].sort_artist, &songs[start].sort_title);
        let mut end = start + 1;
        // Nameless songs aren't anyone's duplicate.
        if !key.1.is_empty() {
            while end < songs.len() && (&songs[end].sort_artist, &songs[end].sort_title) == key {
                end += 1;
            }
        }
        let group = &mut songs[start..end];
        let main = group
            .iter()
            .min_by_key(|s| rank(s))
            .map(|s| s.number)
            .expect("a group has a song");
        let copies = group.len() as u32;
        for s in group {
            s.copies = copies;
            s.copy_of = (copies > 1 && s.number != main).then_some(main);
        }
        start = end;
    }
}

/// A folder's scan, plus its songs' names and keys worked out from it.
/// The names are kept until the scan or the naming settings change, so a
/// change in one folder doesn't redo the whole library.
#[derive(Clone)]
struct FolderEntry {
    root: usize,
    scan: FolderScan,
    /// The folder's modified time when it was listed (see
    /// `library::dir_mtime`).
    mtime: Option<u64>,
    /// (order, folder swapped, one per song in `scan.songs`).
    named: Option<(NameOrder, bool, Vec<Named>)>,
}

#[derive(Clone)]
struct Named {
    name: super::naming::ParsedName,
    search_key: String,
    sort_artist: String,
    sort_title: String,
}

impl Named {
    fn new(name: super::naming::ParsedName) -> Named {
        Named {
            search_key: search::song_key(&name.artist, &name.title, name.disc_id.as_deref()),
            sort_artist: search::normalize(&name.artist),
            sort_title: search::normalize(&name.title),
            name,
        }
    }
}

/// Puts a fresh scan of `dir` in `map`, keeping the names worked out for
/// it if nothing changed. Returns true if it's different from before.
fn put_scan(
    map: &mut BTreeMap<PathBuf, FolderEntry>,
    old: &mut BTreeMap<PathBuf, FolderEntry>,
    dir: PathBuf,
    root: usize,
    scan: FolderScan,
    mtime: Option<u64>,
) -> bool {
    let prev = old.remove(&dir);
    let same = prev
        .as_ref()
        .is_some_and(|o| o.root == root && o.scan == scan);
    let named = prev.filter(|_| same).and_then(|o| o.named);
    map.insert(
        dir,
        FolderEntry {
            root,
            scan,
            mtime,
            named,
        },
    );
    !same
}

/// A finished view of the whole library. Never changes once published.
#[derive(Debug, Default)]
pub struct LibraryIndex {
    pub songs: Vec<Song>,
    pub skipped: Vec<Skipped>,
    /// Increases with every publish, so the UI can tell when to re-filter.
    pub generation: u64,
}

/// What the library thread is doing, for the status line.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub scanning: bool,
    /// The scan running is a quick check (unchanged folders skipped).
    pub checking: bool,
    pub folders_scanned: usize,
    pub last_full_scan: Option<SystemTime>,
    /// Per root: `None` = watching for changes, `Some(reason)` = auto-update
    /// is off for that root (periodic rescans only).
    pub watch_errors: Vec<(PathBuf, Option<String>)>,
    /// Roots on a network share (watching only sees changes made from this
    /// computer; others arrive with the periodic rescan).
    pub network: Vec<PathBuf>,
    /// Last panic message, if the thread ever had to restart.
    pub error: Option<String>,
    pub restarts: u32,
    /// The thread has stopped for good (too many restarts, or shut down).
    pub stopped: bool,
}

type Watcher = notify_debouncer_full::Debouncer<
    notify::RecommendedWatcher,
    notify_debouncer_full::RecommendedCache,
>;

pub enum Cmd {
    SetRoots(Vec<RootConfig>),
    RescanAll,
    /// Paths reported changed by the watcher.
    Dirty(Vec<PathBuf>),
    /// A rename/move reported by the watcher (old, new).
    Renamed(PathBuf, PathBuf),
    SetNameOverride(PathBuf, Option<NameOverride>),
    SetFolderSwap(PathBuf, bool),
    /// The watcher itself failed (e.g. its event queue overflowed).
    WatchError(String),
    /// Watchers set up in the background for the roots of `set_roots` call
    /// number `.0`, with each root's watch error.
    Watching(u64, Vec<Watcher>, Vec<(PathBuf, Option<String>)>),
    Shutdown,
    #[cfg(test)]
    TestPanic,
}

struct Shared {
    index: Mutex<Arc<LibraryIndex>>,
    status: Mutex<Status>,
    stop: AtomicBool,
    /// Don't write the store again ("remove Host data" is deleting it).
    no_save: AtomicBool,
}

/// Handle to the running library thread. Dropping it stops the thread.
pub struct Library {
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Library {
    /// Starts the library thread. `store_path`: where song numbers and name
    /// fixes are saved (`None` = keep them in memory only). `repaint` is
    /// called whenever there's something new to show.
    pub fn start(
        roots: Vec<RootConfig>,
        store_path: Option<PathBuf>,
        repaint: Option<Box<dyn Fn() + Send>>,
    ) -> Library {
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            index: Mutex::new(Arc::new(LibraryIndex::default())),
            status: Mutex::new(Status::default()),
            stop: AtomicBool::new(false),
            no_save: AtomicBool::new(false),
        });
        let thread_shared = shared.clone();
        let thread_tx = tx.clone();
        let thread = std::thread::Builder::new()
            .name("host-library".into())
            .spawn(move || supervise(roots, store_path, repaint, rx, thread_tx, thread_shared))
            .ok();
        Library { tx, shared, thread }
    }

    /// Stops the thread without saving song numbers again - for when its
    /// saved data is about to be deleted.
    pub fn stop_without_saving(mut self) {
        self.shared.no_save.store(true, Ordering::SeqCst);
        self.shutdown();
    }

    /// Asks the thread to stop and waits for it (a few seconds at most: a
    /// scan of a slow disk notices the stop between folders).
    fn shutdown(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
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

    /// The latest finished index. Cheap (clones an `Arc`).
    pub fn snapshot(&self) -> Arc<LibraryIndex> {
        lock(&self.shared.index).clone()
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Locks a mutex, recovering the data if a panicking thread poisoned it.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Runs the worker, restarting it after a panic (up to `MAX_RESTARTS`).
fn supervise(
    roots: Vec<RootConfig>,
    store_path: Option<PathBuf>,
    repaint: Option<Box<dyn Fn() + Send>>,
    rx: Receiver<Cmd>,
    tx: Sender<Cmd>,
    shared: Arc<Shared>,
) {
    let repaint = move || {
        if let Some(r) = &repaint {
            r();
        }
    };
    let mut roots = roots;
    loop {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut w = Worker::new(store_path.clone(), &shared, &repaint, tx.clone());
            w.run(&mut roots, &rx)
        }));
        match result {
            Ok(()) => break,
            Err(panic) => {
                let msg = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown error".into());
                let mut st = lock(&shared.status);
                st.error = Some(msg);
                st.restarts += 1;
                st.scanning = false;
                let give_up = st.restarts > MAX_RESTARTS;
                drop(st);
                repaint();
                if give_up || shared.stop.load(Ordering::Relaxed) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
    lock(&shared.status).stopped = true;
    repaint();
}

struct Worker<'a> {
    roots: Vec<RootConfig>,
    /// Every scanned folder -> (root index, its scan).
    folders: BTreeMap<PathBuf, FolderEntry>,
    store: Store,
    store_path: Option<PathBuf>,
    store_dirty: bool,
    last_save: Instant,
    /// Where the library cache is saved (next to the store).
    cache_path: Option<PathBuf>,
    cache_dirty: bool,
    last_cache_save: Instant,
    next_deep: Instant,
    shared: &'a Arc<Shared>,
    repaint: &'a dyn Fn(),
    tx: Sender<Cmd>,
    generation: u64,
    watchers: Vec<Watcher>,
    /// Counts `set_roots` calls, to drop watchers made for old roots.
    watch_seq: u64,
    next_periodic: Instant,
}

impl<'a> Worker<'a> {
    fn new(
        store_path: Option<PathBuf>,
        shared: &'a Arc<Shared>,
        repaint: &'a dyn Fn(),
        tx: Sender<Cmd>,
    ) -> Self {
        let store = store_path.as_deref().map(Store::load).unwrap_or_default();
        let generation = lock(&shared.index).generation;
        let cache_path = store_path
            .as_deref()
            .map(|p| p.with_file_name(super::cache::CACHE_FILENAME));
        Worker {
            roots: Vec::new(),
            folders: BTreeMap::new(),
            store,
            store_path,
            store_dirty: false,
            last_save: Instant::now(),
            cache_path,
            cache_dirty: false,
            last_cache_save: Instant::now(),
            next_deep: Instant::now() + DEEP_RESCAN,
            shared,
            repaint,
            tx,
            generation,
            watchers: Vec::new(),
            watch_seq: 0,
            next_periodic: Instant::now() + PERIODIC_RESCAN,
        }
    }

    fn stopping(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }

    fn run(&mut self, roots: &mut Vec<RootConfig>, rx: &Receiver<Cmd>) {
        self.set_roots(roots.clone());
        loop {
            if self.stopping() {
                break;
            }
            let wait = self
                .next_periodic
                .saturating_duration_since(Instant::now())
                .min(SAVE_EVERY);
            match rx.recv_timeout(wait) {
                Ok(cmd) => {
                    // Gather everything already queued, so a burst of
                    // watcher events becomes one rescan.
                    let mut cmds = vec![cmd];
                    while let Ok(c) = rx.try_recv() {
                        cmds.push(c);
                    }
                    if self.handle(cmds, roots) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if Instant::now() >= self.next_periodic {
                let deep = Instant::now() >= self.next_deep;
                self.full_scan(deep, false);
            }
            self.maybe_save(false);
        }
        self.maybe_save(true);
    }

    /// Returns true to shut down.
    fn handle(&mut self, cmds: Vec<Cmd>, roots: &mut Vec<RootConfig>) -> bool {
        let mut dirty: BTreeSet<PathBuf> = BTreeSet::new();
        let mut republish = false;
        let mut rescan_all = false;
        for cmd in cmds {
            match cmd {
                Cmd::Shutdown => return true,
                Cmd::SetRoots(r) => {
                    *roots = r.clone();
                    self.set_roots(r);
                }
                Cmd::RescanAll => rescan_all = true,
                Cmd::Dirty(paths) => dirty.extend(paths),
                Cmd::Renamed(from, to) => {
                    self.store.rename(&from, &to, to.is_dir());
                    self.store_dirty = true;
                    for p in [from.parent(), to.parent()].into_iter().flatten() {
                        dirty.insert(p.to_path_buf());
                    }
                    dirty.insert(from);
                    dirty.insert(to);
                }
                Cmd::SetNameOverride(id, o) => {
                    self.store_dirty |= self.store.set_name_override(&id, o);
                    republish = true;
                }
                Cmd::SetFolderSwap(folder, swap) => {
                    self.store.set_folder_swap(&folder, swap);
                    self.store_dirty = true;
                    republish = true;
                }
                Cmd::Watching(seq, watchers, errors) => {
                    if seq == self.watch_seq {
                        self.watchers = watchers;
                        lock(&self.shared.status).watch_errors = errors;
                        republish = true; // for the status line
                    }
                }
                Cmd::WatchError(e) => {
                    // Events may have been lost: check everything (a quick
                    // check finds whatever they'd have reported).
                    lock(&self.shared.status).error = Some(format!("file watching: {e}"));
                    self.full_scan(false, false);
                }
                #[cfg(test)]
                Cmd::TestPanic => panic!("test panic in the library thread"),
            }
        }
        if rescan_all {
            self.full_scan(true, false);
        } else if !dirty.is_empty() {
            self.rescan_paths(&dirty);
        } else if republish {
            self.publish();
        }
        false
    }

    fn set_roots(&mut self, roots: Vec<RootConfig>) {
        self.roots = roots;
        self.watchers.clear();
        let paths: Vec<PathBuf> = self.roots.iter().map(|r| r.path.clone()).collect();
        let network = paths
            .iter()
            .filter(|p| super::netfs::is_network(p))
            .cloned()
            .collect();
        let mut st = lock(&self.shared.status);
        st.watch_errors = Vec::new();
        st.network = network;
        drop(st);
        // Watching a folder walks everything under it, which takes a while
        // on a network share (20 s for 4,000 folders on a NAS): done on the
        // side, so the songs show and the scan starts meanwhile. A change
        // made before it's ready is found by the scan or the next check.
        self.watch_seq += 1;
        let (seq, tx) = (self.watch_seq, self.tx.clone());
        let _ = std::thread::Builder::new()
            .name("host-library-watch".into())
            .spawn(move || {
                let mut watchers = Vec::new();
                let mut errors = Vec::new();
                for path in paths {
                    match make_watcher(&path, tx.clone()) {
                        Ok(w) => {
                            watchers.push(w);
                            errors.push((path, None));
                        }
                        Err(e) => errors.push((path, Some(e))),
                    }
                }
                let _ = tx.send(Cmd::Watching(seq, watchers, errors));
            });
        if self.folders.is_empty() {
            self.load_cache();
        }
        // New folders, or naming changed: publish even if nothing on disk did.
        self.full_scan(false, true);
    }

    /// Shows the library as it was last time straight away (checked against
    /// the disk by the scan that follows).
    fn load_cache(&mut self) {
        let Some(path) = &self.cache_path else { return };
        let roots: Vec<PathBuf> = self.roots.iter().map(|r| r.path.clone()).collect();
        let cached = super::cache::load(path, &roots);
        if cached.is_empty() {
            return;
        }
        for (dir, c) in cached {
            // The deepest root it's under (roots can be nested).
            let Some(root) = (0..self.roots.len())
                .filter(|&i| dir.starts_with(&self.roots[i].path))
                .max_by_key(|&i| self.roots[i].path.components().count())
            else {
                continue;
            };
            self.folders.insert(
                dir,
                FolderEntry {
                    root,
                    scan: c.scan,
                    mtime: c.mtime,
                    named: None,
                },
            );
        }
        self.publish();
    }
}

/// `p` under the library's own path for a root (`shown`) whose real path
/// is `real`, if it's under that; otherwise `p` as it is.
fn under_library_path(p: &Path, real: Option<&Path>, shown: &Path) -> PathBuf {
    match real.and_then(|r| p.strip_prefix(r).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => shown.to_path_buf(),
        Some(rest) => shown.join(rest),
        None => p.to_path_buf(),
    }
}

/// Watches `root` and everything under it, reporting changes to the
/// library thread.
fn make_watcher(root: &Path, tx: Sender<Cmd>) -> Result<Watcher, String> {
    {
        // The system may report changes under the folder's real path rather
        // than the one the library has (macOS does, for a folder reached
        // through a symlink, such as anything in `/var` or `/tmp`): put
        // them back under the library's path, or they'd match no folder.
        let real = root.canonicalize().ok().filter(|r| r != root);
        let shown = root.to_path_buf();
        let to_library = move |p: &PathBuf| under_library_path(p, real.as_deref(), &shown);
        let mut debouncer =
            new_debouncer(DEBOUNCE, None, move |res: DebounceEventResult| match res {
                Ok(events) => {
                    let mut dirty = Vec::new();
                    for e in events {
                        match e.kind {
                            EventKind::Access(_) => {} // opening/closing files: noise
                            EventKind::Modify(notify::event::ModifyKind::Name(
                                notify::event::RenameMode::Both,
                            )) if e.paths.len() == 2 => {
                                let _ = tx.send(Cmd::Renamed(
                                    to_library(&e.paths[0]),
                                    to_library(&e.paths[1]),
                                ));
                            }
                            _ => {
                                for p in e.paths.iter().map(&to_library) {
                                    if let Some(parent) = p.parent() {
                                        dirty.push(parent.to_path_buf());
                                    }
                                    dirty.push(p);
                                }
                            }
                        }
                    }
                    if !dirty.is_empty() {
                        let _ = tx.send(Cmd::Dirty(dirty));
                    }
                }
                Err(errors) => {
                    let msg = errors.first().map(|e| e.to_string()).unwrap_or_default();
                    let _ = tx.send(Cmd::WatchError(msg));
                }
            })
            .map_err(|e| e.to_string())?;
        debouncer
            .watch(root, RecursiveMode::Recursive)
            .map_err(|e| e.to_string())?;
        Ok(debouncer)
    }
}

impl Worker<'_> {
    fn set_scanning(&self, scanning: bool, folders: usize) {
        let mut st = lock(&self.shared.status);
        st.scanning = scanning;
        st.folders_scanned = folders;
        if !scanning {
            st.last_full_scan = Some(SystemTime::now());
        }
    }

    /// Walks every root from scratch.
    /// Walks every library root. `deep`: list every folder; otherwise
    /// folders whose modified time hasn't changed are taken as they were
    /// (each folder is still looked at - a change deep down doesn't touch
    /// its parents' times - but that's one quick look instead of listing
    /// it and checking every file, which matters on a network share).
    /// Publishes if anything changed, or always with `force_publish`.
    fn full_scan(&mut self, deep: bool, force_publish: bool) {
        let now = Instant::now();
        self.next_periodic = now + PERIODIC_RESCAN;
        if deep {
            self.next_deep = now + DEEP_RESCAN;
        }
        let checking = !deep && !self.folders.is_empty();
        lock(&self.shared.status).checking = checking;
        self.set_scanning(true, 0);
        (self.repaint)();
        let mut fresh: BTreeMap<PathBuf, FolderEntry> = BTreeMap::new();
        let mut count = 0;
        let mut changed = false;
        let mut last_publish = Instant::now();
        let first_scan = self.folders.is_empty();
        let roots = self.roots.clone();
        for (i, root) in roots.iter().enumerate() {
            let mut queue = vec![(root.path.clone(), 0usize)];
            while let Some((dir, depth)) = queue.pop() {
                if self.stopping() {
                    return;
                }
                let mtime = library::dir_mtime(&dir);
                let unchanged = !deep
                    && mtime.is_some()
                    && self
                        .folders
                        .get(&dir)
                        .is_some_and(|o| o.root == i && o.mtime == mtime);
                if unchanged {
                    if let Some(entry) = self.folders.remove(&dir) {
                        if depth < library::MAX_DEPTH {
                            let subs = entry.scan.subfolders.iter();
                            queue.extend(subs.map(|s| (s.clone(), depth + 1)));
                        }
                        fresh.insert(dir, entry);
                    }
                } else {
                    let scan = library::scan_folder(&dir);
                    if depth < library::MAX_DEPTH {
                        queue.extend(scan.subfolders.iter().map(|s| (s.clone(), depth + 1)));
                    }
                    changed |= put_scan(&mut fresh, &mut self.folders, dir, i, scan, mtime);
                }
                count += 1;
                if count % 50 == 0 {
                    // Stay polite to the disk (and to playback, later).
                    std::thread::sleep(Duration::from_millis(1));
                    self.set_scanning(true, count);
                }
                // On a big first scan, show songs as they're found.
                if first_scan && last_publish.elapsed() >= PUBLISH_EVERY {
                    last_publish = Instant::now();
                    self.folders = std::mem::take(&mut fresh);
                    self.publish();
                    fresh = std::mem::take(&mut self.folders);
                }
            }
        }
        // Folders left over are gone from the disk.
        changed |= !self.folders.is_empty();
        self.folders = fresh;
        // The finished list first, then "up to date" - never the other way
        // round, or "up to date" could show with a part-scanned list.
        if changed || force_publish || first_scan {
            self.publish();
        }
        self.cache_dirty |= changed || first_scan;
        self.set_scanning(false, count);
    }

    /// Rescans only what changed, for each path the watcher reported:
    /// - a folder we already know: rescan just that folder (not everything
    ///   under it - a file change in a library root must not rescan the
    ///   whole library); subfolders it now has that we didn't know about
    ///   are scanned fully, ones that vanished are dropped
    /// - a folder we didn't know (created, or moved in): scan it and
    ///   everything under it
    /// - a path that no longer exists (deleted, or moved away): drop
    ///   whatever was under it
    /// - a file: nothing here; its parent folder is in the set too
    fn rescan_paths(&mut self, paths: &BTreeSet<PathBuf>) {
        for p in paths {
            let Some(root_idx) = self.roots.iter().position(|r| p.starts_with(&r.path)) else {
                continue;
            };
            let root_path = self.roots[root_idx].path.clone();
            if p.is_dir() {
                if self.folders.contains_key(p) {
                    let mtime = library::dir_mtime(p);
                    let scan = library::scan_folder(p);
                    let known: Vec<PathBuf> = self
                        .folders
                        .keys()
                        .filter(|k| k.parent() == Some(p.as_path()))
                        .cloned()
                        .collect();
                    for k in known {
                        if !scan.subfolders.contains(&k) {
                            self.folders.retain(|f, _| !f.starts_with(&k));
                        }
                    }
                    let new_subs: Vec<PathBuf> = scan
                        .subfolders
                        .iter()
                        .filter(|s| !self.folders.contains_key(*s))
                        .cloned()
                        .collect();
                    let named = self
                        .folders
                        .get_mut(p)
                        .filter(|o| o.root == root_idx && o.scan == scan)
                        .and_then(|o| o.named.take());
                    self.folders.insert(
                        p.clone(),
                        FolderEntry {
                            root: root_idx,
                            scan,
                            mtime,
                            named,
                        },
                    );
                    for sub in new_subs {
                        self.scan_tree(&sub, root_idx, &root_path);
                    }
                } else {
                    self.folders.retain(|k, _| !k.starts_with(p));
                    self.scan_tree(p, root_idx, &root_path);
                }
            } else if !p.exists() {
                self.folders
                    .retain(|k, _| !k.starts_with(p) || *k == root_path);
            }
        }
        self.cache_dirty = true;
        self.publish();
    }

    /// Scans `dir` and everything under it into `folders`.
    fn scan_tree(&mut self, dir: &Path, root_idx: usize, root_path: &Path) {
        let mut queue = vec![dir.to_path_buf()];
        while let Some(d) = queue.pop() {
            let depth = d
                .strip_prefix(root_path)
                .map(|r| r.components().count())
                .unwrap_or(0);
            let mtime = library::dir_mtime(&d);
            let scan = library::scan_folder(&d);
            if depth < library::MAX_DEPTH {
                queue.extend(scan.subfolders.iter().cloned());
            }
            self.folders.insert(
                d,
                FolderEntry {
                    root: root_idx,
                    scan,
                    mtime,
                    named: None,
                },
            );
        }
    }

    /// Builds a new index from the scanned folders and swaps it in. Names
    /// and keys are worked out again only for folders that changed.
    fn publish(&mut self) {
        let mut rows = Vec::new();
        let mut skipped = Vec::new();
        for (folder, entry) in self.folders.iter_mut() {
            let Some(root) = self.roots.get(entry.root) else {
                continue;
            };
            let swapped = self.store.folder_swapped(folder);
            let fresh =
                matches!(&entry.named, Some((o, s, _)) if *o == root.order && *s == swapped);
            if !fresh {
                let names = library::name_folder(
                    folder,
                    &root.path,
                    &entry.scan.songs,
                    root.order,
                    swapped,
                );
                entry.named = Some((
                    root.order,
                    swapped,
                    names.into_iter().map(Named::new).collect(),
                ));
            }
            let Some((_, _, named)) = &entry.named else {
                continue;
            };
            let folder_label = folder
                .strip_prefix(&root.path)
                .map(|r| r.to_string_lossy().to_string())
                .unwrap_or_default();
            for (song, n) in entry.scan.songs.iter().zip(named) {
                rows.push((song, n, entry.root, folder, folder_label.clone(), swapped));
            }
            skipped.extend(entry.scan.skipped.iter().cloned());
        }
        let found: Vec<&library::FoundSong> = rows.iter().map(|r| r.0).collect();
        let numbers = self.store.reconcile(&found, now_s());
        self.store_dirty = true;
        let mut songs: Vec<Song> = rows
            .into_iter()
            .zip(numbers)
            .map(
                |((found, n, root, folder, folder_label, swapped), number)| {
                    let fix = self.store.name_override(&found.id);
                    let overridden = fix.is_some();
                    let named = match fix {
                        // Hand-fixed: just this song's keys are worked out again.
                        Some(f) => Named::new(super::naming::ParsedName {
                            artist: f.artist,
                            title: f.title,
                            disc_id: n.name.disc_id.clone(),
                        }),
                        None => n.clone(),
                    };
                    Song {
                        number,
                        artist: named.name.artist,
                        title: named.name.title,
                        disc_id: named.name.disc_id,
                        files: found.files.clone(),
                        id: found.id.clone(),
                        folder: folder.clone(),
                        folder_label,
                        root,
                        overridden,
                        folder_swapped: swapped,
                        search_key: named.search_key,
                        sort_artist: named.sort_artist,
                        sort_title: named.sort_title,
                        copies: 1,
                        copy_of: None,
                    }
                },
            )
            .collect();
        songs.sort_by(|a, b| {
            (&a.sort_artist, &a.sort_title, a.number).cmp(&(
                &b.sort_artist,
                &b.sort_title,
                b.number,
            ))
        });
        mark_copies(&mut songs);
        self.generation += 1;
        let index = LibraryIndex {
            songs,
            skipped,
            generation: self.generation,
        };
        *lock(&self.shared.index) = Arc::new(index);
        (self.repaint)();
    }

    fn maybe_save(&mut self, force: bool) {
        let no_save = self.shared.no_save.load(Ordering::SeqCst);
        if self.cache_dirty && (force || self.last_cache_save.elapsed() >= CACHE_SAVE_EVERY) {
            if let (Some(path), false) = (&self.cache_path, no_save) {
                let folders = self.folders.iter().map(|(d, e)| (d, &e.scan, e.mtime));
                let _ = super::cache::save(path, folders);
            }
            self.cache_dirty = false;
            self.last_cache_save = Instant::now();
        }
        if !self.store_dirty || (!force && self.last_save.elapsed() < SAVE_EVERY) {
            return;
        }
        if let Some(path) = &self.store_path {
            if !self.shared.no_save.load(Ordering::SeqCst) {
                let _ = self.store.save(path, now_s());
            }
        }
        self.store_dirty = false;
        self.last_save = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    /// Waits (up to `secs`) until `check` passes on a fresh snapshot.
    fn wait_for(
        lib: &Library,
        secs: u64,
        what: &str,
        check: impl Fn(&LibraryIndex) -> bool,
    ) -> Arc<LibraryIndex> {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            let snap = lib.snapshot();
            if check(&snap) {
                return snap;
            }
            if Instant::now() > deadline {
                panic!(
                    "timed out waiting for: {what}\nsongs: {:?}\nstatus: {:?}",
                    snap.songs
                        .iter()
                        .map(|s| (&s.artist, &s.title, s.number))
                        .collect::<Vec<_>>(),
                    lib.status()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn titles(ix: &LibraryIndex) -> Vec<String> {
        let mut t: Vec<String> = ix
            .songs
            .iter()
            .map(|s| format!("{} - {}", s.artist, s.title))
            .collect();
        t.sort();
        t
    }

    fn root(d: &TempDir, order: NameOrder) -> Vec<RootConfig> {
        vec![RootConfig {
            path: d.0.clone(),
            order,
        }]
    }

    #[test]
    fn scans_recursively_with_artist_folders() {
        let d = TempDir::new("w-scan");
        d.file("Queen/Queen - One Vision.cdg", b"c");
        d.file("Queen/Queen - One Vision.mp3", b"a");
        d.file("Queen/Innuendo.mp4", b"v"); // title only: folder is the artist
        d.file("Abba/Waterloo - Abba.mp4", b"v"); // reversed, Auto spots it
        d.file("Abba/SOS - Abba.mp4", b"v");
        d.file("Deep/Er/Still/Toto - Africa.mp4", b"v");
        let lib = Library::start(root(&d, NameOrder::Auto), None, None);
        let ix = wait_for(&lib, 10, "5 songs", |ix| ix.songs.len() == 5);
        assert_eq!(
            titles(&ix),
            vec![
                "Abba - SOS",
                "Abba - Waterloo",
                "Queen - Innuendo",
                "Queen - One Vision",
                "Toto - Africa"
            ]
        );
        let toto = ix.songs.iter().find(|s| s.title == "Africa").unwrap();
        assert_eq!(
            toto.folder_label,
            Path::new("Deep").join("Er").join("Still").to_string_lossy()
        );
        let mut numbers: Vec<u32> = ix.songs.iter().map(|s| s.number).collect();
        numbers.sort();
        assert_eq!(numbers, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn changes_reported_under_a_folders_real_path_are_put_back_under_the_librarys() {
        let shown = Path::new("/var/folders/x/Karaoke");
        let real = Path::new("/private/var/folders/x/Karaoke");
        assert_eq!(
            under_library_path(&real.join("Queen/song.cdg"), Some(real), shown),
            shown.join("Queen/song.cdg")
        );
        assert_eq!(under_library_path(real, Some(real), shown), shown);
        // Already the library's path, or no real path to undo: unchanged.
        let other = shown.join("a.mp3");
        assert_eq!(under_library_path(&other, Some(real), shown), other);
        assert_eq!(under_library_path(&other, None, shown), other);
    }

    #[test]
    fn duplicates_are_found_and_listed_once() {
        let d = TempDir::new("w-dups");
        d.file("A/Queen - One Vision.cdg", b"c");
        d.file("A/Queen - One Vision.mp3", b"a");
        d.file("B/queen - ONE VISION!.mp4", b"v"); // same song, other spelling
        d.file("C/Queen - One Vision.cdg", b"c"); // no audio: can't play
        d.file("Toto - Africa.mp4", b"v");
        let lib = Library::start(root(&d, NameOrder::ArtistTitle), None, None);
        let ix = wait_for(&lib, 10, "4 songs", |ix| ix.songs.len() == 4);
        let copies: Vec<&Song> = ix.songs.iter().filter(|s| s.copies == 3).collect();
        assert_eq!(copies.len(), 3);
        // The video is the one guests see; the others point to it.
        let listed: Vec<&&Song> = copies.iter().filter(|s| s.listed()).collect();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].files.video.is_some());
        for s in &copies {
            if !s.listed() {
                assert_eq!(s.copy_of, Some(listed[0].number));
            }
        }
        let toto = ix.songs.iter().find(|s| s.title == "Africa").unwrap();
        assert_eq!((toto.copies, toto.copy_of), (1, None));
        // The songbook lists each song once.
        assert_eq!(crate::host::songbook::entries(&ix).len(), 2);
    }

    #[test]
    fn picks_up_changes_live_and_keeps_numbers() {
        let d = TempDir::new("w-live");
        d.file("Queen/Queen - One Vision.mp4", b"v1");
        d.file("Toto/Toto - Africa.mp4", b"v2");
        let lib = Library::start(root(&d, NameOrder::ArtistTitle), None, None);
        let ix = wait_for(&lib, 10, "initial scan", |ix| ix.songs.len() == 2);
        let num_of =
            |ix: &LibraryIndex, t: &str| ix.songs.iter().find(|s| s.title == t).map(|s| s.number);
        let africa = num_of(&ix, "Africa").unwrap();

        // Added.
        d.file("Abba/Abba - SOS.mp4", b"v3");
        wait_for(&lib, 10, "new song appears", |ix| {
            num_of(ix, "SOS").is_some()
        });
        // Renamed: same number.
        std::fs::rename(
            d.0.join("Toto/Toto - Africa.mp4"),
            d.0.join("Toto/Toto - Africa (Live).mp4"),
        )
        .unwrap();
        let ix = wait_for(&lib, 10, "rename seen", |ix| {
            num_of(ix, "Africa (Live)").is_some() && num_of(ix, "Africa").is_none()
        });
        assert_eq!(num_of(&ix, "Africa (Live)"), Some(africa));
        // Whole artist folder renamed, then a file added inside it.
        std::fs::rename(d.0.join("Queen"), d.0.join("Queen (Band)")).unwrap();
        wait_for(&lib, 10, "folder rename seen", |ix| {
            ix.songs
                .iter()
                .any(|s| s.title == "One Vision" && s.folder_label == "Queen (Band)")
        });
        d.file("Queen (Band)/Queen - Innuendo.mp4", b"v4");
        wait_for(&lib, 10, "file in renamed folder", |ix| {
            num_of(ix, "Innuendo").is_some()
        });
        // Deleted folder.
        std::fs::remove_dir_all(d.0.join("Abba")).unwrap();
        if cfg!(target_os = "macos") {
            // macOS may report the deletion of a folder this new as
            // "created and removed" at once, which the debouncer drops
            // (notify-debouncer-full's push_remove_event), so the live
            // update can miss it. The automatic check catches it: run one.
            std::thread::sleep(Duration::from_secs(3));
            lib.send(Cmd::RescanAll);
        }
        wait_for(&lib, 10, "deleted folder gone", |ix| {
            num_of(ix, "SOS").is_none()
        });
    }

    #[test]
    fn name_fixes_and_folder_swaps_apply_and_survive_rescans() {
        let d = TempDir::new("w-fix");
        d.file("Misc/Africa - Toto.mp4", b"v");
        d.file("Misc/Hello - Adele.mp4", b"w");
        let lib = Library::start(root(&d, NameOrder::ArtistTitle), None, None);
        let ix = wait_for(&lib, 10, "scan", |ix| ix.songs.len() == 2);
        assert_eq!(titles(&ix), vec!["Africa - Toto", "Hello - Adele"]);
        lib.send(Cmd::SetFolderSwap(d.0.join("Misc"), true));
        wait_for(&lib, 10, "folder swap", |ix| {
            titles(ix) == vec!["Adele - Hello", "Toto - Africa"]
        });
        let id = ix
            .songs
            .iter()
            .find(|s| s.artist == "Hello")
            .unwrap()
            .id
            .clone();
        lib.send(Cmd::SetNameOverride(
            id.clone(),
            Some(NameOverride {
                artist: "Adele".into(),
                title: "Hello (fixed)".into(),
            }),
        ));
        wait_for(&lib, 10, "override", |ix| {
            ix.songs
                .iter()
                .any(|s| s.title == "Hello (fixed)" && s.overridden)
        });
        lib.send(Cmd::RescanAll);
        std::thread::sleep(Duration::from_millis(300));
        wait_for(&lib, 10, "still fixed after rescan", |ix| {
            ix.songs.iter().any(|s| s.title == "Hello (fixed)")
        });
        lib.send(Cmd::SetNameOverride(id, None));
        wait_for(&lib, 10, "override cleared", |ix| {
            ix.songs.iter().all(|s| !s.overridden)
        });
    }

    #[test]
    fn numbers_and_fixes_persist_across_restarts() {
        let d = TempDir::new("w-persist");
        let store = d.0.join("state").join("host-library.json");
        let lib_dir = d.0.join("lib");
        std::fs::create_dir_all(lib_dir.join("A")).unwrap();
        std::fs::write(lib_dir.join("A/A - One.mp4"), b"1").unwrap();
        std::fs::write(lib_dir.join("A/A - Two.mp4"), b"22").unwrap();
        let roots = vec![RootConfig {
            path: lib_dir.clone(),
            order: NameOrder::ArtistTitle,
        }];
        let before: Vec<(String, u32)>;
        {
            let lib = Library::start(roots.clone(), Some(store.clone()), None);
            let ix = wait_for(&lib, 10, "scan", |ix| ix.songs.len() == 2);
            before = ix
                .songs
                .iter()
                .map(|s| (s.title.clone(), s.number))
                .collect();
            lib.send(Cmd::SetNameOverride(
                ix.songs[0].id.clone(),
                Some(NameOverride {
                    artist: "A".into(),
                    title: "Fixed".into(),
                }),
            ));
            wait_for(&lib, 10, "fix", |ix| {
                ix.songs.iter().any(|s| s.title == "Fixed")
            });
        } // dropped: the thread saves on the way out
        let deadline = Instant::now() + Duration::from_secs(10);
        while !Store::load(&store)
            .name_override(&before_id(&lib_dir, "a - one"))
            .is_some()
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        let lib = Library::start(roots, Some(store), None);
        let ix = wait_for(&lib, 10, "rescan after restart", |ix| ix.songs.len() == 2);
        let fixed = ix
            .songs
            .iter()
            .find(|s| s.title == "Fixed")
            .expect("fix kept");
        assert_eq!(
            Some(fixed.number),
            before.iter().find(|(t, _)| t == "One").map(|(_, n)| *n)
        );
    }

    fn before_id(lib: &Path, stem: &str) -> PathBuf {
        lib.join("A").join(stem)
    }

    #[test]
    fn survives_a_panic_and_keeps_working() {
        let d = TempDir::new("w-panic");
        d.file("A - One.mp4", b"1");
        let lib = Library::start(root(&d, NameOrder::ArtistTitle), None, None);
        wait_for(&lib, 10, "scan", |ix| ix.songs.len() == 1);
        lib.send(Cmd::TestPanic);
        let deadline = Instant::now() + Duration::from_secs(10);
        while lib.status().restarts == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let st = lib.status();
        assert_eq!(st.restarts, 1);
        assert!(st.error.as_deref().unwrap_or("").contains("test panic"));
        // Restarted thread still sees changes.
        d.file("B - Two.mp4", b"2");
        wait_for(&lib, 10, "works after restart", |ix| ix.songs.len() == 2);
    }

    #[test]
    fn a_missing_root_is_not_fatal() {
        let lib = Library::start(
            vec![RootConfig {
                path: PathBuf::from("/definitely/not/here"),
                order: NameOrder::Auto,
            }],
            None,
            None,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while (lib.status().last_full_scan.is_none() || lib.status().watch_errors.is_empty())
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        let st = lib.status();
        assert!(st.last_full_scan.is_some());
        assert!(
            st.watch_errors[0].1.is_some(),
            "can't watch a missing folder"
        );
        assert_eq!(lib.snapshot().skipped.len(), 1);
    }

    #[test]
    fn the_cache_shows_the_library_at_once_and_quick_checks_skip_unchanged_folders() {
        let d = TempDir::new("w-cache");
        let lib_dir = d.0.join("lib");
        d.file("lib/A/X - Song.mp4", b"v");
        let zip = d.file("lib/A/Y - Zip.zip", b"not a zip yet");
        let roots = vec![RootConfig {
            path: lib_dir.clone(),
            order: NameOrder::ArtistTitle,
        }];
        let store = d.0.join("data").join(crate::host::store::STORE_FILENAME);
        let cache = d.0.join("data").join(crate::host::cache::CACHE_FILENAME);
        // Folder times only count once they're old enough to trust.
        std::thread::sleep(Duration::from_millis(3200));
        {
            let lib = Library::start(roots.clone(), Some(store.clone()), None);
            wait_for(&lib, 10, "1 song", |ix| ix.songs.len() == 1);
            while lib.status().scanning {
                std::thread::sleep(Duration::from_millis(20));
            }
        } // closing saves the cache
        assert!(cache.exists());
        // While the app is closed: a file replaced in place (its folder's
        // time doesn't change) and a new folder (its parent's does).
        let a_time = library::dir_mtime(&lib_dir.join("A"));
        crate::host::library::tests::write_zip(&zip, &["Y - Zip.cdg", "Y - Zip.mp3"]);
        d.file("lib/New/Z - New.mp4", b"v");
        let a_unchanged = a_time.is_some() && library::dir_mtime(&lib_dir.join("A")) == a_time;

        let lib = Library::start(roots, Some(store), None);
        let ix = wait_for(&lib, 10, "the new folder", |ix| {
            titles(ix).contains(&"Z - New".to_string())
        });
        while lib.status().scanning {
            std::thread::sleep(Duration::from_millis(20));
        }
        if a_unchanged {
            // Taken from the cache without listing A again: proof the cache
            // was used (a fresh scan would have found the zip).
            assert_eq!(titles(&lib.snapshot()), ["X - Song", "Z - New"], "{ix:?}");
        } else {
            eprintln!("this file system changed the folder's time: skipping that check");
        }
        // "Rescan now" reads everything.
        lib.send(Cmd::RescanAll);
        wait_for(&lib, 10, "the replaced zip", |ix| ix.songs.len() == 3);
    }
}
