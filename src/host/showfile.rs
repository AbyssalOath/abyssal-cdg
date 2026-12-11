//! Saving tonight's show (singers, queues, rotation, history) so a crash,
//! power cut or accidental close loses nothing.
//!
//! Saved after every change. Each save writes a temp file, flushes it to
//! disk, keeps the previous save as `.bak`, then moves the new one into
//! place - so at every instant at least one complete copy exists. Loading
//! takes the first that reads: the save, the temp file (a crash between
//! the two moves), the backup.

use super::rotation::Show;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SHOW_FILENAME: &str = "show.json";

fn paths(dir: &Path) -> [PathBuf; 3] {
    let main = dir.join(SHOW_FILENAME);
    [
        main.clone(),
        main.with_extension("json.tmp"),
        main.with_extension("json.bak"),
    ]
}

/// Tonight's show as last saved, or a new one.
pub fn load(dir: Option<&Path>) -> Show {
    let Some(dir) = dir else {
        return Show::default();
    };
    paths(dir)
        .iter()
        .find_map(|p| {
            std::fs::read_to_string(p)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
        })
        .unwrap_or_default()
}

/// Saves the show. Errors are returned so the operator can be told (once);
/// the show carries on either way.
pub fn save(dir: Option<&Path>, show: &Show) -> std::io::Result<()> {
    let Some(dir) = dir else { return Ok(()) };
    std::fs::create_dir_all(dir)?;
    let [main, tmp, bak] = paths(dir);
    let json = serde_json::to_vec(show).map_err(std::io::Error::other)?;
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
    }
    if main.exists() {
        std::fs::rename(&main, &bak)?;
    }
    std::fs::rename(&tmp, &main)?;
    Ok(())
}

/// Deletes the saved show (part of "remove Host data").
pub fn remove(dir: &Path) {
    for p in paths(dir) {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use crate::host::rotation::SongRef;

    fn sample() -> Show {
        let mut sh = Show::default();
        let a = sh.add_singer("Alex").unwrap();
        sh.queue_song(
            a,
            SongRef {
                id: "/lib/x.mp4".into(),
                number: 7,
                artist: "Toto".into(),
                title: "Africa".into(),
            },
            None,
            false,
        )
        .unwrap();
        sh
    }

    #[test]
    fn saves_and_loads() {
        let d = TempDir::new("show-save");
        assert_eq!(load(Some(&d.0)), Show::default());
        let sh = sample();
        save(Some(&d.0), &sh).unwrap();
        assert_eq!(load(Some(&d.0)), sh);
        // A second save keeps the first as the backup.
        let mut sh2 = sh.clone();
        sh2.add_singer("Bo").unwrap();
        save(Some(&d.0), &sh2).unwrap();
        assert_eq!(load(Some(&d.0)), sh2);
        let [_, _, bak] = paths(&d.0);
        assert!(bak.exists());
    }

    #[test]
    fn survives_a_crash_at_any_step() {
        let d = TempDir::new("show-crash");
        let sh = sample();
        save(Some(&d.0), &sh).unwrap();
        let [main, tmp, bak] = paths(&d.0);
        // Crash after "move the old save to .bak", before "move the new one
        // in": only the temp file and the backup exist.
        std::fs::copy(&main, &tmp).unwrap();
        std::fs::rename(&main, &bak).unwrap();
        assert_eq!(load(Some(&d.0)), sh);
        // Torn main file (power cut on a filesystem that lies): falls back.
        std::fs::write(&main, "{\"singers\": [").unwrap();
        std::fs::remove_file(&tmp).unwrap();
        assert_eq!(load(Some(&d.0)), sh);
        remove(&d.0);
        assert_eq!(load(Some(&d.0)), Show::default());
    }
}
