//! Recording performances: what a sound input hears while each song plays
//! (a feed from the mixer, or a microphone hearing the room), one file a
//! song. Off unless the host turns it on.
//!
//! The input stays open while recording is on (so a take starts at once,
//! and the settings can show its level). Its sound goes to a writer thread
//! only while a take is running: a WAV first, its header kept up to date so
//! a crash leaves a file that plays, then an MP3 when the song ends (through
//! the app's ffmpeg, if it has one; otherwise the WAV is kept).

use rodio::cpal;
use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A take shorter than this is thrown away: a song started by mistake.
pub const MIN_SECS: u64 = 5;

/// How often the WAV's header is brought up to date, in seconds of sound.
const FLUSH_SECS: u32 = 5;

/// The longest a name in a file name is, in characters.
const MAX_NAME_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordPrefs {
    /// Recording each song: off unless the host turns it on.
    pub on: bool,
    /// The sound input, by name (`None`: the system's default).
    pub input: Option<String>,
    /// Where the recordings go (`None`: [`default_folder`]).
    pub folder: Option<PathBuf>,
    /// "● Recording" on the singer screen while a song is recorded.
    pub on_screen: bool,
}

impl Default for RecordPrefs {
    fn default() -> Self {
        RecordPrefs {
            on: false,
            input: None,
            folder: None,
            on_screen: true,
        }
    }
}

impl RecordPrefs {
    /// The folder recordings go in.
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder.clone().or_else(default_folder)
    }
}

/// "Abyssal recordings" in the computer's Music folder (or the home
/// folder, if it has none).
pub fn default_folder() -> Option<PathBuf> {
    dirs::audio_dir()
        .or_else(dirs::home_dir)
        .map(|d| d.join("Abyssal recordings"))
}

/// Sound input names, the system default first.
pub fn input_devices() -> Vec<String> {
    if cfg!(test) && std::env::var_os("ABYSSAL_TEST_REAL_SOUND").is_none() {
        return Vec::new();
    }
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .input_devices()
        .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    if let Some(def) = host.default_input_device().and_then(|d| d.name().ok()) {
        names.retain(|n| *n != def);
        names.insert(0, def);
    }
    names
}

/// A take's file name, without its extension: when it started, who and
/// what ("21-34 Ann - Africa (Toto)"), with nothing a file system refuses.
pub fn file_name(clock: &str, singer: &str, title: &str, artist: &str) -> String {
    let mut name = format!("{clock} {} - {}", clean(singer), clean(title));
    let artist = clean(artist);
    if !artist.is_empty() {
        name.push_str(&format!(" ({artist})"));
    }
    name
}

/// Letters a file name can have, shortened.
fn clean(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    // (Not ending in a dot or space: Windows drops them.)
    let s: String = s.chars().take(MAX_NAME_CHARS).collect();
    s.trim_end_matches(['.', ' ']).to_string()
}

/// A take's file not taken yet in `dir`: `name.wav` while it records, and
/// `name.mp3` after (with " 2", " 3"... if those are taken).
fn free_paths(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let mut n = 1;
    loop {
        let stem = if n == 1 {
            name.to_string()
        } else {
            format!("{name} {n}")
        };
        let (wav, mp3) = (
            dir.join(format!("{stem}.wav")),
            dir.join(format!("{stem}.mp3")),
        );
        if !wav.exists() && !mp3.exists() {
            return (wav, mp3);
        }
        n += 1;
    }
}

enum Msg {
    Begin {
        wav: PathBuf,
        mp3: PathBuf,
        channels: u16,
        rate: u32,
    },
    Samples(Vec<i16>),
    End {
        keep: bool,
    },
}

/// A take that's finished: the file it's in, or what went wrong.
pub type Finished = Result<PathBuf, String>;

/// The take running now.
struct Take {
    key: u64,
    keep: bool,
    started: Instant,
    paused: bool,
    /// The file it ends up in (the MP3, or the WAV with no ffmpeg).
    path: PathBuf,
}

pub struct Recorder {
    stream: Option<cpal::Stream>,
    /// The input open now (`None` inside: the default), and its format.
    open: Option<(Option<String>, u16, u32)>,
    capturing: Arc<AtomicBool>,
    /// The loudest sample since the level was last read, 0 to 32768.
    peak: Arc<AtomicU32>,
    /// The input stopped (unplugged...).
    failed: Arc<AtomicBool>,
    tx: Sender<Msg>,
    done: Receiver<Finished>,
    take: Option<Take>,
    /// When opening the input last failed (tried again now and then).
    failed_at: Option<(Instant, String)>,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder::new()
    }
}

impl Recorder {
    pub fn new() -> Recorder {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || writer(rx, done_tx))
            .expect("start the recorder");
        Recorder {
            stream: None,
            open: None,
            capturing: Arc::default(),
            peak: Arc::default(),
            failed: Arc::default(),
            tx,
            done,
            take: None,
            failed_at: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Opens the input called `name` (`None`: the default), if it isn't
    /// already. Tried again 10 s after it last failed.
    pub fn open(&mut self, name: Option<&str>) -> Result<(), String> {
        if self.failed.swap(false, Ordering::Relaxed) {
            self.close();
            self.failed_at = Some((Instant::now(), "The sound input stopped.".into()));
        }
        if let Some((open, ..)) = &self.open {
            if open.as_deref() == name {
                return Ok(());
            }
            self.close();
        }
        if let Some((at, e)) = &self.failed_at {
            if at.elapsed() < Duration::from_secs(10) {
                return Err(e.clone());
            }
        }
        match self.start_stream(name) {
            Ok(()) => {
                self.failed_at = None;
                Ok(())
            }
            Err(e) => {
                self.failed_at = Some((Instant::now(), e.clone()));
                Err(e)
            }
        }
    }

    fn start_stream(&mut self, name: Option<&str>) -> Result<(), String> {
        if cfg!(test) && std::env::var_os("ABYSSAL_TEST_REAL_SOUND").is_none() {
            return Err("No sound input in tests".into());
        }
        let host = cpal::default_host();
        let found = name.and_then(|name| {
            host.input_devices()
                .ok()
                .and_then(|mut ds| ds.find(|d| d.name().ok().as_deref() == Some(name)))
        });
        let device = match found.or_else(|| host.default_input_device()) {
            Some(d) => d,
            None => return Err("This computer has no sound input.".into()),
        };
        let config = device
            .default_input_config()
            .map_err(|e| format!("Couldn't use that sound input: {e}"))?;
        let (channels, rate) = (config.channels().max(1), config.sample_rate().0.max(1));
        let format = config.sample_format();
        let config: cpal::StreamConfig = config.into();
        let (tx, capturing, peak, failed) = (
            self.tx.clone(),
            self.capturing.clone(),
            self.peak.clone(),
            self.failed.clone(),
        );
        let on_error = move |e| {
            eprintln!("sound input: {e}");
            failed.store(true, Ordering::Relaxed);
        };
        // Everything the input hears goes through here: its level, and
        // to the writer while a take runs.
        let take = move |pcm: Vec<i16>| {
            let loudest = pcm
                .iter()
                .map(|v| v.unsigned_abs() as u32)
                .max()
                .unwrap_or(0);
            peak.fetch_max(loudest, Ordering::Relaxed);
            if capturing.load(Ordering::Relaxed) {
                let _ = tx.send(Msg::Samples(pcm));
            }
        };
        let stream = match format {
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config,
                move |d: &[i16], _: &_| take(d.to_vec()),
                on_error,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                &config,
                move |d: &[u16], _: &_| {
                    take(d.iter().map(|&v| (v as i32 - 32768) as i16).collect())
                },
                on_error,
                None,
            ),
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config,
                move |d: &[f32], _: &_| {
                    take(
                        d.iter()
                            .map(|&v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
                            .collect(),
                    )
                },
                on_error,
                None,
            ),
            f => return Err(format!("That sound input's format ({f}) isn't supported.")),
        }
        .map_err(|e| format!("Couldn't open that sound input: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("Couldn't start that sound input: {e}"))?;
        self.stream = Some(stream);
        self.open = Some((name.map(String::from), channels, rate));
        Ok(())
    }

    /// A pretend input (tests): takes start, and [`Recorder::feed`] is
    /// what it hears.
    #[cfg(test)]
    pub fn open_fake(&mut self, channels: u16, rate: u32) {
        self.open = Some((None, channels, rate));
    }

    /// What a pretend input hears (tests).
    #[cfg(test)]
    pub fn feed(&self, pcm: &[i16]) {
        if self.capturing.load(Ordering::Relaxed) {
            let _ = self.tx.send(Msg::Samples(pcm.to_vec()));
        }
    }

    /// Closes the input, ending a take (kept, unless it was thrown away).
    pub fn close(&mut self) {
        self.end();
        self.stream = None;
        self.open = None;
    }

    /// How loud the input has been since this was last asked, 0 to 1.
    pub fn level(&self) -> f32 {
        self.peak.swap(0, Ordering::Relaxed) as f32 / 32768.0
    }

    /// The take running now, by the song's start (`Current::started`).
    pub fn take_key(&self) -> Option<u64> {
        self.take.as_ref().map(|t| t.key)
    }

    /// Starts a take into `dir`, named `name` (see [`file_name`]). The
    /// input must be open.
    pub fn begin(&mut self, key: u64, dir: &Path, name: &str) -> Result<(), String> {
        self.end();
        let Some((_, channels, rate)) = self.open else {
            return Err("The sound input isn't open.".into());
        };
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Couldn't make the recordings folder {}: {e}", dir.display()))?;
        let (wav, mp3) = free_paths(dir, name);
        let path = if crate::ffmpeg_path::check_available().is_ok() {
            mp3.clone()
        } else {
            wav.clone()
        };
        let _ = self.tx.send(Msg::Begin {
            wav,
            mp3,
            channels,
            rate,
        });
        self.capturing.store(true, Ordering::Relaxed);
        self.take = Some(Take {
            key,
            keep: true,
            started: Instant::now(),
            paused: false,
            path,
        });
        Ok(())
    }

    /// Holds the take while the song is paused (and goes on after).
    pub fn pause(&mut self, paused: bool) {
        if let Some(t) = &mut self.take {
            if t.paused != paused {
                t.paused = paused;
                self.capturing.store(!paused, Ordering::Relaxed);
            }
        }
    }

    /// Keeps the take running now when it ends, or throws it away.
    pub fn set_keep(&mut self, keep: bool) {
        if let Some(t) = &mut self.take {
            t.keep = keep;
        }
    }

    /// Whether the take running now will be kept.
    pub fn keeping(&self) -> Option<bool> {
        self.take.as_ref().map(|t| t.keep)
    }

    /// Ends the take running now (one too short to be a song isn't kept).
    pub fn end(&mut self) {
        let Some(t) = self.take.take() else { return };
        self.capturing.store(false, Ordering::Relaxed);
        let keep = t.keep && t.started.elapsed() >= Duration::from_secs(MIN_SECS);
        let _ = self.tx.send(Msg::End { keep });
    }

    /// The file the take running now will be in.
    pub fn take_path(&self) -> Option<&Path> {
        self.take.as_ref().map(|t| t.path.as_path())
    }

    /// Takes finished since this was last asked.
    pub fn finished(&self) -> Vec<Finished> {
        self.done.try_iter().collect()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
    }
}

/// The writer thread: one take at a time, in the order they came.
fn writer(rx: Receiver<Msg>, done: Sender<Finished>) {
    struct Writing {
        out: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
        wav: PathBuf,
        mp3: PathBuf,
        since_flush: u32,
        flush_every: u32,
        failed: bool,
    }
    let mut now: Option<Writing> = None;
    for msg in rx {
        match msg {
            Msg::Begin {
                wav,
                mp3,
                channels,
                rate,
            } => {
                let spec = hound::WavSpec {
                    channels,
                    sample_rate: rate,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                };
                match hound::WavWriter::create(&wav, spec) {
                    Ok(out) => {
                        now = Some(Writing {
                            out,
                            wav,
                            mp3,
                            since_flush: 0,
                            flush_every: rate * channels as u32 * FLUSH_SECS,
                            failed: false,
                        })
                    }
                    Err(e) => {
                        now = None;
                        let _ =
                            done.send(Err(format!("Couldn't record to {}: {e}", wav.display())));
                    }
                }
            }
            Msg::Samples(pcm) => {
                let Some(w) = &mut now else { continue };
                if w.failed {
                    continue;
                }
                let wrote = pcm.iter().try_for_each(|&s| w.out.write_sample(s));
                w.since_flush += pcm.len() as u32;
                let wrote = wrote.and_then(|()| {
                    if w.since_flush >= w.flush_every {
                        w.since_flush = 0;
                        w.out.flush()
                    } else {
                        Ok(())
                    }
                });
                if let Err(e) = wrote {
                    // (The disk is full, or it was unplugged: what's
                    // written so far is kept.)
                    w.failed = true;
                    let _ = done.send(Err(format!("Recording stopped: {e}")));
                }
            }
            Msg::End { keep } => {
                let Some(w) = now.take() else { continue };
                let finished = w.out.finalize();
                if !keep {
                    let _ = std::fs::remove_file(&w.wav);
                    continue;
                }
                if let Err(e) = finished {
                    let _ = done.send(Err(format!("Couldn't finish the recording: {e}")));
                    continue;
                }
                // To MP3 beside it (not holding up the next take).
                let done = done.clone();
                std::thread::spawn(move || {
                    let _ = done.send(Ok(to_mp3(&w.wav, &w.mp3)));
                });
            }
        }
    }
}

/// The MP3 of a take, the WAV gone; or the WAV, if it can't be made.
fn to_mp3(wav: &Path, mp3: &Path) -> PathBuf {
    if crate::ffmpeg_path::check_available().is_err() {
        return wav.to_path_buf();
    }
    match crate::vocals::encode_via_ffmpeg(wav, mp3, "mp3") {
        Ok(()) => {
            let _ = std::fs::remove_file(wav);
            mp3.to_path_buf()
        }
        Err(e) => {
            eprintln!("recording to MP3: {e}");
            let _ = std::fs::remove_file(mp3);
            wav.to_path_buf()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;
    use rodio::Source;

    #[test]
    fn off_unless_turned_on_and_older_settings_load() {
        let p = RecordPrefs::default();
        assert!(!p.on && p.on_screen && p.input.is_none());
        let p: RecordPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, RecordPrefs::default());
        assert!(p.folder().unwrap().ends_with("Abyssal recordings"));
    }

    #[test]
    fn file_names_say_when_who_and_what_and_nothing_a_disk_refuses() {
        assert_eq!(
            file_name("21-34", "Ann", "Africa", "Toto"),
            "21-34 Ann - Africa (Toto)"
        );
        assert_eq!(
            file_name("21-35", "A/B: \"Cy\"", "What?*", ""),
            "21-35 A B Cy - What"
        );
        assert_eq!(file_name("09-00", "Bo", "Song...", " "), "09-00 Bo - Song");
        let long = "x".repeat(200);
        assert!(file_name("09-00", &long, "y", "z").chars().count() < 80);
        // Taken names get a number.
        let dir = TempDir::new("rec-names");
        std::fs::write(dir.0.join("a.mp3"), "").unwrap();
        let (wav, mp3) = free_paths(&dir.0, "a");
        assert!(wav.ends_with("a 2.wav") && mp3.ends_with("a 2.mp3"));
    }

    /// Sound only while the song plays (not while paused), short takes and
    /// thrown-away ones not kept, and a kept one finished as a file that
    /// plays (MP3 when the app has ffmpeg, WAV otherwise).
    #[test]
    fn takes_record_while_the_song_plays_and_are_kept_or_not() {
        let dir = TempDir::new("rec-takes");
        let mut r = Recorder::new();
        assert!(r.begin(1, &dir.0, "x").is_err(), "no input open");
        r.open_fake(2, 8_000);
        let wait = |r: &Recorder| {
            let at = Instant::now();
            loop {
                let f = r.finished();
                if !f.is_empty() || at.elapsed() > Duration::from_secs(30) {
                    return f;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let tone: Vec<i16> = (0..16_000)
            .map(|i| ((i as f32 * 0.2).sin() * 8000.0) as i16)
            .collect();
        // Too short: gone.
        r.begin(1, &dir.0, "short").unwrap();
        r.feed(&tone);
        r.end();
        // Thrown away: gone.
        r.begin(2, &dir.0, "nope").unwrap();
        r.take.as_mut().unwrap().started -= Duration::from_secs(MIN_SECS);
        r.feed(&tone);
        r.set_keep(false);
        assert_eq!(r.keeping(), Some(false));
        r.end();
        // Kept: 1 s, a paused second left out.
        r.begin(3, &dir.0, "kept").unwrap();
        assert_eq!(r.take_key(), Some(3));
        r.take.as_mut().unwrap().started -= Duration::from_secs(MIN_SECS);
        r.feed(&tone[..8_000]);
        r.pause(true);
        r.feed(&tone);
        r.pause(false);
        r.feed(&tone[8_000..]);
        let expect = r.take_path().unwrap().to_path_buf();
        r.end();
        assert_eq!(r.take_key(), None);
        let got = wait(&r).pop().unwrap().unwrap();
        assert_eq!(got, expect);
        let names: Vec<String> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        let src = crate::audio::open_decoder(&got).unwrap();
        assert_eq!((src.channels(), src.sample_rate()), (2, 8_000));
        let pcm: Vec<i16> = src.collect();
        let secs = pcm.len() as f32 / 16_000.0;
        // (An MP3 adds a little silence at the start.)
        assert!((1.0..1.2).contains(&secs), "{secs} s");
    }
}
