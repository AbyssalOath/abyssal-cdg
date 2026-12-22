//! **📂 A whole folder**: turns a folder of songs into karaoke files,
//! hands-off. For each song, one after another:
//!
//! 1. The music is taken out (`vocals.rs`), once, for everything below.
//! 2. The lyrics: a lyrics file beside the song (`Song.lrc` or `Song.txt`),
//!    else LRCLIB (`lyrics_find.rs`, if allowed), else written out from the
//!    singing (`write_out.rs`, if allowed). Lyrics without times (a plain
//!    `.txt`, or LRCLIB's words only) are timed from the singing: the
//!    word-timing model lines up all the song's words at once
//!    (`Aligner::align_song`), then each line starts where its singing
//!    does. (Matching them to what Whisper heard was tried first: on a test
//!    song 29% of lines started within 0.3 s, against 92% this way, and it
//!    took minutes longer.) Times from elsewhere (LRCLIB's, a `.lrc`) may
//!    be for another release, so they're moved as a whole if this
//!    recording's singing starts earlier or later.
//! 3. Each word is timed, as Auto-align does it.
//! 4. A project is saved (`<out>/Projects/<name>.abyzl`, with the open
//!    project's look), then exported with the Export dialog's choices.
//!
//! At the end there's a list of the songs to check, and why (also written
//! as `Songs to check.txt`). Each song's project opens in the editor to fix
//! and export again.

use crate::align::{self, AlignLanguage};
use crate::lyrics::LyricLine;
use crate::whisper::{self, Phrase};
use crate::{formats, lyrics, lyrics_find, project, write_out};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The songs it takes (videos and karaoke files are left alone).
const SONG_EXTS: [&str; 6] = ["mp3", "wav", "flac", "ogg", "m4a", "aac"];

/// The songs in `folder` (not its subfolders), by name, and the ones left
/// out because they're karaoke already (a `.cdg` of the same name beside
/// them).
pub fn songs_in(folder: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut songs = Vec::new();
    let mut karaoke = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return (songs, karaoke);
    };
    for path in entries.flatten().map(|e| e.path()) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_lowercase)
            .unwrap_or_default();
        if !path.is_file() || !SONG_EXTS.contains(&ext.as_str()) {
            continue;
        }
        if sibling(&path, &["cdg"]).is_some() {
            karaoke.push(path);
        } else {
            songs.push(path);
        }
    }
    songs.sort();
    karaoke.sort();
    (songs, karaoke)
}

/// A file beside `song` with the same name and one of `exts` (any case).
fn sibling(song: &Path, exts: &[&str]) -> Option<PathBuf> {
    let stem = song.file_stem()?.to_str()?;
    let dir = song.parent()?;
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p != song
                && p.file_stem().and_then(|s| s.to_str()) == Some(stem)
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
        })
}

/// Lowercase letters and digits only, without anything in brackets:
/// "Africa (2017 Remaster)" and "africa" are the same.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 && c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

/// Whether LRCLIB's song is the one asked for: the titles match (one
/// within the other, brackets aside), and the artists, if there's one.
fn same_song(artist: &str, title: &str, found: &lyrics_find::Found) -> bool {
    let close = |a: &str, b: &str| {
        let (a, b) = (plain(a), plain(b));
        !a.is_empty() && !b.is_empty() && (a.contains(&b) || b.contains(&a))
    };
    close(title, &found.track_name)
        && (artist.trim().is_empty() || close(artist, &found.artist_name))
}

/// Where a song's lyrics came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(String),
    LrclibTimed,
    /// LRCLIB's words, timed from the singing.
    LrclibWords,
    /// Written out from the singing.
    Heard,
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::File(name) => name.clone(),
            Source::LrclibTimed => "LRCLIB".into(),
            Source::LrclibWords => "LRCLIB (words), timed from the singing".into(),
            Source::Heard => "Written out from the singing".into(),
        }
    }
}

/// Loudness steps for finding where the voice comes in.
const STEP_SECS: f64 = 0.05;

/// For each 50 ms of the vocals, whether there's singing (as in
/// `write_out::lines`: from a fifth of the loud singing up).
fn voiced(vocals: &[f32]) -> Vec<bool> {
    let step = (STEP_SECS * whisper::SAMPLE_RATE as f64) as usize;
    let loud: Vec<f32> = vocals
        .chunks(step)
        .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let mut sorted = loud.clone();
    sorted.sort_by(f32::total_cmp);
    let threshold = sorted
        .get(sorted.len() * 9 / 10)
        .map(|v| v * 0.2)
        .unwrap_or(0.0);
    loud.iter().map(|&l| l > threshold && l > 0.0).collect()
}

/// How far lines timed for another recording (LRCLIB's) are from this one:
/// the usual gap between each line's start and the nearest place a voice
/// comes in after a pause. `None` when it can't tell (too few lines near a
/// voice coming in) or it's under 0.15 s.
fn voice_offset(starts: &[f64], vocals: &[f32]) -> Option<f64> {
    let v = voiced(vocals);
    // A voice coming in: singing after at least 0.3 s without.
    let quiet = (0.3 / STEP_SECS) as usize;
    let comes_in: Vec<f64> = (quiet..v.len())
        .filter(|&i| v[i] && !v[i - quiet..i].iter().any(|&x| x))
        .map(|i| i as f64 * STEP_SECS)
        .collect();
    let mut gaps: Vec<f64> = starts
        .iter()
        .filter_map(|&t| {
            comes_in
                .iter()
                .map(|&c| c - t)
                .filter(|d| d.abs() <= 2.0)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        })
        .collect();
    if gaps.len() < 3 || gaps.len() * 10 < starts.len() * 3 {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    let middle = gaps[gaps.len() / 2];
    (middle.abs() >= 0.15).then_some(middle)
}

/// Lines less sure than this (the model's average confidence in their
/// words) are listed to check first, when a song's lines were timed from
/// the singing.
const UNSURE: f32 = 0.15;

/// Each line's start (and how sure the model is of its words, 0 to 1) from
/// whole-song alignment: `words` has every line's words in order, `counts`
/// how many are each line's. A line whose first word is put in silence
/// (words get stretched back over an intro or a break) starts at the first
/// of its words that's on singing held half a second; and starts are
/// kept in order.
fn line_starts(
    counts: &[usize],
    words: &[align::WordAlignment],
    vocals: &[f32],
) -> Vec<(f64, f32)> {
    let v = voiced(vocals);
    let voiced_at = |t: f64| v.get((t / STEP_SECS) as usize).copied().unwrap_or(false);
    // Singing for most of the next half second, not a breath or a blip.
    let held_at = |t: f64| {
        let i = (t / STEP_SECS) as usize;
        voiced_at(t)
            && (i..i + 10)
                .filter(|&j| v.get(j).copied().unwrap_or(false))
                .count()
                >= 8
    };
    let mut out: Vec<(f64, f32)> = Vec::with_capacity(counts.len());
    let mut k = 0;
    for &n in counts {
        let mine = &words[k.min(words.len())..(k + n).min(words.len())];
        k += n;
        let Some(first) = mine.first() else {
            // A line with no words to sing (shouldn't happen): just after
            // the one before.
            let t = out.last().map(|(t, _)| t + 0.5).unwrap_or(0.0);
            out.push((t, 0.0));
            continue;
        };
        // The first moment from `from` to `to` that passes `test`.
        let find = |from: f64, to: f64, test: &dyn Fn(f64) -> bool| {
            let mut t = from;
            while t < to.max(from + STEP_SECS) {
                if test(t) {
                    return Some(t);
                }
                t += STEP_SECS;
            }
            None
        };
        // Up to the next word's start, so the gap after a word counts.
        let until = |j: usize| mine.get(j + 1).map(|w| w.start).unwrap_or(mine[j].end);
        let start = find(first.start, until(0), &voiced_at)
            .or_else(|| (1..mine.len()).find_map(|j| find(mine[j].start, until(j), &held_at)))
            // No singing anywhere in the line: keep where it was put.
            .unwrap_or(first.start);
        let start = match out.last() {
            Some(&(before, _)) => start.max(before + 0.1),
            None => start,
        };
        let sure = mine.iter().map(|w| w.sure).sum::<f32>() / mine.len() as f32;
        out.push((start, sure));
    }
    out
}

/// "3, 7–9 and 12" for line numbers counted from 1.
fn line_list(numbers: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &n in numbers {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == n => *end = n,
            _ => runs.push((n, n)),
        }
    }
    let parts: Vec<String> = runs
        .iter()
        .map(|&(a, b)| {
            if a == b {
                a.to_string()
            } else {
                format!("{a}–{b}")
            }
        })
        .collect();
    match parts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => parts.join(""),
    }
}

/// What to do: the songs, where to put everything, and how.
pub struct Settings {
    pub songs: Vec<PathBuf>,
    pub out: PathBuf,
    /// Look lyrics up on LRCLIB.
    pub online: bool,
    /// When there are no lyrics, write them out from the singing (Whisper).
    pub listen: bool,
    pub language: AlignLanguage,
    pub vocal_model: crate::mdx::MdxModel,
    pub export: crate::ExportOptions,
    /// The look (colors, font, background, lead-in...) each song gets.
    pub template: project::ProjectFile,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Waiting,
    Working(&'static str),
    Ready,
    Check,
    Failed,
}

/// One song in the list.
#[derive(Clone, Debug)]
pub struct Row {
    pub song: PathBuf,
    pub verdict: Verdict,
    pub source: Option<Source>,
    /// Why to check it, or what went wrong.
    pub notes: Vec<String>,
    /// Worth knowing, but no reason to check it.
    pub info: Vec<String>,
    pub project: Option<PathBuf>,
}

/// A running (or finished) batch.
pub struct Run {
    pub rows: Arc<Mutex<Vec<Row>>>,
    /// 0 to 1000, over all the songs.
    pub progress: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
    pub done: Arc<AtomicBool>,
    pub out: PathBuf,
}

impl Run {
    pub fn start(settings: Settings, ctx: egui::Context) -> Self {
        let rows: Vec<Row> = settings
            .songs
            .iter()
            .map(|s| Row {
                song: s.clone(),
                verdict: Verdict::Waiting,
                source: None,
                notes: Vec::new(),
                info: Vec::new(),
                project: None,
            })
            .collect();
        let run = Self {
            rows: Arc::new(Mutex::new(rows)),
            progress: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            done: Arc::new(AtomicBool::new(false)),
            out: settings.out.clone(),
        };
        let (rows, progress, cancel, done) = (
            run.rows.clone(),
            run.progress.clone(),
            run.cancel.clone(),
            run.done.clone(),
        );
        std::thread::spawn(move || {
            let mut worker = Worker {
                settings: &settings,
                rows: &rows,
                progress: &progress,
                cancel: &cancel,
                ctx: &ctx,
                whisper: None,
                aligner: None,
                used_names: Default::default(),
            };
            worker.all();
            done.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
        run
    }

    pub fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

/// The background side.
struct Worker<'a> {
    settings: &'a Settings,
    rows: &'a Mutex<Vec<Row>>,
    progress: &'a AtomicU32,
    cancel: &'a AtomicBool,
    ctx: &'a egui::Context,
    /// Loaded once, the first time a song needs it.
    whisper: Option<whisper::Whisper>,
    aligner: Option<align::Aligner>,
    used_names: std::collections::HashSet<String>,
}

/// Why a song stopped.
type Stop = String;

impl Worker<'_> {
    fn all(&mut self) {
        let n = self.settings.songs.len();
        for i in 0..n {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let result = self.one(i);
            let mut rows = self.rows.lock().unwrap();
            let row = &mut rows[i];
            row.verdict = match result {
                Err(e) => {
                    row.notes.insert(0, e);
                    Verdict::Failed
                }
                Ok(()) if row.notes.is_empty() => Verdict::Ready,
                Ok(()) => Verdict::Check,
            };
            drop(rows);
            self.set_progress(i, 1.0);
        }
        // Cancelled: the songs not done stay Waiting.
        let rows = self.rows.lock().unwrap().clone();
        let _ = std::fs::write(
            self.settings.out.join("Songs to check.txt"),
            review_text(&rows),
        );
    }

    fn set_progress(&self, i: usize, within: f32) {
        let n = self.settings.songs.len().max(1) as f32;
        self.progress.store(
            ((i as f32 + within.clamp(0.0, 1.0)) / n * 1000.0) as u32,
            Ordering::Relaxed,
        );
        self.ctx.request_repaint();
    }

    fn step(&self, i: usize, what: &'static str, within: f32) {
        self.rows.lock().unwrap()[i].verdict = Verdict::Working(what);
        self.set_progress(i, within);
    }

    fn note(&self, i: usize, note: impl Into<String>) {
        self.rows.lock().unwrap()[i].notes.push(note.into());
    }

    fn stopped(&self) -> Result<(), Stop> {
        if self.cancel.load(Ordering::Relaxed) {
            Err("Stopped.".into())
        } else {
            Ok(())
        }
    }

    fn one(&mut self, i: usize) -> Result<(), Stop> {
        let song = self.settings.songs[i].clone();
        let (artist, title) = crate::parse_artist_title_from_filename(&song).unwrap_or_else(|| {
            (
                String::new(),
                song.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        });

        self.step(i, "Taking out the music", 0.0);
        let vocals_wav =
            crate::vocals::separate_vocals_to_temp_wav(&song, self.settings.vocal_model, |f| {
                self.set_progress(i, f * 0.4)
            })
            .map_err(|e| format!("Couldn't take the music out: {e}"))?;
        let vocals = align::load_mono_16k(&vocals_wav);
        let _ = std::fs::remove_file(&vocals_wav);
        let vocals = vocals.map_err(|e| format!("Couldn't read the song: {e}"))?;
        let duration = vocals.len() as f64 / whisper::SAMPLE_RATE as f64;
        self.stopped()?;

        self.step(i, "Finding the lyrics", 0.4);
        let (mut lines, source) = self.lyrics(i, &song, &artist, &title, duration, &vocals)?;
        self.rows.lock().unwrap()[i].source = Some(source.clone());
        if lines.is_empty() {
            return Err("No lyrics.".into());
        }
        self.stopped()?;

        // Kept for the UltraStar melody, so the export needn't separate
        // the song again.
        let export = &self.settings.export;
        let for_melody = (export.ultrastar && export.ultrastar_melody)
            .then(|| std::sync::Arc::new(vocals.clone()));
        self.step(i, "Timing each word", 0.7);
        self.align(i, &mut lines, duration, vocals)?;
        self.stopped()?;

        self.step(i, "Exporting", 0.85);
        let mut p = self.settings.template.clone();
        p.audio_path = Some(song.clone());
        p.lyrics_raw = lines
            .iter()
            .map(|l| l.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        p.lines = lines;
        p.title = title;
        p.artist = artist;
        // Sections of the open song where its voice was kept mean nothing
        // in another song.
        p.keep_sections.clear();
        let base = crate::unique_base_name(
            &crate::default_export_base_name(Some(&song), &p.title),
            &mut self.used_names,
        );
        let projects = self.settings.out.join("Projects");
        std::fs::create_dir_all(&projects)
            .map_err(|e| format!("Couldn't make {}: {e}", projects.display()))?;
        let project_path = projects.join(format!("{base}.{}", project::FILE_EXTENSION));
        p.save_to_file(&project_path)
            .map_err(|e| format!("Couldn't save the project: {e}"))?;
        self.rows.lock().unwrap()[i].project = Some(project_path);
        let mut inputs = crate::ExportInputs::from_project(p);
        inputs.vocals_16k = for_melody;
        if let Some(reason) = crate::missing_timing(&inputs.lines) {
            return Err(format!("Not exported: {reason}"));
        }
        let outcomes = crate::run_export(
            &inputs,
            &self.settings.export,
            &self.settings.out,
            &base,
            &|f| self.set_progress(i, 0.85 + f * 0.15),
            self.cancel,
        );
        for o in outcomes {
            if let Err(e) = o.result {
                self.note(i, format!("{}: {e}", o.label));
            }
        }
        Ok(())
    }

    /// The song's lyrics as editor lines, every one with a start.
    fn lyrics(
        &mut self,
        i: usize,
        song: &Path,
        artist: &str,
        title: &str,
        duration: f64,
        vocals: &[f32],
    ) -> Result<(Vec<LyricLine>, Source), Stop> {
        // A lyrics file beside the song.
        if let Some(file) = sibling(song, &["lrc", "txt"]) {
            let name = file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let text =
                std::fs::read_to_string(&file).map_err(|e| format!("Couldn't read {name}: {e}"))?;
            let lines = import(&text)?;
            return self.timed(i, lines, Source::File(name), vocals);
        }
        // LRCLIB.
        if self.settings.online {
            match self.lrclib(artist, title, duration) {
                Ok(Some((found, timed_ok))) => {
                    if artist.trim().is_empty() {
                        self.note(i, "Found by title only: check it's the right song.");
                    }
                    if let (true, Some(lrc)) = (timed_ok, found.timed()) {
                        let mut lines = formats::import_lrc(&lrc);
                        self.fit_to_voice(i, &mut lines, vocals);
                        return Ok((lines, Source::LrclibTimed));
                    }
                    if let Some(words) = found.words() {
                        if (found.duration - duration).abs() > 3.0 {
                            self.note_info(
                                i,
                                format!(
                                    "LRCLIB's recording is {:.0} s longer or shorter: only its \
                                     words are used.",
                                    (found.duration - duration).abs()
                                ),
                            );
                        }
                        let lines = formats::import_plain_text(&words);
                        return self.timed(i, lines, Source::LrclibWords, vocals);
                    }
                }
                Ok(None) => {}
                Err(e) => self.note(i, format!("LRCLIB: {e}")),
            }
        }
        // Written out from the singing.
        if !self.settings.listen {
            return Err("No lyrics found (and writing them out from the singing is off).".into());
        }
        self.step(i, "Listening to the singing", 0.5);
        let phrases = self.hear(i, vocals)?;
        let lrc = write_out::to_lrc(&write_out::lines(&phrases, vocals));
        self.note(i, "Written out from the singing: check every word.");
        Ok((formats::import_lrc(&lrc), Source::Heard))
    }

    /// Lines timed for another recording (LRCLIB's, or a lyrics file from
    /// somewhere) are moved as a whole to fit this one's singing.
    fn fit_to_voice(&self, i: usize, lines: &mut [LyricLine], vocals: &[f32]) {
        let Some(shift) = voice_offset(&starts_of(lines), vocals).filter(|s| s.abs() <= 2.0) else {
            return;
        };
        for l in lines.iter_mut() {
            l.start = l.start.map(|t| (t + shift).max(0.0));
            for w in l.word_overrides.iter_mut().flatten() {
                *w = (*w + shift).max(0.0);
            }
            for w in l.word_end_overrides.iter_mut().flatten() {
                *w = (*w + shift).max(0.0);
            }
            l.sing_end_override = l.sing_end_override.map(|t| (t + shift).max(0.0));
        }
        let way = if shift > 0.0 { "later" } else { "earlier" };
        self.note_info(
            i,
            format!(
                "The lyrics' times didn't fit this recording's singing: moved {:.2} s {way}.",
                shift.abs()
            ),
        );
    }

    /// A note that isn't a reason to check the song by itself.
    fn note_info(&self, i: usize, note: String) {
        self.rows.lock().unwrap()[i].info.push(note);
    }

    /// Lines as they came: timed already, or timed now from the singing.
    fn timed(
        &mut self,
        i: usize,
        mut lines: Vec<LyricLine>,
        source: Source,
        vocals: &[f32],
    ) -> Result<(Vec<LyricLine>, Source), Stop> {
        if lines.iter().all(|l| l.start.is_some()) {
            self.fit_to_voice(i, &mut lines, vocals);
            return Ok((lines, source));
        }
        self.step(i, "Timing the lines from the singing", 0.5);
        // A Chinese or Japanese character is a word of its own here.
        let per_line: Vec<Vec<String>> =
            lines.iter().map(|l| lyrics::align_words(&l.text)).collect();
        let counts: Vec<usize> = per_line.iter().map(Vec::len).collect();
        let words: Vec<&str> = per_line.iter().flatten().map(String::as_str).collect();
        let cancel = self.cancel;
        let aligned = self
            .aligner(vocals.to_vec())?
            .align_song(&words, cancel)
            .map_err(|e| format!("Couldn't time the lines: {e:#}"))?;
        let starts = line_starts(&counts, &aligned, vocals);
        let mut unsure = Vec::new();
        for (n, (l, (t, sure))) in lines.iter_mut().zip(starts).enumerate() {
            l.start = Some(t);
            if sure < UNSURE {
                unsure.push(n + 1);
            }
        }
        self.note(
            i,
            if unsure.is_empty() {
                "The lyrics had no times: they were timed from the singing. Check them.".to_string()
            } else {
                format!(
                    "The lyrics had no times: they were timed from the singing. Check them, \
                     lines {} first.",
                    line_list(&unsure)
                )
            },
        );
        let source = match source {
            Source::File(name) => Source::File(format!("{name}, timed from the singing")),
            s => s,
        };
        Ok((lines, source))
    }

    /// The word-timing model, loaded the first time, listening to `vocals`.
    fn aligner(&mut self, vocals: Vec<f32>) -> Result<&mut align::Aligner, Stop> {
        match self.aligner.as_mut() {
            Some(a) => a.set_samples(vocals),
            None => {
                // `Aligner::load` reads a file: write these vocals out for it.
                let tmp = std::env::temp_dir()
                    .join(format!("abyssal-cdg-hands-off-{}.wav", std::process::id()));
                let a = write_wav(&tmp, &vocals)
                    .map_err(|e| e.to_string())
                    .and_then(|()| {
                        align::Aligner::load(&tmp, self.settings.language)
                            .map_err(|e| format!("The word-timing model: {e:#}"))
                    });
                let _ = std::fs::remove_file(&tmp);
                self.aligner = Some(a?);
            }
        }
        Ok(self.aligner.as_mut().expect("loaded above"))
    }

    fn hear(&mut self, i: usize, vocals: &[f32]) -> Result<Vec<Phrase>, Stop> {
        if self.whisper.is_none() {
            if !write_out::model_is_here() {
                self.step(i, "Downloading the speech model (once)", 0.5);
            }
            self.whisper =
                Some(write_out::load_model().map_err(|e| format!("The speech model: {e:#}"))?);
        }
        let mut w = self.whisper.take().expect("loaded above");
        let lang = write_out::whisper_code(self.settings.language);
        let heard = w
            .transcribe(
                vocals,
                lang,
                |f| self.set_progress(i, 0.5 + f * 0.2),
                self.cancel,
            )
            .map_err(|e| e.to_string());
        self.whisper = Some(w);
        heard
    }

    /// LRCLIB's best match for the song, if it's the same song, and whether
    /// its times are for a recording as long as this one (within 3 s).
    fn lrclib(
        &self,
        artist: &str,
        title: &str,
        duration: f64,
    ) -> Result<Option<(lyrics_find::Found, bool)>, String> {
        let mut tries = 0;
        let mut found = loop {
            match lyrics_find::search(artist, title) {
                Ok(f) => break f,
                Err(lyrics_find::Failed::Busy(wait)) if tries == 0 => {
                    tries += 1;
                    let until = std::time::Instant::now() + wait;
                    while std::time::Instant::now() < until {
                        if self.cancel.load(Ordering::Relaxed) {
                            return Ok(None);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                }
                Err(lyrics_find::Failed::Busy(_)) => return Err("busy, try later".into()),
                Err(lyrics_find::Failed::Other(e)) => return Err(e),
            }
        };
        found.retain(|f| !f.instrumental && f.words().is_some() && same_song(artist, title, f));
        lyrics_find::rank(&mut found, Some(duration));
        // LRCLIB asks batch users to pause between requests.
        std::thread::sleep(std::time::Duration::from_millis(500));
        Ok(found.into_iter().next().map(|f| {
            let close = (f.duration - duration).abs() <= 3.0;
            (f, close)
        }))
    }

    /// Times each word, as Auto-align does.
    fn align(
        &mut self,
        i: usize,
        lines: &mut [LyricLine],
        duration: f64,
        vocals: Vec<f32>,
    ) -> Result<(), Stop> {
        let settings = lyrics::TimingSettings::default();
        let (timed, indices) = lyrics::resolve_timing_indexed(lines, Some(duration), &settings);
        let total = timed.last().map(|t| t.end).unwrap_or(0.0).max(duration);
        let requests = crate::align_requests(lines, &timed, &indices, total);
        if requests.is_empty() {
            return Ok(());
        }
        self.aligner(vocals)?;
        let mut aligner = self.aligner.take().expect("loaded above");
        let n = requests.len().max(1);
        let mut outcomes = Vec::new();
        for (k, (line_idx, words, start, end)) in requests.into_iter().enumerate() {
            if self.stopped().is_err() {
                break;
            }
            let refs: Vec<&str> = words.iter().map(String::as_str).collect();
            outcomes.push(crate::AlignOutcome {
                line_idx,
                result: aligner
                    .align_line(&refs, start, end)
                    .map_err(|e| e.to_string()),
            });
            self.set_progress(i, 0.7 + 0.15 * (k + 1) as f32 / n as f32);
        }
        self.aligner = Some(aligner);
        self.stopped()?;
        let tried = outcomes.len();
        let (_, _, failures) = crate::apply_alignment(lines, outcomes);
        if failures.len() * 10 > tried {
            self.note(
                i,
                format!(
                    "{} of {tried} lines couldn't be word-timed.",
                    failures.len()
                ),
            );
        }
        Ok(())
    }
}

fn starts_of(lines: &[LyricLine]) -> Vec<f64> {
    lines.iter().filter_map(|l| l.start).collect()
}

/// Lyrics text in any format the editor reads.
fn import(text: &str) -> Result<Vec<LyricLine>, Stop> {
    match formats::detect_format(text) {
        formats::LyricFormat::Lrc => Ok(formats::import_lrc(text)),
        formats::LyricFormat::UltraStar => formats::import_ultrastar(text),
        formats::LyricFormat::Kok => Ok(formats::import_kok(text)),
        formats::LyricFormat::PlainText => Ok(formats::import_plain_text(text)),
    }
}

/// 16 kHz mono as a WAV file.
fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: whisper::SAMPLE_RATE as u32,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(std::io::Error::other)?;
    for &s in samples {
        w.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            .map_err(std::io::Error::other)?;
    }
    w.finalize().map_err(std::io::Error::other)
}

/// What the window asks the editor to do.
pub enum Action {
    /// Start, with these songs, into this folder.
    Start {
        songs: Vec<PathBuf>,
        out: PathBuf,
        online: bool,
        listen: bool,
    },
    /// Open a song's project in the editor.
    Open(PathBuf),
    /// Show the Export dialog (to change what's exported).
    ExportChoices,
    /// Show a folder.
    ShowFolder(PathBuf),
}

/// The window: choose a folder, how, then the list of songs as they go.
pub struct Window {
    pub open: bool,
    folder: String,
    out: String,
    /// `out` was typed (else it follows the songs' folder).
    out_typed: bool,
    online: bool,
    listen: bool,
    /// The songs found in `folder`, and the karaoke ones left out (looked
    /// at again when `folder` changes).
    found: Option<(String, Vec<PathBuf>, Vec<PathBuf>)>,
    run: Option<Run>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            open: false,
            folder: String::new(),
            out: String::new(),
            out_typed: false,
            online: true,
            listen: true,
            found: None,
            run: None,
        }
    }
}

impl Window {
    pub fn busy(&self) -> bool {
        self.run.as_ref().is_some_and(|r| !r.finished())
    }

    pub fn begin(&mut self, settings: Settings, ctx: &egui::Context) {
        self.run = Some(Run::start(settings, ctx.clone()));
    }

    /// `exports`: what the Export dialog will make (empty: nothing chosen).
    /// `language`: the Auto-align language, used for every song.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        exports: &str,
        language: &mut AlignLanguage,
    ) -> Option<Action> {
        if !self.open {
            return None;
        }
        let mut action = None;
        let mut open = self.open;
        egui::Window::new("📂 A whole folder")
            .open(&mut open)
            .default_width(620.0)
            .min_width(560.0)
            .show(ctx, |ui| {
                if self.run.is_some() {
                    action = self.run_ui(ui);
                } else {
                    action = self.setup_ui(ui, exports, language);
                }
            });
        // Closing it only hides it: a batch keeps going (Stop stops it).
        self.open = open;
        action
    }

    fn setup_ui(
        &mut self,
        ui: &mut egui::Ui,
        exports: &str,
        language: &mut AlignLanguage,
    ) -> Option<Action> {
        let mut action = None;
        ui.label(
            "Turns a folder of songs into karaoke files, hands-off: the music is taken out, \
             the lyrics found, every word timed, and each song exported. At the end you get \
             a list of the songs to check.",
        );
        ui.add_space(6.0);
        egui::Grid::new("hands_off_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Songs");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.folder)
                            .hint_text("A folder of songs (MP3, FLAC, WAV…)")
                            .desired_width(380.0),
                    );
                    if ui.button("Choose…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() {
                            self.folder = p.display().to_string();
                        }
                    }
                });
                ui.end_row();
                ui.label("Save to");
                ui.horizontal(|ui| {
                    if !self.out_typed {
                        self.out = if self.folder.trim().is_empty() {
                            String::new()
                        } else {
                            Path::new(self.folder.trim())
                                .join("Karaoke")
                                .display()
                                .to_string()
                        };
                    }
                    if ui
                        .add(egui::TextEdit::singleline(&mut self.out).desired_width(380.0))
                        .changed()
                    {
                        self.out_typed = true;
                    }
                    if ui.button("Choose…").clicked() {
                        if let Some(p) = rfd::FileDialog::new().pick_folder() {
                            self.out = p.display().to_string();
                            self.out_typed = true;
                        }
                    }
                });
                ui.end_row();
                ui.label("Lyrics");
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(
                            "A lyrics file beside a song (same name, .lrc or .txt) is used \
                             first.",
                        )
                        .small()
                        .weak(),
                    );
                    ui.checkbox(&mut self.online, "Look them up online (LRCLIB)")
                        .on_hover_text(
                            "Sends each song's artist and title (from its file name, \
                             \"Artist - Title.mp3\") to lrclib.net, a free lyrics database.",
                        );
                    ui.checkbox(
                        &mut self.listen,
                        "None found? Write them out from the singing",
                    )
                    .on_hover_text(format!(
                        "Whisper, on this computer: a rough draft, every word to check. The \
                         first time, it downloads (about {} MB).",
                        write_out::MODEL_MB
                    ));
                });
                ui.end_row();
                ui.label("Sung in");
                egui::ComboBox::from_id_salt("hands_off_language")
                    .selected_text(language.label())
                    .show_ui(ui, |ui| {
                        for l in AlignLanguage::ALL {
                            ui.selectable_value(language, l, l.label());
                        }
                    });
                ui.end_row();
                ui.label("Export");
                ui.horizontal(|ui| {
                    if exports.is_empty() {
                        ui.colored_label(
                            egui::Color32::from_rgb(230, 160, 60),
                            "Nothing chosen yet.",
                        );
                    } else {
                        ui.label(exports);
                    }
                    if ui.small_button("Change…").clicked() {
                        action = Some(Action::ExportChoices);
                    }
                });
                ui.end_row();
            });
        ui.label(
            egui::RichText::new(
                "Every song gets the open project's look: colors, font, background, lead-in.",
            )
            .small()
            .weak(),
        );
        // What's in the folder.
        let folder = self.folder.trim().to_string();
        if self.found.as_ref().is_none_or(|(f, _, _)| *f != folder) {
            let (songs, karaoke) = if folder.is_empty() {
                (Vec::new(), Vec::new())
            } else {
                songs_in(Path::new(&folder))
            };
            self.found = Some((folder.clone(), songs, karaoke));
        }
        let (_, songs, karaoke) = self.found.as_ref().expect("set above");
        ui.add_space(6.0);
        if !folder.is_empty() {
            let mut text = format!("{} found.", songs_count(songs.len()));
            if !karaoke.is_empty() {
                text.push_str(&format!(
                    " {} left out: already karaoke (a .cdg of the same name).",
                    karaoke.len()
                ));
            }
            ui.label(text);
            if !songs.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "It takes a few minutes a song (the music is taken out of each), so a \
                         big folder can run for hours. You can close this and keep working meanwhile.",
                    )
                    .small()
                    .weak(),
                );
            }
        }
        let can = !songs.is_empty() && !exports.is_empty() && !self.out.trim().is_empty();
        if ui
            .add_enabled(
                can,
                egui::Button::new(format!("Start ({})", songs_count(songs.len()))),
            )
            .clicked()
        {
            action = Some(Action::Start {
                songs: songs.clone(),
                out: PathBuf::from(self.out.trim()),
                online: self.online,
                listen: self.listen,
            });
        }
        action
    }

    fn run_ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let run = self.run.as_ref().expect("checked by the caller");
        let rows = run.rows.lock().unwrap().clone();
        let finished = run.finished();
        let (cancel, out, progress) = (run.cancel.clone(), run.out.clone(), run.progress.clone());
        let mut again = false;
        if finished {
            let count = |v: Verdict| rows.iter().filter(|r| r.verdict == v).count();
            ui.label(format!(
                "Done: {} ready, {} to check, {} didn't work.",
                count(Verdict::Ready),
                count(Verdict::Check),
                count(Verdict::Failed)
            ));
        } else {
            let p = progress.load(Ordering::Relaxed) as f32 / 1000.0;
            ui.add(egui::ProgressBar::new(p).show_percentage());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
        ui.horizontal(|ui| {
            if !finished {
                if ui
                    .button("Stop")
                    .on_hover_text("After the song it's on.")
                    .clicked()
                {
                    cancel.store(true, Ordering::Relaxed);
                }
            } else {
                if ui.button("📂 Show the folder").clicked() {
                    action = Some(Action::ShowFolder(out.clone()));
                }
                if ui.button("Do another folder").clicked() {
                    again = true;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("hands_off_rows")
            .max_height(360.0)
            .show(ui, |ui| {
                egui::Grid::new("hands_off_rows_grid")
                    .num_columns(4)
                    .striped(true)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for r in &rows {
                            let (mark, color) = match r.verdict {
                                Verdict::Waiting => ("·", ui.visuals().weak_text_color()),
                                Verdict::Working(_) => ("…", ui.visuals().text_color()),
                                Verdict::Ready => ("✔", egui::Color32::from_rgb(90, 190, 110)),
                                Verdict::Check => ("⚠", egui::Color32::from_rgb(230, 160, 60)),
                                Verdict::Failed => ("✖", egui::Color32::from_rgb(235, 85, 85)),
                            };
                            ui.colored_label(color, mark);
                            let name = r
                                .song
                                .file_stem()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            ui.label(name);
                            let what = match &r.verdict {
                                Verdict::Waiting => "Waiting".to_string(),
                                Verdict::Working(step) => format!("{step}…"),
                                _ => r
                                    .notes
                                    .first()
                                    .cloned()
                                    .or_else(|| r.source.as_ref().map(|s| s.label()))
                                    .unwrap_or_default(),
                            };
                            let more: Vec<String> = r
                                .source
                                .iter()
                                .map(|s| format!("Lyrics: {}", s.label()))
                                .chain(r.notes.iter().cloned())
                                .chain(r.info.iter().cloned())
                                .collect();
                            let l = ui.add_sized(
                                [300.0, 18.0],
                                egui::Label::new(what).truncate().halign(egui::Align::Min),
                            );
                            if !more.is_empty() {
                                l.on_hover_text(more.join("\n"));
                            }
                            match &r.project {
                                Some(p) if finished || r.verdict != Verdict::Waiting => {
                                    if ui
                                        .small_button("Open")
                                        .on_hover_text("Open its project in the editor.")
                                        .clicked()
                                    {
                                        action = Some(Action::Open(p.clone()));
                                    }
                                }
                                _ => {
                                    ui.label("");
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        if again {
            self.run = None;
        }
        action
    }
}

/// "1 song", "3 songs".
fn songs_count(n: usize) -> String {
    if n == 1 {
        "1 song".to_string()
    } else {
        format!("{n} songs")
    }
}

/// `Songs to check.txt`: what to look at, song by song.
pub fn review_text(rows: &[Row]) -> String {
    let name = |r: &Row| {
        r.song
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut out = String::new();
    let mut section = |title: &str, which: &dyn Fn(&Row) -> bool| {
        let picked: Vec<&Row> = rows.iter().filter(|r| which(r)).collect();
        if picked.is_empty() {
            return;
        }
        out.push_str(&format!("{title} ({})\n", picked.len()));
        for r in picked {
            out.push_str(&format!("- {}", name(r)));
            if let Some(s) = &r.source {
                out.push_str(&format!(" [lyrics: {}]", s.label()));
            }
            out.push('\n');
            for n in r.notes.iter().chain(&r.info) {
                out.push_str(&format!("    {n}\n"));
            }
        }
        out.push('\n');
    };
    section("Didn't work", &|r| r.verdict == Verdict::Failed);
    section("Check these", &|r| r.verdict == Verdict::Check);
    section("Ready", &|r| r.verdict == Verdict::Ready);
    section("Not done (stopped)", &|r| {
        matches!(r.verdict, Verdict::Waiting | Verdict::Working(_))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_s_songs_are_found_and_karaoke_ones_left_out() {
        let dir = std::env::temp_dir().join(format!("abyssal-hands-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in [
            "b - two.mp3",
            "a - one.FLAC",
            "c.mp3",
            "c.cdg",
            "notes.txt",
            "v.mp4",
        ] {
            std::fs::write(dir.as_path().join(f), b"x").unwrap();
        }
        std::fs::create_dir(dir.as_path().join("sub.mp3")).unwrap();
        let (songs, karaoke) = songs_in(dir.as_path());
        let names: Vec<String> = songs
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a - one.FLAC", "b - two.mp3"]);
        assert_eq!(karaoke.len(), 1);
        // A lyrics file beside a song is found, any case.
        std::fs::write(dir.as_path().join("b - two.LRC"), b"[00:01.00]hi").unwrap();
        assert!(sibling(&songs[1], &["lrc", "txt"]).is_some());
        assert!(sibling(&songs[0], &["lrc", "txt"]).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn found(artist: &str, title: &str) -> lyrics_find::Found {
        lyrics_find::Found {
            track_name: title.into(),
            artist_name: artist.into(),
            album_name: None,
            duration: 200.0,
            instrumental: false,
            plain_lyrics: Some("words".into()),
            synced_lyrics: None,
        }
    }

    #[test]
    fn only_the_same_song_is_taken_from_lrclib() {
        assert!(same_song(
            "Toto",
            "Africa",
            &found("TOTO", "Africa (2017 Remaster)")
        ));
        assert!(same_song("", "Africa", &found("Toto", "Africa")));
        assert!(same_song(
            "Toto",
            "Africa",
            &found("Toto feat. Someone", "Africa")
        ));
        assert!(!same_song("Toto", "Africa", &found("Weezer", "Africa")));
        assert!(!same_song("Toto", "Africa", &found("Toto", "Rosanna")));
    }

    fn word(start: f64, end: f64, sure: f32) -> align::WordAlignment {
        align::WordAlignment { start, end, sure }
    }

    #[test]
    fn line_starts_wait_for_the_voice() {
        let rate = whisper::SAMPLE_RATE;
        // Singing from 10 s to 14 s and 20 s to 24 s.
        let vocals: Vec<f32> = (0..30 * rate)
            .map(|i| {
                let t = i as f64 / rate as f64;
                if (10.0..14.0).contains(&t) || (20.0..24.0).contains(&t) {
                    0.3 * ((i % 40) as f32 / 20.0 - 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        let words = [
            // Line 1's first word stretched back over the intro.
            word(2.0, 10.4, 0.1),
            word(10.6, 11.0, 0.5),
            // Line 2 is where the voice is.
            word(20.0, 20.5, 0.9),
            word(20.6, 21.0, 0.7),
            // Line 3, all in silence: left where it was put, but after
            // line 2.
            word(19.0, 19.5, 0.2),
            // Line 4: two words spread over silence, the third sung.
            word(15.0, 16.0, 0.1),
            word(16.5, 19.0, 0.1),
            word(20.2, 20.6, 0.4),
        ];
        let starts = line_starts(&[2, 2, 1], &words[..5], &vocals);
        assert!((starts[0].0 - 10.0).abs() < 0.06, "{starts:?}");
        assert!((starts[0].1 - 0.3).abs() < 1e-6);
        assert!((starts[1].0 - 20.0).abs() < 0.06, "{starts:?}");
        assert!((starts[2].0 - 20.1).abs() < 0.06, "{starts:?}");
        let starts = line_starts(&[3], &words[5..], &vocals);
        // Where the singing comes in, just before the third word.
        assert!((starts[0].0 - 20.0).abs() < 0.06, "{starts:?}");
    }

    /// How well plain lyrics are timed (whole-song alignment, then the
    /// voice snapping), on real songs:
    /// `TRANSCRIBE_DIR=<folder of song.vocals.wav + song.txt (lyrics, a
    /// line each) + song.lines.csv (start,end,text)> cargo test --release
    /// -- --ignored --nocapture plain_lyrics_line_up_on_real_songs`. Needs the English
    /// model.
    #[test]
    #[ignore]
    fn plain_lyrics_line_up_on_real_songs() {
        let dir = std::path::PathBuf::from(std::env::var("TRANSCRIBE_DIR").unwrap());
        let mut csvs: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(".lines.csv"))
            .collect();
        csvs.sort();
        let never = std::sync::atomic::AtomicBool::new(false);
        let mut aligner: Option<align::Aligner> = None;
        for csv in csvs {
            let stem = csv.to_string_lossy().replace(".lines.csv", "");
            let vocals = std::path::PathBuf::from(format!("{stem}.vocals.wav"));
            let lyrics = std::fs::read_to_string(format!("{stem}.txt")).unwrap();
            let lines: Vec<&str> = lyrics.lines().filter(|l| !l.trim().is_empty()).collect();
            let real: Vec<f64> = std::fs::read_to_string(&csv)
                .unwrap()
                .lines()
                .skip(1)
                .filter_map(|l| l.split(',').next()?.parse().ok())
                .collect();
            match aligner.as_mut() {
                Some(a) => a.set_samples(align::load_mono_16k(&vocals).unwrap()),
                None => aligner = Some(align::Aligner::load(&vocals, AlignLanguage::Eng).unwrap()),
            }
            let a = aligner.as_mut().unwrap();
            let words: Vec<&str> = lines.iter().flat_map(|l| l.split_whitespace()).collect();
            let started = std::time::Instant::now();
            let got = a.align_song(&words, &never).unwrap();
            let counts: Vec<usize> = lines.iter().map(|l| l.split_whitespace().count()).collect();
            let samples = align::load_mono_16k(&vocals).unwrap();
            let placed = line_starts(&counts, &got, &samples);
            let starts: Vec<f64> = placed.iter().map(|p| p.0).collect();
            if std::env::var("SHOW_LINES").is_ok() {
                for ((l, (s, sure)), r) in lines.iter().zip(&placed).zip(&real) {
                    eprintln!("  {s:7.2} {r:7.2}  {sure:.2}  {l}");
                }
            }
            let mut off: Vec<f64> = starts
                .iter()
                .zip(&real)
                .map(|(a, b)| (a - b).abs())
                .collect();
            let flagged: Vec<bool> = placed.iter().map(|p| p.1 < UNSURE).collect();
            let bad: Vec<bool> = off.iter().map(|&o| o > 1.0).collect();
            let caught = bad.iter().zip(&flagged).filter(|(b, f)| **b && **f).count();
            eprintln!(
                "  listed to check: {} lines; of the {} more than 1 s off, {caught} listed",
                flagged.iter().filter(|f| **f).count(),
                bad.iter().filter(|b| **b).count()
            );
            off.sort_by(f64::total_cmp);
            let within = |s: f64| off.iter().filter(|&&o| o <= s).count() * 100 / off.len();
            eprintln!(
                "{}: {} lines ({} real); middle {:.2} s off, {}% within 0.3 s, {}% within 1 s, \
                 worst {:.1} s; {:.0} s",
                std::path::Path::new(&stem)
                    .file_name()
                    .unwrap()
                    .to_string_lossy(),
                lines.len(),
                real.len(),
                off[off.len() / 2],
                within(0.3),
                within(1.0),
                off[off.len() - 1],
                started.elapsed().as_secs_f64()
            );
        }
    }

    /// The real LRCLIB: a well-known song's search, narrowed as a batch
    /// does it, gives that song with times. `cargo test -- --ignored
    /// lrclib_picks_the_song`.
    #[test]
    #[ignore]
    fn lrclib_picks_the_song() {
        let mut found = lyrics_find::search("Toto", "Africa").unwrap();
        found.retain(|f| !f.instrumental && f.words().is_some() && same_song("Toto", "Africa", f));
        lyrics_find::rank(&mut found, Some(295.0));
        let best = &found[0];
        assert!(
            plain(&best.artist_name).contains("toto"),
            "{}",
            best.artist_name
        );
        assert!(
            plain(&best.track_name).contains("africa"),
            "{}",
            best.track_name
        );
        assert!(best.timed().is_some());
        assert!((best.duration - 295.0).abs() <= 3.0, "{}", best.duration);
        // Someone else's song of the same name is left out.
        let mut other = lyrics_find::search("Weezer", "Africa").unwrap();
        other.retain(|f| same_song("Toto", "Africa", f));
        assert!(other.iter().all(|f| plain(&f.artist_name).contains("toto")));
    }

    #[test]
    fn line_numbers_are_listed_in_runs() {
        assert_eq!(line_list(&[3]), "3");
        assert_eq!(line_list(&[3, 7, 8, 9, 12]), "3, 7–9 and 12");
        assert_eq!(line_list(&[1, 2]), "1–2");
    }

    #[test]
    fn lines_timed_for_another_recording_are_moved_to_fit() {
        let rate = whisper::SAMPLE_RATE;
        // Singing comes in at 5, 10, 15 and 20 s, two seconds each.
        let vocals: Vec<f32> = (0..25 * rate)
            .map(|i| {
                let t = i as f64 / rate as f64;
                if [5.0, 10.0, 15.0, 20.0]
                    .iter()
                    .any(|s| (*s..s + 2.0).contains(&t))
                {
                    0.3 * ((i % 40) as f32 / 20.0 - 1.0)
                } else {
                    0.0
                }
            })
            .collect();
        // LRCLIB's lines are 0.8 s late.
        let shift = voice_offset(&[5.8, 10.8, 15.8, 20.8], &vocals).unwrap();
        assert!((shift + 0.8).abs() < 0.06, "{shift}");
        // On time: nothing to move.
        assert_eq!(voice_offset(&[5.0, 10.0, 15.0, 20.0], &vocals), None);
    }

    #[test]
    fn the_review_list_puts_problems_first() {
        let row = |name: &str, verdict: Verdict, notes: &[&str]| Row {
            song: PathBuf::from(name),
            verdict,
            source: Some(Source::LrclibTimed),
            notes: notes.iter().map(|s| s.to_string()).collect(),
            info: Vec::new(),
            project: None,
        };
        let text = review_text(&[
            row("ok.mp3", Verdict::Ready, &[]),
            row(
                "odd.mp3",
                Verdict::Check,
                &["Only 3 of 20 lines were heard"],
            ),
            row("bad.mp3", Verdict::Failed, &["No lyrics."]),
        ]);
        let (bad, odd, ok) = (
            text.find("bad.mp3").unwrap(),
            text.find("odd.mp3").unwrap(),
            text.find("ok.mp3").unwrap(),
        );
        assert!(bad < odd && odd < ok, "{text}");
        assert!(text.contains("    Only 3 of 20 lines were heard"));
        assert!(text.contains("[lyrics: LRCLIB]"));
    }
}
