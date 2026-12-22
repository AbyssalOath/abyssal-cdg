//! **📝 Write out the words**: when a song has no lyrics anywhere, writes
//! them out from the singing. The vocals are separated (`vocals.rs`), then
//! Whisper (`whisper.rs`) writes out what it hears, in phrases with times,
//! which come into the editor as timed lines, like an imported LRC file.
//! It's a first draft, there to be fixed: measured on real songs, Whisper
//! gets most words right in clear pop singing and many wrong in loud rock
//! (see `whisper.rs`).
//!
//! The model is downloaded the first time, like Auto-align's (see
//! [`MODEL`]); after that it all runs on this computer.

use crate::align::AlignLanguage;
use crate::whisper::{self, Phrase};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// One file of the model: its name in the cache, where it comes from, and
/// its SHA-256 (checked after downloading).
struct ModelFile {
    name: &'static str,
    url: &'static str,
    sha256: &'static str,
}

/// Pinned to one version of the files (the hashes are checked too).
const HF: &str = "https://huggingface.co/onnx-community/whisper-large-v3-turbo/resolve/\
                  360ebcde2559d60bb474678be3c1de9ef347d01a/";

/// Whisper large-v3-turbo (OpenAI, MIT), ONNX-converted by onnx-community,
/// compressed (a 4-bit encoder, an 8-bit decoder). Encoder, decoder, then
/// its settings and words. Measured against Whisper small (250 MB): about
/// a third fewer wrong words (33% against 40% on the test songs) for 3.5
/// times the download and about 3 times the time.
const MODEL: [ModelFile; 5] = [
    ModelFile {
        name: "whisper-large-v3-turbo-encoder-q4.onnx",
        url: "onnx/encoder_model_q4.onnx",
        sha256: "7e64b20dd7b556cb7a2c1c65d9fbf31af985323c006f993d2a9dd10083547d78",
    },
    ModelFile {
        name: "whisper-large-v3-turbo-decoder-merged-int8.onnx",
        url: "onnx/decoder_model_merged_int8.onnx",
        sha256: "61481bd3be3a445d5a4b9070e8f8b2c6cc4fbbbbdc9f0e7ed048a132b8b84e0d",
    },
    ModelFile {
        name: "whisper-large-v3-turbo-config.json",
        url: "config.json",
        sha256: "35cd83669f75bc2867f3b3a4461850392d5e308cd6ea951c3700539883c28df1",
    },
    ModelFile {
        name: "whisper-large-v3-turbo-generation-config.json",
        url: "generation_config.json",
        sha256: "16f95291d2f47c944d3c2b19390bba7965666555c1ea2a0bdc850d1fab45612f",
    },
    ModelFile {
        name: "whisper-large-v3-turbo-vocab.json",
        url: "vocab.json",
        sha256: "e2aa043ef015641d363d8288e7c241c85e36a5c761fb303598e0710233344387",
    },
];

/// About how big the download is, for the window.
pub const MODEL_MB: u32 = 870;

/// Whisper's name for each of the app's languages.
pub fn whisper_code(lang: AlignLanguage) -> &'static str {
    match lang {
        AlignLanguage::Eng => "en",
        AlignLanguage::Spa => "es",
        AlignLanguage::Fra => "fr",
        AlignLanguage::Deu => "de",
        AlignLanguage::Ita => "it",
        AlignLanguage::Por => "pt",
        AlignLanguage::Jpn => "ja",
        AlignLanguage::Kor => "ko",
        AlignLanguage::Cmn => "zh",
    }
}

/// Whether the model is here already (bundled or downloaded before).
pub fn model_is_here() -> bool {
    MODEL
        .iter()
        .all(|f| crate::model_assets::find_model(f.name).is_some())
}

pub(crate) fn load_model() -> Result<whisper::Whisper> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for f in &MODEL {
        let url = format!("{HF}{}", f.url);
        paths.push(
            crate::model_assets::resolve_model(f.name, &url, f.sha256)
                .with_context(|| format!("couldn't get the speech model's {}", f.name))?,
        );
    }
    let read = |p: &Path| {
        std::fs::read_to_string(p).with_context(|| format!("couldn't read {}", p.display()))
    };
    let (config, generation, vocab) = (read(&paths[2])?, read(&paths[3])?, read(&paths[4])?);
    whisper::Whisper::load(whisper::Files {
        encoder: &paths[0],
        decoder: &paths[1],
        config_json: &config,
        generation_json: &generation,
        vocab_json: &vocab,
    })
}

/// The longest line made from one phrase, in words; longer phrases are
/// split (at a comma near the middle if there is one).
const MAX_LINE_WORDS: usize = 9;

/// Splits a phrase into lines of at most [`MAX_LINE_WORDS`], sharing its
/// time out by length.
fn split_phrase(p: &Phrase) -> Vec<Phrase> {
    let words: Vec<&str> = p.text.split_whitespace().collect();
    if words.len() <= MAX_LINE_WORDS {
        return vec![p.clone()];
    }
    let mid = words.len() / 2;
    // A comma (or other break) nearest the middle, if not too near an end.
    let cut = (2..words.len() - 1)
        .filter(|&i| words[i - 1].ends_with([',', ';', ':', '.', '!', '?']))
        .min_by_key(|&i| i.abs_diff(mid))
        .filter(|&i| i.abs_diff(mid) <= mid / 2)
        .unwrap_or(mid);
    let (a, b) = (words[..cut].join(" "), words[cut..].join(" "));
    let share = a.chars().count() as f64 / (a.chars().count() + b.chars().count()) as f64;
    let at = p.start + (p.end - p.start) * share;
    let mut out = split_phrase(&Phrase {
        start: p.start,
        end: at,
        text: a,
    });
    out.extend(split_phrase(&Phrase {
        start: at,
        end: p.end,
        text: b,
    }));
    out
}

fn lrc_time(secs: f64) -> String {
    let cs = (secs.max(0.0) * 100.0).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, (cs / 100) % 60, cs % 100)
}

/// The lines as LRC, for the lyrics importer.
pub fn to_lrc(lines: &[Phrase]) -> String {
    lines
        .iter()
        .map(|p| format!("[{}]{}", lrc_time(p.start), p.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Loudness is measured in steps of this long...
const STEP_SECS: f64 = 0.05;
/// ...and a step counts as singing from this share of the song's loud
/// singing (its 90th percentile) up.
const VOICE_SHARE: f32 = 0.2;

/// The phrases as lines (long ones split), each starting where the voice
/// comes in. Whisper's times are rough (often whole seconds, sometimes the
/// end of the last phrase rather than the start of this one), but the
/// separated vocals are quiet between phrases, so the first loud step in a
/// line's stretch is where it's sung. `vocals`: 16 kHz mono.
pub fn lines(phrases: &[Phrase], vocals: &[f32]) -> Vec<Phrase> {
    let rate = whisper::SAMPLE_RATE as f64;
    let step = (STEP_SECS * rate) as usize;
    let loud: Vec<f32> = vocals
        .chunks(step.max(1))
        .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let mut sorted = loud.clone();
    sorted.sort_by(f32::total_cmp);
    let threshold = sorted
        .get(sorted.len() * 9 / 10)
        .map(|v| v * VOICE_SHARE)
        .unwrap_or(0.0);
    let mut out: Vec<Phrase> = phrases.iter().flat_map(split_phrase).collect();
    for p in &mut out {
        let (a, b) = (
            (p.start / STEP_SECS) as usize,
            (p.end / STEP_SECS).ceil() as usize,
        );
        if let Some(i) = (a..b.min(loud.len())).find(|&i| loud[i] > threshold) {
            p.start = (i as f64 * STEP_SECS).max(p.start);
        }
    }
    out
}

/// A running write-out.
pub struct Job {
    /// 0 to 1000.
    pub progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    pub step: Arc<std::sync::Mutex<&'static str>>,
    done: Receiver<Result<Vec<Phrase>, String>>,
}

impl Job {
    /// Starts on `audio` (the whole song): separates the vocals with
    /// `vocal_model`, then writes out the words.
    pub fn start(
        audio: PathBuf,
        vocal_model: crate::mdx::MdxModel,
        language: AlignLanguage,
        ctx: egui::Context,
    ) -> Self {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let step = Arc::new(std::sync::Mutex::new("Taking out the music…"));
        let (tx, done) = channel();
        let (p, c, s) = (progress.clone(), cancel.clone(), step.clone());
        std::thread::spawn(move || {
            let result = run(&audio, vocal_model, language, &p, &c, &s).map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        Self {
            progress,
            cancel,
            step,
            done,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The result, once it's done.
    pub fn poll(&self) -> Option<Result<Vec<Phrase>, String>> {
        self.done.try_recv().ok()
    }
}

fn run(
    audio: &Path,
    vocal_model: crate::mdx::MdxModel,
    language: AlignLanguage,
    progress: &AtomicU32,
    cancel: &AtomicBool,
    step: &std::sync::Mutex<&'static str>,
) -> Result<Vec<Phrase>> {
    let set = |s: &'static str| *step.lock().unwrap() = s;
    // The music confuses it: separated vocals, or (if that fails) the song.
    let vocals = crate::vocals::separate_vocals_to_temp_wav(audio, vocal_model, |f| {
        progress.store((f * 600.0) as u32, Ordering::Relaxed)
    })
    .ok();
    let source = vocals.as_deref().unwrap_or(audio);
    let samples = crate::align::load_mono_16k(source);
    if let Some(v) = &vocals {
        let _ = std::fs::remove_file(v);
    }
    let samples = samples?;
    anyhow::ensure!(!cancel.load(Ordering::Relaxed), "stopped");
    set(if model_is_here() {
        "Loading the speech model…"
    } else {
        "Downloading the speech model (the first time only)…"
    });
    progress.store(600, Ordering::Relaxed);
    let mut model = load_model()?;
    set("Listening to the singing…");
    let phrases = model.transcribe(
        &samples,
        whisper_code(language),
        |f| progress.store(600 + (f * 400.0) as u32, Ordering::Relaxed),
        cancel,
    )?;
    Ok(lines(&phrases, &samples))
}

/// The window: what it does, Start, then progress. Returns the phrases
/// when they're ready.
#[derive(Default)]
pub struct WriteOutWindow {
    pub open: bool,
    job: Option<Job>,
    error: Option<String>,
}

impl WriteOutWindow {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// `audio`: the loaded song, if any. `has_lyrics`: there are lyrics
    /// already (they'll be replaced). `language` and `vocal_model` are the
    /// Auto-align settings, shown and used here.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        audio: Option<&Path>,
        has_lyrics: bool,
        language: &mut AlignLanguage,
        vocal_model: crate::mdx::MdxModel,
    ) -> Option<Vec<Phrase>> {
        if !self.open {
            return None;
        }
        let mut got = None;
        if let Some(job) = &self.job {
            if let Some(result) = job.poll() {
                self.job = None;
                match result {
                    Ok(p) if p.is_empty() => {
                        self.error = Some(
                            "No words were heard. Is the song's language right, and is there \
                             singing in it?"
                                .into(),
                        )
                    }
                    Ok(p) => got = Some(p),
                    Err(e) if e == "stopped" => {}
                    Err(e) => self.error = Some(e),
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        let mut open = self.open;
        egui::Window::new("📝 Write out the words")
            .open(&mut open)
            .default_width(440.0)
            .show(ctx, |ui| {
                ui.label(
                    "No lyrics anywhere? This listens to the singing and writes out what it \
                     hears, each line with its start time.",
                );
                ui.label(
                    egui::RichText::new(
                        "It's a rough draft: expect wrong words, more in loud or fast songs. \
                         Play it through and fix them, then Auto-align for each word's time.",
                    )
                    .weak(),
                );
                ui.add_space(4.0);
                if let Some(job) = &self.job {
                    let p = job.progress.load(Ordering::Relaxed) as f32 / 1000.0;
                    ui.label(*job.step.lock().unwrap());
                    ui.add(egui::ProgressBar::new(p).show_percentage());
                    if ui.button("Cancel").clicked() {
                        job.cancel();
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label("The singing is in");
                    egui::ComboBox::from_id_salt("write_out_language")
                        .selected_text(language.label())
                        .show_ui(ui, |ui| {
                            for l in AlignLanguage::ALL {
                                ui.selectable_value(language, l, l.label());
                            }
                        });
                });
                if !model_is_here() {
                    ui.label(
                        egui::RichText::new(format!(
                            "The first time, this downloads the speech model (Whisper, about \
                             {MODEL_MB} MB) from Hugging Face. After that it all runs on this \
                             computer."
                        ))
                        .small(),
                    );
                }
                ui.label(
                    egui::RichText::new("It takes a few minutes: the music is taken out first.")
                        .small(),
                );
                if has_lyrics {
                    ui.label(
                        egui::RichText::new("This replaces the lyrics you have now.")
                            .small()
                            .color(egui::Color32::from_rgb(230, 160, 60)),
                    );
                }
                if let Some(e) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(230, 160, 60), format!("⚠ {e}"));
                }
                let start = ui
                    .add_enabled(audio.is_some(), egui::Button::new("Start"))
                    .on_disabled_hover_text("Load the song's audio first.");
                if start.clicked() {
                    if let Some(a) = audio {
                        self.error = None;
                        self.job = Some(Job::start(
                            a.to_path_buf(),
                            vocal_model,
                            *language,
                            ctx.clone(),
                        ));
                    }
                }
            });
        if !open {
            if let Some(job) = &self.job {
                job.cancel();
            }
        }
        self.open = open && got.is_none();
        got
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrase(start: f64, end: f64, text: &str) -> Phrase {
        Phrase {
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn long_phrases_become_lines_of_a_singable_length() {
        let p = phrase(
            10.0,
            20.0,
            "Keep on working on your dreams, and don't run away from what you know",
        );
        let lines = split_phrase(&p);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Keep on working on your dreams,");
        assert_eq!(lines[1].text, "and don't run away from what you know");
        assert_eq!((lines[0].start, lines[1].end), (10.0, 20.0));
        assert!(
            lines[0].end > 13.0 && lines[0].end < 16.0,
            "{}",
            lines[0].end
        );
        assert_eq!(lines[0].end, lines[1].start);
        // No comma: the middle. Short ones stay as they are.
        let lines = split_phrase(&phrase(0.0, 1.0, "a b c d e f g h i j k l"));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "a b c d e f");
        assert_eq!(split_phrase(&phrase(0.0, 1.0, "a b c")).len(), 1);
        // Very long: split again.
        let long = ["word"; 30].join(" ");
        assert!(split_phrase(&phrase(0.0, 1.0, &long)).iter().all(|l| l
            .text
            .split_whitespace()
            .count()
            <= MAX_LINE_WORDS));
    }

    /// How close the line starts are on real songs, against their real
    /// line times: `TRANSCRIBE_DIR=<folder of song.vocals.wav (see
    /// whisper.rs's test) + song.lines.csv (start,end,text)> cargo test
    /// --release -- --ignored --nocapture line_starts_on_real_songs`. Uses
    /// the app's model (downloaded on first use).
    #[test]
    #[ignore]
    fn line_starts_on_real_songs() {
        let dir = PathBuf::from(std::env::var("TRANSCRIBE_DIR").expect("set TRANSCRIBE_DIR"));
        let mut model = load_model().unwrap();
        let never = AtomicBool::new(false);
        let mut songs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(".lines.csv"))
            .collect();
        songs.sort();
        // For each real line start, how far the nearest line start is.
        let report = |name: &str, real: &[f64], got: &[Phrase]| {
            let mut off: Vec<f64> = real
                .iter()
                .map(|r| {
                    got.iter()
                        .map(|g| (g.start - r).abs())
                        .fold(f64::INFINITY, f64::min)
                })
                .collect();
            off.sort_by(f64::total_cmp);
            let within = |s: f64| off.iter().filter(|&&o| o <= s).count() * 100 / off.len();
            eprintln!(
                "  {name}: middle {:.2} s off; {}% within 0.3 s, {}% within 1 s",
                off[off.len() / 2],
                within(0.3),
                within(1.0)
            );
        };
        for csv in songs {
            let stem = csv.to_string_lossy().replace(".lines.csv", "");
            let vocals =
                crate::align::load_mono_16k(Path::new(&format!("{stem}.vocals.wav"))).unwrap();
            let real: Vec<f64> = std::fs::read_to_string(&csv)
                .unwrap()
                .lines()
                .skip(1)
                .filter_map(|l| l.split(',').next()?.parse().ok())
                .collect();
            let phrases = model.transcribe(&vocals, "en", |_| {}, &never).unwrap();
            eprintln!(
                "{}:",
                Path::new(&stem).file_name().unwrap().to_string_lossy()
            );
            let unsnapped: Vec<Phrase> = phrases.iter().flat_map(split_phrase).collect();
            report("Whisper's own times", &real, &unsnapped);
            report(
                "started where the voice comes in",
                &real,
                &lines(&phrases, &vocals),
            );
        }
    }

    #[test]
    fn lines_start_where_the_voice_comes_in() {
        let rate = whisper::SAMPLE_RATE;
        // 20 s: quiet, then singing from 4.0 to 7.0 s and from 12.5 s on.
        let vocals: Vec<f32> = (0..20 * rate)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let on = (4.0..7.0).contains(&t) || t >= 12.5;
                if on {
                    0.3 * ((i % 40) as f32 / 20.0 - 1.0)
                } else {
                    0.001
                }
            })
            .collect();
        // Whisper said 0 to 7, and 10 to 20 (18 words: split in two).
        let out = lines(
            &[
                phrase(0.0, 7.0, "Hello there"),
                phrase(10.0, 20.0, "a b c d e f g h i j k l m n o p q r"),
            ],
            &vocals,
        );
        assert_eq!(out.len(), 3);
        assert!((out[0].start - 4.0).abs() < 0.06, "{}", out[0].start);
        assert!((out[1].start - 12.5).abs() < 0.06, "{}", out[1].start);
        // The split-off second half is in singing already: unchanged.
        assert!((out[2].start - 15.0).abs() < 0.01, "{}", out[2].start);
        // No singing found in a line's stretch: it stays where it was.
        let silent = vec![0.0f32; 5 * rate];
        assert_eq!(lines(&[phrase(1.0, 2.0, "x")], &silent)[0].start, 1.0);
    }

    #[test]
    fn the_phrases_come_in_as_timed_lines() {
        let lrc = to_lrc(&[
            phrase(5.0, 7.0, "Hello there"),
            phrase(65.25, 70.0, "Again"),
        ]);
        assert_eq!(lrc, "[00:05.00]Hello there\n[01:05.25]Again");
        let lines = crate::formats::import_lrc(&lrc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].start, Some(65.25));
        assert_eq!(lines[1].text, "Again");
    }
}
