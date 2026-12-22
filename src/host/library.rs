//! Library scanning: walking a library folder, pairing files into songs,
//! and turning a folder's songs into artist/title entries.
//!
//! All file system work here runs on the library thread (`worker.rs`),
//! never on the UI thread. Nothing in here panics on odd input - unreadable
//! folders, broken zips and strange filenames become [`Skipped`] entries or
//! are simply ignored.

use super::naming::{self, NameOrder, SplitName};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Video formats a karaoke video can come in.
pub const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "webm", "avi", "mov", "m4v"];
/// Audio formats that can pair with a `.cdg`.
pub const AUDIO_EXTS: &[&str] = &["mp3", "ogg", "flac", "wav", "m4a"];
/// How deep the walk goes below a library root.
pub const MAX_DEPTH: usize = 16;

/// The files that make up one song (same folder, same name, different
/// extensions).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SongFiles {
    pub video: Option<PathBuf>,
    pub cdg: Option<PathBuf>,
    /// Audio paired with the `.cdg` (or with `lyrics`).
    pub audio: Option<PathBuf>,
    /// An MP3+G `.zip` (one `.cdg` + one audio file inside).
    pub zip: Option<PathBuf>,
    /// An Abyssal project (`.abyzl`), played by rendering its CD+G (only a
    /// song by itself when there's no `.cdg`, zip or video of the same
    /// name: an exported one plays instead).
    pub project: Option<PathBuf>,
    /// Timed lyrics, `.lrc` or UltraStar `.txt`, played with `audio` the
    /// same way (and on the same condition).
    pub lyrics: Option<PathBuf>,
}

impl SongFiles {
    /// The file that identifies the song for rename tracking and size/date
    /// checks: video, else `.cdg`, else zip, else the project or lyrics.
    pub fn primary(&self) -> Option<&Path> {
        self.video
            .as_deref()
            .or(self.cdg.as_deref())
            .or(self.zip.as_deref())
            .or(self.project.as_deref())
            .or(self.lyrics.as_deref())
    }

    /// Played by rendering a project or lyrics file (no `.cdg`, zip or
    /// video to play instead).
    pub fn rendered(&self) -> bool {
        self.video.is_none()
            && self.cdg.is_none()
            && self.zip.is_none()
            && (self.project.is_some() || (self.lyrics.is_some() && self.audio.is_some()))
    }

    /// Can it be played: a video, a zip, a `.cdg` with its audio, a
    /// project, or lyrics with their audio.
    pub fn playable(&self) -> bool {
        self.video.is_some()
            || self.zip.is_some()
            || (self.cdg.is_some() && self.audio.is_some())
            || self.rendered()
    }

    /// Short format label for the library table.
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(v) = &self.video {
            parts.push(ext_upper(v));
        }
        if self.cdg.is_some() {
            parts.push(match &self.audio {
                // CDG + MP3 is what karaoke people call "MP3+G".
                Some(a) if ext_upper(a) == "MP3" => "MP3+G".to_string(),
                Some(a) => format!("CDG + {}", ext_upper(a)),
                None => "CDG (no audio)".to_string(),
            });
        }
        if self.zip.is_some() {
            parts.push("MP3+G zip".to_string());
        }
        if self.rendered() {
            if self.project.is_some() {
                parts.push("Abyssal project".to_string());
            } else if let (Some(l), Some(a)) = (&self.lyrics, &self.audio) {
                let kind = if ext_upper(l) == "LRC" {
                    "LRC"
                } else {
                    "UltraStar"
                };
                parts.push(format!("{kind} + {}", ext_upper(a)));
            }
        }
        parts.join(", ")
    }
}

fn ext_upper(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_default()
}

/// One song found in a folder, before song numbers and overrides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundSong {
    /// Identity: the folder plus the shared filename stem, no extension.
    /// Stays the same whichever of the song's files is added or removed.
    pub id: PathBuf,
    pub stem: String,
    pub files: SongFiles,
    /// Size and modification time (ms since 1970) of the primary file, for
    /// spotting moved/renamed files.
    pub size: u64,
    pub mtime_ms: u64,
}

/// A file or folder that couldn't be used, with the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: String,
}

/// The result of scanning one folder (not its subfolders).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderScan {
    pub songs: Vec<FoundSong>,
    pub skipped: Vec<Skipped>,
    pub subfolders: Vec<PathBuf>,
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn lower_ext(p: &Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_lowercase())
}

/// Scans one folder: groups its files into songs and lists subfolders.
/// Hidden files/folders (`.DS_Store`, `.Trash`) and symlinks are ignored
/// (symlinks could make the walk loop forever).
pub fn scan_folder(dir: &Path) -> FolderScan {
    let mut out = FolderScan::default();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            out.skipped.push(Skipped {
                path: dir.to_path_buf(),
                reason: format!("couldn't read folder: {e}"),
            });
            return out;
        }
    };
    // stem (lowercase) -> (display stem, files)
    let mut groups: BTreeMap<String, (String, SongFiles)> = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if is_hidden(&name) {
            continue;
        }
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            out.subfolders.push(path);
            continue;
        }
        if !ft.is_file() {
            continue;
        }
        let Some(ext) = lower_ext(&path) else {
            continue;
        };
        let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
            continue;
        };
        let group = groups
            .entry(stem.to_lowercase())
            .or_insert_with(|| (stem.clone(), SongFiles::default()));
        // Files of one song can differ only in case ("queen - one vision.mp4"
        // next to "Queen - One Vision.cdg"). Show the better-capitalized
        // name, whatever order the folder listing comes in.
        let caps = |t: &str| t.chars().filter(|c| c.is_uppercase()).count();
        if (caps(&stem), std::cmp::Reverse(&stem)) > (caps(&group.0), std::cmp::Reverse(&group.0)) {
            group.0 = stem.clone();
        }
        let slot = &mut group.1;
        if VIDEO_EXTS.contains(&ext.as_str()) {
            slot.video = Some(path);
        } else if ext == "cdg" {
            slot.cdg = Some(path);
        } else if AUDIO_EXTS.contains(&ext.as_str()) {
            slot.audio = Some(path);
        } else if ext == crate::project::FILE_EXTENSION {
            slot.project = Some(path);
        } else if ext == "lrc" || ext == "txt" {
            slot.lyrics = Some(path);
        } else if ext == "zip" {
            match classify_zip(&path) {
                Ok(true) => slot.zip = Some(path),
                Ok(false) => {} // some other archive (e.g. a zip of videos) - not a song
                Err(e) => out.skipped.push(Skipped {
                    path,
                    reason: format!("unreadable zip: {e}"),
                }),
            }
        }
    }
    for (key, (stem, mut files)) in groups {
        // A `.txt` is only lyrics if it's UltraStar (it starts with its
        // `#TITLE:`-style header); there are plenty of other text files.
        if files
            .lyrics
            .as_deref()
            .is_some_and(|l| lower_ext(l).as_deref() == Some("txt") && !is_ultrastar(l))
        {
            files.lyrics = None;
        }
        // Audio with nothing to show is break music or a stem, not a song.
        if files.video.is_none() && files.cdg.is_none() && files.zip.is_none() && !files.rendered()
        {
            continue;
        }
        let (size, mtime_ms) = files.primary().map(file_size_and_mtime).unwrap_or((0, 0));
        out.songs.push(FoundSong {
            id: dir.join(&key),
            stem,
            files,
            size,
            mtime_ms,
        });
    }
    out.subfolders.sort();
    out
}

/// Does this `.txt` look like an UltraStar file: its first line that
/// isn't blank is a `#KEY:value` header? Reads at most 4 KB.
pub(crate) fn is_ultrastar(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 4096];
    let n = fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..n]);
    let first = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty());
    first.is_some_and(|l| l.starts_with('#') && l.contains(':'))
}

/// A folder's modified time (ms since 1970): it changes when a file or
/// subfolder in it is added, removed or renamed, so an unchanged time means
/// listing the folder again would find the same. `None` when it can't be
/// read, or when it's too recent to trust - on file systems with coarse
/// times (FAT: 2 s) a change in the same tick as our listing wouldn't move
/// it.
pub fn dir_mtime(dir: &Path) -> Option<u64> {
    let m = fs::metadata(dir).ok()?.modified().ok()?;
    let ms = m.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64;
    (now.saturating_sub(ms) >= 3_000).then_some(ms)
}

pub fn file_size_and_mtime(p: &Path) -> (u64, u64) {
    match fs::metadata(p) {
        Ok(m) => {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            (m.len(), mtime)
        }
        Err(_) => (0, 0),
    }
}

/// Is this zip an MP3+G karaoke zip (one `.cdg` and one audio file)?
/// Reads only the zip's directory at the end of the file.
pub fn classify_zip(path: &Path) -> std::io::Result<bool> {
    let names = zip_entry_names(path)?;
    let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let cdgs = lower.iter().filter(|n| n.ends_with(".cdg")).count();
    let audio = lower
        .iter()
        .filter(|n| AUDIO_EXTS.iter().any(|e| n.ends_with(&format!(".{e}"))))
        .count();
    Ok(cdgs == 1 && audio == 1)
}

/// Lists the file names inside a zip by reading its central directory -
/// no decompression. Zip64 archives (> 4 GB, never karaoke zips) are
/// reported as an error.
pub fn zip_entry_names(path: &Path) -> std::io::Result<Vec<String>> {
    Ok(super::zipread::entries(path)?
        .into_iter()
        .map(|e| e.name)
        .collect())
}

/// Per-song name override set by the operator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameOverride {
    pub artist: String,
    pub title: String,
}

/// Artist/title for every song of one folder, in the order given.
/// `root` is the library root the folder belongs to (a song directly in
/// the root has no folder artist to fall back on). `swap` flips the
/// decided order for the whole folder (the operator's "swap for this
/// folder").
pub fn name_folder(
    folder: &Path,
    root: &Path,
    songs: &[FoundSong],
    order: NameOrder,
    swap: bool,
) -> Vec<naming::ParsedName> {
    let splits: Vec<SplitName> = songs.iter().map(|s| naming::split(&s.stem)).collect();
    let folder_name = if folder == root {
        String::new()
    } else {
        folder
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let mut decided = match order {
        NameOrder::Auto => naming::decide_order(&folder_name, &splits, NameOrder::ArtistTitle),
        o => o,
    };
    if swap {
        decided = match decided {
            NameOrder::TitleArtist => NameOrder::ArtistTitle,
            _ => NameOrder::TitleArtist,
        };
    }
    let folder_artist = (!folder_name.is_empty()).then_some(folder_name.as_str());
    splits
        .iter()
        .map(|s| naming::resolve(s, decided, folder_artist))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fresh empty temp folder for a test, removed on drop.
    pub(crate) struct TempDir(pub PathBuf);
    impl TempDir {
        pub(crate) fn new(label: &str) -> Self {
            let p = std::env::temp_dir().join(format!(
                "abyssal-cdg-host-test-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        pub(crate) fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, bytes).unwrap();
            p
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Writes a real (stored, uncompressed) zip with the given entry names.
    pub(crate) fn write_zip(path: &Path, names: &[&str]) {
        let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (*n, &b"x"[..])).collect();
        crate::zipfile::write_zip(path, &entries).unwrap();
    }

    #[test]
    fn pairs_files_into_songs() {
        let d = TempDir::new("pair");
        d.file("Queen - One Vision.cdg", b"c");
        d.file("Queen - One Vision.MP3", b"a"); // case-insensitive extension
        d.file("queen - one vision.mp4", b"v"); // same song, different case
        d.file("Toto - Africa.cdg", b"c"); // no audio
        d.file("Abba - SOS.mp4", b"v");
        d.file("Break Music.mp3", b"a"); // audio alone: not a song
        d.file(".DS_Store", b"junk");
        d.file("notes.txt", b"t");
        d.file("kvideos.tar.xz", b"t");
        write_zip(
            &d.0.join("Prince - Kiss.zip"),
            &["Prince - Kiss.cdg", "Prince - Kiss.mp3"],
        );
        write_zip(&d.0.join("Videos.zip"), &["a.mp4", "b.mp4"]); // not MP3+G
        d.file("Broken.zip", b"PK not really");
        fs::create_dir_all(d.0.join("Sub")).unwrap();
        fs::create_dir_all(d.0.join(".hidden")).unwrap();

        let scan = scan_folder(&d.0);
        let mut got: Vec<(String, String, bool)> = scan
            .songs
            .iter()
            .map(|s| (s.stem.clone(), s.files.label(), s.files.playable()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("Abba - SOS".into(), "MP4".into(), true),
                ("Prince - Kiss".into(), "MP3+G zip".into(), true),
                ("Queen - One Vision".into(), "MP4, MP3+G".into(), true),
                ("Toto - Africa".into(), "CDG (no audio)".into(), false),
            ]
        );
        assert_eq!(scan.subfolders, vec![d.0.join("Sub")]);
        assert_eq!(scan.skipped.len(), 1, "{:?}", scan.skipped);
        assert!(scan.skipped[0].path.ends_with("Broken.zip"));
        // The id is the folder + lowercase stem, whatever the files' case.
        let queen = scan
            .songs
            .iter()
            .find(|s| s.stem.starts_with("Queen"))
            .unwrap();
        assert_eq!(queen.id, d.0.join("queen - one vision"));
        assert_eq!(queen.files.primary(), queen.files.video.as_deref());
    }

    #[test]
    fn projects_and_lyrics_files_are_songs_when_nothing_else_is() {
        let d = TempDir::new("pair-render");
        d.file("Queen - Innuendo.abyzl", b"{}"); // a project alone
        d.file("Toto - Africa.lrc", b"[00:01.00]x");
        d.file("Toto - Africa.flac", b"a");
        d.file("Abba - SOS.txt", b"\xef\xbb\xbf\n#TITLE:SOS\n#BPM:120\n");
        d.file("Abba - SOS.ogg", b"a");
        d.file("Readme.txt", b"just some notes");
        d.file("Readme.mp3", b"a"); // a text file is not lyrics
        d.file("Lonely.lrc", b"[00:01.00]x"); // lyrics with no audio
                                              // Exported next to its project: the .cdg plays.
        d.file("Prince - Kiss.abyzl", b"{}");
        d.file("Prince - Kiss.cdg", b"c");
        d.file("Prince - Kiss.mp3", b"a");
        d.file("Prince - Kiss.lrc", b"[00:01.00]x");
        let scan = scan_folder(&d.0);
        let mut got: Vec<(String, String, bool)> = scan
            .songs
            .iter()
            .map(|s| (s.stem.clone(), s.files.label(), s.files.rendered()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("Abba - SOS".into(), "UltraStar + OGG".into(), true),
                ("Prince - Kiss".into(), "MP3+G".into(), false),
                ("Queen - Innuendo".into(), "Abyssal project".into(), true),
                ("Toto - Africa".into(), "LRC + FLAC".into(), true),
            ]
        );
        assert!(scan.songs.iter().all(|s| s.files.playable()));
        let toto = scan
            .songs
            .iter()
            .find(|s| s.stem.starts_with("Toto"))
            .unwrap();
        assert_eq!(toto.files.primary(), toto.files.lyrics.as_deref());
    }

    #[test]
    fn unreadable_folder_is_skipped_not_fatal() {
        let scan = scan_folder(Path::new("/definitely/not/a/folder"));
        assert!(scan.songs.is_empty());
        assert_eq!(scan.skipped.len(), 1);
    }

    #[test]
    fn zip_listing() {
        let d = TempDir::new("zip");
        let p = d.0.join("a.zip");
        write_zip(&p, &["x.cdg", "x.mp3", "readme.txt"]);
        assert_eq!(
            zip_entry_names(&p).unwrap(),
            vec!["x.cdg", "x.mp3", "readme.txt"]
        );
        // An extra readme doesn't matter: one .cdg + one audio file.
        assert!(classify_zip(&p).unwrap());
        let p2 = d.0.join("b.zip");
        write_zip(&p2, &["Song.CDG", "Song.mp3"]);
        assert!(classify_zip(&p2).unwrap());
        let empty = d.file("empty.zip", b"");
        assert!(zip_entry_names(&empty).is_err());
    }

    #[test]
    fn names_a_folder_with_auto_order_and_swap() {
        let root = Path::new("/lib");
        let folder = Path::new("/lib/Queen");
        let songs: Vec<FoundSong> = ["One Vision - Queen", "Innuendo - Queen", "Napoleon"]
            .iter()
            .map(|stem| FoundSong {
                id: folder.join(stem.to_lowercase()),
                stem: stem.to_string(),
                files: SongFiles::default(),
                size: 0,
                mtime_ms: 0,
            })
            .collect();
        let names = name_folder(folder, root, &songs, NameOrder::Auto, false);
        assert_eq!(names[0].artist, "Queen");
        assert_eq!(names[0].title, "One Vision");
        assert_eq!(names[2].artist, "Queen"); // one part: folder is the artist
        assert_eq!(names[2].title, "Napoleon");
        let swapped = name_folder(folder, root, &songs, NameOrder::Auto, true);
        assert_eq!(swapped[0].artist, "One Vision");
        // Songs directly in the root have no folder artist.
        let at_root = name_folder(root, root, &songs[2..], NameOrder::ArtistTitle, false);
        assert_eq!(at_root[0].artist, "");
    }
}
