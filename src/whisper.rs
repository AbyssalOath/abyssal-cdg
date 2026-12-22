//! Writes out the words of a song from its (separated) vocals with
//! OpenAI's **Whisper** speech model, ONNX-converted
//! (`onnx-community/whisper-*`), run through ONNX Runtime like the other
//! models. Used when there are no lyrics at all: the user fixes what it
//! heard in the editor.
//!
//! Why not the auto-align model (`align.rs`)? Measured on 4 real songs
//! (JamendoLyrics, CC-licensed with exact lyrics, from separated vocals),
//! the share of words wrong (missing, extra or misheard):
//!
//! | Song                      | wav2vec2 (align.rs) | Whisper small | large-v3-turbo |
//! |---------------------------|---------------------|---------------|----------------|
//! | Avercage - Embers (rock)  | 96%                 | 71%           | 64%            |
//! | Color Out - Falling Star  | 86%                 | 36%           | 23%            |
//! | HILA - Give Me the Same   | 69%                 | 25%           | 20%            |
//! | Quentin Hannappe - Keep On| 65%                 | 30%           | 26%            |
//!
//! The auto-align model is trained on read-out speech, and lining up known
//! words is a much easier job than working out unknown ones. Measure again
//! with `whisper_writes_out_songs` in this file's tests.
//!
//! What's here, each piece checked against OpenAI's own `whisper` package:
//! - [`Features`]: the log-mel spectrogram Whisper takes (25 ms Hann
//!   windows every 10 ms, Slaney mel bands up to 8 kHz, `log10`, clamped
//!   to 8 below the loudest, scaled), 30 s at a time.
//! - [`Tokens`]: turning token IDs back into text (GPT-2 style byte-level
//!   BPE: each token is a run of bytes spelled with stand-in characters).
//! - [`Whisper::transcribe`]: the encoder once per 30 s, then the decoder a
//!   token at a time (with its cache), greedy, under Whisper's timestamp
//!   rules, so the text comes in phrases with start and end times. Long
//!   audio is read the way OpenAI's `transcribe` does it: each window
//!   starts where the last whole phrase ended.

use crate::stft::Stft;
use anyhow::{Context, Result};
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::{DynValue, Tensor};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub const SAMPLE_RATE: usize = 16_000;
const N_FFT: usize = 400;
const HOP: usize = 160;
/// Whisper always takes 30 s: 3000 frames of 10 ms.
const CHUNK_SAMPLES: usize = 30 * SAMPLE_RATE;
const CHUNK_FRAMES: usize = CHUNK_SAMPLES / HOP;
/// Each timestamp token is this many seconds after the last.
const TIME_STEP: f64 = 0.02;
/// The most tokens one 30 s window may write (half the model's limit, as
/// OpenAI's own `transcribe` allows).
const MAX_TOKENS: usize = 224;
/// Below this loudness a window of the vocals is taken as silence (Whisper
/// makes things up in silence: "Thank you.", "Subtitles by...").
const SILENT_RMS: f32 = 0.004;

/// One phrase Whisper heard, in seconds of the whole song.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// The model's settings, from its `config.json` and
/// `generation_config.json`.
#[derive(Clone, Debug)]
pub struct Config {
    pub n_mels: usize,
    layers: usize,
    heads: usize,
    head_dim: usize,
    start_of_transcript: i64,
    end_of_text: i64,
    transcribe: i64,
    no_timestamps: i64,
    /// The first timestamp token (`<|0.00|>`); every token from here up is
    /// a timestamp.
    timestamp_begin: i64,
    /// `<|en|>` and so on.
    languages: HashMap<String, i64>,
    suppress: Vec<i64>,
    begin_suppress: Vec<i64>,
    /// The first timestamp may be at most this many steps in.
    max_initial_timestamp: i64,
}

impl Config {
    pub fn parse(config_json: &str, generation_json: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct C {
            num_mel_bins: usize,
            decoder_layers: usize,
            decoder_attention_heads: usize,
            d_model: usize,
        }
        #[derive(Deserialize)]
        struct G {
            decoder_start_token_id: i64,
            eos_token_id: i64,
            no_timestamps_token_id: i64,
            task_to_id: HashMap<String, i64>,
            lang_to_id: HashMap<String, i64>,
            #[serde(default)]
            suppress_tokens: Vec<i64>,
            #[serde(default)]
            begin_suppress_tokens: Vec<i64>,
            #[serde(default)]
            max_initial_timestamp_index: Option<i64>,
        }
        let c: C = serde_json::from_str(config_json).context("bad Whisper config.json")?;
        let g: G =
            serde_json::from_str(generation_json).context("bad Whisper generation_config.json")?;
        Ok(Self {
            n_mels: c.num_mel_bins,
            layers: c.decoder_layers,
            heads: c.decoder_attention_heads,
            head_dim: c.d_model / c.decoder_attention_heads.max(1),
            start_of_transcript: g.decoder_start_token_id,
            end_of_text: g.eos_token_id,
            transcribe: *g
                .task_to_id
                .get("transcribe")
                .context("no transcribe token")?,
            no_timestamps: g.no_timestamps_token_id,
            timestamp_begin: g.no_timestamps_token_id + 1,
            languages: g.lang_to_id,
            suppress: g.suppress_tokens,
            begin_suppress: g.begin_suppress_tokens,
            max_initial_timestamp: g.max_initial_timestamp_index.unwrap_or(50),
        })
    }

    /// The token for a language: `"en"` gives `<|en|>`.
    pub fn language(&self, code: &str) -> Option<i64> {
        self.languages.get(&format!("<|{code}|>")).copied()
    }
}

/// Turns token IDs back into text.
pub struct Tokens {
    /// Each token's bytes.
    bytes: HashMap<i64, Vec<u8>>,
}

/// GPT-2's byte-level BPE spells each byte as a printable character: the
/// printable Latin-1 ones as themselves, the rest from U+0100 up.
fn byte_for_char() -> HashMap<char, u8> {
    let mut printable: Vec<u8> = (b'!'..=b'~').collect();
    printable.extend(0xA1u8..=0xAC);
    printable.extend(0xAEu8..=0xFF);
    let mut map: HashMap<char, u8> = printable.iter().map(|&b| (b as char, b)).collect();
    let mut next = 0u32;
    for b in 0u8..=255 {
        if !printable.contains(&b) {
            map.insert(char::from_u32(256 + next).unwrap(), b);
            next += 1;
        }
    }
    map
}

impl Tokens {
    /// From the model's `vocab.json` (`{"token": id}`). Special tokens
    /// (`<|en|>`, timestamps) aren't in it and decode to nothing.
    pub fn parse(vocab_json: &str) -> Result<Self> {
        let raw: HashMap<String, i64> =
            serde_json::from_str(vocab_json).context("bad Whisper vocab.json")?;
        let map = byte_for_char();
        let bytes = raw
            .into_iter()
            .map(|(tok, id)| {
                let b = tok.chars().filter_map(|c| map.get(&c).copied()).collect();
                (id, b)
            })
            .collect();
        Ok(Self { bytes })
    }

    pub fn decode(&self, ids: &[i64]) -> String {
        let bytes: Vec<u8> = ids
            .iter()
            .filter_map(|id| self.bytes.get(id))
            .flatten()
            .copied()
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Mel band weights, `[n_mels][N_FFT / 2 + 1]`, as `librosa.filters.mel`
/// makes them by default (Slaney's mel scale and area normalization),
/// which is what Whisper was trained with.
fn mel_filters(n_mels: usize) -> Vec<Vec<f32>> {
    let to_mel = |hz: f64| {
        if hz < 1000.0 {
            hz * 3.0 / 200.0
        } else {
            15.0 + (hz / 1000.0).ln() / (6.4f64.ln() / 27.0)
        }
    };
    let to_hz = |mel: f64| {
        if mel < 15.0 {
            mel * 200.0 / 3.0
        } else {
            1000.0 * ((mel - 15.0) * (6.4f64.ln() / 27.0)).exp()
        }
    };
    let bins = N_FFT / 2 + 1;
    let fft_hz: Vec<f64> = (0..bins)
        .map(|k| k as f64 * SAMPLE_RATE as f64 / N_FFT as f64)
        .collect();
    let top = to_mel(SAMPLE_RATE as f64 / 2.0);
    let hz: Vec<f64> = (0..n_mels + 2)
        .map(|i| to_hz(top * i as f64 / (n_mels + 1) as f64))
        .collect();
    (0..n_mels)
        .map(|m| {
            let norm = 2.0 / (hz[m + 2] - hz[m]);
            fft_hz
                .iter()
                .map(|&f| {
                    let lower = (f - hz[m]) / (hz[m + 1] - hz[m]);
                    let upper = (hz[m + 2] - f) / (hz[m + 2] - hz[m + 1]);
                    (lower.min(upper).max(0.0) * norm) as f32
                })
                .collect()
        })
        .collect()
}

/// Whisper's input: the log-mel spectrogram of 30 s of audio.
pub struct Features {
    stft: Stft,
    filters: Vec<Vec<f32>>,
}

impl Features {
    pub fn new(n_mels: usize) -> Self {
        Self {
            stft: Stft::new(N_FFT, HOP),
            filters: mel_filters(n_mels),
        }
    }

    /// `[n_mels * 3000]`, band by band. `samples` (16 kHz mono) is padded
    /// with silence or cut to 30 s.
    pub fn of(&self, samples: &[f32]) -> Vec<f32> {
        let mut audio = samples[..samples.len().min(CHUNK_SAMPLES)].to_vec();
        audio.resize(CHUNK_SAMPLES, 0.0);
        // `torch.stft` with `center=True` gives one frame more than 3000;
        // Whisper drops the last.
        let spec = self.stft.forward(&audio);
        let n_mels = self.filters.len();
        let mut out = vec![0f32; n_mels * CHUNK_FRAMES];
        for (t, frame) in spec.iter().take(CHUNK_FRAMES).enumerate() {
            let power: Vec<f32> = frame.iter().map(|c| c.norm_sqr()).collect();
            for (m, w) in self.filters.iter().enumerate() {
                let e: f32 = w.iter().zip(&power).map(|(a, b)| a * b).sum();
                out[m * CHUNK_FRAMES + t] = e.max(1e-10).log10();
            }
        }
        let top = out.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        for v in &mut out {
            *v = ((*v).max(top - 8.0) + 4.0) / 4.0;
        }
        out
    }
}

/// Whisper's rules for what may come next, applied to `logits` (the
/// next token's scores) given the tokens written so far in this window
/// (after the prompt). From OpenAI's `ApplyTimestampRules`.
fn apply_rules(logits: &mut [f32], sampled: &[i64], cfg: &Config, max_timestamp: i64) {
    let ts = cfg.timestamp_begin as usize;
    let text_end = cfg.end_of_text as usize;
    let block = |l: &mut [f32], r: std::ops::Range<usize>| {
        let n = l.len();
        for v in &mut l[r.start.min(n)..r.end.min(n)] {
            *v = f32::NEG_INFINITY;
        }
    };
    for &s in &cfg.suppress {
        if let Some(v) = logits.get_mut(s as usize) {
            *v = f32::NEG_INFINITY;
        }
    }
    logits[cfg.no_timestamps as usize] = f32::NEG_INFINITY;
    if sampled.is_empty() {
        for &s in &cfg.begin_suppress {
            if let Some(v) = logits.get_mut(s as usize) {
                *v = f32::NEG_INFINITY;
            }
        }
        // It starts with a timestamp, early in the window.
        block(logits, 0..ts);
        let last_ok = ts + cfg.max_initial_timestamp as usize;
        block(logits, last_ok + 1..logits.len());
        return;
    }
    let is_ts = |t: i64| t >= cfg.timestamp_begin;
    let last_was_ts = is_ts(sampled[sampled.len() - 1]);
    let penult_was_ts = sampled.len() < 2 || is_ts(sampled[sampled.len() - 2]);
    if last_was_ts {
        if penult_was_ts {
            // A phrase just closed: text (or the end) comes next.
            block(logits, ts..logits.len());
        } else {
            // A phrase's end time must follow its text (or the end).
            block(logits, 0..text_end);
        }
    }
    // Times never go back (and a phrase can't end where it started).
    if let Some(&last_ts) = sampled.iter().rev().find(|&&t| is_ts(t)) {
        let from = if last_was_ts && !penult_was_ts {
            last_ts
        } else {
            last_ts + 1
        };
        block(logits, ts..from as usize);
    }
    // No times past the end of the audio in this window.
    block(
        logits,
        (ts as i64 + max_timestamp + 1) as usize..logits.len(),
    );
    // If a timestamp is likelier than any single word, it's a timestamp.
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if max == f32::NEG_INFINITY {
        return;
    }
    let log_sum = |r: &[f32]| {
        let s: f32 = r.iter().map(|v| (v - max).exp()).sum();
        s.ln() + max
    };
    let ts_mass = log_sum(&logits[ts..]);
    let best_text = logits[..ts]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    if ts_mass > best_text {
        block(logits, 0..ts);
    }
}

/// A window this much longer than its last phrase is read again from there.
const REREAD_AFTER_SECS: f64 = 5.0;

/// The words of a phrase, without what Whisper writes for things that
/// aren't words: `[Music]`, `(applause)`, `♪`, or just "Music".
fn sung_words(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            '♪' | '♫' | '♬' | '♩' => {}
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let bare: String = words
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    if matches!(
        bare.as_str(),
        "music" | "instrumental" | "applause" | "musicplaying"
    ) {
        String::new()
    } else {
        words
    }
}

/// The phrases in one window's tokens: `<|t0|> text <|t1|>` each. Returns
/// them (in window seconds) and where the next window should start, in
/// seconds: after the last whole phrase, or the whole window if it ended
/// cleanly.
fn phrases_in(tokens: &[i64], cfg: &Config, toks: &Tokens, window_secs: f64) -> (Vec<Phrase>, f64) {
    let is_ts = |t: i64| t >= cfg.timestamp_begin;
    let secs = |t: i64| (t - cfg.timestamp_begin) as f64 * TIME_STEP;
    let mut phrases = Vec::new();
    let mut start: Option<i64> = None;
    let mut text: Vec<i64> = Vec::new();
    let mut last_end = None;
    for &t in tokens {
        if t == cfg.end_of_text {
            break;
        }
        if is_ts(t) {
            match start {
                Some(s) if !text.is_empty() => {
                    let words = sung_words(&toks.decode(&text));
                    if !words.is_empty() {
                        phrases.push(Phrase {
                            start: secs(s),
                            end: secs(t),
                            text: words,
                        });
                    }
                    last_end = Some(secs(t));
                    start = None;
                    text.clear();
                }
                _ => start = Some(t),
            }
        } else if t < cfg.end_of_text {
            text.push(t);
        }
    }
    // A phrase left open (cut off at the window's end) is read again from
    // its start in the next window.
    let next = match (start, text.is_empty()) {
        (Some(s), false) => secs(s),
        _ => window_secs,
    };
    let next = match last_end {
        Some(e) if next < window_secs => next.max(e),
        // Whisper often hears an intro as "Music" and then calls the
        // window done: whatever's sung after that would be skipped. So a
        // window that ends more than a few seconds after the last phrase
        // is read again from there.
        Some(e) if window_secs - e > REREAD_AFTER_SECS => e,
        _ => next,
    };
    (phrases, next)
}

pub struct Whisper {
    encoder: Session,
    decoder: Session,
    cfg: Config,
    tokens: Tokens,
    features: Features,
}

/// The model's files.
pub struct Files<'a> {
    pub encoder: &'a Path,
    pub decoder: &'a Path,
    pub config_json: &'a str,
    pub generation_json: &'a str,
    pub vocab_json: &'a str,
}

impl Whisper {
    pub fn load(files: Files) -> Result<Self> {
        crate::onnxrt::ensure_loaded()?;
        let cfg = Config::parse(files.config_json, files.generation_json)?;
        let tokens = Tokens::parse(files.vocab_json)?;
        let session = |p: &Path| -> Result<Session> {
            Session::builder()
                .map_err(|e| anyhow::anyhow!("ONNX Runtime: {e}"))?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .map_err(|e| anyhow::anyhow!("ONNX Runtime: {e}"))?
                .commit_from_file(p)
                .map_err(|e| anyhow::anyhow!("couldn't load {}: {e}", p.display()))
        };
        Ok(Self {
            encoder: session(files.encoder)?,
            decoder: session(files.decoder)?,
            features: Features::new(cfg.n_mels),
            cfg,
            tokens,
        })
    }

    /// Writes out what's sung in `samples` (16 kHz mono, ideally the
    /// separated vocals), in phrases with song times. `language`: `"en"`
    /// and so on. `on_progress` gets 0 to 1; `cancel` stops it between
    /// windows.
    pub fn transcribe(
        &mut self,
        samples: &[f32],
        language: &str,
        mut on_progress: impl FnMut(f32),
        cancel: &AtomicBool,
    ) -> Result<Vec<Phrase>> {
        let lang = self
            .cfg
            .language(language)
            .with_context(|| format!("Whisper doesn't know the language {language}"))?;
        let prompt = [self.cfg.start_of_transcript, lang, self.cfg.transcribe];
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut out = Vec::new();
        let mut seek = 0usize;
        while seek + SAMPLE_RATE / 2 < samples.len() {
            if cancel.load(Ordering::Relaxed) {
                anyhow::bail!("stopped");
            }
            on_progress(seek as f32 / samples.len() as f32);
            let window = &samples[seek..(seek + CHUNK_SAMPLES).min(samples.len())];
            let window_secs = window.len() as f64 / SAMPLE_RATE as f64;
            if rms(window) < SILENT_RMS {
                seek += window.len();
                continue;
            }
            let max_ts = (window_secs / TIME_STEP).floor() as i64;
            let hidden = self.encode(window)?;
            // OpenAI's fallback: a result that repeats itself or that the
            // model isn't sure of is decoded again, a little less strictly
            // each time.
            let mut tried = None;
            for &temperature in &TEMPERATURES {
                let d = self.decode(&hidden, &prompt, max_ts, temperature, &mut rng)?;
                let text = self.tokens.decode(&d.tokens);
                let silence = d.no_speech > NO_SPEECH;
                let good =
                    compression_ratio(&text) <= MAX_COMPRESSION && d.avg_logprob >= MIN_AVG_LOGPROB;
                tried = Some(d);
                if good || silence {
                    break;
                }
            }
            let d = tried.expect("at least one temperature");
            // Probably no singing, and nothing it's sure of: skip it.
            if d.no_speech > NO_SPEECH && d.avg_logprob < MIN_AVG_LOGPROB {
                seek += window.len();
                continue;
            }
            let (phrases, next) = phrases_in(&d.tokens, &self.cfg, &self.tokens, window_secs);
            let offset = seek as f64 / SAMPLE_RATE as f64;
            for p in phrases {
                out.push(Phrase {
                    start: offset + p.start,
                    end: offset + p.end.min(window_secs),
                    text: p.text,
                });
            }
            // On to where the model says (at least a second on, so it can't
            // stall), or the next window.
            let advance = if (1.0..window_secs).contains(&next) {
                (next * SAMPLE_RATE as f64) as usize
            } else {
                window.len()
            };
            seek += advance.clamp(SAMPLE_RATE.min(window.len()), window.len());
        }
        on_progress(1.0);
        Ok(out)
    }

    /// The encoder, for one window of up to 30 s.
    fn encode(&mut self, window: &[f32]) -> Result<DynValue> {
        let features = self.features.of(window);
        let input = Tensor::from_array(([1usize, self.cfg.n_mels, CHUNK_FRAMES], features))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut enc = self
            .encoder
            .run(ort::inputs!["input_features" => input])
            .map_err(|e| anyhow::anyhow!("Whisper encoder: {e}"))?;
        enc.remove("last_hidden_state")
            .context("no last_hidden_state")
    }

    /// The decoder, a token at a time, under Whisper's rules. `temperature`
    /// 0 takes the likeliest token each time; above that, it picks at
    /// random, likelier ones more often.
    fn decode(
        &mut self,
        hidden: &DynValue,
        prompt: &[i64],
        max_ts: i64,
        temperature: f32,
        rng: &mut Rng,
    ) -> Result<Decoded> {
        let cfg = self.cfg.clone();
        let empty = || -> Result<DynValue> {
            Ok(
                Tensor::from_array(([1usize, cfg.heads, 0, cfg.head_dim], Vec::<f32>::new()))
                    .map_err(|e| anyhow::anyhow!("{e}"))?
                    .into_dyn(),
            )
        };
        // Per layer: decoder key, decoder value, encoder key, encoder value.
        let mut past: Vec<[DynValue; 4]> = (0..cfg.layers)
            .map(|_| Ok([empty()?, empty()?, empty()?, empty()?]))
            .collect::<Result<_>>()?;
        let mut sampled: Vec<i64> = Vec::new();
        let mut logprob_sum = 0.0f64;
        let mut no_speech = 0.0f32;
        let mut next_input: Vec<i64> = prompt.to_vec();
        for step in 0..MAX_TOKENS {
            let ids = Tensor::from_array(([1usize, next_input.len()], next_input.clone()))
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let cache = Tensor::from_array(([1usize], vec![step > 0]))
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let mut inputs: Vec<(String, ort::session::SessionInputValue)> = vec![
                ("input_ids".into(), ids.into()),
                ("encoder_hidden_states".into(), hidden.into()),
                ("use_cache_branch".into(), cache.into()),
            ];
            for (i, kv) in past.iter().enumerate() {
                for (j, name) in KV_NAMES.iter().enumerate() {
                    inputs.push((format!("past_key_values.{i}.{name}"), (&kv[j]).into()));
                }
            }
            let mut outs = self
                .decoder
                .run(inputs)
                .map_err(|e| anyhow::anyhow!("Whisper decoder: {e}"))?;
            let (shape, data) = outs["logits"]
                .try_extract_tensor::<f32>()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let vocab = shape[2] as usize;
            let last = (shape[1] as usize).saturating_sub(1);
            let mut logits = data[last * vocab..(last + 1) * vocab].to_vec();
            if step == 0 {
                // How likely "no speech here" is, given the prompt.
                let probs = softmax(&logits, 1.0);
                no_speech = probs
                    .get((cfg.no_timestamps - 1) as usize)
                    .copied()
                    .unwrap_or(0.0);
            }
            let mut new_past = Vec::with_capacity(cfg.layers);
            for (i, old) in past.into_iter().enumerate() {
                let mut take = |name: &str| outs.remove(format!("present.{i}.{name}"));
                let [_, _, ek, ev] = old;
                let dk = take("decoder.key").context("no present key")?;
                let dv = take("decoder.value").context("no present value")?;
                // The audio's keys and values are made on the first step
                // and kept.
                let (ek, ev) = if step == 0 {
                    (
                        take("encoder.key").context("no encoder key")?,
                        take("encoder.value").context("no encoder value")?,
                    )
                } else {
                    (ek, ev)
                };
                new_past.push([dk, dv, ek, ev]);
            }
            past = new_past;
            drop(outs);

            apply_rules(&mut logits, &sampled, &cfg, max_ts);
            let probs = softmax(&logits, 1.0);
            let token = if temperature <= 0.0 {
                argmax(&logits)
            } else {
                rng.pick(&softmax(&logits, temperature))
            };
            logprob_sum += (probs[token].max(1e-30) as f64).ln();
            let token = token as i64;
            sampled.push(token);
            if token == cfg.end_of_text {
                break;
            }
            next_input = vec![token];
        }
        Ok(Decoded {
            avg_logprob: logprob_sum / (sampled.len() + 1) as f64,
            tokens: sampled,
            no_speech,
        })
    }
}

const KV_NAMES: [&str; 4] = [
    "decoder.key",
    "decoder.value",
    "encoder.key",
    "encoder.value",
];

/// OpenAI's defaults for the fallback.
const TEMPERATURES: [f32; 6] = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0];
/// Text that zlib squeezes more than this is repeating itself.
const MAX_COMPRESSION: f64 = 2.4;
/// The model's average log-probability for its tokens below this: unsure.
const MIN_AVG_LOGPROB: f64 = -1.0;
/// "No speech" likelier than this (and unsure): no singing here.
const NO_SPEECH: f32 = 0.6;

/// One decoding of a window.
struct Decoded {
    tokens: Vec<i64>,
    avg_logprob: f64,
    no_speech: f32,
}

/// How much zlib squeezes `text`: repeating text squeezes a lot.
fn compression_ratio(text: &str) -> f64 {
    use std::io::Write;
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return 0.0;
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = z.write_all(bytes);
    let packed = z.finish().map(|v| v.len()).unwrap_or(bytes.len());
    bytes.len() as f64 / packed.max(1) as f64
}

fn softmax(logits: &[f32], temperature: f32) -> Vec<f32> {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let e: Vec<f32> = logits
        .iter()
        .map(|&v| ((v - max) / temperature).exp())
        .collect();
    let sum: f32 = e.iter().sum();
    e.into_iter().map(|v| v / sum).collect()
}

fn argmax(v: &[f32]) -> usize {
    v.iter()
        .enumerate()
        .fold((0usize, f32::NEG_INFINITY), |b, (i, &x)| {
            if x > b.1 {
                (i, x)
            } else {
                b
            }
        })
        .0
}

/// A small random number maker (xorshift), seeded the same every time so a
/// song always comes out the same.
struct Rng(u64);

impl Rng {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// An index, each as likely as its probability.
    fn pick(&mut self, probs: &[f32]) -> usize {
        let mut r = self.next_f32();
        for (i, &p) in probs.iter().enumerate() {
            if r < p {
                return i;
            }
            r -= p;
        }
        argmax(probs)
    }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str =
        r#"{"num_mel_bins":80,"decoder_layers":2,"decoder_attention_heads":4,"d_model":256}"#;
    const GENERATION: &str = r#"{"decoder_start_token_id":50258,"eos_token_id":50257,
        "no_timestamps_token_id":50363,"task_to_id":{"transcribe":50359,"translate":50358},
        "lang_to_id":{"<|en|>":50259,"<|de|>":50261},"suppress_tokens":[1,2],
        "begin_suppress_tokens":[220,50257],"max_initial_timestamp_index":50}"#;

    #[test]
    fn repeating_text_squeezes_more() {
        let looped = "It's a good day, it's a good day. ".repeat(14);
        assert!(compression_ratio(&looped) > MAX_COMPRESSION);
        let verse = "Through days of thunders, continuing stolid smiles to wear, we're going \
                     on, we nearly carried it to the end";
        assert!(compression_ratio(verse) < MAX_COMPRESSION);
    }

    #[test]
    fn random_picks_follow_the_odds_and_repeat() {
        let mut a = Rng(7);
        let probs = [0.1f32, 0.0, 0.9];
        let picks: Vec<usize> = (0..1000).map(|_| a.pick(&probs)).collect();
        assert!(!picks.contains(&1));
        let twos = picks.iter().filter(|&&p| p == 2).count();
        assert!((850..950).contains(&twos), "{twos}");
        let mut b = Rng(7);
        assert_eq!(
            picks[..10],
            (0..10).map(|_| b.pick(&probs)).collect::<Vec<_>>()[..]
        );
        let s = softmax(&[1.0, 2.0, f32::NEG_INFINITY], 1.0);
        assert!((s.iter().sum::<f32>() - 1.0).abs() < 1e-6 && s[2] == 0.0);
    }

    #[test]
    fn labels_that_arent_words_are_dropped() {
        assert_eq!(sung_words(" ♪ Hello (oh) there [Music] ♪"), "Hello there");
        assert_eq!(sung_words("Music"), "");
        assert_eq!(sung_words(" [MUSIC PLAYING]"), "");
        assert_eq!(sung_words("Music to my ears"), "Music to my ears");
    }

    #[test]
    fn the_settings_are_read() {
        let c = Config::parse(CONFIG, GENERATION).unwrap();
        assert_eq!((c.n_mels, c.layers, c.heads, c.head_dim), (80, 2, 4, 64));
        assert_eq!(c.timestamp_begin, 50364);
        assert_eq!(c.language("en"), Some(50259));
        assert_eq!(c.language("xx"), None);
    }

    #[test]
    fn tokens_turn_back_into_text() {
        // "Ġ" is how GPT-2 spells a space; "Ã©" is é's two bytes.
        let t = Tokens::parse(r#"{"Hello":0,"Ġcaf":1,"Ã©":2,"!":3}"#).unwrap();
        assert_eq!(t.decode(&[0, 1, 2, 3]), "Hello café!");
        // Special tokens aren't in the vocabulary and add nothing.
        assert_eq!(t.decode(&[0, 50364, 3]), "Hello!");
    }

    #[test]
    fn the_mel_bands_match_librosa() {
        // librosa.filters.mel(sr=16000, n_fft=400, n_mels=80): band 0
        // peaks at bin 1 (40 Hz) with 0.02486, band 79 covers the top.
        let f = mel_filters(80);
        assert_eq!((f.len(), f[0].len()), (80, 201));
        assert!((f[0][1] - 0.024_862).abs() < 1e-4, "{}", f[0][1]);
        assert_eq!(f[0][0], 0.0);
        assert!(f[79][195] > 0.0 && f[79][200] < f[79][195]);
        // Every bin up to 8 kHz is in some band.
        assert!((1..200).all(|k| f.iter().any(|b| b[k] > 0.0)));
    }

    #[test]
    fn the_features_are_scaled_like_whispers() {
        let feats = Features::new(80);
        // One second of a 440 Hz tone, then silence.
        let tone: Vec<f32> = (0..SAMPLE_RATE)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / SAMPLE_RATE as f32).sin() * 0.5)
            .collect();
        let f = feats.of(&tone);
        assert_eq!(f.len(), 80 * 3000);
        let top = f.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let bottom = f.iter().copied().fold(f32::INFINITY, f32::min);
        // Clamped 8 (in log10) below the top, then /4: a range of 2.
        assert!((top - bottom - 2.0).abs() < 1e-4, "{top} {bottom}");
        // The silence is at the floor; the tone's band is near the top.
        assert_eq!(f[2999], bottom);
    }

    fn cfg() -> Config {
        Config::parse(CONFIG, GENERATION).unwrap()
    }

    #[test]
    fn it_starts_with_an_early_time_and_times_come_in_pairs() {
        let c = cfg();
        let ts = c.timestamp_begin as usize;
        let mut l = vec![0.0f32; ts + 1501];
        apply_rules(&mut l, &[], &c, 1500);
        // Only timestamps 0..=50 (the first second) are allowed first.
        assert!(l[..ts].iter().all(|v| v.is_infinite()));
        assert!(l[ts..=ts + 50].iter().all(|v| v.is_finite()));
        assert!(l[ts + 51..].iter().all(|v| v.is_infinite()));

        // After <|1.00|> hello <|2.00|>: a phrase is open... no: closed
        // by the second time, so the next may be text or a new start, not
        // before 2.00.
        let hello = 100i64;
        let t = |s: f64| c.timestamp_begin + (s / TIME_STEP) as i64;
        let mut l = vec![0.0f32; ts + 1501];
        apply_rules(&mut l, &[t(1.0), hello, t(2.0)], &c, 1500);
        assert!(l[(t(1.5)) as usize].is_infinite());
        assert!(
            l[(t(2.0)) as usize].is_finite(),
            "a new phrase may start where one ended"
        );
        assert!(
            l[hello as usize].is_infinite(),
            "text after a lone end time isn't allowed"
        );

        // After a start time and a new start: text must come.
        let mut l = vec![0.0f32; ts + 1501];
        apply_rules(&mut l, &[t(1.0), hello, t(2.0), t(2.5)], &c, 1500);
        assert!(l[ts..].iter().all(|v| v.is_infinite()));
        assert!(l[hello as usize].is_finite());

        // No time past the window's end.
        let mut l = vec![0.0f32; ts + 1501];
        apply_rules(&mut l, &[t(1.0), hello], &c, 500);
        assert!(l[ts + 501..].iter().all(|v| v.is_infinite()));
    }

    /// The share of words wrong (missing, extra or misheard) in `heard`
    /// against `real`: the "word error rate".
    fn word_error_rate(real: &[String], heard: &[String]) -> f64 {
        let mut prev: Vec<usize> = (0..=heard.len()).collect();
        for (i, r) in real.iter().enumerate() {
            let mut row = vec![i + 1; heard.len() + 1];
            for (j, h) in heard.iter().enumerate() {
                row[j + 1] = (prev[j] + usize::from(r != h))
                    .min(prev[j + 1] + 1)
                    .min(row[j] + 1);
            }
            prev = row;
        }
        prev[heard.len()] as f64 / real.len().max(1) as f64
    }

    fn plain_words(text: &str) -> Vec<String> {
        text.split_whitespace()
            .map(|w| {
                w.chars()
                    .filter(|c| c.is_alphanumeric() || *c == '\'')
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
            })
            .filter(|w| !w.is_empty())
            .collect()
    }

    #[test]
    fn word_errors_are_counted() {
        let w = |s: &str| plain_words(s);
        assert_eq!(word_error_rate(&w("a b c d"), &w("a b c d")), 0.0);
        assert_eq!(word_error_rate(&w("a b c d"), &w("a x c")), 0.5);
        assert_eq!(word_error_rate(&w("a b"), &w("")), 1.0);
    }

    /// How well songs are written out from their vocals:
    /// `WHISPER_DIR=<folder with the model's files> TRANSCRIBE_DIR=<folder
    /// of song.mp3 + song.txt lyrics> cargo test --release -- --ignored
    /// --nocapture whisper_writes_out_songs`. Keeps each song's separated
    /// vocals beside it (`song.vocals.wav`) for the next run.
    #[test]
    #[ignore]
    fn whisper_writes_out_songs() {
        use std::path::PathBuf;
        let model = PathBuf::from(std::env::var("WHISPER_DIR").expect("set WHISPER_DIR"));
        let dir = PathBuf::from(std::env::var("TRANSCRIBE_DIR").expect("set TRANSCRIBE_DIR"));
        let read = |f: &str| std::fs::read_to_string(model.join(f)).unwrap();
        let pick = |names: &[&str]| {
            names
                .iter()
                .map(|n| model.join(n))
                .find(|p| p.exists())
                .unwrap_or_else(|| panic!("none of {names:?} in WHISPER_DIR"))
        };
        let (enc, dec) = (
            pick(&[
                "encoder_model_q4.onnx",
                "encoder_model_int8.onnx",
                "encoder_model.onnx",
            ]),
            pick(&[
                "decoder_model_merged_int8.onnx",
                "decoder_model_merged_q4.onnx",
            ]),
        );
        let (cfg, gen, voc) = (
            read("config.json"),
            read("generation_config.json"),
            read("vocab.json"),
        );
        let mut w = Whisper::load(Files {
            encoder: &enc,
            decoder: &dec,
            config_json: &cfg,
            generation_json: &gen,
            vocab_json: &voc,
        })
        .unwrap();
        eprintln!("model: {} + {}", enc.display(), dec.display());
        let mut songs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "mp3"))
            .collect();
        songs.sort();
        let never = AtomicBool::new(false);
        let mut all = Vec::new();
        for song in songs {
            let real = plain_words(&std::fs::read_to_string(song.with_extension("txt")).unwrap());
            let vocals = song.with_extension("vocals.wav");
            if !vocals.exists() {
                let tmp = crate::vocals::separate_vocals_to_temp_wav(
                    &song,
                    crate::mdx::MdxModel::default(),
                    |_| {},
                )
                .unwrap();
                std::fs::copy(&tmp, &vocals).unwrap();
                let _ = std::fs::remove_file(&tmp);
            }
            let samples = crate::align::load_mono_16k(&vocals).unwrap();
            let started = std::time::Instant::now();
            let phrases = w.transcribe(&samples, "en", |_| {}, &never).unwrap();
            let text: Vec<&str> = phrases.iter().map(|p| p.text.as_str()).collect();
            let heard = plain_words(&text.join(" "));
            let wer = word_error_rate(&real, &heard);
            all.push(wer);
            eprintln!(
                "\n{}: {} real words, {} heard, {:.0}% wrong; {:.0} s for {:.0} s of song",
                song.file_stem().unwrap().to_string_lossy(),
                real.len(),
                heard.len(),
                wer * 100.0,
                started.elapsed().as_secs_f64(),
                samples.len() as f64 / SAMPLE_RATE as f64,
            );
            for p in phrases
                .iter()
                .take(if std::env::var("ALL_PHRASES").is_ok() {
                    999
                } else {
                    8
                })
            {
                eprintln!("  {:6.1}-{:6.1}  {}", p.start, p.end, p.text);
            }
            eprintln!("  real: {}", real[..real.len().min(30)].join(" "));
        }
        eprintln!(
            "\naverage: {:.0}% of words wrong",
            all.iter().sum::<f64>() / all.len().max(1) as f64 * 100.0
        );
    }

    #[test]
    fn phrases_are_read_and_a_cut_off_one_is_read_again() {
        let c = cfg();
        let toks = Tokens::parse(r#"{"Ġhi":10,"Ġthere":11,"Ġagain":12}"#).unwrap();
        let t = |s: f64| c.timestamp_begin + (s / TIME_STEP).round() as i64;
        let eot = c.end_of_text;
        // Two whole phrases, then the end: the next window starts after 30 s.
        let (p, next) = phrases_in(
            &[t(1.0), 10, 11, t(2.5), t(3.0), 12, t(4.0), eot],
            &c,
            &toks,
            30.0,
        );
        assert_eq!(
            p,
            [
                Phrase {
                    start: 1.0,
                    end: 2.5,
                    text: "hi there".into()
                },
                Phrase {
                    start: 3.0,
                    end: 4.0,
                    text: "again".into()
                },
            ]
        );
        // It called the window done at 4 s of 30: read again from there
        // (Whisper does that after "Music" for an intro).
        assert!((next - 4.0).abs() < 1e-9, "{next}");
        // Done near the window's end: on to the next window.
        let (_, next) = phrases_in(&[t(20.0), 10, t(27.0), eot], &c, &toks, 30.0);
        assert_eq!(next, 30.0);
        // A phrase cut off by the window: read again from where it began.
        let (p, next) = phrases_in(&[t(1.0), 10, t(2.5), t(27.0), 11], &c, &toks, 30.0);
        assert_eq!(p.len(), 1);
        assert!((next - 27.0).abs() < 1e-9, "{next}");
    }
}
