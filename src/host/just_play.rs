//! **▶ Just play**: a simple karaoke player, with no Host mode setup.
//!
//! Drop karaoke files on it (MP3+G zips, a `.cdg` with its audio beside
//! it, videos, or a folder of them), or pick them with **Add songs…**, and
//! they play one after another on the singer screen. There's no library
//! scan, no singers, no rotation and no phones: it's for playing songs at
//! home. Host mode's player and singer screen window do the playing and
//! the drawing; this keeps the list and the buttons.
//!
//! The playlist, the volume and "play the next one by itself" are kept in
//! `just-play.json`, beside Host mode's files. The sound output, the
//! screen delay and volume leveling are Host mode's (Host settings), as
//! it's the same computer, speakers and TV.

use super::keyshift::{Adjust, MAX_KEY, MAX_TEMPO, MIN_TEMPO, TEMPO_STEP};
use super::library::{self, SongFiles, AUDIO_EXTS, VIDEO_EXTS};
use super::night::fmt_time;
use super::player::{Player, PlayerEvent};
use super::screen_window::{OwnedLook, ScreenShare, ScreenView};
use super::settings::PlayerPrefs;
use egui::{Color32, RichText};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "just-play.json";
const SCREEN_ID: &str = "just_play_screen";
/// The longest wait between songs offered, in seconds.
pub const MAX_GAP_SECS: u32 = 60;
/// Seconds into a song after which ⏮ starts it again instead of going
/// back one.
const RESTART_AFTER: f64 = 3.0;

/// One song in the playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Shown in the list: the file's name without its extension.
    pub name: String,
    pub files: SongFiles,
}

impl Item {
    /// The file that stands for the song (saved in the playlist).
    fn path(&self) -> PathBuf {
        self.files
            .primary()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }
}

fn lower_ext(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| p.display().to_string())
}

/// A file beside `path` with the same name (any case) and one of `exts`.
fn sibling(path: &Path, exts: &[&str]) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().to_lowercase();
    let dir = path.parent()?;
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p != path && p.is_file())
        .filter(|p| {
            p.file_stem()
                .is_some_and(|s| s.to_string_lossy().to_lowercase() == stem)
                && exts.contains(&lower_ext(p).as_str())
        })
        .collect();
    // The first in `exts`' order (mp3 before ogg...), whatever the folder's.
    found.sort_by_key(|p| exts.iter().position(|e| *e == lower_ext(p)));
    found.into_iter().next()
}

/// The song a file belongs to: a zip or a video by itself, a `.cdg` with
/// the audio of the same name beside it (dropping either one finds the
/// other), an Abyssal project, or timed lyrics with their audio. `Err`
/// says why it can't be played, for "… can't be played: <why>".
pub fn song_for(path: &Path) -> Result<Item, String> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = lower_ext(path);
    let mut files = SongFiles::default();
    if !path.is_file() {
        return Err("it isn't there any more".into());
    }
    if ext == "zip" {
        match library::classify_zip(path) {
            Ok(true) => files.zip = Some(path.to_path_buf()),
            Ok(false) => {
                return Err("it's a zip with no karaoke song (.cdg and audio) in it".into())
            }
            Err(e) => return Err(format!("the zip couldn't be read ({e})")),
        }
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        files.video = Some(path.to_path_buf());
    } else if ext == "cdg" {
        files.audio = Some(
            sibling(path, AUDIO_EXTS)
                .ok_or("there's no audio file of the same name beside it (an .mp3 for the .cdg)")?,
        );
        files.cdg = Some(path.to_path_buf());
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        files.audio = Some(path.to_path_buf());
        if let Some(cdg) = sibling(path, &["cdg"]) {
            files.cdg = Some(cdg);
        } else if let Some(l) = sibling(path, &["lrc", "txt"])
            .filter(|l| lower_ext(l) == "lrc" || library::is_ultrastar(l))
        {
            files.lyrics = Some(l);
        } else {
            return Err("it's only the music: there's no .cdg of the same name beside it".into());
        }
    } else if ext == crate::project::FILE_EXTENSION {
        files.project = Some(path.to_path_buf());
    } else if ext == "lrc" || (ext == "txt" && library::is_ultrastar(path)) {
        files.audio = Some(
            sibling(path, AUDIO_EXTS).ok_or("there's no audio file of the same name beside it")?,
        );
        files.lyrics = Some(path.to_path_buf());
    } else {
        return Err("it isn't a karaoke file (a zip, a .cdg, or a video)".into());
    }
    Ok(Item { name, files })
}

/// A playlist file (`.m3u`, `.m3u8`): one song's file per line, with the
/// song's name before it, so other players show it too.
pub fn m3u_text(items: &[Item]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for i in items {
        out.push_str(&format!("#EXTINF:-1,{}\n{}\n", i.name, i.path().display()));
    }
    out
}

/// The files a playlist lists: lines that aren't `#` notes. Other players
/// write paths beside the playlist (relative) or as `file://` links.
pub fn m3u_paths(text: &str, folder: &Path) -> Vec<PathBuf> {
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}'))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let p = match l.strip_prefix("file://") {
                Some(url) => PathBuf::from(percent_decode(url)?),
                // Web links (internet radio) aren't karaoke songs.
                None if l.contains("://") => return None,
                None => PathBuf::from(l.replace('\\', std::path::MAIN_SEPARATOR_STR)),
            };
            Some(if p.is_absolute() { p } else { folder.join(p) })
        })
        .collect()
}

/// `%20` and friends; `None` if it isn't valid text.
fn percent_decode(s: &str) -> Option<String> {
    // Windows' file:///C:/…: no slash before the drive.
    let s = match s.strip_prefix('/') {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => s,
    };
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn is_playlist(p: &Path) -> bool {
    matches!(lower_ext(p).as_str(), "m3u" | "m3u8")
}

/// The songs in what was dropped or picked: files, folders (their songs,
/// not their subfolders'), and playlists (`.m3u`). A `.cdg` and its `.mp3`
/// dropped together are one song. Also returns what couldn't be added, and
/// why.
pub fn songs_from(paths: &[PathBuf]) -> (Vec<Item>, Vec<String>) {
    let mut songs: Vec<Item> = Vec::new();
    let mut skipped = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |item: Item, songs: &mut Vec<Item>| {
        let p = item.path();
        let key = (
            p.parent().map(Path::to_path_buf),
            p.file_stem().map(|s| s.to_string_lossy().to_lowercase()),
        );
        if seen.insert(key) {
            songs.push(item);
        }
    };
    // A playlist's songs take its place.
    let mut expanded = Vec::new();
    for path in paths {
        if is_playlist(path) {
            match std::fs::read(path) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let folder = path.parent().unwrap_or(Path::new("."));
                    let listed = m3u_paths(&text, folder);
                    if listed.is_empty() {
                        skipped.push(format!("\"{}\" lists no songs", file_name(path)));
                    }
                    expanded.extend(listed);
                }
                Err(e) => skipped.push(format!("\"{}\" couldn't be read ({e})", file_name(path))),
            }
        } else {
            expanded.push(path.clone());
        }
    }
    for path in &expanded {
        if path.is_dir() {
            let scan = library::scan_folder(path);
            if scan.songs.is_empty() {
                skipped.push(format!(
                    "\"{}\" has no karaoke songs in it",
                    file_name(path)
                ));
            }
            for s in scan.songs {
                push(
                    Item {
                        name: s.stem,
                        files: s.files,
                    },
                    &mut songs,
                );
            }
            continue;
        }
        match song_for(path) {
            Ok(item) => push(item, &mut songs),
            Err(why) => skipped.push(format!("\"{}\" can't be played: {why}", file_name(path))),
        }
    }
    (songs, skipped)
}

/// The playlist, and where in it things are. Pure, so it's tested alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playlist {
    pub items: Vec<Item>,
    /// The song playing or paused.
    pub playing: Option<usize>,
    /// The song ▶ Play starts (the one picked in the list): the next one
    /// after a song, the same one after ⏹ Stop.
    pub cursor: usize,
}

impl Playlist {
    /// Adds songs at the end; returns the first one's place.
    pub fn add(&mut self, items: Vec<Item>) -> usize {
        let first = self.items.len();
        let was_done = self.playing.is_none() && self.cursor >= self.items.len();
        self.items.extend(items);
        if was_done {
            // The list had played to the end (or was empty): the new songs
            // are next.
            self.cursor = first;
        }
        first
    }

    /// Takes a song out. Returns true if it was the one playing.
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.items.len() {
            return false;
        }
        self.items.remove(i);
        let was_playing = self.playing == Some(i);
        self.playing = match self.playing {
            Some(p) if p == i => None,
            Some(p) if p > i => Some(p - 1),
            p => p,
        };
        if self.cursor > i {
            self.cursor -= 1;
        }
        was_playing
    }

    /// Moves a song from `from` to `to` (its place after the move).
    pub fn move_item(&mut self, from: usize, to: usize) {
        let n = self.items.len();
        if from >= n || from == to {
            return;
        }
        let to = to.min(n - 1);
        let item = self.items.remove(from);
        self.items.insert(to, item);
        let moved = |p: usize| {
            if p == from {
                to
            } else if from < p && p <= to {
                p - 1
            } else if to <= p && p < from {
                p + 1
            } else {
                p
            }
        };
        self.playing = self.playing.map(moved);
        if self.cursor < n {
            self.cursor = moved(self.cursor);
        }
    }

    pub fn clear(&mut self) {
        *self = Playlist::default();
    }

    /// The song after the one playing (or after the cursor's, if none is).
    pub fn next(&self) -> Option<usize> {
        let after = match self.playing {
            Some(p) => p + 1,
            None => self.cursor,
        };
        (after < self.items.len()).then_some(after)
    }

    /// The song before the one playing.
    pub fn previous(&self) -> Option<usize> {
        let at = self.playing.unwrap_or(self.cursor);
        at.checked_sub(1).filter(|&p| p < self.items.len())
    }

    /// What ▶ Play starts when nothing is playing.
    pub fn to_play(&self) -> Option<usize> {
        (self.cursor < self.items.len()).then_some(self.cursor)
    }

    /// A song started.
    pub fn started(&mut self, i: usize) {
        self.playing = Some(i);
        self.cursor = i;
    }

    /// The song playing ended (or was stopped: `stopped`, and then ▶ Play
    /// starts it again).
    pub fn ended(&mut self, stopped: bool) {
        if let Some(p) = self.playing.take() {
            self.cursor = if stopped { p } else { p + 1 };
        }
    }
}

/// What's kept in `just-play.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    songs: Vec<PathBuf>,
    #[serde(default = "full")]
    volume: f32,
    /// Play the next song by itself when one ends.
    #[serde(default = "yes")]
    play_on: bool,
    /// Seconds between songs (with `play_on`).
    #[serde(default)]
    gap_secs: u32,
    /// Where the screen's window was last.
    #[serde(default)]
    screen_pos: Option<[f32; 2]>,
    /// Double-clicking karaoke files plays them here (`file_types.rs`):
    /// None until asked.
    #[serde(default)]
    file_types: Option<bool>,
    /// The program that was set up for that, to set it up again if it
    /// moves (a new AppImage).
    #[serde(default)]
    file_types_program: Option<PathBuf>,
}

fn full() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            songs: Vec::new(),
            volume: 1.0,
            play_on: true,
            gap_secs: 0,
            screen_pos: None,
            file_types: None,
            file_types_program: None,
        }
    }
}

fn load(dir: Option<&Path>) -> Saved {
    dir.and_then(|d| std::fs::read(d.join(FILE)).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(dir: Option<&Path>, s: &Saved) {
    let Some(dir) = dir else { return };
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join(FILE);
    let tmp = path.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_vec_pretty(s) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// A computer mouse, its left button pressed, white on clear (tinted where
/// it's drawn). Drawn once at 3x for a sharp 10x14 point icon.
pub fn mouse_icon(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("just_play_mouse_icon");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let img = egui::ColorImage::from_rgba_unmultiplied([30, 42], &mouse_pixels(30, 42));
    let t = ctx.load_texture("just_play_mouse", img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// The mouse's pixels (RGBA), `w` by `h`.
fn mouse_pixels(w: usize, h: usize) -> Vec<u8> {
    let (wf, hf) = (w as f32, h as f32);
    let stroke = wf * 0.09;
    // The body: a rounded rectangle (signed distance: negative inside).
    let (cx, half_w) = (wf / 2.0, wf / 2.0 - stroke);
    let (top, bottom) = (stroke, hf - stroke);
    let (cy, half_h) = ((top + bottom) / 2.0, (bottom - top) / 2.0);
    let r = half_w * 0.9;
    let body = |x: f32, y: f32| {
        let qx = (x - cx).abs() - (half_w - r);
        let qy = (y - cy).abs() - (half_h - r);
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        outside + qx.max(qy).min(0.0) - r
    };
    let split = top + (bottom - top) * 0.42;
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = body(fx, fy);
            let edge = (stroke / 2.0 - (d + stroke / 2.0).abs()).clamp(-0.5, 0.5) + 0.5;
            let inside = (-d).clamp(0.0, 1.0);
            // The line between the buttons, and down the middle above it.
            let line =
                ((stroke / 2.0 - (fy - split).abs()).clamp(-0.5, 0.5) + 0.5).max(if fy < split {
                    (stroke / 2.0 - (fx - cx).abs()).clamp(-0.5, 0.5) + 0.5
                } else {
                    0.0
                }) * inside;
            // The left button, filled: it's being clicked.
            let pressed = if fy < split && fx < cx { inside } else { 0.0 };
            let a = edge.max(line).max(pressed);
            let i = (y * w + x) * 4;
            px[i..i + 3].copy_from_slice(&[255, 255, 255]);
            px[i + 3] = (a * 255.0).round() as u8;
        }
    }
    px
}

/// What the player screen asks the rest of the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// Back to making karaoke files.
    Editor,
}

pub struct JustPlay {
    data_dir: Option<PathBuf>,
    pub list: Playlist,
    saved: Saved,
    player: Player,
    screen: ScreenShare,
    screen_open: bool,
    fullscreen: bool,
    fullscreen_set: Option<Instant>,
    screen_opened_at: Option<Option<[f32; 2]>>,
    /// The song loading or playing, by its file.
    playing_id: Option<PathBuf>,
    /// Waiting between songs: the next one starts then.
    gap: Option<(Instant, usize)>,
    /// While the mouse is down on the seek bar: where it is.
    scrub: Option<f64>,
    /// A line under the buttons (and whether it's a warning).
    message: Option<(String, bool)>,
    /// Host mode's song is playing: ours waits (see `HostState::logic`).
    blocked: bool,
    dirty: bool,
    keys: super::shortcuts::Shortcuts,
}

impl JustPlay {
    /// Loads the last playlist. `prefs`: Host mode's sound settings.
    pub fn new(data_dir: Option<PathBuf>, prefs: &PlayerPrefs) -> JustPlay {
        let saved = load(data_dir.as_deref());
        let mut list = Playlist::default();
        let mut gone = 0;
        for p in &saved.songs {
            match song_for(p) {
                Ok(item) => list.items.push(item),
                Err(_) => gone += 1,
            }
        }
        let mut player = Player::default();
        let screen = ScreenShare::new(player.feed());
        player.set_volume(saved.volume.clamp(0.0, 1.5));
        let mut jp = JustPlay {
            data_dir,
            list,
            saved,
            player,
            screen,
            screen_open: false,
            fullscreen: false,
            fullscreen_set: None,
            screen_opened_at: None,
            playing_id: None,
            gap: None,
            scrub: None,
            message: None,
            blocked: false,
            dirty: gone > 0,
            keys: Default::default(),
        };
        jp.use_prefs(prefs);
        if gone > 0 {
            jp.warn(format!(
                "{gone} song{} from last time {} gone (moved or deleted), so {} not in the list.",
                if gone == 1 { "" } else { "s" },
                if gone == 1 { "is" } else { "are" },
                if gone == 1 { "it's" } else { "they're" },
            ));
        }
        jp
    }

    /// Sets double-clicking up again if the program has moved since (a new
    /// AppImage in another place). Slow on Windows (`reg.exe`): call off the
    /// main thread.
    #[cfg_attr(test, allow(dead_code))]
    pub fn refresh_file_types(data_dir: Option<PathBuf>) {
        let mut saved = load(data_dir.as_deref());
        let now = super::file_types::program();
        if saved.file_types == Some(true)
            && now.is_some()
            && saved.file_types_program != now
            && super::file_types::set(true).is_ok()
        {
            saved.file_types_program = now;
            save(data_dir.as_deref(), &saved);
        }
    }

    /// Host settings' sound output, screen delay, leveling, mono and the
    /// songs' tone.
    pub fn use_prefs(&mut self, prefs: &PlayerPrefs) {
        self.player.prefer_device(prefs.device.clone());
        self.player.set_screen_delay(prefs.screen_delay());
        self.player.set_leveling(prefs.level_songs);
        self.player.set_softening(prefs.soften_peaks);
        self.player.set_mono(prefs.mono);
        self.player.set_tone(prefs.tone);
        self.player.set_video_height(prefs.video_height as usize);
        if self.saved.screen_pos.is_none() {
            self.saved.screen_pos = prefs.screen_pos;
        }
    }

    fn warn(&mut self, msg: String) {
        self.message = Some((msg, true));
    }

    fn note(&mut self, msg: String) {
        self.message = Some((msg, false));
    }

    /// A song is loading, playing or paused.
    pub fn is_on(&self) -> bool {
        self.playing_id.is_some()
    }

    /// Adds songs (dropped, picked, or opened with the app). With `play`,
    /// the first one starts if nothing is playing.
    pub fn add(&mut self, paths: &[PathBuf], play: bool) {
        let (songs, skipped) = songs_from(paths);
        let n = songs.len();
        if n > 0 {
            let first = self.list.add(songs);
            self.dirty = true;
            if play && !self.is_on() && self.gap.is_none() {
                self.play(first);
            }
        }
        match (n, skipped.len()) {
            (_, 0) if n > 0 => {
                self.note(format!("Added {n} song{}.", if n == 1 { "" } else { "s" }))
            }
            (0, 1) => self.warn(format!("{}.", skipped[0])),
            (_, k) if k > 0 => {
                let mut msg = format!(
                    "Added {n} song{}. {k} couldn't be added: {}",
                    if n == 1 { "" } else { "s" },
                    skipped[0]
                );
                if k > 1 {
                    msg.push_str(&format!(", and {} more", k - 1));
                }
                msg.push('.');
                self.warn(msg);
            }
            _ => {}
        }
    }

    /// Plays the song at `i`, from the start.
    pub fn play(&mut self, i: usize) {
        let Some(item) = self.list.items.get(i) else {
            return;
        };
        if self.blocked {
            self.warn("Host mode is playing a song. Stop it there first.".into());
            return;
        }
        self.gap = None;
        let id = item.path();
        let files = item.files.clone();
        self.player.set_adjust(Adjust::default());
        self.player.play(id.clone(), &files);
        self.playing_id = Some(id);
        self.list.started(i);
        self.screen.state().tex = None;
        self.message = None;
    }

    pub fn toggle_pause(&mut self) {
        if !self.is_on() {
            if let Some(i) = self.list.to_play() {
                self.play(i);
            }
        } else if self.player.is_paused() {
            self.player.resume();
        } else {
            self.player.pause();
        }
    }

    pub fn stop(&mut self) {
        self.gap = None;
        if self.is_on() {
            self.player.stop();
            self.playing_id = None;
            self.list.ended(true);
        }
    }

    pub fn next(&mut self) {
        match self.list.next() {
            Some(i) => self.play(i),
            None => self.stop(),
        }
    }

    pub fn previous(&mut self) {
        if self.is_on() && self.player.position() > RESTART_AFTER {
            self.player.seek(0.0);
        } else if let Some(i) = self.list.previous() {
            self.play(i);
        } else if self.is_on() {
            self.player.seek(0.0);
        }
    }

    pub fn remove(&mut self, i: usize) {
        if self.list.remove(i) {
            self.player.stop();
            self.playing_id = None;
        }
        if self.gap.is_some_and(|(_, g)| g == i) {
            self.gap = None;
        }
        self.dirty = true;
    }

    /// Host mode's song started or ended: ours pauses (it never plays over
    /// a karaoke night).
    pub fn set_blocked(&mut self, blocked: bool) {
        if blocked && !self.blocked && self.is_on() && !self.player.is_paused() {
            self.player.pause();
            self.note("Paused: Host mode started a song.".into());
        }
        if blocked {
            self.gap = None;
        }
        self.blocked = blocked;
    }

    /// Plays, moves on and saves. Call every frame, shown or not.
    pub fn logic(&mut self, ctx: &egui::Context) {
        for ev in self.player.poll() {
            match ev {
                PlayerEvent::Started(_) => self.screen.state().tex = None,
                PlayerEvent::Failed(id, e) => {
                    if self.playing_id.as_ref() == Some(&id) {
                        let name = self
                            .list
                            .playing
                            .and_then(|i| self.list.items.get(i))
                            .map(|s| s.name.clone())
                            .unwrap_or_default();
                        self.playing_id = None;
                        self.list.ended(false);
                        self.warn(format!("Couldn't play \"{name}\": {e}"));
                    }
                }
                PlayerEvent::Ended(id) => {
                    if self.playing_id.as_ref() == Some(&id) {
                        self.playing_id = None;
                        self.list.ended(false);
                        if self.saved.play_on {
                            if let Some(i) = self.list.to_play() {
                                let wait = Duration::from_secs(self.saved.gap_secs.into());
                                self.gap = Some((Instant::now() + wait, i));
                            }
                        }
                    }
                }
            }
        }
        if let Some((at, i)) = self.gap {
            let left = at.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.play(i);
            } else {
                ctx.request_repaint_after(left.min(Duration::from_millis(250)));
            }
        }
        if self.player.is_fading() || self.player.is_loading() {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        self.update_screen(ctx);
        if self.dirty {
            self.dirty = false;
            self.saved.songs = self.list.items.iter().map(Item::path).collect();
            save(self.data_dir.as_deref(), &self.saved);
        }
    }

    /// What the screen shows: the song, or the next one's name.
    fn screen_view(&self) -> (ScreenView, String) {
        if self.is_on() {
            let view = ScreenView::Picture {
                error: self.player.picture_error(),
                singing: None,
                next: None,
                intro: false,
            };
            return (view, String::new());
        }
        let next = self
            .gap
            .map(|(_, i)| i)
            .or(self.list.to_play())
            .and_then(|i| self.list.items.get(i));
        let title = next
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Karaoke".into());
        (
            ScreenView::Idle {
                next: Vec::new(),
                music: None,
            },
            title,
        )
    }

    fn update_screen(&mut self, ctx: &egui::Context) {
        let (view, title) = self.screen_view();
        let look = OwnedLook {
            title,
            brightness_pct: 100,
            fill: true,
            ..Default::default()
        };
        let events = {
            let mut st = self.screen.state();
            st.pump(ctx);
            let changed = st.view != view || st.look != look;
            st.view = view;
            st.look = look;
            st.chrome.fullscreen = self.fullscreen;
            if changed && self.screen_open {
                ctx.request_repaint_of(egui::ViewportId::from_hash_of(SCREEN_ID));
            }
            std::mem::take(&mut st.chrome.events)
        };
        if !self.screen_open {
            return;
        }
        if let Some(p) = events.moved_to {
            if self.saved.screen_pos != Some(p) {
                self.saved.screen_pos = Some(p);
            }
        }
        let full = super::night::really_full(self.fullscreen, self.fullscreen_set, events.is_full);
        if full != self.fullscreen {
            self.fullscreen = full;
            self.screen.state().chrome.fullscreen = full;
        }
        if events.close {
            self.screen_open = false;
            self.fullscreen = false;
            self.screen_opened_at = None;
            self.screen.state().chrome.fullscreen = false;
            self.dirty = true; // where it was
        } else if events.toggle_full {
            self.set_fullscreen(ctx, !self.fullscreen);
        } else if events.exit_full && self.fullscreen {
            self.set_fullscreen(ctx, false);
        }
        // The keys in the screen's window work as in Host mode.
        for s in events.shortcuts {
            self.shortcut(s);
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        self.fullscreen_set = Some(Instant::now());
        {
            let mut st = self.screen.state();
            st.chrome.hint_until = None;
            st.chrome.fullscreen = on;
        }
        ctx.send_viewport_cmd_to(
            egui::ViewportId::from_hash_of(SCREEN_ID),
            egui::ViewportCommand::Fullscreen(on),
        );
    }

    /// The screen's own window, while it's open. Call from `ui`.
    pub fn show_screen(&mut self, ctx: &egui::Context) {
        if !self.screen_open {
            self.screen_opened_at = None;
            return;
        }
        let id = egui::ViewportId::from_hash_of(SCREEN_ID);
        let mut builder = egui::ViewportBuilder::default()
            .with_title("Abyssal - Karaoke screen")
            .with_inner_size([960.0, 540.0])
            .with_min_inner_size([320.0, 180.0])
            .with_fullscreen(self.fullscreen);
        let start = *self.screen_opened_at.get_or_insert(self.saved.screen_pos);
        if let Some([x, y]) = start {
            builder = builder.with_position([x, y]);
        }
        let share = self.screen.clone();
        ctx.show_viewport_deferred(id, builder, move |ui, class| share.window_ui(ui, class));
    }

    /// Stops and saves now (the tests' "closing the app").
    #[cfg(test)]
    fn shut_down(&mut self) {
        self.stop();
        self.screen_open = false;
        self.dirty = true;
        self.saved.songs = self.list.items.iter().map(Item::path).collect();
        save(self.data_dir.as_deref(), &self.saved);
    }

    // ---- drawing ------------------------------------------------------------

    /// The whole player screen. `can_host`: show a 🎤 Host button.
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        host_button: impl FnOnce(&mut egui::Ui),
    ) -> Option<Leave> {
        let mut leave = None;
        let ctx = ui.ctx().clone();
        self.keys(&ctx);
        egui::Panel::top("just_play_top").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Abyssal CDG Creator");
                ui.label(RichText::new("Just play").weak());
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .button("✏ Create")
                    .on_hover_text("Back to making karaoke files. The playlist stays.")
                    .clicked()
                {
                    leave = Some(Leave::Editor);
                }
                host_button(ui);
                ui.separator();
                if ui
                    .button("➕ Add songs…")
                    .on_hover_text(
                        "MP3+G zips, a .cdg (with its .mp3 beside it) or videos. You can also \
                         drag them, or a whole folder, onto this window.",
                    )
                    .clicked()
                {
                    let picked = rfd::FileDialog::new()
                        .set_title("Add karaoke songs")
                        .add_filter(
                            "Karaoke songs",
                            &[
                                "zip",
                                "cdg",
                                "mp4",
                                "mkv",
                                "webm",
                                "avi",
                                "mov",
                                "m4v",
                                "m3u",
                                "m3u8",
                                crate::project::FILE_EXTENSION,
                            ],
                        )
                        .add_filter("All files", &["*"])
                        .pick_files();
                    if let Some(paths) = picked {
                        self.add(&paths, false);
                    }
                }
                if ui
                    .button("📁 Add a folder…")
                    .on_hover_text("Every karaoke song in a folder (not its subfolders).")
                    .clicked()
                {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        self.add(&[dir], false);
                    }
                }
                ui.separator();
                if ui
                    .button("📂 Open a list…")
                    .on_hover_text(
                        "A playlist (.m3u) saved here or by another player: its songs are \
                         added at the end.",
                    )
                    .clicked()
                {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Open a playlist")
                        .add_filter("Playlists", &["m3u", "m3u8"])
                        .pick_file()
                    {
                        self.add(&[p], false);
                    }
                }
                if ui
                    .add_enabled(
                        !self.list.items.is_empty(),
                        egui::Button::new("💾 Save the list…"),
                    )
                    .on_hover_text(
                        "Saves the list as a playlist (.m3u), to play again another day.",
                    )
                    .clicked()
                {
                    self.save_playlist();
                }
                ui.separator();
                self.file_types_menu(ui);
            });
            self.file_types_ask(ui);
            ui.add_space(4.0);
        });
        egui::Panel::top("just_play_transport").show(ui, |ui| {
            ui.add_space(6.0);
            self.transport(ui);
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| self.list_ui(ui));
        leave
    }

    fn shortcut(&mut self, s: super::shortcuts::Shortcut) {
        use super::shortcuts::{Shortcut, JUMP_SECS};
        let pos = self.player.position();
        let mut adj = self.player.adjust();
        match s {
            Shortcut::PlayPause => self.toggle_pause(),
            Shortcut::NextSinger => self.next(),
            Shortcut::Back if self.is_on() => self.player.seek((pos - JUMP_SECS).max(0.0)),
            Shortcut::Ahead if self.is_on() => self.player.seek(pos + JUMP_SECS),
            Shortcut::KeyDown if self.is_on() => {
                adj.key -= 1;
                self.player.set_adjust(adj.clamped());
            }
            Shortcut::KeyUp if self.is_on() => {
                adj.key += 1;
                self.player.set_adjust(adj.clamped());
            }
            _ => {}
        }
    }

    fn save_playlist(&mut self) {
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("Save the list")
            .add_filter("Playlist", &["m3u"])
            .set_file_name("Karaoke.m3u")
            .save_file()
        else {
            return;
        };
        if !is_playlist(&path) {
            path.set_extension("m3u");
        }
        match std::fs::write(&path, m3u_text(&self.list.items)) {
            Ok(()) => self.note(format!("Saved the list as \"{}\".", file_name(&path))),
            Err(e) => self.warn(format!("Couldn't save the list: {e}")),
        }
    }

    /// Switches double-clicking on or off, and says how it went.
    fn set_file_types(&mut self, on: bool) {
        match super::file_types::set(on) {
            Ok(()) => {
                self.saved.file_types = Some(on);
                self.saved.file_types_program = super::file_types::program().filter(|_| on);
                self.note(if on {
                    "Done: double-click a .cdg file and it plays here. Zips and videos have \
                     \"Open with Abyssal\"."
                        .into()
                } else {
                    "Done: double-clicking karaoke files no longer opens Abyssal.".into()
                });
            }
            Err(e) => self.warn(format!("That didn't work: {e}")),
        }
        self.dirty = true;
    }

    /// The question, once: may double-clicking karaoke files play them here?
    fn file_types_ask(&mut self, ui: &mut egui::Ui) {
        use super::file_types::{support, Support};
        if self.saved.file_types.is_some() || support() == Support::None {
            return;
        }
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| match support() {
                Support::Switch => {
                    ui.label(
                        "Play karaoke files with a double-click? .cdg files will open here. \
                         Zips and videos get \"Open with Abyssal\" (your usual zip and video \
                         apps stay as they are).",
                    );
                    if ui.button("Yes, do that").clicked() {
                        self.set_file_types(true);
                    }
                    if ui.button("No thanks").clicked() {
                        self.saved.file_types = Some(false);
                        self.dirty = true;
                    }
                }
                _ => {
                    ui.label(
                        "To play .cdg files with a double-click: in the Finder, right-click a \
                         .cdg file, choose Get Info, pick Abyssal CDG Creator under \"Open \
                         with\", then Change All. Zips and videos already have \"Open With\" \
                         for Abyssal.",
                    );
                    if ui.button("Got it").clicked() {
                        self.saved.file_types = Some(false);
                        self.dirty = true;
                    }
                }
            });
        });
    }

    fn file_types_menu(&mut self, ui: &mut egui::Ui) {
        use super::file_types::{support, Support};
        if support() != Support::Switch {
            return;
        }
        let on = self.saved.file_types == Some(true);
        // A drawn mouse: the fonts' 🖱 draws oddly.
        let icon = egui::Image::new(&mouse_icon(ui.ctx()))
            .fit_to_exact_size(egui::vec2(10.0, 14.0))
            .tint(ui.visuals().text_color());
        ui.menu_button((icon, "Double-click"), |ui| {
            ui.set_max_width(320.0);
            if on {
                ui.label(
                    "Double-clicking a .cdg file plays it here, and zips and videos have \
                          \"Open with Abyssal\".",
                );
                if ui.button("Stop that").clicked() {
                    self.set_file_types(false);
                    ui.close();
                }
            } else {
                ui.label(
                    "Play .cdg files here with a double-click, and give zips and videos \
                          \"Open with Abyssal\". Your usual zip and video apps stay as they are.",
                );
                if ui.button("Turn it on").clicked() {
                    self.set_file_types(true);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Whether double-clicking karaoke files plays them here.");
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        // Host mode's keys (Space, N, ← →, − +), and Delete and Enter.
        let (keys, del, enter) = ctx.input(|i| {
            (
                self.keys.pressed(&i.events, Instant::now()),
                i.key_pressed(egui::Key::Delete),
                i.key_pressed(egui::Key::Enter),
            )
        });
        for k in keys {
            self.shortcut(k);
        }
        if del && self.list.cursor < self.list.items.len() {
            self.remove(self.list.cursor);
        }
        if enter {
            if let Some(i) = self.list.to_play() {
                self.play(i);
            }
        }
    }

    fn transport(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            // What the screen shows; click to open it.
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(160.0, 90.0), egui::Sense::click());
            self.screen.state().draw(ui.ctx(), ui.painter(), rect);
            if resp
                .on_hover_text("What the karaoke screen shows. Click to open it.")
                .clicked()
            {
                self.screen_open = true;
            }
            ui.vertical(|ui| {
                self.now_line(ui);
                ui.horizontal(|ui| self.buttons(ui));
                ui.horizontal(|ui| self.sound_and_screen(ui));
                let mut clear = false;
                if let Some((msg, warn)) = &self.message {
                    ui.horizontal(|ui| {
                        if *warn {
                            ui.colored_label(Color32::from_rgb(230, 160, 60), format!("⚠ {msg}"));
                        } else {
                            ui.label(RichText::new(msg).weak());
                        }
                        clear = ui.small_button("✖").clicked();
                    });
                }
                if clear {
                    self.message = None;
                }
            });
        });
    }

    fn now_line(&mut self, ui: &mut egui::Ui) {
        let name = |i: Option<usize>| {
            i.and_then(|i| self.list.items.get(i))
                .map(|s| s.name.clone())
        };
        if let Some(n) = name(self.list.playing) {
            let state = if self.player.is_loading() {
                "Loading"
            } else if self.player.is_paused() {
                "⏸ Paused"
            } else {
                "▶ Playing"
            };
            ui.label(RichText::new(format!("{state}: {n}")).strong());
        } else if let Some((at, i)) = self.gap {
            let secs = at
                .saturating_duration_since(Instant::now())
                .as_secs_f32()
                .ceil();
            let n = name(Some(i)).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(format!("Next: {n}, in {secs:.0} s"));
                if ui.small_button("Play now").clicked() {
                    self.play(i);
                }
                if ui
                    .small_button("Wait")
                    .on_hover_text("Don't start it by itself.")
                    .clicked()
                {
                    self.gap = None;
                }
            });
        } else if self.list.items.is_empty() {
            ui.label(
                RichText::new(
                    "Drop karaoke songs here (MP3+G zips, .cdg files or videos), or press \
                     ➕ Add songs…",
                )
                .strong(),
            );
        } else if let Some(n) = name(self.list.to_play()) {
            ui.label(format!("Ready: {n}"));
        } else {
            ui.label("That was the last song. Add more, or pick one in the list.");
        }
    }

    fn buttons(&mut self, ui: &mut egui::Ui) {
        let on = self.is_on();
        let paused = self.player.is_paused();
        let (label, tip) = if on && !paused {
            ("⏸ Pause", "Space")
        } else if on {
            ("▶ Resume", "Space")
        } else {
            ("▶ Play", "Space. Plays the song picked in the list.")
        };
        let can = on || self.list.to_play().is_some();
        if ui
            .add_enabled(can, egui::Button::new(RichText::new(label).strong()))
            .on_hover_text(tip)
            .clicked()
        {
            self.toggle_pause();
        }
        if ui.add_enabled(on, egui::Button::new("⏹ Stop")).clicked() {
            self.stop();
        }
        let back = on || self.list.previous().is_some();
        if ui
            .add_enabled(back, egui::Button::new("⏮"))
            .on_hover_text("Back to the start of the song, or the one before.")
            .clicked()
        {
            self.previous();
        }
        if ui
            .add_enabled(on, egui::Button::new("⏭"))
            .on_hover_text("The next song.")
            .clicked()
        {
            self.next();
        }
        if on {
            let dur = self.player.duration();
            let mut pos = self.scrub.unwrap_or_else(|| self.player.position());
            ui.label(fmt_time(pos));
            let r = ui.add(
                egui::Slider::new(&mut pos, 0.0..=dur.max(0.1))
                    .show_value(false)
                    .trailing_fill(true),
            );
            if r.is_pointer_button_down_on() {
                self.scrub = Some(pos);
            } else if r.clicked() || r.drag_stopped() {
                self.scrub = None;
                self.player.seek(pos);
            } else if let Some(t) = self.scrub.take() {
                self.player.seek(t);
            }
            ui.label(fmt_time(dur));
            ui.separator();
            self.key_tempo(ui);
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }

    fn key_tempo(&mut self, ui: &mut egui::Ui) {
        let mut adj = self.player.adjust();
        let before = adj;
        let small = |ui: &mut egui::Ui, text: &str, enabled: bool| {
            ui.add_enabled(enabled, egui::Button::new(text).small())
                .clicked()
        };
        ui.label("Key")
            .on_hover_text("Moves the song up or down in semitones, at the same speed.");
        if small(ui, "−", adj.key > -MAX_KEY) {
            adj.key -= 1;
        }
        ui.label(RichText::new(adj.key_label()).monospace());
        if small(ui, "+", adj.key < MAX_KEY) {
            adj.key += 1;
        }
        ui.label("Tempo")
            .on_hover_text("Plays the song faster or slower, in the same key.");
        if small(ui, "−", adj.tempo > MIN_TEMPO) {
            adj.tempo -= TEMPO_STEP;
        }
        ui.label(RichText::new(format!("{}%", adj.tempo)).monospace());
        if small(ui, "+", adj.tempo < MAX_TEMPO) {
            adj.tempo += TEMPO_STEP;
        }
        if !adj.is_none()
            && ui
                .small_button("↺")
                .on_hover_text("Back to the original key and tempo.")
                .clicked()
        {
            adj = Adjust::default();
        }
        if self.player.is_shifting() {
            ui.spinner();
        }
        if adj != before {
            self.player.set_adjust(adj.clamped());
        }
    }

    fn sound_and_screen(&mut self, ui: &mut egui::Ui) {
        let mut vol = self.player.volume();
        ui.label("🔊");
        if ui
            .add(egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false))
            .on_hover_text(format!("Volume {:.0}%", vol * 100.0))
            .changed()
        {
            self.player.set_volume(vol);
            self.saved.volume = vol;
            self.dirty = true;
        }
        ui.separator();
        let label = if self.screen_open {
            "📺 Close the screen"
        } else {
            "📺 Karaoke screen"
        };
        if ui
            .button(label)
            .on_hover_text("The words, in a window of their own: move it to the TV.")
            .clicked()
        {
            self.screen_open = !self.screen_open;
            if !self.screen_open {
                self.fullscreen = false;
            }
        }
        let full = if self.screen_open && self.fullscreen {
            "Leave fullscreen"
        } else {
            "⛶ Fullscreen"
        };
        if ui
            .button(full)
            .on_hover_text("The karaoke screen fills the TV. Esc or a double-click on it leaves.")
            .clicked()
        {
            if self.screen_open {
                let on = !self.fullscreen;
                self.set_fullscreen(ui.ctx(), on);
            } else {
                self.screen_open = true;
                self.fullscreen = true;
                self.fullscreen_set = Some(Instant::now());
            }
        }
        ui.separator();
        let mut on = self.saved.play_on;
        if ui
            .checkbox(&mut on, "Play the next one by itself")
            .on_hover_text("Off: it stops after each song, and ▶ Play starts the next.")
            .changed()
        {
            self.saved.play_on = on;
            if !on {
                self.gap = None;
            }
            self.dirty = true;
        }
        if on {
            let mut gap = self.saved.gap_secs;
            ui.label("after");
            if ui
                .add(
                    egui::DragValue::new(&mut gap)
                        .range(0..=MAX_GAP_SECS)
                        .suffix(" s"),
                )
                .on_hover_text("Seconds between songs, to swap the microphone.")
                .changed()
            {
                self.saved.gap_secs = gap;
                self.dirty = true;
            }
        }
    }

    fn list_ui(&mut self, ui: &mut egui::Ui) {
        if self.list.items.is_empty() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("🎵").size(48.0));
                ui.label(RichText::new("Drag karaoke songs onto this window").size(20.0));
                ui.label(
                    RichText::new(
                        "MP3+G zips, a .cdg with its .mp3 beside it, videos, or a whole folder.",
                    )
                    .weak(),
                );
            });
            return;
        }
        ui.horizontal(|ui| {
            let n = self.list.items.len();
            ui.label(RichText::new(format!("{n} song{}", if n == 1 { "" } else { "s" })).weak());
            ui.label(
                RichText::new("Double-click to play · drag to reorder · Delete takes one out")
                    .weak()
                    .small(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("Clear the list")
                    .on_hover_text("Takes every song out of the list (not off your computer).")
                    .clicked()
                {
                    self.stop();
                    self.list.clear();
                    self.dirty = true;
                }
            });
        });
        ui.separator();
        let mut play = None;
        let mut remove = None;
        let mut moved = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for i in 0..self.list.items.len() {
                    let playing = self.list.playing == Some(i);
                    let picked = self.list.cursor == i && !playing;
                    let name = &self.list.items[i].name;
                    let text = if playing {
                        RichText::new(format!("▶  {}. {name}", i + 1)).strong()
                    } else {
                        RichText::new(format!("    {}. {name}", i + 1))
                    };
                    let id = egui::Id::unique(("just_play_row", i));
                    let row = ui.dnd_drag_source(id, i, |ui| {
                        ui.add(
                            egui::Button::selectable(playing || picked, text)
                                .truncate()
                                .min_size(egui::vec2(ui.available_width(), 0.0)),
                        )
                    });
                    let r = row.inner;
                    if r.clicked() {
                        self.list.cursor = i;
                    }
                    if r.double_clicked() {
                        play = Some(i);
                    }
                    if let Some(from) = row.response.dnd_release_payload::<usize>() {
                        moved = Some((*from, i));
                    }
                    if row.response.dnd_hover_payload::<usize>().is_some() {
                        let rect = row.response.rect;
                        ui.painter().hline(
                            rect.x_range(),
                            rect.top(),
                            egui::Stroke::new(2.0, ui.visuals().selection.stroke.color),
                        );
                    }
                    r.context_menu(|ui| {
                        if ui.button("▶ Play").clicked() {
                            play = Some(i);
                            ui.close();
                        }
                        if i > 0 && ui.button("Move up").clicked() {
                            moved = Some((i, i - 1));
                            ui.close();
                        }
                        if i + 1 < self.list.items.len() && ui.button("Move down").clicked() {
                            moved = Some((i, i + 1));
                            ui.close();
                        }
                        if ui.button("Take it out").clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    });
                }
            });
        if let Some((from, to)) = moved {
            self.list.move_item(from, to);
            self.dirty = true;
        }
        if let Some(i) = remove {
            self.remove(i);
        }
        if let Some(i) = play {
            self.play(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> Item {
        Item {
            name: name.into(),
            files: SongFiles {
                video: Some(PathBuf::from(format!("/s/{name}.mp4"))),
                ..Default::default()
            },
        }
    }

    fn list(names: &[&str]) -> Playlist {
        let mut l = Playlist::default();
        l.add(names.iter().map(|n| item(n)).collect());
        l
    }

    fn names(l: &Playlist) -> Vec<&str> {
        l.items.iter().map(|i| i.name.as_str()).collect()
    }

    #[test]
    fn songs_play_one_after_another_and_stop_starts_the_same_again() {
        let mut l = list(&["a", "b", "c"]);
        assert_eq!(l.to_play(), Some(0));
        l.started(0);
        assert_eq!(l.next(), Some(1));
        l.ended(false);
        assert_eq!(l.to_play(), Some(1));
        l.started(1);
        l.ended(true);
        assert_eq!(l.to_play(), Some(1), "stopped: play starts it again");
        l.started(2);
        assert_eq!(l.next(), None);
        assert_eq!(l.previous(), Some(1));
        l.ended(false);
        assert_eq!(l.to_play(), None, "the end of the list");
        // Songs added then are next.
        l.add(vec![item("d")]);
        assert_eq!(l.to_play(), Some(3));
    }

    #[test]
    fn adding_songs_doesnt_change_whats_next_mid_list() {
        let mut l = list(&["a", "b"]);
        l.started(0);
        l.add(vec![item("c")]);
        assert_eq!(l.next(), Some(1));
        let mut l = Playlist::default();
        assert_eq!(l.add(vec![item("a")]), 0);
        assert_eq!(l.to_play(), Some(0));
    }

    #[test]
    fn removing_and_moving_keep_track_of_the_song_playing() {
        let mut l = list(&["a", "b", "c", "d"]);
        l.started(2);
        assert!(!l.remove(0));
        assert_eq!((l.playing, names(&l)), (Some(1), vec!["b", "c", "d"]));
        l.move_item(1, 2); // c below d
        assert_eq!((l.playing, names(&l)), (Some(2), vec!["b", "d", "c"]));
        l.move_item(0, 2); // b to the end
        assert_eq!((l.playing, names(&l)), (Some(1), vec!["d", "c", "b"]));
        l.move_item(2, 0);
        assert_eq!((l.playing, names(&l)), (Some(2), vec!["b", "d", "c"]));
        assert!(l.remove(2), "the one playing");
        assert_eq!(l.playing, None);
        l.move_item(5, 0); // nothing there: nothing happens
        assert_eq!(names(&l), vec!["b", "d"]);
    }

    #[test]
    fn a_dropped_cdg_finds_its_audio_and_the_two_are_one_song() {
        let dir = crate::host::library::tests::TempDir::new("just-play");
        let d = dir.0.as_path();
        std::fs::write(d.join("Toto - Africa.CDG"), b"x").unwrap();
        std::fs::write(d.join("Toto - Africa.mp3"), b"x").unwrap();
        std::fs::write(d.join("Lonely.mp3"), b"x").unwrap();
        std::fs::write(d.join("notes.txt"), b"hello").unwrap();
        std::fs::write(d.join("Clip.mp4"), b"x").unwrap();
        std::fs::write(d.join("Alone.cdg"), b"x").unwrap();
        let (songs, skipped) = songs_from(&[
            d.join("Toto - Africa.mp3"),
            d.join("Toto - Africa.CDG"),
            d.join("Lonely.mp3"),
            d.join("notes.txt"),
            d.join("Clip.mp4"),
            d.join("Alone.cdg"),
            d.join("Gone.zip"),
        ]);
        assert_eq!(songs.len(), 2, "{songs:?}");
        assert_eq!(songs[0].name, "Toto - Africa");
        assert_eq!(songs[0].files.cdg, Some(d.join("Toto - Africa.CDG")));
        assert_eq!(songs[0].files.audio, Some(d.join("Toto - Africa.mp3")));
        assert_eq!(songs[1].files.video, Some(d.join("Clip.mp4")));
        assert_eq!(skipped.len(), 4, "{skipped:?}");
        assert!(skipped[0].starts_with("\"Lonely.mp3\" can't be played: it's only the music"));
        assert!(skipped[1].contains("isn't a karaoke file"));
        assert!(skipped[2].contains("no audio file of the same name"));
        assert!(skipped[3].contains("isn't there any more"));
        // Saved by its .cdg, and found again from it.
        let again = song_for(&songs[0].path()).unwrap();
        assert_eq!(again, songs[0]);
    }

    #[test]
    fn playlists_are_written_and_read_back_and_other_players_ones_too() {
        let dir = crate::host::library::tests::TempDir::new("m3u");
        let d = dir.0.as_path();
        std::fs::write(d.join("One.mp4"), b"x").unwrap();
        std::fs::create_dir(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/Two words.mp4"), b"x").unwrap();
        let (songs, _) = songs_from(&[d.join("One.mp4"), d.join("sub/Two words.mp4")]);
        let text = m3u_text(&songs);
        assert!(text.starts_with("#EXTM3U\n#EXTINF:-1,One\n"));
        std::fs::write(d.join("mine.m3u"), &text).unwrap();
        let (back, skipped) = songs_from(&[d.join("mine.m3u")]);
        assert_eq!(back, songs);
        assert!(skipped.is_empty());
        // Another player's: relative, a file:// link, a web stream, a note.
        let other = format!(
            "\u{feff}#EXTM3U\r\nOne.mp4\r\n# a note\r\nfile://{}/sub/Two%20words.mp4\r\n\
             http://radio.example/stream\r\n",
            d.display()
        );
        assert_eq!(
            m3u_paths(&other, d),
            [d.join("One.mp4"), d.join("sub/Two words.mp4")]
        );
        // Windows' file:///C:/… form.
        let win = m3u_paths("file:///C:/Karaoke/A%20B.zip\n", d);
        assert!(
            win[0].to_string_lossy().ends_with("C:/Karaoke/A B.zip"),
            "{win:?}"
        );
        std::fs::write(d.join("empty.m3u"), "#EXTM3U\n").unwrap();
        let (none, skipped) = songs_from(&[d.join("empty.m3u")]);
        assert!(none.is_empty());
        assert_eq!(skipped, ["\"empty.m3u\" lists no songs"]);
    }

    /// An outline, a pressed left button, and clear around it.
    #[test]
    fn the_mouse_icon_is_drawn() {
        let px = mouse_pixels(30, 42);
        let alpha = |x: usize, y: usize| px[(y * 30 + x) * 4 + 3];
        assert_eq!(alpha(0, 0), 0, "corner clear");
        assert_eq!(alpha(15, 41), 0, "below the body clear");
        assert!(alpha(6, 8) > 200, "the pressed left button");
        assert!(alpha(22, 30) < 60, "inside, bottom right");
        assert!((0..30).any(|x| alpha(x, 30) > 200), "the outline");
    }

    #[test]
    fn a_dropped_folder_adds_its_songs() {
        let dir = crate::host::library::tests::TempDir::new("just-play");
        let d = dir.0.as_path();
        std::fs::write(d.join("B.mp4"), b"x").unwrap();
        std::fs::write(d.join("A.cdg"), b"x").unwrap();
        std::fs::write(d.join("A.mp3"), b"x").unwrap();
        std::fs::write(d.join("music.mp3"), b"x").unwrap();
        std::fs::create_dir(d.join("empty")).unwrap();
        let (songs, skipped) = songs_from(&[d.to_path_buf(), d.join("empty")]);
        assert_eq!(
            songs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["A", "B"]
        );
        assert_eq!(skipped, ["\"empty\" has no karaoke songs in it"]);
    }

    #[test]
    fn the_playlist_is_kept_and_songs_that_are_gone_are_said() {
        let dir = crate::host::library::tests::TempDir::new("just-play");
        let d = dir.0.as_path();
        std::fs::write(d.join("One.mp4"), b"x").unwrap();
        std::fs::write(d.join("Two.mp4"), b"x").unwrap();
        let prefs = PlayerPrefs::default();
        let mut jp = JustPlay::new(Some(d.to_path_buf()), &prefs);
        jp.add(&[d.join("One.mp4"), d.join("Two.mp4")], false);
        jp.saved.gap_secs = 5;
        jp.shut_down();
        std::fs::remove_file(d.join("One.mp4")).unwrap();
        let jp = JustPlay::new(Some(d.to_path_buf()), &prefs);
        assert_eq!(names(&jp.list), ["Two"]);
        assert_eq!(jp.saved.gap_secs, 5);
        let (msg, warn) = jp.message.clone().unwrap();
        assert!(
            warn && msg.starts_with("1 song from last time is gone"),
            "{msg}"
        );
    }
}
