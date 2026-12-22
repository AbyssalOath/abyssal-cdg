//! The sound board: pads that play a sound over whatever's on (a song,
//! background music), each with its own volume, and a volume for the
//! board. On the Host screen, on F1 to F8, and on the KJ's phone remote.
//!
//! The built-in sounds are made here, from sine waves and noise (like the
//! wheel's ticks), so they're the app's own: nothing to license. The
//! host's own sounds are copied into the data folder (so the file can
//! move) and decoded when first played.

use super::loudness;
use rodio::Source;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The built-in sounds' sample rate (mono).
pub const RATE: u32 = 44_100;
/// The host's own sounds: longest file taken, and most of it played.
pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_SECS: u32 = 60;
/// Pads on the keyboard (F1 to F8).
pub const KEYS: usize = 8;
/// Most pads on the board.
pub const MAX_PADS: usize = 24;
/// The folder (in the data folder) the host's own sounds are copied to.
pub const FOLDER: &str = "host-sounds";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Builtin {
    Applause,
    AirHorn,
    DrumRoll,
    Rimshot,
    Ding,
    Fanfare,
}

impl Builtin {
    pub const ALL: [Builtin; 6] = [
        Builtin::Applause,
        Builtin::AirHorn,
        Builtin::DrumRoll,
        Builtin::Rimshot,
        Builtin::Ding,
        Builtin::Fanfare,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Builtin::Applause => "Applause",
            Builtin::AirHorn => "Air horn",
            Builtin::DrumRoll => "Drum roll",
            Builtin::Rimshot => "Ba-dum-tss",
            Builtin::Ding => "Ding",
            Builtin::Fanfare => "Fanfare",
        }
    }

    /// The sound, mono at [`RATE`].
    pub fn pcm(self) -> Vec<i16> {
        let s = match self {
            Builtin::Applause => applause(),
            Builtin::AirHorn => air_horn(),
            Builtin::DrumRoll => drum_roll(),
            Builtin::Rimshot => rimshot(),
            Builtin::Ding => ding(),
            Builtin::Fanfare => fanfare(),
        };
        to_pcm(&s)
    }
}

/// What a pad plays.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PadSound {
    Builtin {
        sound: Builtin,
    },
    /// The host's own: our copy's file name in [`FOLDER`].
    File {
        file: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pad {
    pub id: u32,
    pub name: String,
    pub sound: PadSound,
    /// Its own volume, in percent (up to 150).
    #[serde(default = "full")]
    pub volume_pct: u8,
}

fn full() -> u8 {
    100
}

/// The board's settings (the host's own: the same at every venue).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardPrefs {
    /// The whole board's volume, in percent (up to 150), under the main
    /// volume.
    pub volume_pct: u8,
    pub pads: Vec<Pad>,
    /// The remote shows the board.
    pub on_remote: bool,
}

impl Default for BoardPrefs {
    fn default() -> Self {
        BoardPrefs {
            volume_pct: 80,
            pads: Builtin::ALL
                .iter()
                .enumerate()
                .map(|(i, &b)| Pad {
                    id: i as u32 + 1,
                    name: b.name().into(),
                    sound: PadSound::Builtin { sound: b },
                    volume_pct: 100,
                })
                .collect(),
            on_remote: true,
        }
    }
}

pub const MAX_VOLUME_PCT: u8 = 150;
pub const MAX_NAME_CHARS: usize = 24;

impl BoardPrefs {
    pub fn pad(&self, id: u32) -> Option<&Pad> {
        self.pads.iter().find(|p| p.id == id)
    }

    /// The pad on F-key `n` (0 for F1).
    pub fn on_key(&self, n: usize) -> Option<&Pad> {
        (n < KEYS).then(|| self.pads.get(n)).flatten()
    }

    fn next_id(&self) -> u32 {
        self.pads.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }

    /// Adds a pad (at the end). `None` if the board is full.
    pub fn add(&mut self, name: &str, sound: PadSound) -> Option<u32> {
        if self.pads.len() >= MAX_PADS {
            return None;
        }
        let id = self.next_id();
        self.pads.push(Pad {
            id,
            name: clean_name(name),
            sound,
            volume_pct: 100,
        });
        Some(id)
    }

    /// The built-in sounds not on the board (taken off, to bring back).
    pub fn missing_builtins(&self) -> Vec<Builtin> {
        Builtin::ALL
            .into_iter()
            .filter(|b| {
                !self
                    .pads
                    .iter()
                    .any(|p| p.sound == PadSound::Builtin { sound: *b })
            })
            .collect()
    }

    /// Takes a pad off. Returns the file of the host's own sound it
    /// played, to delete, if no other pad plays it.
    pub fn remove(&mut self, id: u32) -> Option<String> {
        let i = self.pads.iter().position(|p| p.id == id)?;
        let pad = self.pads.remove(i);
        match pad.sound {
            PadSound::File { file }
                if !self
                    .pads
                    .iter()
                    .any(|p| p.sound == PadSound::File { file: file.clone() }) =>
            {
                Some(file)
            }
            _ => None,
        }
    }

    /// Moves a pad one place earlier (or later).
    pub fn shift(&mut self, id: u32, earlier: bool) {
        let Some(i) = self.pads.iter().position(|p| p.id == id) else {
            return;
        };
        let j = if earlier {
            i.checked_sub(1)
        } else {
            Some(i + 1).filter(|&j| j < self.pads.len())
        };
        if let Some(j) = j {
            self.pads.swap(i, j);
        }
    }

    /// Within the ranges the board offers (a hand-edited file).
    pub fn clamped(mut self) -> BoardPrefs {
        self.volume_pct = self.volume_pct.min(MAX_VOLUME_PCT);
        self.pads.truncate(MAX_PADS);
        for p in &mut self.pads {
            p.volume_pct = p.volume_pct.min(MAX_VOLUME_PCT);
            p.name = clean_name(&p.name);
        }
        self
    }
}

/// A pad's name: one line, not too long, never empty.
pub fn clean_name(name: &str) -> String {
    let one: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = one.chars().take(MAX_NAME_CHARS).collect();
    if short.is_empty() {
        "Sound".into()
    } else {
        short
    }
}

/// A pad's name from a sound file's name ("airhorn_long.mp3": "airhorn long").
pub fn name_from_file(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Sound");
    clean_name(&stem.replace(['_', '-'], " "))
}

/// A sound ready to play.
#[derive(Clone, Debug)]
pub struct Clip {
    pub pcm: Arc<[i16]>,
    pub channels: u16,
    pub rate: u32,
}

/// Copies the host's own sound at `from` into the data folder, if it can
/// be played. Returns our copy's file name.
pub fn import(dir: &Path, from: &Path) -> Result<String, String> {
    let size = std::fs::metadata(from)
        .map_err(|e| format!("Couldn't read that file: {e}"))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "That file is too big for a pad (the most is {} MB): use a short sound.",
            MAX_FILE_BYTES / 1024 / 1024
        ));
    }
    decode(from)?;
    let ext = from
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "audio".into());
    let folder = dir.join(FOLDER);
    std::fs::create_dir_all(&folder).map_err(|e| format!("Couldn't keep a copy: {e}"))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros())
        .unwrap_or(0);
    let mut name = format!("{stamp}.{ext}");
    let mut n = 0;
    while folder.join(&name).exists() {
        n += 1;
        name = format!("{stamp}-{n}.{ext}");
    }
    std::fs::copy(from, folder.join(&name)).map_err(|e| format!("Couldn't keep a copy: {e}"))?;
    Ok(name)
}

/// Where our copy of the host's own sound is.
pub fn file_path(dir: &Path, file: &str) -> PathBuf {
    // (Only a plain name: never anywhere else.)
    let plain = Path::new(file)
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_default();
    dir.join(FOLDER).join(plain)
}

/// Decodes a sound file, at most [`MAX_SECS`] of it.
pub fn decode(path: &Path) -> Result<Clip, String> {
    let src =
        crate::audio::open_decoder(path).map_err(|e| format!("Couldn't play that file: {e}"))?;
    let (channels, rate) = (src.channels().max(1), src.sample_rate().max(1));
    let most = (rate * MAX_SECS) as usize * channels as usize;
    let pcm: Vec<i16> = src.take(most).collect();
    if pcm.is_empty() {
        return Err("That file has no sound in it.".into());
    }
    // As loud as the built-in sounds (our copy of the file stays as it was).
    let g = gain(&pcm, channels, rate);
    let pcm: Vec<i16> = pcm
        .iter()
        .map(|&v| {
            (v as f32 * g)
                .round()
                .clamp(i16::MIN as f32, i16::MAX as f32) as i16
        })
        .collect();
    Ok(Clip {
        pcm: pcm.into(),
        channels,
        rate,
    })
}

/// Deletes our copies of the host's own sounds that no pad plays (and
/// nothing else in the folder).
pub fn tidy(dir: &Path, board: &BoardPrefs) {
    let keep: Vec<&str> = board
        .pads
        .iter()
        .filter_map(|p| match &p.sound {
            PadSound::File { file } => Some(file.as_str()),
            _ => None,
        })
        .collect();
    for f in std::fs::read_dir(dir.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = f.file_name().to_string_lossy().into_owned();
        let ours = name
            .split('.')
            .next()
            .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '-'));
        if ours && !keep.contains(&name.as_str()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Deletes all our copies (part of "remove Host data").
pub fn remove_all(dir: &Path) {
    tidy(
        dir,
        &BoardPrefs {
            pads: Vec::new(),
            ..Default::default()
        },
    );
    let _ = std::fs::remove_dir(dir.join(FOLDER));
}

// ---- making the built-in sounds -------------------------------------------

use std::f32::consts::TAU;

/// Noise that's the same every time (so the sounds are too).
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn secs(s: f32) -> usize {
    (s * RATE as f32) as usize
}

fn t_of(i: usize) -> f32 {
    i as f32 / RATE as f32
}

/// Adds `src` into `out` from `at` seconds.
fn mix(out: &mut Vec<f32>, at: f32, src: &[f32], gain: f32) {
    let start = secs(at);
    if out.len() < start + src.len() {
        out.resize(start + src.len(), 0.0);
    }
    for (o, s) in out[start..].iter_mut().zip(src) {
        *o += s * gain;
    }
}

/// To 16 bits, the loudest moment at 80% (no clipping), with a few
/// milliseconds' fade at each end (no clicks).
/// How loud every built-in sound is, as ears hear it (LUFS, as the
/// songs are measured): all the same, so no pad jumps out. A little
/// under the songs' [`loudness::TARGET`], to sit just under the singing.
pub const LOUDNESS: f64 = -16.0;

/// The highest a built-in sound's peaks go: room for the pad and board
/// volumes above 100%.
const PEAK: f32 = 0.8;

/// How much to turn a sound up or down to be as loud as [`LOUDNESS`], but
/// never so far up that its peaks pass [`PEAK`]. 1 for one too short or
/// quiet to measure.
fn gain(pcm: &[i16], channels: u16, rate: u32) -> f32 {
    let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    let Some(lufs) = loudness::measure(pcm, channels, rate).filter(|_| peak > 0) else {
        return 1.0;
    };
    let room = PEAK * i16::MAX as f32 / peak as f32;
    10f32.powf((LOUDNESS - lufs) as f32 / 20.0).min(room)
}

/// To 16-bit, as loud as [`LOUDNESS`] (or as near as its peaks allow),
/// with a short fade at each end so it doesn't click.
fn to_pcm(s: &[f32]) -> Vec<i16> {
    let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let at = |k: f32| -> Vec<i16> {
        let fade = secs(0.004).min(s.len() / 2).max(1);
        let n = s.len();
        s.iter()
            .enumerate()
            .map(|(i, v)| {
                let edge = (i.min(n - 1 - i) as f32 / fade as f32).min(1.0);
                (v * k * edge * i16::MAX as f32).round() as i16
            })
            .collect()
    };
    let loudest = at(PEAK / peak);
    // (Already as high as its peaks go: only ever turned down here.)
    match gain(&loudest, 1, RATE) {
        g if g < 1.0 => at(PEAK / peak * g),
        _ => loudest,
    }
}

/// A simple filter: low-pass (and the high-pass is what's left).
struct OnePole {
    a: f32,
    y: f32,
}

impl OnePole {
    fn new(hz: f32) -> OnePole {
        OnePole {
            a: 1.0 - (-TAU * hz / RATE as f32).exp(),
            y: 0.0,
        }
    }
    fn low(&mut self, x: f32) -> f32 {
        self.y += self.a * (x - self.y);
        self.y
    }
}

/// A clap: a burst of noise between `lo` and `hi` Hz.
fn clap(noise: &mut Noise, lo: f32, hi: f32, decay: f32) -> Vec<f32> {
    let (mut low, mut high) = (OnePole::new(hi), OnePole::new(lo));
    (0..secs(0.09))
        .map(|i| {
            let x = low.low(noise.next());
            let band = x - high.low(x);
            band * (-t_of(i) * decay).exp()
        })
        .collect()
}

fn applause() -> Vec<f32> {
    let len = 4.0;
    let mut noise = Noise(0x1234_5678);
    let mut out = vec![0.0; secs(len)];
    // The crowd joins in, claps hard, then dies down.
    let mut t = 0.0f32;
    while t < len - 0.1 {
        let swell = (t / 0.6).min(1.0) * ((len - t) / 1.6).min(1.0);
        let rate = 8.0 + 70.0 * swell;
        let gap = -(noise.next().abs().max(1e-3)).ln() / rate;
        t += gap;
        let lo = 700.0 + 600.0 * noise.next().abs();
        let decay = 60.0 + 40.0 * noise.next().abs();
        let c = clap(&mut noise, lo, lo * 3.5, decay);
        mix(
            &mut out,
            t,
            &c,
            (0.4 + 0.6 * noise.next().abs()) * swell.max(0.15),
        );
    }
    // A wash under it.
    let mut low = OnePole::new(4000.0);
    for (i, o) in out.iter_mut().enumerate() {
        let tt = t_of(i);
        let swell = (tt / 0.6).min(1.0) * ((len - tt) / 1.6).clamp(0.0, 1.0);
        *o += low.low(noise.next()) * 0.25 * swell;
    }
    out
}

fn air_horn() -> Vec<f32> {
    let mut out = Vec::new();
    for (at, dur) in [(0.0, 0.32), (0.42, 0.32), (0.84, 1.1)] {
        let blast: Vec<f32> = (0..secs(dur))
            .map(|i| {
                let t = t_of(i);
                let env = (t / 0.02).min(1.0) * ((dur - t) / 0.06).clamp(0.0, 1.0);
                // Three reeds a little out of tune with each other, and a
                // wobble; the pitch sags a bit as the air runs out.
                let sag = 1.0 - 0.03 * (t / dur);
                let mut v = 0.0;
                for (k, hz) in [466.0f32, 470.0, 587.0].iter().enumerate() {
                    let f = hz * sag * (1.0 + 0.004 * (TAU * 6.0 * t + k as f32).sin());
                    let phase = (f * t).fract();
                    v += 2.0 * phase - 1.0;
                }
                (v * 0.9).tanh() * env
            })
            .collect();
        mix(&mut out, at, &blast, 1.0);
    }
    let mut low = OnePole::new(3500.0);
    out.iter().map(|&v| low.low(v)).collect()
}

/// A drum hit: a falling tone and some noise.
fn drum(noise: &mut Noise, hz: f32, decay: f32, snare: f32, len: f32) -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..secs(len))
        .map(|i| {
            let t = t_of(i);
            let f = hz * (1.0 + 0.6 * (-t * 30.0).exp());
            phase += f / RATE as f32;
            let tone = (TAU * phase).sin() * (-t * decay).exp();
            let rattle = noise.next() * (-t * decay * 1.4).exp() * snare;
            tone + rattle
        })
        .collect()
}

/// A cymbal: bright noise ringing out.
fn cymbal(noise: &mut Noise, len: f32, decay: f32) -> Vec<f32> {
    let mut low = OnePole::new(5000.0);
    (0..secs(len))
        .map(|i| {
            let x = noise.next();
            let bright = x - low.low(x);
            bright * (-t_of(i) * decay).exp()
        })
        .collect()
}

fn drum_roll() -> Vec<f32> {
    let mut noise = Noise(0x0bad_cafe);
    let mut out = Vec::new();
    let roll: f32 = 2.4;
    let mut t = 0.0;
    let mut hand = false;
    while t < roll {
        let loud = 0.25 + 0.75 * (t / roll).powf(1.5);
        let hit = drum(
            &mut noise,
            190.0 + if hand { 8.0 } else { 0.0 },
            40.0,
            1.2,
            0.12,
        );
        mix(&mut out, t, &hit, loud * if hand { 0.85 } else { 1.0 });
        hand = !hand;
        t += 0.045;
    }
    let boom = drum(&mut noise, 60.0, 6.0, 0.3, 1.0);
    mix(&mut out, roll + 0.05, &boom, 1.6);
    let crash = cymbal(&mut noise, 2.0, 2.2);
    mix(&mut out, roll + 0.05, &crash, 1.2);
    out
}

fn rimshot() -> Vec<f32> {
    let mut noise = Noise(0x5eed_0001);
    let mut out = Vec::new();
    let ba = drum(&mut noise, 200.0, 18.0, 0.4, 0.25);
    let dum = drum(&mut noise, 150.0, 14.0, 0.4, 0.3);
    let tss = cymbal(&mut noise, 1.2, 3.0);
    let kick = drum(&mut noise, 55.0, 10.0, 0.0, 0.4);
    mix(&mut out, 0.0, &ba, 1.0);
    mix(&mut out, 0.17, &dum, 1.0);
    mix(&mut out, 0.38, &kick, 1.2);
    mix(&mut out, 0.38, &tss, 0.9);
    out
}

fn ding() -> Vec<f32> {
    // A bell's partials, each fading at its own pace.
    let partials = [
        (1.0f32, 1.0f32, 1.2f32),
        (2.76, 0.5, 2.0),
        (5.4, 0.25, 3.5),
        (8.93, 0.12, 5.0),
    ];
    (0..secs(2.2))
        .map(|i| {
            let t = t_of(i);
            let strike = (t / 0.002).min(1.0);
            partials
                .iter()
                .map(|(k, a, d)| (TAU * 988.0 * k * t).sin() * a * (-t * d).exp())
                .sum::<f32>()
                * strike
        })
        .collect()
}

/// A brassy note (`hz`) `dur` seconds long.
fn brass(hz: f32, dur: f32) -> Vec<f32> {
    let mut low = OnePole::new(1800.0);
    (0..secs(dur))
        .map(|i| {
            let t = t_of(i);
            let env = (t / 0.03).min(1.0) * ((dur - t) / 0.05).clamp(0.0, 1.0);
            let vib = 1.0 + 0.006 * (TAU * 5.5 * t).sin() * (t / 0.3).min(1.0);
            let v: f32 = (1..=8)
                .map(|n| (TAU * hz * vib * n as f32 * t).sin() / n as f32)
                .sum();
            low.low(v) * env
        })
        .collect()
}

fn fanfare() -> Vec<f32> {
    // Our own little tune: up in triplets, then a held chord.
    let (c, e, g, c2) = (523.25, 659.25, 783.99, 1046.5);
    let mut out = Vec::new();
    let mut t = 0.0;
    for hz in [g / 2.0, c, e, g, e, g] {
        mix(&mut out, t, &brass(hz, 0.13), 0.8);
        t += 0.13;
    }
    for hz in [c, e, g, c2] {
        mix(&mut out, t, &brass(hz, 1.2), 0.5);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    #[test]
    fn the_built_in_sounds_sound_and_never_clip() {
        for b in Builtin::ALL {
            let pcm = b.pcm();
            let secs = pcm.len() as f32 / RATE as f32;
            assert!((0.5..=5.0).contains(&secs), "{b:?}: {secs} s");
            let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!(peak <= (i16::MAX as f32 * 0.81) as u16, "{b:?}: {peak}");
            // All about as loud as each other, as ears hear it.
            let lufs = loudness::measure(&pcm, 1, RATE).unwrap();
            assert!((lufs - LOUDNESS).abs() < 1.0, "{b:?}: {lufs:.1} LUFS");
            // Starts and ends quietly (no click).
            assert!(
                pcm[0].unsigned_abs() < 200 && pcm[pcm.len() - 1].unsigned_abs() < 200,
                "{b:?}"
            );
            // The same every time.
            assert_eq!(pcm, b.pcm(), "{b:?}");
        }
    }

    #[test]
    fn the_board_starts_with_the_built_in_sounds_and_can_change() {
        let mut b = BoardPrefs::default();
        assert_eq!(b.pads.len(), Builtin::ALL.len());
        assert!(b.missing_builtins().is_empty());
        assert_eq!(b.on_key(0).unwrap().name, "Applause");
        assert!(b.on_key(KEYS).is_none());
        let id = b
            .add(
                "  my   horn  ",
                PadSound::File {
                    file: "1.mp3".into(),
                },
            )
            .unwrap();
        assert_eq!(b.pad(id).unwrap().name, "my horn");
        b.shift(id, true);
        assert_eq!(b.pads[b.pads.len() - 2].id, id);
        b.shift(b.pads[0].id, true);
        assert_eq!(b.pads[0].name, "Applause", "the first can't go earlier");
        // A second pad on the same file: the file stays until both go.
        let twin = b
            .add(
                "again",
                PadSound::File {
                    file: "1.mp3".into(),
                },
            )
            .unwrap();
        assert_eq!(b.remove(id), None);
        assert_eq!(b.remove(twin).as_deref(), Some("1.mp3"));
        assert_eq!(b.remove(1), None);
        assert_eq!(b.missing_builtins(), vec![Builtin::Applause]);
        while b.pads.len() < MAX_PADS {
            b.add(
                "x",
                PadSound::Builtin {
                    sound: Builtin::Ding,
                },
            )
            .unwrap();
        }
        assert!(b
            .add(
                "one too many",
                PadSound::Builtin {
                    sound: Builtin::Ding
                }
            )
            .is_none());
        // Older settings, and hand edits.
        let back: BoardPrefs = serde_json::from_str(r#"{"volume_pct": 250, "pads": [{"id": 3, "name": "", "sound": {"kind": "builtin", "sound": "ding"}}]}"#).unwrap();
        let back = back.clamped();
        assert_eq!((back.volume_pct, back.pads[0].volume_pct), (150, 100));
        assert_eq!(back.pads[0].name, "Sound");
        assert_eq!(
            name_from_file(Path::new("/x/big_air-horn.wav")),
            "big air horn"
        );
    }

    /// The host's own sounds play as loud as the built-in ones: a loud
    /// one turned down, a quiet one up, but not so far its peaks distort.
    #[test]
    fn own_sounds_play_as_loud_as_the_built_in_ones() {
        let dir = TempDir::new("board-level");
        let level = |peak: f32| {
            let f = dir.0.join(format!("{peak}.wav"));
            wav_at(&f, 2.0, peak);
            let c = decode(&f).unwrap();
            let top = c.pcm.iter().map(|v| v.unsigned_abs()).max().unwrap();
            (loudness::measure(&c.pcm, c.channels, c.rate).unwrap(), top)
        };
        let max = (i16::MAX as f32 * PEAK) as u16 + 1;
        for peak in [30_000.0, 10_000.0, 2_000.0, 60.0] {
            let (lufs, top) = level(peak);
            assert!((lufs - LOUDNESS).abs() < 0.5, "{peak}: {lufs:.1} LUFS");
            assert!(top <= max, "{peak}: {top}");
        }
        // Quiet, with one sharp peak: up only as far as that peak allows.
        let mut quiet: Vec<i16> = (0..44_100)
            .map(|i| ((i as f32 * 0.1).sin() * 300.0) as i16)
            .collect();
        quiet[1000] = 20_000;
        let g = gain(&quiet, 1, 22_050);
        assert!((g * 20_000.0 - i16::MAX as f32 * PEAK).abs() < 2.0, "{g}");
    }

    /// A WAV file of `secs` of a tone.
    pub fn wav(path: &Path, secs: f32) {
        wav_at(path, secs, 10_000.0);
    }

    /// A tone, `secs` long, its peaks at `peak` (of 32767).
    pub fn wav_at(path: &Path, secs: f32, peak: f32) {
        let rate = 22_050u32;
        let n = (secs * rate as f32) as u32;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + n * 2).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * 2).to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((n * 2).to_le_bytes());
        for i in 0..n {
            let v = ((i as f32 * 0.1).sin() * peak) as i16;
            b.extend(v.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn own_sounds_are_copied_checked_cut_short_and_tidied() {
        let d = TempDir::new("soundboard");
        let data = d.0.join("data");
        let from = d.0.join("my horn.WAV");
        wav(&from, 1.0);
        let name = import(&data, &from).unwrap();
        assert!(name.ends_with(".wav"));
        std::fs::remove_file(&from).unwrap();
        let clip = decode(&file_path(&data, &name)).unwrap();
        assert_eq!((clip.channels, clip.rate), (1, 22_050));
        assert_eq!(clip.pcm.len(), 22_050);
        // A long one plays its first minute only.
        let long = d.0.join("long.wav");
        wav(&long, MAX_SECS as f32 + 2.0);
        assert_eq!(decode(&long).unwrap().pcm.len(), 22_050 * MAX_SECS as usize);
        // Not a sound: refused, nothing kept.
        let junk = d.0.join("notes.mp3");
        std::fs::write(&junk, "hello").unwrap();
        assert!(import(&data, &junk).is_err());
        assert_eq!(std::fs::read_dir(data.join(FOLDER)).unwrap().count(), 1);
        // Only a plain name is ever looked up.
        assert_eq!(
            file_path(&data, "../../etc/passwd"),
            data.join(FOLDER).join("passwd")
        );
        // Tidied: ours that no pad plays go; anything else stays.
        let theirs = data.join(FOLDER).join("readme.txt");
        std::fs::write(&theirs, "x").unwrap();
        let mut board = BoardPrefs::default();
        board.add("horn", PadSound::File { file: name.clone() });
        tidy(&data, &board);
        assert!(file_path(&data, &name).exists());
        remove_all(&data);
        assert!(!file_path(&data, &name).exists() && theirs.exists());
    }
}
