//! "Open in the editor": taking a song from the Host library back to the
//! editor, to fix its timing and export it again.
//!
//! What it opens, best first:
//!
//! 1. **The song's project**: an `.abyzl` with the same name next to the
//!    song's file (`Queen - One Vision.abyzl` beside `Queen - One
//!    Vision.cdg`), or one of the editor's recent projects with the same
//!    artist and title. That's the song exactly as it was made.
//! 2. **A `.cdg` and its audio**, for a song made somewhere else: the audio
//!    is loaded and the `.cdg` is kept, so once the lyrics are in, "Import
//!    timing from this song's .cdg" copies its timing (`cdg_import.rs`).
//! 3. **An `.lrc` or UltraStar file and its audio**: both are loaded, timing
//!    included.
//!
//! A video or an MP3+G zip with no project has nothing the editor can use,
//! so the menu item explains that instead.

use super::search::normalize;
use super::worker::Song;
use std::path::{Path, PathBuf};

use crate::project::FILE_EXTENSION as PROJECT_EXT;

/// What "Open in the editor" opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorSource {
    /// An editor project.
    Project(PathBuf),
    /// A `.cdg` and its audio, with no project.
    Cdg {
        audio: PathBuf,
        cdg: PathBuf,
        artist: String,
        title: String,
    },
    /// An `.lrc` or UltraStar file and its audio, with no project.
    Lyrics {
        audio: PathBuf,
        lyrics: PathBuf,
        artist: String,
        title: String,
    },
}

/// An editor project the Host screen knows about (from the editor's recent
/// projects), with its artist and title folded for matching.
#[derive(Clone, Debug)]
pub struct KnownProject {
    pub path: PathBuf,
    artist: String,
    title: String,
}

impl KnownProject {
    pub fn new(path: PathBuf, artist: &str, title: &str) -> Self {
        KnownProject {
            path,
            artist: normalize(artist),
            title: normalize(title),
        }
    }
}

/// Reads the artist and title of each project in `paths` (the editor's
/// recent projects, at most a handful). Projects that are gone or don't
/// parse are skipped.
pub fn known_projects(paths: &[PathBuf]) -> Vec<KnownProject> {
    #[derive(serde::Deserialize)]
    struct Names {
        #[serde(default)]
        artist: String,
        #[serde(default)]
        title: String,
    }
    paths
        .iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(p).ok()?;
            let n: Names = serde_json::from_str(&text).ok()?;
            Some(KnownProject::new(p.clone(), &n.artist, &n.title))
        })
        .collect()
}

/// The project next to `file` with the same name, if there is one.
fn project_beside(file: &Path) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_string_lossy().to_lowercase();
    let dir = file.parent()?;
    // Same name, any case of the extension (and of the name, on file
    // systems that ignore case anyway).
    let direct = dir.join(format!(
        "{}.{PROJECT_EXT}",
        file.file_stem()?.to_string_lossy()
    ));
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let p = e.path();
        let ext = p.extension()?.to_string_lossy().to_lowercase();
        let same = ext == PROJECT_EXT && p.file_stem()?.to_string_lossy().to_lowercase() == stem;
        (same && p.is_file()).then_some(p)
    })
}

/// What "Open in the editor" would open for `song`, or `None` if there's
/// nothing the editor can use.
pub fn source_for(song: &Song, known: &[KnownProject]) -> Option<EditorSource> {
    let files = &song.files;
    let beside = [
        &files.project,
        &files.cdg,
        &files.video,
        &files.zip,
        &files.lyrics,
        &files.audio,
    ]
    .into_iter()
    .flatten()
    .find_map(|f| project_beside(f));
    if let Some(p) = beside {
        return Some(EditorSource::Project(p));
    }
    let (artist, title) = (normalize(&song.artist), normalize(&song.title));
    if !title.is_empty() {
        if let Some(k) = known
            .iter()
            .find(|k| k.artist == artist && k.title == title && k.path.is_file())
        {
            return Some(EditorSource::Project(k.path.clone()));
        }
    }
    match (&files.cdg, &files.lyrics, &files.audio) {
        (Some(cdg), _, Some(audio)) => Some(EditorSource::Cdg {
            audio: audio.clone(),
            cdg: cdg.clone(),
            artist: song.artist.clone(),
            title: song.title.clone(),
        }),
        (None, Some(lyrics), Some(audio)) => Some(EditorSource::Lyrics {
            audio: audio.clone(),
            lyrics: lyrics.clone(),
            artist: song.artist.clone(),
            title: song.title.clone(),
        }),
        _ => None,
    }
}

/// Why a song can't be opened in the editor (for the menu item's hover).
pub const NOTHING_TO_OPEN: &str = "No project was found for this song, and a video or zip has no \
     timing the editor can read. To open it from here, keep its project (.abyzl) next to it with \
     the same name, or open the project in the editor once so it's in Recent.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use crate::host::library::SongFiles;

    fn song(files: SongFiles, artist: &str, title: &str) -> Song {
        Song {
            number: 1,
            artist: artist.into(),
            title: title.into(),
            disc_id: None,
            id: files.primary().unwrap().to_path_buf(),
            files,
            folder: PathBuf::new(),
            folder_label: String::new(),
            root: 0,
            overridden: false,
            folder_swapped: false,
            search_key: String::new(),
            sort_artist: String::new(),
            sort_title: String::new(),
            copies: 1,
            copy_of: None,
        }
    }

    #[test]
    fn finds_the_project_beside_a_song_then_a_recent_one_then_the_cdg() {
        let d = TempDir::new("to-editor");
        let cdg = d.file("Queen - One Vision.cdg", b"c");
        let mp3 = d.file("Queen - One Vision.mp3", b"a");
        let s = song(
            SongFiles {
                cdg: Some(cdg.clone()),
                audio: Some(mp3.clone()),
                ..Default::default()
            },
            "Queen",
            "One Vision",
        );
        // Nothing else: the .cdg and its audio.
        assert_eq!(
            source_for(&s, &[]),
            Some(EditorSource::Cdg {
                audio: mp3.clone(),
                cdg: cdg.clone(),
                artist: "Queen".into(),
                title: "One Vision".into(),
            })
        );
        // A recent project for the same song, elsewhere, spelled differently.
        let elsewhere = d.file(
            "projects/vision.abyzl",
            br#"{"artist":"QUEEN","title":"One Vision!","other":1}"#,
        );
        let known = known_projects(&[elsewhere.clone(), d.0.join("gone.abyzl")]);
        assert_eq!(known.len(), 1);
        assert_eq!(
            source_for(&s, &known),
            Some(EditorSource::Project(elsewhere))
        );
        // One beside the song wins, whatever the case of its name.
        let beside = d.file("queen - one vision.ABYZL", b"{}");
        let found = source_for(&s, &known);
        assert!(
            matches!(&found, Some(EditorSource::Project(p)) if p.file_name() == beside.file_name()),
            "{found:?}"
        );
    }

    #[test]
    fn lyrics_files_open_with_their_audio() {
        let d = TempDir::new("to-editor-lrc");
        let lrc = d.file("Toto - Africa.lrc", b"[00:01.00]x");
        let flac = d.file("Toto - Africa.flac", b"a");
        let s = song(
            SongFiles {
                lyrics: Some(lrc.clone()),
                audio: Some(flac.clone()),
                ..Default::default()
            },
            "Toto",
            "Africa",
        );
        assert_eq!(
            source_for(&s, &[]),
            Some(EditorSource::Lyrics {
                audio: flac,
                lyrics: lrc,
                artist: "Toto".into(),
                title: "Africa".into(),
            })
        );
        // A project alone opens itself.
        let p = d.file("Abba - SOS.abyzl", b"{}");
        let s = song(
            SongFiles {
                project: Some(p.clone()),
                ..Default::default()
            },
            "Abba",
            "SOS",
        );
        assert_eq!(source_for(&s, &[]), Some(EditorSource::Project(p)));
    }

    #[test]
    fn a_video_or_zip_needs_a_project() {
        let d = TempDir::new("to-editor-video");
        let mp4 = d.file("Toto - Africa.mp4", b"v");
        let zip = d.file("Abba - SOS.zip", b"z");
        let video = song(
            SongFiles {
                video: Some(mp4),
                ..Default::default()
            },
            "Toto",
            "Africa",
        );
        let zipped = song(
            SongFiles {
                zip: Some(zip),
                ..Default::default()
            },
            "Abba",
            "SOS",
        );
        assert_eq!(source_for(&video, &[]), None);
        assert_eq!(source_for(&zipped, &[]), None);
        // A nameless project never matches a nameless song.
        let blank = d.file("p/blank.abyzl", br#"{"artist":"","title":""}"#);
        let nameless = song(video.files.clone(), "", "");
        assert_eq!(source_for(&nameless, &known_projects(&[blank])), None);
        let p = d.file("Toto - Africa.abyzl", b"{}");
        assert_eq!(source_for(&video, &[]), Some(EditorSource::Project(p)));
    }
}
