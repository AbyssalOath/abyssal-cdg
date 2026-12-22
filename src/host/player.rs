//! Host mode's player: plays a library song (video, CDG + audio, or an
//! MP3+G zip) and hands out the picture for the singer screen.
//!
//! - **Audio** is decoded whole into memory (symphonia, through
//!   `audio::open_decoder` - never `rodio::Decoder`, which crashes on MP4
//!   containers) and played from there. It's the master clock: the picture
//!   follows it, and nothing ever slows the sound down for the picture.
//! - **CDG** is decoded at the audio position each frame (`cdg_decode`).
//! - **Video** comes from the app's bundled ffmpeg: decoded, scaled and
//!   sent as raw RGBA frames through a pipe into a small queue; each UI
//!   frame shows the one matching the audio time (late frames are dropped,
//!   early ones wait).
//! - Loading runs on a background thread, and the next song can be loaded
//!   ahead of time ([`Player::preload`]) so it starts instantly.

use super::keyshift::{self, Adjust};
use super::library::SongFiles;
use super::limiter::{Drive, Limited};
use super::loudness::{self, Level};
use super::sound::{Shape, Shaped, Tone};
use super::zipread;
use crate::cdg_decode::{self, CdgPlayback};
use rodio::{buffer::SamplesBuffer, OutputStream, OutputStreamHandle, Sink, Source};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Video frames per second asked of ffmpeg. Karaoke videos are 30 fps (or
/// 25/60, which ffmpeg converts); a fixed rate keeps the frame <-> time
/// mapping exact.
pub const VIDEO_FPS: f64 = 30.0;
/// Decoded video frames waiting in the pipe queue (ffmpeg pauses when full).
const VIDEO_QUEUE: usize = 8;

/// Audio file types tried inside an MP3+G zip, best first.
const ZIP_AUDIO: [&str; 6] = ["mp3", "ogg", "flac", "wav", "m4a", "aac"];

/// A song loaded and ready to play.
pub struct Media {
    pub audio: Arc<Vec<i16>>,
    pub channels: u16,
    pub rate: u32,
    pub visual: MediaVisual,
    /// How much to turn it up (or down) to match other songs.
    pub leveling: Level,
}

pub enum MediaVisual {
    Cdg(Box<CdgPlayback>),
    /// The video file, and its ffmpeg already started at 0:00 (or why it
    /// couldn't be: the song still plays, with a message on screen).
    Video(PathBuf, Result<VideoStream, String>),
}

impl Media {
    fn new(audio: Vec<i16>, channels: u16, rate: u32, visual: MediaVisual) -> Media {
        Media {
            leveling: loudness::level(&audio, channels, rate),
            audio: Arc::new(audio),
            channels,
            rate,
            visual,
        }
    }

    pub fn duration(&self) -> f64 {
        self.audio.len() as f64 / self.channels.max(1) as f64 / self.rate.max(1) as f64
    }
}

/// A song played by rendering it (see `SongFiles::rendered`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderSource {
    Project(PathBuf),
    Lyrics { lyrics: PathBuf, audio: PathBuf },
}

/// A project or lyrics file rendered as its export would be (by
/// `render_for_host` in `main.rs`): the `.cdg`, the audio to play with it,
/// and the seconds of silence the export adds before that audio.
pub struct RenderedSong {
    pub cdg: Vec<u8>,
    pub audio: PathBuf,
    pub lead_in: f64,
}

/// `pcm` with `secs` of silence before it, rounded as the export's
/// `ffmpeg adelay` rounds it (to the millisecond).
fn pad_start(pcm: &mut Vec<i16>, channels: u16, rate: u32, secs: f64) {
    let ms = (secs * 1000.0).round().max(0.0);
    let frames = (ms * rate as f64 / 1000.0).round() as usize;
    pcm.splice(0..0, std::iter::repeat_n(0, frames * channels as usize));
}

/// Loads a song: decodes its audio and prepares its picture. `video_height`
/// is the height video frames are scaled to (720 or 1080).
pub fn load_media(files: &SongFiles, video_height: usize) -> Result<Media, String> {
    if let Some(video) = &files.video {
        let (audio, channels, rate) = decode_file_audio(video)?;
        let stream = VideoStream::spawn(video, 0.0, video_height);
        return Ok(Media::new(
            audio,
            channels,
            rate,
            MediaVisual::Video(video.clone(), stream),
        ));
    }
    if let (Some(cdg), Some(audio_path)) = (&files.cdg, &files.audio) {
        let bytes =
            std::fs::read(cdg).map_err(|e| format!("Couldn't read {}: {e}", cdg.display()))?;
        let (audio, channels, rate) = decode_file_audio(audio_path)?;
        return Ok(Media::new(
            audio,
            channels,
            rate,
            MediaVisual::Cdg(Box::new(CdgPlayback::new(bytes))),
        ));
    }
    if let Some(zip) = &files.zip {
        return load_zip(zip);
    }
    if files.rendered() {
        let source = match (&files.project, &files.lyrics, &files.audio) {
            (Some(p), _, _) => RenderSource::Project(p.clone()),
            (None, Some(l), Some(a)) => RenderSource::Lyrics {
                lyrics: l.clone(),
                audio: a.clone(),
            },
            _ => unreachable!("rendered() checked these"),
        };
        let r = crate::render_for_host(&source)?;
        let (mut audio, channels, rate) = decode_file_audio(&r.audio)?;
        pad_start(&mut audio, channels, rate, r.lead_in);
        return Ok(Media::new(
            audio,
            channels,
            rate,
            MediaVisual::Cdg(Box::new(CdgPlayback::new(r.cdg))),
        ));
    }
    if files.cdg.is_some() {
        return Err("This song's .cdg has no audio file next to it (same name, .mp3).".into());
    }
    Err("This song has no file that can be played.".into())
}

/// Only a song's sound, decoded: no picture is prepared.
pub fn load_audio(files: &SongFiles) -> Result<(Vec<i16>, u16, u32), String> {
    match (&files.video, &files.cdg, &files.audio, &files.zip) {
        (Some(v), ..) => decode_file_audio(v),
        (_, Some(_), Some(a), _) => decode_file_audio(a),
        (.., Some(z)) => {
            let entries =
                zipread::entries(z).map_err(|e| format!("Couldn't read {}: {e}", z.display()))?;
            zip_audio(z, &entries)
        }
        // A lyrics file plays with the audio next to it, a project with the
        // audio its render says.
        (.., Some(a), _) if files.project.is_none() => decode_file_audio(a),
        _ => load_media(files, 720).map(|m| {
            let audio = Arc::try_unwrap(m.audio).unwrap_or_else(|a| (*a).clone());
            (audio, m.channels, m.rate)
        }),
    }
}

fn load_zip(zip: &Path) -> Result<Media, String> {
    let err = |e: std::io::Error| format!("Couldn't read {}: {e}", zip.display());
    let entries = zipread::entries(zip).map_err(err)?;
    let cdg = entries
        .iter()
        .find(|e| e.name.to_lowercase().ends_with(".cdg"))
        .ok_or("The zip has no .cdg file in it.")?;
    let cdg_bytes = zipread::read(zip, cdg).map_err(err)?;
    let (audio, channels, rate) = zip_audio(zip, &entries)?;
    Ok(Media::new(
        audio,
        channels,
        rate,
        MediaVisual::Cdg(Box::new(CdgPlayback::new(cdg_bytes))),
    ))
}

fn zip_audio(zip: &Path, entries: &[zipread::ZipEntry]) -> Result<(Vec<i16>, u16, u32), String> {
    let err = |e: std::io::Error| format!("Couldn't read {}: {e}", zip.display());
    let lower = |e: &zipread::ZipEntry| e.name.to_lowercase();
    let (audio_entry, ext) = ZIP_AUDIO
        .iter()
        .find_map(|ext| {
            entries
                .iter()
                .find(|e| lower(e).ends_with(&format!(".{ext}")))
                .map(|e| (e, *ext))
        })
        .ok_or("The zip has no audio file in it.")?;
    let audio_bytes = zipread::read(zip, audio_entry).map_err(err)?;
    let label = format!("{} (in {})", audio_entry.name, zip.display());
    let src =
        crate::audio::open_decoder_bytes(audio_bytes, ext, &label).map_err(|e| e.to_string())?;
    Ok(collect(src))
}

fn collect(src: crate::audio::FileDecoder) -> (Vec<i16>, u16, u32) {
    let (channels, rate) = (src.channels(), src.sample_rate());
    (src.collect(), channels, rate)
}

/// Decodes a file's audio track with symphonia, or with ffmpeg for audio
/// symphonia can't read (e.g. AC-3 in some videos).
fn decode_file_audio(path: &Path) -> Result<(Vec<i16>, u16, u32), String> {
    match crate::audio::open_decoder(path) {
        Ok(src) => Ok(collect(src)),
        Err(e) => {
            decode_with_ffmpeg(path).map_err(|e2| format!("{e} (ffmpeg couldn't either: {e2})"))
        }
    }
}

/// Given before every `-i` of a library or project file: ffmpeg may open
/// local files only. A playlist (`.m3u8`, a concat list...) among
/// downloaded karaoke files, or named as a project's audio, then can't
/// make it fetch anything from the network. (ffmpeg's own default for a
/// local playlist is already close to this; this doesn't depend on the
/// build.)
const LOCAL_FILES_ONLY: [&str; 2] = ["-protocol_whitelist", "file"];

fn decode_with_ffmpeg(path: &Path) -> Result<(Vec<i16>, u16, u32), String> {
    let out = crate::ffmpeg_path::command()
        .map_err(|e| e.to_string())?
        .args(["-hide_banner", "-v", "error"])
        .args(LOCAL_FILES_ONLY)
        .arg("-i")
        .arg(path)
        .args(["-vn", "-f", "s16le", "-ac", "2", "-ar", "48000", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("no audio decoded".into());
    }
    let samples = out
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    Ok((samples, 2, 48000))
}

/// One ffmpeg process decoding a video from `start` seconds into a bounded
/// queue of RGBA frames (`w` x `h`, letterboxed to 16:9).
pub struct VideoStream {
    child: Child,
    rx: Receiver<(u64, Vec<u8>)>,
    pub start: f64,
    pub w: usize,
    pub h: usize,
    /// A frame read but not shown yet (it's for later).
    pending: Option<(u64, Vec<u8>)>,
    /// Frames received so far.
    got: u64,
    /// ffmpeg's last error line (when it stops without a picture).
    stderr: Arc<std::sync::Mutex<String>>,
    /// Why there's no picture, once that's known.
    failed: Option<String>,
}

/// A short reason from ffmpeg's error output.
fn video_error(stderr: &str) -> String {
    let s = stderr.to_lowercase();
    if s.contains("av1") {
        "This video is AV1, which this copy of ffmpeg can't decode. The song still plays.".into()
    } else if stderr.trim().is_empty() {
        "Couldn't show this video's picture. The song still plays.".into()
    } else {
        let line = stderr.trim().lines().last().unwrap_or("").trim();
        let line: String = line.chars().take(160).collect();
        format!("Couldn't show this video's picture ({line}). The song still plays.")
    }
}

impl VideoStream {
    pub fn spawn(file: &Path, start: f64, h: usize) -> Result<VideoStream, String> {
        let h = h.clamp(144, 2160) & !1;
        let w = (h * 16 / 9) & !1;
        let vf = format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,fps={VIDEO_FPS}"
        );
        let mut cmd = crate::ffmpeg_path::command().map_err(|e| e.to_string())?;
        let mut child = cmd
            .args(["-hide_banner", "-v", "error", "-ss", &format!("{start:.3}")])
            .args(LOCAL_FILES_ONLY)
            .arg("-i")
            .arg(file)
            .args([
                "-an", "-sn", "-vf", &vf, "-pix_fmt", "rgba", "-f", "rawvideo", "-",
            ])
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Couldn't start ffmpeg: {e}"))?;
        let mut stdout = child.stdout.take().ok_or("ffmpeg gave no output")?;
        let stderr_text = Arc::new(std::sync::Mutex::new(String::new()));
        if let Some(mut err) = child.stderr.take() {
            let keep = stderr_text.clone();
            let _ = std::thread::Builder::new()
                .name("host-video-err".into())
                .spawn(move || {
                    // Keep the first few KB: enough for the reason.
                    let mut buf = Vec::new();
                    let _ = (&mut err).take(8192).read_to_end(&mut buf);
                    if let Ok(mut k) = keep.lock() {
                        *k = String::from_utf8_lossy(&buf).into_owned();
                    }
                    // Drain the rest so ffmpeg never blocks on a full pipe.
                    let _ = std::io::copy(&mut err, &mut std::io::sink());
                });
        }
        let (tx, rx) = sync_channel(VIDEO_QUEUE);
        let _ = std::thread::Builder::new()
            .name("host-video".into())
            .spawn(move || {
                let mut i = 0u64;
                loop {
                    let mut buf = vec![0u8; w * h * 4];
                    if stdout.read_exact(&mut buf).is_err() || tx.send((i, buf)).is_err() {
                        break;
                    }
                    i += 1;
                }
            });
        Ok(VideoStream {
            child,
            rx,
            start,
            w,
            h,
            pending: None,
            got: 0,
            stderr: stderr_text,
            failed: None,
        })
    }

    /// Why this video shows no picture, if it doesn't.
    pub fn error(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// The newest frame due at time `t` (seconds), if there's a new one.
    /// Frames that are already late are skipped.
    fn frame_at(&mut self, t: f64) -> Option<Vec<u8>> {
        let want = ((t - self.start).max(0.0) * VIDEO_FPS) as u64;
        let mut best = None;
        loop {
            let next = match self.pending.take() {
                Some(f) => f,
                None => match self.rx.try_recv() {
                    Ok(f) => {
                        self.got += 1;
                        f
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        // ffmpeg finished: reap it, and if it never gave a
                        // single frame, say why.
                        if self.failed.is_none() && self.got == 0 {
                            let _ = self.child.wait();
                            let text = self.stderr.lock().map(|s| s.clone()).unwrap_or_default();
                            self.failed = Some(video_error(&text));
                        }
                        break;
                    }
                },
            };
            if next.0 > want {
                self.pending = Some(next);
                break;
            }
            best = Some(next.1);
        }
        best
    }
}

impl Drop for VideoStream {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The picture of the song playing now.
enum LiveVisual {
    Cdg {
        playback: Box<CdgPlayback>,
        shown: usize,
    },
    Video {
        path: PathBuf,
        stream: Result<VideoStream, String>,
    },
}

/// The song's picture, shared with the singer screen's own window.
///
/// The singer screen draws in a window of its own, which keeps redrawing
/// when the app's main window is covered or minimized (when the main
/// window gets no frames, only its logic, a few times a second). So the
/// picture can't come only from the main window's frames: whichever
/// window draws next takes the newest one, at the time the song's clock
/// says. The clock is the player's position when it last looked, run on
/// from there (the player looks every time its logic runs).
#[derive(Clone, Default)]
pub struct PictureFeed(Arc<Mutex<FeedState>>);

#[derive(Default)]
struct FeedState {
    visual: Option<LiveVisual>,
    clock: Clock,
    /// Seconds (as heard) the picture runs behind the audio sent out, for
    /// speakers that play late (Bluetooth).
    delay: f64,
}

/// Where the song is: `pos` seconds at `at`, moving at `speed` song
/// seconds per second (or standing still, if not `playing`).
#[derive(Clone, Copy, Debug, Default)]
struct Clock {
    at: Option<Instant>,
    pos: f64,
    speed: f64,
    playing: bool,
    duration: f64,
}

impl Clock {
    /// Where the song is in what's heard `delay` seconds after it's sent
    /// out. Paused, it stays that far behind, so pausing and resuming
    /// don't make the picture jump.
    fn heard(&self, delay: f64) -> f64 {
        let Some(at) = self.at else { return self.pos };
        let since = if self.playing {
            at.elapsed().as_secs_f64()
        } else {
            0.0
        };
        (self.pos + (since - delay) * self.speed).clamp(0.0, self.duration.max(0.0))
    }
}

impl PictureFeed {
    fn state(&self) -> MutexGuard<'_, FeedState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The picture for what's heard now (the song's current time, less the
    /// screen delay), if it changed since anyone last asked.
    pub fn frame(&self) -> Option<Frame> {
        let mut s = self.state();
        let t = s.clock.heard(s.delay);
        match s.visual.as_mut()? {
            LiveVisual::Cdg { playback, shown } => {
                let p = playback.seek(t);
                if p == *shown {
                    return None;
                }
                *shown = p;
                Some(Frame {
                    size: [cdg_decode::WIDTH, cdg_decode::HEIGHT],
                    rgba: playback.rgba(),
                    pixel_art: true,
                })
            }
            LiveVisual::Video { stream, .. } => {
                let s = stream.as_mut().ok()?;
                let rgba = s.frame_at(t)?;
                Some(Frame {
                    size: [s.w, s.h],
                    rgba,
                    pixel_art: false,
                })
            }
        }
    }

    /// Why the picture can't be shown (the song still plays).
    pub fn error(&self) -> Option<String> {
        match &self.state().visual {
            Some(LiveVisual::Video { stream: Err(e), .. }) => Some(e.clone()),
            Some(LiveVisual::Video { stream: Ok(s), .. }) => s.error().map(str::to_string),
            _ => None,
        }
    }
}

/// What happened since the last [`Player::poll`].
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerEvent {
    Started(PathBuf),
    /// Loading or playing failed (the song id, and why).
    Failed(PathBuf, String),
    /// The song played to the end.
    Ended(PathBuf),
}

/// A new picture for the screen.
pub struct Frame {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    /// CDG graphics: scale with nearest-neighbour, not smoothing.
    pub pixel_art: bool,
}

type Loading = (PathBuf, Receiver<Result<Media, String>>);

/// A background-music track ready to play.
enum MusicSource {
    /// Read and decoded as it plays (most files).
    Stream(crate::audio::FileDecoder),
    /// Decoded whole by ffmpeg (formats symphonia can't read, e.g. Opus).
    Pcm(Vec<i16>, u16, u32),
}

type MusicLoad = Result<(MusicSource, String, Level), String>;

/// How loud tracks are, measured so far.
type MusicLevels = Arc<Mutex<HashMap<PathBuf, Level>>>;

/// Tracks are measured by their first minutes: enough to tell, and an
/// hour-long mix doesn't take ages (or a gigabyte).
const MEASURE_SECS: usize = 5 * 60;

/// How loud the track at `path` is, from `levels` if it's there. `None` if
/// only ffmpeg can read it.
fn music_level(path: &Path, levels: &MusicLevels) -> Option<Level> {
    let known = |l: &MusicLevels| {
        l.lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(path)
            .copied()
    };
    if let Some(l) = known(levels) {
        return Some(l);
    }
    let d = crate::audio::open_decoder(path).ok()?;
    let (ch, rate) = (d.channels(), d.sample_rate());
    let most = MEASURE_SECS * ch as usize * rate as usize;
    let audio: Vec<i16> = d.take(most).collect();
    let l = loudness::level(&audio, ch, rate);
    levels
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.to_path_buf(), l);
    Some(l)
}

/// The background-music track playing (or loading).
struct MusicTrack {
    path: PathBuf,
    title: String,
    sink: Option<Sink>,
    loading: Option<Receiver<MusicLoad>>,
    /// The music slider, and how far it's faded in (0..=1).
    volume: f32,
    fade: f32,
    level: Level,
}

fn spawn_music_load(path: PathBuf, levels: MusicLevels) -> Receiver<MusicLoad> {
    let (tx, rx) = sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("host-music-load".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(|| {
                let title = super::music::track_title(&path);
                let level = music_level(&path, &levels);
                match crate::audio::open_decoder(&path) {
                    Ok(d) => Ok((MusicSource::Stream(d), title, level.unwrap_or_default())),
                    Err(e) => decode_with_ffmpeg(&path)
                        .map(|(pcm, ch, rate)| {
                            let level = loudness::level(&pcm, ch, rate);
                            (MusicSource::Pcm(pcm, ch, rate), title, level)
                        })
                        .map_err(|_| e.to_string()),
                }
            })
            .unwrap_or_else(|_| Err("reading the file crashed".into()));
            let _ = tx.send(result);
        });
    rx
}

/// A key or tempo change being worked out (`keyshift.rs`). Dropping it
/// stops the work.
struct Shifting {
    adjust: Adjust,
    rx: Receiver<Option<Vec<i16>>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Shifting {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// A stopped song's sound, fading out. The player has let go of the song
/// itself: the buttons and the singer screen move on at once, and only the
/// next song's start waits for this.
struct Fading {
    sink: Sink,
    started: Instant,
    secs: f32,
    /// The song's own part of its volume ([`Player::song_gain`]).
    gain: f32,
}

/// How loud a fade is (0..=1) `t` seconds into its `secs`. Squared, as a
/// steady ramp sounds like it drops off a cliff at the end.
fn fade_level(t: f32, secs: f32) -> f32 {
    let left = 1.0 - (t / secs.max(0.01)).clamp(0.0, 1.0);
    left * left
}

pub struct Player {
    output: Option<(OutputStream, OutputStreamHandle)>,
    /// The output device by name (`None` = the system default).
    device: Option<String>,
    /// Background music's own output (`sound.rs`), for its own fader on
    /// a mixer: the device by name, `None` = the songs' output.
    music_device: Option<String>,
    music_output: Option<(OutputStream, OutputStreamHandle)>,
    /// Mono and the songs' tone, applied to everything played.
    shape: Shape,
    sink: Option<Sink>,
    /// The song playing (id), its audio (kept for device switches) and
    /// picture.
    song: Option<PathBuf>,
    /// The song's audio as recorded (channels, rate).
    media_audio: Option<(Arc<Vec<i16>>, u16, u32)>,
    /// The audio in the sink: `media_audio` in the `applied` key and tempo.
    playing_audio: Option<Arc<Vec<i16>>>,
    /// The key and tempo wanted for the song (playing or about to), and
    /// the ones it's playing in now.
    adjust: Adjust,
    applied: Adjust,
    shifting: Option<Shifting>,
    duration: f64,
    feed: PictureFeed,
    volume: f32,
    /// Even out songs' volumes, and what that takes for the song playing
    /// ([`Media::leveling`]).
    level: bool,
    leveling: Level,
    /// Songs turned up past what their peaks allow have those softened
    /// (`limiter.rs`); `drive` tells the song playing how much it's turned
    /// up.
    soften: bool,
    drive: Drive,
    /// What the host turned this song up or down, in dB (like `adjust`:
    /// for the song playing or about to).
    song_db: i8,
    video_height: usize,
    loading: Option<Loading>,
    preloading: Option<Loading>,
    preloaded: Option<(PathBuf, Result<Media, String>)>,
    ended_sent: bool,
    music: Option<MusicTrack>,
    music_levels: MusicLevels,
    fading: Option<Fading>,
    /// The tap-along test's clicks (`tap_test.rs`).
    clicks: Option<Sink>,
    /// A sound effect over everything else: the wheel's ticks
    /// (`wheel.rs`).
    effect: Option<Sink>,
    /// The sound board's pads playing (by pad id), over everything else.
    pads: Vec<(u32, Sink)>,
}

impl Default for Player {
    fn default() -> Self {
        Player {
            output: None,
            device: None,
            music_device: None,
            music_output: None,
            shape: Shape::default(),
            sink: None,
            song: None,
            media_audio: None,
            playing_audio: None,
            adjust: Adjust::default(),
            applied: Adjust::default(),
            shifting: None,
            duration: 0.0,
            feed: PictureFeed::default(),
            volume: 1.0,
            level: true,
            leveling: Level::default(),
            soften: true,
            drive: Drive::default(),
            song_db: 0,
            video_height: 720,
            loading: None,
            preloading: None,
            preloaded: None,
            ended_sent: false,
            music: None,
            music_levels: MusicLevels::default(),
            fading: None,
            clicks: None,
            effect: None,
            pads: Vec::new(),
        }
    }
}

fn spawn_load(files: SongFiles, video_height: usize) -> Receiver<Result<Media, String>> {
    let (tx, rx) = sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("host-load".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(|| load_media(&files, video_height))
                .unwrap_or_else(|_| Err("Loading the song crashed.".into()));
            let _ = tx.send(result);
        });
    rx
}

/// Opens the output device called `name` (`None`, or one not there any
/// more: the system default).
fn open_device(
    name: Option<&str>,
) -> Result<(OutputStream, OutputStreamHandle), rodio::StreamError> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let dev = name.and_then(|name| {
        rodio::cpal::default_host()
            .output_devices()
            .ok()
            .and_then(|mut ds| ds.find(|d| d.name().ok().as_deref() == Some(name)))
    });
    match dev {
        Some(d) => OutputStream::try_from_device(&d),
        None => OutputStream::try_default(),
    }
}

/// Output device names, the system default first.
pub fn output_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let host = rodio::cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    if let Some(def) = host.default_output_device().and_then(|d| d.name().ok()) {
        names.retain(|n| *n != def);
        names.insert(0, def);
    }
    names
}

impl Player {
    /// A song is loading, or waiting on its key or tempo change to start.
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
            || (self.song.is_some() && self.sink.is_none() && self.shifting.is_some())
    }

    /// The key and tempo for the song playing (or the next one to start).
    pub fn adjust(&self) -> Adjust {
        self.adjust
    }

    /// A key or tempo change is still being worked out.
    pub fn is_shifting(&self) -> bool {
        self.shifting.is_some()
    }

    /// Sets the key and tempo for the song playing, or the next one to
    /// start if none is. A song playing carries on as it is until the new
    /// version is ready, then continues from the same point in it.
    pub fn set_adjust(&mut self, adjust: Adjust) {
        let adjust = adjust.clamped();
        self.adjust = adjust;
        if self.media_audio.is_none() {
            return;
        }
        if adjust == self.applied && self.sink.is_some() {
            self.shifting = None;
        } else if self.shifting.as_ref().map(|s| s.adjust) != Some(adjust) {
            self.start_shift();
        }
    }

    fn start_shift(&mut self) {
        let Some((audio, ch, _)) = self.media_audio.clone() else {
            return;
        };
        let adjust = self.adjust;
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel(1);
        let stop = cancel.clone();
        let _ = std::thread::Builder::new()
            .name("host-key".into())
            .spawn(move || {
                let out = std::panic::catch_unwind(|| keyshift::process(&audio, ch, adjust, &stop))
                    .ok()
                    .flatten();
                let _ = tx.send(out);
            });
        self.shifting = Some(Shifting { adjust, rx, cancel });
    }

    /// Plays `audio` (the song in `adjust`) from the same point in the song.
    fn swap_audio(&mut self, audio: Arc<Vec<i16>>, adjust: Adjust) -> Result<(), String> {
        let Some((_, ch, rate)) = self.media_audio.clone() else {
            return Ok(());
        };
        let t = self.position();
        let paused = self.is_paused();
        self.applied = adjust;
        self.playing_audio = Some(audio.clone());
        self.start_sink(audio, ch, rate)?;
        if let Some(s) = &self.sink {
            if t > 0.0 {
                let _ = s.try_seek(Duration::from_secs_f64(t / adjust.speed()));
            }
            if paused {
                s.pause();
            }
        }
        self.sync_clock();
        Ok(())
    }

    /// The picture, for the singer screen (and the preview).
    pub fn feed(&self) -> PictureFeed {
        self.feed.clone()
    }

    /// Tells the picture where the song is now. Called every time the
    /// app's logic runs, and straight after anything that moves it.
    pub fn sync_clock(&self) {
        let playing = self
            .sink
            .as_ref()
            .is_some_and(|s| !s.is_paused() && !s.empty());
        let clock = Clock {
            at: Some(Instant::now()),
            pos: self.position(),
            speed: self.applied.speed(),
            playing,
            duration: self.duration,
        };
        self.feed.state().clock = clock;
    }

    /// Runs the picture this far behind the audio, for speakers that play
    /// late. The audio isn't touched; it applies straight away.
    pub fn set_screen_delay(&mut self, ms: u32) {
        self.feed.state().delay = ms as f64 / 1000.0;
    }

    pub fn is_paused(&self) -> bool {
        self.sink.as_ref().is_some_and(|s| s.is_paused())
    }

    /// Seconds into the song (as recorded, whatever its tempo now).
    pub fn position(&self) -> f64 {
        self.sink
            .as_ref()
            .map(|s| s.get_pos().as_secs_f64() * self.applied.speed())
            .unwrap_or(0.0)
            .min(self.duration)
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.5);
        self.apply_volume();
    }

    fn apply_volume(&self) {
        if let Some(s) = &self.sink {
            s.set_volume(self.volume * self.song_gain());
        }
        self.set_drive();
    }

    fn set_drive(&self) {
        let up = self.volume * self.song_gain();
        self.drive.set(if self.soften { up } else { 0.0 });
    }

    /// The song's own part of its volume: leveling, and what the host set.
    fn song_gain(&self) -> f32 {
        loudness::factor(self.leveling().unwrap_or(0.0) + self.song_db as f32)
    }

    /// How much leveling turns the song up or down, in dB (`None`: it's
    /// off).
    pub fn leveling(&self) -> Option<f32> {
        self.level.then(|| self.leveling.up(self.soften))
    }

    /// Evens out songs' volumes (and matches background music to them), or
    /// not. Applies straight away.
    pub fn set_leveling(&mut self, on: bool) {
        self.level = on;
        self.apply_volume();
        self.apply_music_volume();
    }

    /// Softens the loudest moments of songs turned up past them, or not.
    /// Applies straight away.
    pub fn set_softening(&mut self, on: bool) {
        self.soften = on;
        self.apply_volume();
    }

    /// Matching the song playing to the others takes softening it.
    pub fn is_softened(&self) -> bool {
        self.level && self.leveling.softened(self.soften)
    }

    pub fn song_db(&self) -> i8 {
        self.song_db
    }

    /// Turns the song playing, or the next one to start, up or down.
    pub fn set_song_db(&mut self, db: i8) {
        self.song_db = db;
        self.apply_volume();
    }

    /// Video frames are made this tall (pick to match the singer screen).
    pub fn set_video_height(&mut self, h: usize) {
        self.video_height = h;
    }

    /// The output device to use from the first song on (`None` = the
    /// system default). Doesn't open it yet.
    pub fn prefer_device(&mut self, device: Option<String>) {
        self.device = device;
    }

    /// Switches the output device; a song playing carries on there.
    pub fn set_device(&mut self, device: Option<String>) -> Result<(), String> {
        if device == self.device && self.output.is_some() {
            return Ok(());
        }
        let unused = self.sink.is_none()
            && self.music.is_none()
            && self.clicks.is_none()
            && self.effect.is_none()
            && self.pads.is_empty()
            && self.playing_audio.is_none();
        if self.output.is_none() && unused {
            // Nothing's open or playing yet: the first sound opens this one.
            self.device = device;
            return Ok(());
        }
        self.device = device;
        let pos = self.position();
        let paused = self.is_paused();
        self.sink = None;
        self.fading = None;
        // Background music on this output moves on to a new track there.
        if self.music_device.is_none() {
            self.music = None;
        }
        self.clicks = None;
        self.effect = None;
        self.pads.clear();
        self.output = None;
        self.open_output()?;
        if let (Some((_, ch, rate)), Some(audio)) =
            (self.media_audio.clone(), self.playing_audio.clone())
        {
            self.start_sink(audio, ch, rate)?;
            if let Some(s) = &self.sink {
                let _ = s.try_seek(Duration::from_secs_f64(pos / self.applied.speed()));
                if paused {
                    s.pause();
                }
            }
        }
        Ok(())
    }

    /// Both speakers get the same mix, or not. Applies at once.
    pub fn set_mono(&mut self, on: bool) {
        self.shape.set_mono(on);
    }

    /// The songs' bass, middle and treble. Applies at once.
    pub fn set_tone(&mut self, tone: Tone) {
        self.shape.set_tone(tone);
    }

    /// Plays background music on its own output (`None`: the songs').
    /// Music playing moves on to a new track there.
    pub fn set_music_device(&mut self, device: Option<String>) {
        if device == self.music_device {
            return;
        }
        self.music_device = device;
        self.music = None;
        self.music_output = None;
    }

    fn open_music_output(&mut self) -> Result<(), String> {
        if self.music_output.is_some() {
            return Ok(());
        }
        if cfg!(test) && std::env::var_os("ABYSSAL_TEST_REAL_SOUND").is_none() {
            return Err("No sound output in tests".into());
        }
        let name = self.music_device.clone().unwrap_or_default();
        self.music_output = Some(
            open_device(Some(&name))
                .map_err(|e| format!("No sound output for the music ({name}): {e}"))?,
        );
        Ok(())
    }

    fn open_output(&mut self) -> Result<(), String> {
        if self.output.is_some() {
            return Ok(());
        }
        // Tests never open the computer's sound output: on a machine with no
        // sound device (Windows CI) the audio library can crash the whole
        // test run instead of returning an error.
        if cfg!(test) && std::env::var_os("ABYSSAL_TEST_REAL_SOUND").is_none() {
            return Err("No sound output in tests".into());
        }
        let opened = open_device(self.device.as_deref());
        self.output = Some(opened.map_err(|e| format!("No sound output: {e}"))?);
        Ok(())
    }

    fn start_sink(&mut self, audio: Arc<Vec<i16>>, ch: u16, rate: u32) -> Result<(), String> {
        self.open_output()?;
        let (_, handle) = self.output.as_ref().expect("opened");
        let sink = Sink::try_new(handle).map_err(|e| format!("No sound output: {e}"))?;
        sink.set_volume(self.volume * self.song_gain());
        // (Its own: a song fading out keeps the last one.)
        self.drive = Drive::default();
        self.set_drive();
        let limited = Limited::new(audio, ch, rate, self.drive.clone());
        sink.append(Shaped::new(limited, self.shape.clone(), true));
        self.sink = Some(sink);
        Ok(())
    }

    /// Starts loading `song` to play as soon as it's ready (straight away
    /// if it was preloaded). The song playing now keeps going until then.
    pub fn play(&mut self, id: PathBuf, files: &SongFiles) {
        if let Some((pid, media)) = self.preloaded.take() {
            if pid == id {
                let (tx, rx) = sync_channel(1);
                let _ = tx.send(media);
                self.loading = Some((id, rx));
                return;
            }
        }
        if self.preloading.as_ref().is_some_and(|p| p.0 == id) {
            self.loading = self.preloading.take();
            return;
        }
        self.loading = Some((id, spawn_load(files.clone(), self.video_height)));
    }

    /// Loads the song that's up next in the background.
    pub fn preload(&mut self, id: PathBuf, files: &SongFiles) {
        let already = self.song.as_ref() == Some(&id)
            || self.loading.as_ref().is_some_and(|l| l.0 == id)
            || self.preloading.as_ref().is_some_and(|l| l.0 == id)
            || self.preloaded.as_ref().is_some_and(|l| l.0 == id);
        if !already {
            self.preloaded = None;
            self.preloading = Some((id, spawn_load(files.clone(), self.video_height)));
        }
    }

    /// Stops and unloads the song, its sound fading out over `secs` (0, or
    /// a paused song: at once). A fade already going carries on.
    pub fn fade_out(&mut self, secs: f32) {
        let gain = self.song_gain();
        let fading = match self.sink.take() {
            Some(sink) if secs > 0.0 && !sink.is_paused() && !sink.empty() => Some(Fading {
                sink,
                started: Instant::now(),
                secs,
                gain,
            }),
            _ => self.fading.take(),
        };
        self.stop();
        self.fading = fading;
    }

    /// A stopped song can still be heard, fading out.
    pub fn is_fading(&self) -> bool {
        self.fading.is_some()
    }

    fn fade_tick(&mut self) {
        let Some(f) = &self.fading else { return };
        let t = f.started.elapsed().as_secs_f32();
        if t >= f.secs || f.sink.empty() {
            self.fading = None;
        } else {
            f.sink
                .set_volume(self.volume * f.gain * fade_level(t, f.secs));
        }
    }

    /// Stops and unloads the song at once.
    pub fn stop(&mut self) {
        self.fading = None;
        self.clicks = None;
        self.sink = None;
        self.song = None;
        self.media_audio = None;
        self.playing_audio = None;
        self.applied = Adjust::default();
        self.leveling = Level::default();
        self.shifting = None;
        {
            let mut f = self.feed.state();
            f.visual = None;
            f.clock = Clock::default();
        }
        self.loading = None;
        self.duration = 0.0;
        self.ended_sent = false;
    }

    pub fn pause(&mut self) {
        if let Some(s) = &self.sink {
            s.pause();
        }
        self.sync_clock();
    }

    pub fn resume(&mut self) {
        if let Some(s) = &self.sink {
            s.play();
        }
        self.sync_clock();
    }

    pub fn seek(&mut self, t: f64) {
        let t = t.clamp(0.0, (self.duration - 0.25).max(0.0));
        if let Some(s) = &self.sink {
            let _ = s.try_seek(Duration::from_secs_f64(t / self.applied.speed()));
        }
        let h = self.video_height;
        if let Some(LiveVisual::Video { path, stream }) = &mut self.feed.state().visual {
            *stream = VideoStream::spawn(path, t, h);
        }
        self.ended_sent = false;
        self.sync_clock();
    }

    // ---- the tap-along test --------------------------------------------

    /// Plays the tap-along test's clicks, from the start.
    pub fn clicks_start(&mut self) -> Result<(), String> {
        self.fading = None;
        self.clicks = None;
        self.open_output()?;
        let (_, handle) = self.output.as_ref().expect("opened");
        let sink = Sink::try_new(handle).map_err(|e| format!("No sound output: {e}"))?;
        sink.set_volume(self.volume);
        let pcm = super::tap_test::clicks();
        let clicks = SamplesBuffer::new(1, super::tap_test::RATE, pcm);
        sink.append(Shaped::new(clicks, self.shape.clone(), false));
        self.clicks = Some(sink);
        Ok(())
    }

    pub fn clicks_stop(&mut self) {
        self.clicks = None;
    }

    /// Seconds into the clicks, while they play. The same clock as a
    /// song's [`Self::position`], which the screen delay is taken from.
    pub fn clicks_position(&self) -> Option<f64> {
        self.clicks
            .as_ref()
            .filter(|s| !s.empty())
            .map(|s| s.get_pos().as_secs_f64())
    }

    // ---- sound effects -------------------------------------------------

    /// Plays `pcm` (mono, at `rate`) over whatever else is playing, at the
    /// main volume. Replaces an effect still playing.
    pub fn effect_play(&mut self, pcm: Vec<i16>, rate: u32) -> Result<(), String> {
        self.effect = None;
        self.open_output()?;
        let (_, handle) = self.output.as_ref().expect("opened");
        let sink = Sink::try_new(handle).map_err(|e| format!("No sound output: {e}"))?;
        sink.set_volume(self.volume);
        let effect = SamplesBuffer::new(1, rate, pcm);
        sink.append(Shaped::new(effect, self.shape.clone(), false));
        self.effect = Some(sink);
        Ok(())
    }

    /// Seconds into the effect, while it plays: the clock the wheel's
    /// picture follows, so it matches the ticks.
    pub fn effect_position(&self) -> Option<f64> {
        self.effect
            .as_ref()
            .filter(|s| !s.empty())
            .map(|s| s.get_pos().as_secs_f64())
    }

    pub fn effect_stop(&mut self) {
        self.effect = None;
    }

    /// Plays a sound board pad over everything else, at `gain` (its own
    /// and the board's volume) under the main volume. Pressed again, it
    /// starts over; other pads carry on.
    pub fn pad_play(
        &mut self,
        id: u32,
        clip: &super::soundboard::Clip,
        gain: f32,
    ) -> Result<(), String> {
        self.pads.retain(|(p, s)| *p != id && !s.empty());
        self.open_output()?;
        let (_, handle) = self.output.as_ref().expect("opened");
        let sink = Sink::try_new(handle).map_err(|e| format!("No sound output: {e}"))?;
        sink.set_volume(self.volume * gain);
        let src = SamplesBuffer::new(clip.channels, clip.rate, clip.pcm.to_vec());
        sink.append(Shaped::new(src, self.shape.clone(), false));
        self.pads.push((id, sink));
        Ok(())
    }

    /// The pads still playing.
    pub fn pads_playing(&self) -> Vec<u32> {
        self.pads
            .iter()
            .filter(|(_, s)| !s.empty())
            .map(|(id, _)| *id)
            .collect()
    }

    pub fn pads_stop(&mut self) {
        self.pads.clear();
    }

    /// How far the picture runs behind the sound (see
    /// [`Self::set_screen_delay`]), in seconds.
    pub fn screen_delay(&self) -> f64 {
        self.feed.state().delay
    }

    // ---- background music ----------------------------------------------

    /// Starts loading a background-music track; it plays at `volume`,
    /// faded in as far as `fade`, as soon as it's ready (see
    /// [`Self::music_poll`]).
    pub fn music_play(&mut self, path: PathBuf, volume: f32, fade: f32) {
        self.music = Some(MusicTrack {
            loading: Some(spawn_music_load(path.clone(), self.music_levels.clone())),
            path,
            title: String::new(),
            sink: None,
            volume,
            fade,
            level: Level::default(),
        });
    }

    /// Measures a track that plays later, so it starts without a wait.
    pub fn music_prepare(&self, path: PathBuf) {
        let levels = self.music_levels.clone();
        let _ = std::thread::Builder::new()
            .name("host-music-level".into())
            .spawn(move || {
                // (A file that crashes the decoder is dealt with when it
                // loads.)
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    music_level(&path, &levels)
                }));
            });
    }

    /// Finishes loading the music track. Returns why it can't play, if it
    /// can't (the caller moves on to another track).
    pub fn music_poll(&mut self) -> Option<String> {
        let m = self.music.as_mut()?;
        let rx = m.loading.as_ref()?;
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("loading stopped".into()),
        };
        let m = self.music.as_mut().expect("checked");
        m.loading = None;
        let (src, title, level) = match result {
            Ok(x) => x,
            Err(e) => {
                let name = m.path.display().to_string();
                self.music = None;
                return Some(format!("Couldn't play {name}: {e}"));
            }
        };
        m.title = title;
        m.level = level;
        let opened = if self.music_device.is_some() {
            self.open_music_output()
        } else {
            self.open_output()
        };
        if let Err(e) = opened {
            self.music = None;
            return Some(e);
        }
        let (_, handle) = self
            .music_output
            .as_ref()
            .filter(|_| self.music_device.is_some())
            .or(self.output.as_ref())
            .expect("opened");
        let sink = match Sink::try_new(handle) {
            Ok(s) => s,
            Err(e) => {
                self.music = None;
                return Some(format!("No sound output: {e}"));
            }
        };
        if let Some(m) = self.music.as_mut() {
            m.sink = Some(sink);
        }
        // Set before there's anything to hear.
        self.apply_music_volume();
        if let Some(sink) = self.music.as_ref().and_then(|m| m.sink.as_ref()) {
            let shape = self.shape.clone();
            match src {
                MusicSource::Stream(d) => sink.append(Shaped::new(d, shape, false)),
                MusicSource::Pcm(pcm, ch, rate) => {
                    sink.append(Shaped::new(SamplesBuffer::new(ch, rate, pcm), shape, false))
                }
            }
        }
        None
    }

    /// The music slider (0..=1.5), and how far the music is faded in
    /// (0..=1).
    pub fn music_set_volume(&mut self, volume: f32, fade: f32) {
        if let Some(m) = &mut self.music {
            (m.volume, m.fade) = (volume, fade);
        }
        self.apply_music_volume();
    }

    fn apply_music_volume(&self) {
        if let Some((m, s)) = self
            .music
            .as_ref()
            .and_then(|m| Some((m, m.sink.as_ref()?)))
        {
            s.set_volume(m.fade * loudness::music_volume(m.volume, m.level, self.level));
        }
    }

    /// How much leveling turns the music track up or down, in dB (`None`:
    /// it's off).
    pub fn music_leveling(&self) -> Option<f32> {
        let m = self.music.as_ref().filter(|_| self.level)?;
        Some(m.level.db)
    }

    pub fn music_stop(&mut self) {
        self.music = None;
    }

    /// A music track is loaded or loading.
    pub fn music_active(&self) -> bool {
        self.music.is_some()
    }

    /// The music track played to its end.
    pub fn music_ended(&self) -> bool {
        self.music
            .as_ref()
            .and_then(|m| m.sink.as_ref())
            .is_some_and(|s| s.empty())
    }

    /// "Artist - Title" of the track playing.
    pub fn music_title(&self) -> Option<&str> {
        self.music
            .as_ref()
            .filter(|m| m.sink.is_some())
            .map(|m| m.title.as_str())
    }

    /// Checks on loading and playback. Call every frame.
    pub fn poll(&mut self) -> Vec<PlayerEvent> {
        let mut events = Vec::new();
        self.fade_tick();
        if let Some((id, rx)) = &self.preloading {
            match rx.try_recv() {
                Ok(m) => {
                    self.preloaded = Some((id.clone(), m));
                    self.preloading = None;
                }
                Err(TryRecvError::Disconnected) => self.preloading = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        // (The next song waits for the last one to fade out.)
        if let Some((id, rx)) = self.loading.as_ref().filter(|_| self.fading.is_none()) {
            match rx.try_recv() {
                Ok(Ok(media)) => {
                    let id = id.clone();
                    self.loading = None;
                    match self.begin(id.clone(), media) {
                        Ok(()) => events.push(PlayerEvent::Started(id)),
                        Err(e) => events.push(PlayerEvent::Failed(id, e)),
                    }
                }
                Ok(Err(e)) => {
                    events.push(PlayerEvent::Failed(id.clone(), e));
                    self.loading = None;
                }
                Err(TryRecvError::Disconnected) => {
                    events.push(PlayerEvent::Failed(id.clone(), "Loading stopped.".into()));
                    self.loading = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(sh) = &self.shifting {
            match sh.rx.try_recv() {
                Ok(Some(audio)) => {
                    let adjust = sh.adjust;
                    self.shifting = None;
                    if let Err(e) = self.swap_audio(Arc::new(audio), adjust) {
                        if let Some(id) = &self.song {
                            events.push(PlayerEvent::Failed(id.clone(), e));
                        }
                    }
                }
                Ok(None) | Err(TryRecvError::Disconnected) => {
                    // Cancelled or crashed: carry on as it is (or, if the
                    // song hasn't started, in its original key).
                    self.shifting = None;
                    self.adjust = self.applied;
                    if self.sink.is_none() {
                        if let Some((audio, _, _)) = self.media_audio.clone() {
                            if let Err(e) = self.swap_audio(audio, Adjust::default()) {
                                if let Some(id) = &self.song {
                                    events.push(PlayerEvent::Failed(id.clone(), e));
                                }
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let (Some(id), Some(s)) = (&self.song, &self.sink) {
            if s.empty() && !self.ended_sent && self.loading.is_none() {
                self.ended_sent = true;
                events.push(PlayerEvent::Ended(id.clone()));
            }
        }
        events
    }

    fn begin(&mut self, id: PathBuf, media: Media) -> Result<(), String> {
        self.stop();
        self.duration = media.duration();
        self.leveling = media.leveling;
        self.media_audio = Some((media.audio.clone(), media.channels, media.rate));
        if self.adjust.is_none() {
            self.start_sink(media.audio.clone(), media.channels, media.rate)?;
            self.playing_audio = Some(media.audio);
        } else {
            // Starts once it's in the singer's key (see `poll`).
            self.start_shift();
        }
        self.feed.state().visual = Some(match media.visual {
            MediaVisual::Cdg(playback) => LiveVisual::Cdg {
                playback,
                shown: usize::MAX,
            },
            MediaVisual::Video(path, stream) => LiveVisual::Video { path, stream },
        });
        self.song = Some(id);
        self.sync_clock();
        Ok(())
    }

    /// Why the picture can't be shown (the song still plays).
    pub fn picture_error(&self) -> Option<String> {
        self.feed.error()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    /// Plays through the real sound output (`ABYSSAL_TEST_REAL_SOUND=1`,
    /// record the default output while it runs): a song with 60 Hz on the
    /// left and 3 kHz on the right, plain for 2 s, mono for 2 s, then the
    /// bass down 12 dB for 2 s; then 1 kHz background music on its own
    /// output (`MUSIC_DEVICE`) over the song for 2 s.
    #[test]
    #[ignore]
    fn real_sound_mono_tone_and_music_output() {
        eprintln!("devices: {:?}", output_devices());
        let rate = 44_100u32;
        let sine = |hz: f64, i: usize| {
            (0.3 * 32767.0 * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin())
                as i16
        };
        let song: Vec<i16> = (0..rate as usize * 9)
            .flat_map(|i| [sine(60.0, i), sine(3000.0, i)])
            .collect();
        let dir = TempDir::new("real-sound");
        let track = dir.0.join("music.wav");
        let pcm: Vec<i16> = (0..rate as usize * 4).map(|i| sine(1000.0, i)).collect();
        let mut wav = Vec::new();
        let data = (pcm.len() * 2) as u32;
        wav.extend(b"RIFF");
        wav.extend((36 + data).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes()); // PCM
        wav.extend(1u16.to_le_bytes()); // mono
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(data.to_le_bytes());
        pcm.iter().for_each(|s| wav.extend(s.to_le_bytes()));
        std::fs::write(&track, wav).unwrap();

        let mut p = Player::default();
        let audio = Arc::new(song);
        p.media_audio = Some((audio.clone(), 2, rate));
        p.playing_audio = Some(audio.clone());
        p.duration = 9.0;
        p.start_sink(audio, 2, rate).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        p.set_mono(true);
        std::thread::sleep(Duration::from_secs(2));
        p.set_mono(false);
        p.set_tone(Tone {
            on: true,
            bass: -12,
            middle: 0,
            treble: 0,
        });
        std::thread::sleep(Duration::from_secs(2));
        p.set_music_device(std::env::var("MUSIC_DEVICE").ok());
        p.music_play(track, 1.0, 1.0);
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if let Some(e) = p.music_poll() {
                panic!("{e}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(p.music_output.is_some(), "the music has its own output");
        std::thread::sleep(Duration::from_secs(2));
    }

    #[test]
    fn background_music_moves_to_its_own_output_and_stays_there() {
        let mut p = Player::default();
        p.music_play(PathBuf::from("/no/such/track.mp3"), 1.0, 1.0);
        assert!(p.music_active());
        // Its own output: the track playing moves on (a new one there).
        p.set_music_device(Some("Desk 3/4".into()));
        assert_eq!(p.music_device.as_deref(), Some("Desk 3/4"));
        assert!(!p.music_active());
        // The songs changing output leaves music on its own alone.
        p.music_play(PathBuf::from("/no/such/track.mp3"), 1.0, 1.0);
        let _ = p.set_device(Some("Speakers".into()));
        assert!(p.music_active());
        // Back on the songs' output, it moves with them.
        p.set_music_device(None);
        p.music_play(PathBuf::from("/no/such/track.mp3"), 1.0, 1.0);
        let _ = p.set_device(Some("Headphones".into()));
        assert!(!p.music_active());
    }

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// A tiny valid .cdg: clear the screen to color 1 (red) at packet 0.
    fn tiny_cdg() -> Vec<u8> {
        let mut w = crate::cdg::CdgWriter::new();
        let mut low = [crate::cdg::CdgColor::new(0, 0, 0); 8];
        low[1] = crate::cdg::CdgColor::new(15, 0, 0);
        w.load_color_table(&low, false);
        w.memory_preset(1);
        w.into_bytes()
    }

    #[test]
    fn leveling_and_the_songs_volume_go_on_top_of_the_main_one() {
        let (s, _out) = Sink::new_idle();
        let mut p = Player {
            sink: Some(s),
            leveling: Level {
                db: -6.0,
                room: 0.0,
            },
            ..Default::default()
        };
        let vol = |p: &Player| p.sink.as_ref().unwrap().volume();
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
        p.set_volume(0.5);
        near(vol(&p), 0.25);
        p.set_song_db(6);
        near(vol(&p), 0.5);
        p.set_leveling(false);
        near(vol(&p), 1.0);
        assert_eq!(p.leveling(), None);
        // It fades from where it was, whatever the next song is set to.
        p.sink
            .as_ref()
            .unwrap()
            .append(SamplesBuffer::new(1, 44_100, vec![0i16; 44_100]));
        p.fade_out(60.0);
        p.set_song_db(-12);
        p.poll();
        near(p.fading.as_ref().unwrap().sink.volume(), 1.0);
    }

    #[test]
    fn music_is_measured_once_and_follows_the_leveling_switch() {
        let levels = MusicLevels::default();
        let tone = fixture("tone-440hz-1s.mp3");
        let l = music_level(&tone, &levels).unwrap();
        assert_ne!(l.db, 0.0);
        assert_eq!(levels.lock().unwrap().get(&tone), Some(&l));
        assert_eq!(music_level(Path::new("/nope/missing.mp3"), &levels), None);

        let (sink, _out) = Sink::new_idle();
        let mut p = Player {
            music: Some(MusicTrack {
                path: tone,
                title: String::new(),
                sink: Some(sink),
                loading: None,
                volume: 0.0,
                fade: 0.0,
                level: Level {
                    db: -6.0,
                    room: 0.0,
                },
            }),
            ..Default::default()
        };
        let vol = |p: &Player| p.music.as_ref().unwrap().sink.as_ref().unwrap().volume();
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} {b}");
        p.music_set_volume(1.0, 1.0);
        near(vol(&p), 0.5);
        p.music_set_volume(1.0, 0.5);
        near(vol(&p), 0.25);
        p.set_leveling(false);
        near(vol(&p), 0.5);
        assert_eq!(p.music_leveling(), None);
        // The karaoke volume is separate.
        p.set_volume(0.1);
        near(vol(&p), 0.5);
    }

    #[test]
    fn a_stopped_song_fades_and_the_next_waits_for_it() {
        // (A sink with no sound output: it never runs dry.)
        let sink = || {
            let (s, out) = Sink::new_idle();
            s.append(SamplesBuffer::new(1, 44_100, vec![0i16; 44_100]));
            (s, out)
        };
        let mut p = Player::default();
        let (s, _out) = sink();
        p.sink = Some(s);
        p.song = Some("a".into());
        p.fade_out(0.2);
        assert!(p.is_fading() && p.song.is_none() && p.sink.is_none());
        // Stopping again doesn't cut it, and the next song holds on.
        p.fade_out(0.2);
        assert!(p.is_fading());
        let (tx, rx) = sync_channel(1);
        tx.send(Err("broken".into())).unwrap();
        p.loading = Some(("b".into(), rx));
        assert!(p.poll().is_empty() && p.is_loading());
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(p.poll().len(), 1, "loads once it's quiet");
        assert!(!p.is_fading());

        // Set to 0, or paused: nothing to fade.
        for (secs, paused) in [(0.0, false), (3.0, true)] {
            let (s, _out) = sink();
            if paused {
                s.pause();
            }
            p.sink = Some(s);
            p.fade_out(secs);
            assert!(!p.is_fading());
        }
        assert_eq!((fade_level(0.0, 3.0), fade_level(3.0, 3.0)), (1.0, 0.0));
    }

    #[test]
    fn loads_cdg_with_audio() {
        let d = TempDir::new("pl-cdg");
        let cdg = d.file("A - B.cdg", &tiny_cdg());
        let mp3 = d.0.join("A - B.mp3");
        std::fs::copy(fixture("tone-440hz-1s.mp3"), &mp3).unwrap();
        let m = load_media(
            &SongFiles {
                cdg: Some(cdg),
                audio: Some(mp3),
                ..Default::default()
            },
            720,
        )
        .unwrap();
        assert!((m.duration() - 1.0).abs() < 0.1, "{}", m.duration());
        let MediaVisual::Cdg(mut pb) = m.visual else {
            panic!("not cdg")
        };
        pb.seek(0.5);
        assert_eq!(&pb.rgba()[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn the_screen_delay_holds_the_picture_back() {
        let paused = Clock {
            at: Some(Instant::now()),
            pos: 10.0,
            speed: 1.0,
            playing: false,
            duration: 60.0,
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.05, "{a} isn't about {b}");
        near(paused.heard(0.0), 10.0);
        // The same distance behind while paused as while playing.
        near(paused.heard(0.2), 9.8);
        let playing = Clock {
            playing: true,
            ..paused
        };
        near(playing.heard(0.2), 9.8);
        // The speakers are late in real time: at half speed that's half as
        // much of the song.
        let slow = Clock {
            speed: 0.5,
            ..paused
        };
        near(slow.heard(0.2), 9.9);
        // The first moments of a song: not before its start.
        let start = Clock { pos: 0.1, ..paused };
        assert_eq!(start.heard(0.5), 0.0);
    }

    /// Through the feed the singer screen draws from: a red screen that
    /// turns up 1 s in isn't shown until the delay has passed too.
    #[test]
    fn the_feed_shows_the_delayed_picture() {
        let mut w = crate::cdg::CdgWriter::new();
        let mut low = [crate::cdg::CdgColor::new(0, 0, 0); 8];
        low[1] = crate::cdg::CdgColor::new(15, 0, 0);
        w.load_color_table(&low, false);
        w.memory_preset(0);
        w.pad_until(1.0);
        w.memory_preset(1);
        w.pad_until(3.0);
        let mut p = Player::default();
        {
            let mut f = p.feed.state();
            f.visual = Some(LiveVisual::Cdg {
                playback: Box::new(CdgPlayback::new(w.into_bytes())),
                shown: usize::MAX,
            });
            f.clock = Clock {
                at: Some(Instant::now()),
                pos: 1.2,
                speed: 1.0,
                playing: false,
                duration: 3.0,
            };
        }
        let red = |p: &Player| p.feed().frame().expect("a new picture").rgba[0] == 255;
        assert!(red(&p), "no delay");
        p.set_screen_delay(400);
        assert!(!red(&p), "0.4 s behind: not there yet");
        p.set_screen_delay(0);
        assert!(red(&p), "and back");
        // It's the operator's setting: stopping a song doesn't reset it.
        p.set_screen_delay(400);
        p.stop();
        assert_eq!(p.feed.state().delay, 0.4);
    }

    /// A WAV of a 440 Hz tone, `secs` long.
    fn tone_wav(secs: f64) -> Vec<u8> {
        let rate = 44_100u32;
        let n = (rate as f64 * secs) as usize;
        let mut w = Vec::new();
        let data = (n * 2) as u32;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2).to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data.to_le_bytes());
        for i in 0..n {
            let v = (2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate as f64).sin();
            w.extend_from_slice(&((v * 8000.0) as i16).to_le_bytes());
        }
        w
    }

    #[test]
    fn plays_in_the_singers_key_and_changes_tempo_mid_song() {
        let Some(_sound) = crate::test_support::sound_output_lock() else {
            return;
        };
        let d = TempDir::new("pl-key");
        let cdg = d.file("A - B.cdg", &tiny_cdg());
        let wav = d.file("A - B.wav", &tone_wav(6.0));
        let files = SongFiles {
            cdg: Some(cdg.clone()),
            audio: Some(wav),
            ..Default::default()
        };
        let mut p = Player::default();
        if p.open_output().is_err() {
            eprintln!("no sound output here - skipped");
            return;
        }
        p.set_volume(0.0);
        let up = Adjust { key: 2, tempo: 100 };
        p.set_adjust(up);
        p.play(cdg.clone(), &files);
        let wait = |p: &mut Player, what: &str, ok: &dyn Fn(&Player) -> bool| {
            let t = std::time::Instant::now();
            while !ok(p) {
                for e in p.poll() {
                    if let PlayerEvent::Failed(_, e) = e {
                        panic!("{e}");
                    }
                }
                assert!(t.elapsed() < Duration::from_secs(30), "timed out: {what}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        // Loads, then waits for the new key before it starts.
        wait(&mut p, "song loaded", &|p| p.song.is_some());
        wait(&mut p, "key applied", &|p| p.sink.is_some());
        assert_eq!(p.applied, up);
        assert!(!p.is_loading());
        let shifted = p.playing_audio.as_ref().unwrap().len();
        assert_eq!(shifted, p.media_audio.as_ref().unwrap().0.len());
        // A second in, slower: carries on from the same point in the song.
        std::thread::sleep(Duration::from_millis(1000));
        let slower = Adjust { key: 2, tempo: 80 };
        let before = p.position();
        let asked = std::time::Instant::now();
        p.set_adjust(slower);
        assert!(p.is_shifting());
        wait(&mut p, "tempo applied", &|p| p.applied == slower);
        // The song kept playing while the change was worked out (how long
        // that takes depends on the computer), then carried on from there,
        // not from the start: at most that long later, in song time.
        let at = p.position();
        let most = before + asked.elapsed().as_secs_f64() + 0.3;
        assert!(
            at > before - 0.1 && at < most,
            "position after the change: {at} (was {before}, at most {most})"
        );
        assert!(p.playing_audio.as_ref().unwrap().len() > shifted * 5 / 4 - 10);
        // Seeking is in song time too.
        p.seek(4.0);
        std::thread::sleep(Duration::from_millis(100));
        let at = p.position();
        assert!((3.9..4.3).contains(&at), "after seeking: {at}");
        // Asking for what is already playing needs no work.
        p.set_adjust(slower);
        assert!(!p.is_shifting());
        p.stop();
        assert_eq!(p.adjust(), slower, "kept for the next song until changed");
    }

    #[test]
    fn plays_a_project_as_its_export_would() {
        let d = TempDir::new("pl-project");
        let mp3 = d.0.join("Band - Song.mp3");
        std::fs::copy(fixture("tone-440hz-1s.mp3"), &mp3).unwrap();
        let c = serde_json::json!({ "r": 200, "g": 200, "b": 200 });
        let mut line = crate::lyrics::LyricLine::new("right away");
        line.start = Some(0.3);
        line.sing_end_override = Some(0.9);
        let project = serde_json::json!({
            "version": 1,
            "audio_path": mp3,
            "lyrics_raw": "right away",
            "lines": [line],
            "title": "Song",
            "artist": "Band",
            "colors": {
                "background": c, "male_unsung": c, "male_highlight": c,
                "female_unsung": c, "female_highlight": c, "duet_unsung": c,
                "duet_highlight": c, "preview": c, "title": c, "artist": c,
                "screaming_unsung": c, "screaming_highlight": c
            },
            "video_resolution": "Hd1080",
            "lead_in": { "mode": "Auto", "secs": 5.0 },
        });
        let path = d.file(
            "Band - Song.abyzl",
            serde_json::to_string(&project).unwrap().as_bytes(),
        );
        let m = load_media(
            &SongFiles {
                project: Some(path),
                ..Default::default()
            },
            720,
        )
        .unwrap();
        // The 1 s song with the export's 5 s lead-in before it.
        assert!((m.duration() - 6.0).abs() < 0.1, "{}", m.duration());
        let quiet = (5.0 * m.rate as f64) as usize * m.channels as usize - 100;
        assert!(m.audio[..quiet].iter().all(|&s| s == 0));
        assert!(matches!(m.visual, MediaVisual::Cdg(_)));
    }

    /// A playlist among the library's files (or named as a project's audio)
    /// must not make ffmpeg fetch anything from the network.
    #[test]
    fn ffmpeg_reads_library_files_from_disk_only() {
        use std::net::TcpListener;
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let d = TempDir::new("pl-playlist");
        let list = d.file(
            "song.m3u8",
            format!(
                "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nhttp://127.0.0.1:{port}/a.ts\n#EXT-X-ENDLIST\n"
            )
            .as_bytes(),
        );
        if crate::ffmpeg_path::command().is_err() {
            eprintln!("ffmpeg not available here - skipped");
            return;
        }
        assert!(decode_with_ffmpeg(&list).is_err());
        let _ = VideoStream::spawn(&list, 0.0, 144).map(|mut v| {
            let t = std::time::Instant::now();
            while t.elapsed() < Duration::from_secs(2) && v.error().is_none() {
                let _ = v.frame_at(0.0);
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        assert!(
            listener.accept().is_err(),
            "ffmpeg connected to the network"
        );
        assert_eq!(LOCAL_FILES_ONLY, ["-protocol_whitelist", "file"]);
    }

    #[test]
    fn the_lead_in_is_silence_before_the_audio() {
        let mut pcm = vec![7i16; 10];
        pad_start(&mut pcm, 2, 44_100, 5.0);
        assert_eq!(pcm.len(), 10 + 5 * 44_100 * 2);
        assert!(pcm[..5 * 44_100 * 2].iter().all(|&s| s == 0));
        assert_eq!(&pcm[5 * 44_100 * 2..], &[7; 10]);
        // To the millisecond, as the export asks ffmpeg for it.
        let mut pcm = Vec::new();
        pad_start(&mut pcm, 1, 48_000, 0.0004);
        assert!(pcm.is_empty());
        pad_start(&mut pcm, 1, 48_000, 1.2346);
        assert_eq!(pcm.len(), 48_000 * 1235 / 1000);
    }

    #[test]
    fn loads_mp3g_zips() {
        let d = TempDir::new("pl-zip");
        let mp3 = std::fs::read(fixture("tone-440hz-1s.mp3")).unwrap();
        let zip = d.0.join("A - B.zip");
        crate::zipfile::write_zip(
            &zip,
            &[
                ("A - B.cdg", &tiny_cdg()[..]),
                ("A - B.mp3", &mp3[..]),
                ("readme.txt", b"hi"),
            ],
        )
        .unwrap();
        let m = load_media(
            &SongFiles {
                zip: Some(zip),
                ..Default::default()
            },
            720,
        )
        .unwrap();
        assert!((m.duration() - 1.0).abs() < 0.1);
        assert!(matches!(m.visual, MediaVisual::Cdg(_)));
    }

    #[test]
    fn video_audio_comes_from_the_audio_track() {
        // Audio decoding only; the picture needs ffmpeg, which may be
        // missing on a test machine - that's a message, not a failure.
        let m = load_media(
            &SongFiles {
                video: Some(fixture("tone-with-video-track.mp4")),
                ..Default::default()
            },
            144,
        )
        .unwrap();
        assert!((m.duration() - 1.0).abs() < 0.1);
        assert!(matches!(m.visual, MediaVisual::Video(..)));
    }

    #[test]
    fn video_frames_come_out_at_the_audio_time() {
        let Ok(mut s) = VideoStream::spawn(&fixture("tone-with-video-track.mp4"), 0.0, 144) else {
            eprintln!("ffmpeg not available here - skipped");
            return;
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut got = None;
        while got.is_none() && std::time::Instant::now() < deadline {
            got = s.frame_at(0.5);
            std::thread::sleep(Duration::from_millis(10));
        }
        let Some(f) = got else {
            eprintln!("ffmpeg here can't decode this video - skipped");
            return;
        };
        assert_eq!(f.len(), 256 * 144 * 4);
        // Catch up to 0.5 s (the queue is only a few frames deep, so the
        // frames due arrive over several calls)...
        let until = std::time::Instant::now() + Duration::from_millis(500);
        while std::time::Instant::now() < until {
            s.frame_at(0.5);
            std::thread::sleep(Duration::from_millis(5));
        }
        // ...then nothing new until the next frame is due, and it is then.
        assert!(s.frame_at(0.5).is_none());
        let next = 0.5 + 1.0 / VIDEO_FPS + 0.001;
        let until = std::time::Instant::now() + Duration::from_secs(5);
        let mut got = None;
        while got.is_none() && std::time::Instant::now() < until {
            got = s.frame_at(next);
        }
        assert!(got.is_some());
    }

    #[test]
    fn music_tracks_load_off_the_ui_thread() {
        let Some(_sound) = crate::test_support::sound_output_lock() else {
            return;
        };
        let mut p = Player::default();
        p.music_play(fixture("tone-440hz-1s.mp3"), 0.0, 0.0);
        assert!(p.music_active() && p.music_title().is_none());
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let mut err = None;
        while p.music_title().is_none() && p.music_active() && std::time::Instant::now() < until {
            err = p.music_poll().or(err);
            std::thread::sleep(Duration::from_millis(10));
        }
        // No sound device on a test machine is fine: it's reported, not a
        // crash. With one, the track is playing.
        match err {
            Some(e) => assert!(e.contains("No sound output"), "{e}"),
            None => assert!(p.music_title().is_some()),
        }
        p.music_play(PathBuf::from("/nope/missing.mp3"), 0.0, 0.0);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let mut err = None;
        while err.is_none() && std::time::Instant::now() < until {
            err = p.music_poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(err.unwrap().contains("missing.mp3"));
        assert!(!p.music_active());
    }

    #[test]
    fn video_errors_read_well() {
        assert!(video_error(
            "[av1 @ 0x1] Your platform doesn't support hardware accelerated AV1 decoding.\n"
        )
        .contains("AV1"));
        assert!(video_error("").contains("still plays"));
        assert!(video_error("x\nmoov atom not found\n").contains("moov atom not found"));
    }

    #[test]
    fn helpful_errors() {
        let d = TempDir::new("pl-err");
        let cdg = d.file("x.cdg", &tiny_cdg());
        let e = load_media(
            &SongFiles {
                cdg: Some(cdg),
                ..Default::default()
            },
            720,
        )
        .err()
        .unwrap();
        assert!(e.contains("no audio"), "{e}");
        let z = d.file("bad.zip", b"not a zip");
        assert!(load_media(
            &SongFiles {
                zip: Some(z),
                ..Default::default()
            },
            720
        )
        .is_err());
    }
}
