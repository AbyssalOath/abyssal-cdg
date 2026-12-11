//! The library as last scanned, saved to disk so a big library (a NAS with
//! thousands of songs) is there the moment Host mode opens, instead of
//! after a full scan. The library thread checks it against the disk right
//! after (see `worker.rs`: folders whose modified time hasn't changed
//! aren't listed again).
//!
//! It's only ever a head start: missing, unreadable, from another version
//! or for other folders, it's ignored and the library is scanned as usual.
//! Saved as `host-library-cache.json` next to the song numbers; paths are
//! stored relative to their folder to keep it small.

use super::library::{FolderScan, FoundSong, Skipped, SongFiles};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CACHE_FILENAME: &str = "host-library-cache.json";
/// Bump when the format or what a scan finds changes: an old cache is
/// then ignored.
/// 2: projects and lyrics files (an older cache has none, so it's read
/// again).
const VERSION: u32 = 2;

#[derive(Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    folders: Vec<CachedFolder>,
}

#[derive(Serialize, Deserialize)]
struct CachedFolder {
    path: PathBuf,
    /// The folder's modified time when it was listed (ms since 1970).
    /// `None`: don't trust it - list the folder again next time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mtime: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    songs: Vec<CachedSong>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    skipped: Vec<(String, String)>,
    /// Subfolder names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subs: Vec<String>,
}

/// File names, not paths: they're all in the folder.
#[derive(Serialize, Deserialize)]
struct CachedSong {
    stem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    video: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cdg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    audio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lyrics: Option<String>,
    size: u64,
    mtime: u64,
}

/// One cached folder: its scan and modified time.
pub struct Cached {
    pub scan: FolderScan,
    pub mtime: Option<u64>,
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Saves the folders (temp file + rename, so a crash never leaves half a
/// file).
pub fn save<'a>(
    path: &Path,
    folders: impl Iterator<Item = (&'a PathBuf, &'a FolderScan, Option<u64>)>,
) -> std::io::Result<()> {
    let folders = folders
        .map(|(dir, scan, mtime)| CachedFolder {
            path: dir.clone(),
            mtime,
            songs: scan
                .songs
                .iter()
                .map(|s| CachedSong {
                    stem: s.stem.clone(),
                    video: s.files.video.as_deref().map(name_of),
                    cdg: s.files.cdg.as_deref().map(name_of),
                    audio: s.files.audio.as_deref().map(name_of),
                    zip: s.files.zip.as_deref().map(name_of),
                    project: s.files.project.as_deref().map(name_of),
                    lyrics: s.files.lyrics.as_deref().map(name_of),
                    size: s.size,
                    mtime: s.mtime_ms,
                })
                .collect(),
            skipped: scan
                .skipped
                .iter()
                .map(|s| {
                    // "" = the folder itself (it couldn't be read).
                    let n = if s.path == *dir {
                        String::new()
                    } else {
                        name_of(&s.path)
                    };
                    (n, s.reason.clone())
                })
                .collect(),
            subs: scan.subfolders.iter().map(|p| name_of(p)).collect(),
        })
        .collect();
    let json = serde_json::to_vec(&CacheFile {
        version: VERSION,
        folders,
    })
    .map_err(std::io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}

/// Loads the cached folders that are under one of `roots`. Empty if there's
/// no usable cache.
pub fn load(path: &Path, roots: &[PathBuf]) -> BTreeMap<PathBuf, Cached> {
    let Ok(bytes) = std::fs::read(path) else {
        return BTreeMap::new();
    };
    let Ok(file) = serde_json::from_slice::<CacheFile>(&bytes) else {
        return BTreeMap::new();
    };
    if file.version != VERSION {
        return BTreeMap::new();
    }
    file.folders
        .into_iter()
        .filter(|f| roots.iter().any(|r| f.path.starts_with(r)))
        .map(|f| {
            let dir = f.path;
            let file = |n: Option<String>| n.map(|n| dir.join(n));
            let scan = FolderScan {
                songs: f
                    .songs
                    .into_iter()
                    .map(|s| FoundSong {
                        // As `library::scan_folder` makes it.
                        id: dir.join(s.stem.to_lowercase()),
                        files: SongFiles {
                            video: file(s.video),
                            cdg: file(s.cdg),
                            audio: file(s.audio),
                            zip: file(s.zip),
                            project: file(s.project),
                            lyrics: file(s.lyrics),
                        },
                        stem: s.stem,
                        size: s.size,
                        mtime_ms: s.mtime,
                    })
                    .collect(),
                skipped: f
                    .skipped
                    .into_iter()
                    .map(|(n, reason)| Skipped {
                        path: if n.is_empty() {
                            dir.clone()
                        } else {
                            dir.join(n)
                        },
                        reason,
                    })
                    .collect(),
                subfolders: f.subs.into_iter().map(|n| dir.join(n)).collect(),
            };
            (
                dir,
                Cached {
                    scan,
                    mtime: f.mtime,
                },
            )
        })
        .collect()
}

/// Deletes the cache (part of "remove Host data").
pub fn remove(dir: &Path) {
    let p = dir.join(CACHE_FILENAME);
    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(p.with_extension("json.tmp"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::{self, tests::TempDir};

    #[test]
    fn a_scan_comes_back_exactly() {
        let d = TempDir::new("cache");
        d.file("lib/Queen/Queen - One Vision.mp4", b"v");
        d.file("lib/Queen/queen - one vision.cdg", b"c");
        d.file("lib/Pairs/ABBA - SOS.cdg", b"c");
        d.file("lib/Pairs/ABBA - SOS.mp3", b"a");
        d.file("lib/Pairs/Sub Folder/x.txt", b"");
        d.file("lib/Pairs/Bad - Zip.zip", b"not a zip");
        let lib = d.0.join("lib");
        let mut folders = BTreeMap::new();
        for dir in [lib.clone(), lib.join("Queen"), lib.join("Pairs")] {
            folders.insert(dir.clone(), (library::scan_folder(&dir), Some(123)));
        }
        let path = d.0.join(CACHE_FILENAME);
        save(&path, folders.iter().map(|(k, (s, m))| (k, s, *m))).unwrap();
        let back = load(&path, std::slice::from_ref(&lib));
        assert_eq!(back.len(), 3);
        for (dir, (scan, mtime)) in &folders {
            let c = &back[dir];
            assert_eq!(&c.scan, scan, "{}", dir.display());
            assert_eq!(c.mtime, *mtime);
        }
        assert!(
            !back[&lib.join("Pairs")].scan.skipped.is_empty(),
            "skipped too"
        );
    }

    #[test]
    fn unusable_caches_are_ignored() {
        let d = TempDir::new("cache-bad");
        let path = d.0.join(CACHE_FILENAME);
        let roots = [d.0.clone()];
        assert!(load(&path, &roots).is_empty(), "none yet");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(load(&path, &roots).is_empty(), "damaged");
        std::fs::write(&path, br#"{"version": 999, "folders": []}"#).unwrap();
        assert!(load(&path, &roots).is_empty(), "another version");
        let other = d.0.join("elsewhere");
        save(&path, [(&other, &FolderScan::default(), None)].into_iter()).unwrap();
        assert!(
            load(&path, &[d.0.join("lib")]).is_empty(),
            "not one of the folders now"
        );
        remove(&d.0);
        assert!(!path.exists());
    }
}
