//! Even volumes from song to song, for Host mode: old CD+G rips are often
//! much quieter than new karaoke videos.
//!
//! - **Leveling**: how loud a song sounds is measured when it's loaded (its
//!   audio is in memory by then, see `player.rs`), the way broadcasters do
//!   it: ITU-R BS.1770, in LUFS. It's then played louder or quieter to land
//!   on the same level as the others. Only the playback volume changes;
//!   files are never touched. Background music from folders is matched to
//!   the songs the same way ([`music_volume`]).
//!   A quiet song whose peaks leave no room has those softened as it plays
//!   (`limiter.rs`), unless the host turned that off.
//! - **Song volumes**: what the host sets for a song by ear, on top of
//!   that, kept by song number for every singer and night.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The level songs are brought to, in LUFS: the streaming services' level.
/// Most songs are louder than this, so they're turned down, which is always
/// safe. Turning a quiet one up only works as far as its peaks allow. (It
/// was -18 until 0.5.0: songs came out so much quieter that hosts turned
/// the whole mixer up, microphones included.)
pub const TARGET: f64 = -14.0;
/// The most a song is turned up or down, in dB.
const MAX_UP: f64 = 12.0;
const MAX_DOWN: f64 = 20.0;
/// Peaks stay this far under full scale when a song is turned up, in dB.
pub const PEAK: f64 = -1.0;
/// How far past that a song is turned up when its loudest moments are
/// softened (`limiter.rs`), in dB. Much more, and it would sound squashed.
const MAX_SOFTEN: f64 = 8.0;

/// How far the host can turn one song up or down, in dB.
pub const MAX_SONG_DB: i8 = 12;

pub const VOLUMES_FILENAME: &str = "host-song-volumes.json";

/// dB as a factor for the samples.
pub fn factor(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A second-order filter, one per channel.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// BS.1770's "K" weighting, about how loud the ear finds each pitch: a lift
/// for the highs, then a cut for the lowest bass. The standard lists it for
/// 48 kHz only; these are the analog filters behind those numbers, so any
/// rate works.
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let k = |f: f64| (std::f64::consts::PI * f / rate as f64).tan();
    let z = [0.0; 2];
    let (k1, q1) = (k(1681.974450955533), 0.7071752369554196);
    let vh = 10f64.powf(3.999843853973347 / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let n = 1.0 + k1 / q1 + k1 * k1;
    let shelf = Biquad {
        b: [
            (vh + vb * k1 / q1 + k1 * k1) / n,
            2.0 * (k1 * k1 - vh) / n,
            (vh - vb * k1 / q1 + k1 * k1) / n,
        ],
        a: [2.0 * (k1 * k1 - 1.0) / n, (1.0 - k1 / q1 + k1 * k1) / n],
        z,
    };
    let (k2, q2) = (k(38.13547087602444), 0.5003270373238773);
    let n = 1.0 + k2 / q2 + k2 * k2;
    let high_pass = Biquad {
        b: [1.0, -2.0, 1.0],
        a: [2.0 * (k2 * k2 - 1.0) / n, (1.0 - k2 / q2 + k2 * k2) / n],
        z,
    };
    [shelf, high_pass]
}

fn lufs(power: f64) -> f64 {
    -0.691 + 10.0 * power.log10()
}

/// How loud `audio` is overall, in LUFS. `None` if it's silent or under
/// 0.4 seconds long. Quiet stretches (an intro's silence, a pause) don't
/// count, as the standard has it.
pub(super) fn measure(audio: &[i16], channels: u16, rate: u32) -> Option<f64> {
    let ch = channels.max(1) as usize;
    // Below 8 kHz the filters make no sense (and no song is).
    if rate < 8_000 {
        return None;
    }
    // Mono plays from both speakers. In 5.1 the bass channel doesn't count.
    let weight = |c: usize| match (ch, c) {
        (1, _) => 2.0,
        (6, 3) => 0.0,
        _ => 1.0,
    };
    let mut filters = vec![k_weighting(rate); ch];
    let step = rate as usize / 10;
    // Power in each tenth of a second, then in 0.4 s blocks, one starting
    // every tenth.
    let tenths: Vec<f64> = audio
        .chunks_exact(step * ch)
        .map(|part| {
            let mut sums = vec![0.0; ch];
            for frame in part.chunks_exact(ch) {
                for ((x, f), sum) in frame.iter().zip(&mut filters).zip(&mut sums) {
                    let y = f[0].run(*x as f64 / 32768.0);
                    let y = f[1].run(y);
                    *sum += y * y;
                }
            }
            let total: f64 = sums.iter().enumerate().map(|(c, s)| s * weight(c)).sum();
            total / step as f64
        })
        .collect();
    let blocks: Vec<f64> = tenths
        .windows(4)
        .map(|w| w.iter().sum::<f64>() / 4.0)
        .collect();
    let mean_over = |gate: f64| {
        let loud = blocks.iter().filter(|&&p| p > 0.0 && lufs(p) > gate);
        let (n, sum) = loud.fold((0u32, 0.0), |(n, s), p| (n + 1, s + p));
        (n > 0).then(|| lufs(sum / n as f64))
    };
    let first = mean_over(-70.0)?;
    mean_over((first - 10.0).max(-70.0))
}

/// What [`level`] finds out about a recording.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    /// How much to turn it up (or down, negative) to match the others, in
    /// dB. 0 if it can't be told. This may take softening its loudest
    /// moments: see [`Level::up`].
    pub db: f32,
    /// How far it can be turned up before its peaks distort, in dB.
    pub room: f32,
}

impl Level {
    /// How much to turn a song up (or down), if its loudest moments may be
    /// softened or not.
    pub fn up(self, soften: bool) -> f32 {
        if soften {
            self.db
        } else {
            self.db.min(self.room)
        }
    }

    /// Matching the others takes softening.
    pub fn softened(self, soften: bool) -> bool {
        soften && self.db > self.room + 0.5
    }
}

/// What a recording measures, for [`level`] and the loudness report
/// (`loud_report.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// In LUFS. `None`: silent, or too short to tell.
    pub loud: Option<f32>,
    pub level: Level,
}

impl Reading {
    /// How far under the others the song still is once leveled, in dB.
    pub fn short(&self, soften: bool) -> f32 {
        let loud = self.loud.unwrap_or(TARGET as f32);
        (TARGET as f32 - loud - self.level.up(soften)).max(0.0)
    }
}

/// Measures a recording to play it as loud as the others.
pub fn level(audio: &[i16], channels: u16, rate: u32) -> Level {
    read(audio, channels, rate).level
}

pub fn read(audio: &[i16], channels: u16, rate: u32) -> Reading {
    let peak = audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
    let room = (PEAK - 20.0 * (peak.max(1) as f64 / 32768.0).log10()).max(0.0);
    let loud = measure(audio, channels, rate);
    let db = loud.map_or(0.0, |loud| {
        (TARGET - loud)
            .clamp(-MAX_DOWN, MAX_UP)
            .min(room + MAX_SOFTEN)
    });
    Reading {
        loud: loud.map(|l| l as f32),
        level: Level {
            db: db as f32,
            room: room as f32,
        },
    }
}

/// How loud to play a background track: the music slider (1 = as loud as
/// the songs, if `on`), but never so loud that its peaks distort.
pub fn music_volume(slider: f32, level: Level, on: bool) -> f32 {
    let db = if on { level.db } else { 0.0 };
    (slider * factor(db)).min(factor(level.room))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct VolumesFile {
    /// dB, by song number. Only songs the host changed.
    #[serde(default)]
    db: BTreeMap<u32, i8>,
}

/// The volumes the host set for songs.
#[derive(Debug, Default)]
pub struct SongVolumes {
    file: VolumesFile,
    dir: Option<PathBuf>,
}

impl SongVolumes {
    /// The saved volumes (none if there's no file, or it can't be read).
    pub fn load(dir: Option<&Path>) -> SongVolumes {
        SongVolumes {
            file: dir
                .and_then(|d| std::fs::read(d.join(VOLUMES_FILENAME)).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default(),
            dir: dir.map(Path::to_path_buf),
        }
    }

    pub fn get(&self, number: u32) -> i8 {
        let db = self.file.db.get(&number).copied().unwrap_or(0);
        db.clamp(-MAX_SONG_DB, MAX_SONG_DB)
    }

    /// Sets and saves a song's volume (0 forgets it).
    pub fn set(&mut self, number: u32, db: i8) -> std::io::Result<()> {
        match db.clamp(-MAX_SONG_DB, MAX_SONG_DB) {
            0 => self.file.db.remove(&number),
            db => self.file.db.insert(number, db),
        };
        let Some(dir) = &self.dir else { return Ok(()) };
        let text = serde_json::to_string_pretty(&self.file).expect("serializes");
        let tmp = dir.join(format!("{VOLUMES_FILENAME}.tmp"));
        std::fs::create_dir_all(dir)?;
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, dir.join(VOLUMES_FILENAME))
    }
}

/// Deletes the saved volumes ("Turn off and remove Host data").
pub fn remove(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(VOLUMES_FILENAME));
    let _ = std::fs::remove_file(dir.join(format!("{VOLUMES_FILENAME}.tmp")));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    /// `secs` of a 997 Hz tone at `db` under full scale, in `on` of
    /// `channels`.
    fn tone(rate: u32, channels: usize, on: usize, secs: f64, db: f64) -> Vec<i16> {
        let amp = 32767.0 * 10f64.powf(db / 20.0);
        let frames = (rate as f64 * secs) as usize;
        (0..frames * channels)
            .map(|i| {
                let t = (i / channels) as f64 / rate as f64;
                let x = (t * 997.0 * std::f64::consts::TAU).sin();
                if i % channels < on {
                    (x * amp) as i16
                } else {
                    0
                }
            })
            .collect()
    }

    #[test]
    fn measures_as_the_standard_says() {
        // The filters are the ones BS.1770 lists for 48 kHz.
        let [shelf, high_pass] = k_weighting(48_000);
        let listed = [
            (shelf.b[0], 1.53512485958697),
            (shelf.b[1], -2.69169618940638),
            (shelf.b[2], 1.19839281085285),
            (shelf.a[0], -1.69065929318241),
            (shelf.a[1], 0.73248077421585),
            (high_pass.a[0], -1.99004745483398),
            (high_pass.a[1], 0.99007225036621),
        ];
        for (ours, theirs) in listed {
            assert!((ours - theirs).abs() < 1e-6, "{ours} {theirs}");
        }
        // BS.1770's own check: a full-scale 997 Hz tone in one channel
        // reads -3.01, at any sample rate.
        for rate in [22_050, 44_100, 48_000] {
            let l = measure(&tone(rate, 2, 1, 2.0, 0.0), 2, rate).unwrap();
            assert!((l + 3.01).abs() < 0.1, "{rate}: {l}");
        }
        // Both channels: 3 dB more; mono plays from both, so the same.
        let both = measure(&tone(44_100, 2, 2, 2.0, -20.0), 2, 44_100).unwrap();
        let mono = measure(&tone(44_100, 1, 1, 2.0, -20.0), 1, 44_100).unwrap();
        assert!((both + 20.0).abs() < 0.1 && (mono - both).abs() < 0.01);
        // Silence before a song changes next to nothing.
        let mut late = vec![0i16; 44_100 * 2 * 5];
        late.extend(tone(44_100, 2, 2, 5.0, -20.0));
        let late = measure(&late, 2, 44_100).unwrap();
        assert!((late - both).abs() < 0.3, "{late}");
        assert_eq!(measure(&[0; 88_200], 2, 44_100), None);
        assert_eq!(measure(&[], 2, 44_100), None);
    }

    #[test]
    fn songs_land_on_the_same_level_without_distorting() {
        let level = |db| super::level(&tone(44_100, 2, 2, 2.0, db), 2, 44_100).db;
        assert!((level(-6.0) + 8.0).abs() < 0.1, "loud: down to -14");
        assert!((level(-24.0) - 10.0).abs() < 0.1, "quiet: up to -14");
        assert_eq!(level(-50.0), MAX_UP as f32, "only so far");
        // Quiet with one loud peak: there's no room to turn it up, unless
        // that's softened, and then only so far.
        let mut spiky = tone(44_100, 2, 2, 2.0, -30.0);
        spiky[1000] = i16::MIN;
        let l = super::level(&spiky, 2, 44_100);
        assert_eq!((l.up(false), l.up(true)), (0.0, MAX_SOFTEN as f32));
        assert!(l.softened(true) && !l.softened(false));
        assert_eq!(super::level(&[0; 88_200], 2, 44_100).db, 0.0, "silence");
    }

    #[test]
    fn background_music_matches_the_songs() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.02, "{a} {b}");
        // A loud and a quiet track, with the slider at 100%: both come out
        // at the songs' level (a tone at -14 dB reads -14 LUFS).
        for db in [-4.0, -24.0] {
            let l = level(&tone(44_100, 2, 2, 2.0, db), 2, 44_100);
            let out = db as f32 + 20.0 * music_volume(1.0, l, true).log10();
            assert!((out + 14.0).abs() < 0.1, "{db}: {out}");
            near(music_volume(0.5, l, true), factor(l.db) / 2.0);
        }
        // Not leveled: the file's own volume.
        let loud = Level {
            db: -8.0,
            room: 0.0,
        };
        near(music_volume(0.6, loud, false), 0.6);
        // Over 100%, up to where it would distort.
        near(music_volume(1.5, loud, true), 1.5 * factor(-8.0));
        near(music_volume(1.5, loud, false), 1.0);
        let quiet = Level { db: 6.0, room: 7.0 };
        near(music_volume(1.5, quiet, true), factor(7.0));
    }

    #[test]
    fn song_volumes_are_kept() {
        let d = TempDir::new("song-volumes");
        let mut v = SongVolumes::load(Some(&d.0));
        v.set(7, -3).unwrap();
        v.set(8, 100).unwrap();
        v.set(9, 2).unwrap();
        v.set(9, 0).unwrap();
        let back = SongVolumes::load(Some(&d.0));
        assert_eq!((back.get(7), back.get(8), back.get(9)), (-3, 12, 0));
        assert_eq!(back.file.db.len(), 2);
        std::fs::write(d.0.join(VOLUMES_FILENAME), "junk").unwrap();
        assert_eq!(SongVolumes::load(Some(&d.0)).get(7), 0);
        remove(&d.0);
        assert!(!d.0.join(VOLUMES_FILENAME).exists());
    }
}
