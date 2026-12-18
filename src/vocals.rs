//! Removes vocals from the loaded audio via real ML source separation -
//! native Rust, running real UVR-MDX-NET ONNX weights through `ort` (ONNX
//! Runtime) directly (see `mdx.rs` for the separation algorithm, its
//! selectable [`crate::mdx::MdxModel`]s, and `stft.rs` for the STFT/
//! ISTFT). This used to shell out to the `audio-separator` Python CLI;
//! now nothing needs to be installed separately - the model ships with
//! the app (see `model_assets.rs`) and inference runs in-process.
//!
//! Produces *both* stems from a single separation pass - whichever one
//! the loaded model doesn't output directly is derived from the other by
//! subtraction (see `mdx.rs`), not a second, independently expensive
//! model run, so exposing both here costs nothing extra over the old
//! instrumental-only feature.

use crate::mdx::{MdxModel, MdxSeparator};
use crate::model_assets;
use anyhow::{Context, Result};
use rodio::Source;
use rubato::audioadapter::Adapter;
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler, WindowFunction};
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// UVR-MDX-NET-Inst_HQ_3 (like every MDX-Net model) is trained on fixed
/// 44.1kHz audio - input at any other rate is resampled to this before
/// separation (see `resample_to`).
const MODEL_SAMPLE_RATE: u32 = 44_100;

/// The result of one separation pass - both stems, same sample rate as
/// [`MODEL_SAMPLE_RATE`].
pub struct Separation {
    pub sample_rate: u32,
    /// Music with vocals removed.
    pub instrumental: [Vec<f32>; 2],
    /// Vocals only.
    pub vocals: [Vec<f32>; 2],
}

/// Same as [`load_separator_with_model`], using [`MdxModel::InstHq3`] -
/// the "Instrumental audio"/"Vocals audio" export checkboxes and video
/// export's "Remove vocals" all go through this one, unconditionally, not
/// the model picker next to auto-align's own "isolate vocals" step (see
/// `main.rs`'s `start_word_alignment`) - kept deliberately separate so
/// experimenting with a different model there can never change what an
/// export actually produces.
pub fn load_separator() -> Result<MdxSeparator> {
    load_separator_with_model(MdxModel::InstHq3)
}

/// Locates (bundled, cached, or freshly downloaded - see `model_assets.rs`)
/// `model` and loads it. Callers that only need one separation can skip
/// this and just call [`separate`]; this exists so a caller doing several
/// in a row (e.g. instrumental export *and* video vocal removal in the
/// same export run) can load the ~65MB model once and reuse it, instead
/// of paying that cost twice.
pub fn load_separator_with_model(model: MdxModel) -> Result<MdxSeparator> {
    let model_path = model_assets::resolve_model(
        model.filename(),
        model.download_url(),
        model.download_sha256(),
    )
    .context("couldn't locate or download the vocal separation model")?;
    MdxSeparator::load(&model_path, model)
}

/// Separates `input_path` into instrumental and vocals, calling
/// `on_progress(0.0..=1.0)` as it goes.
pub fn separate(
    separator: &mut MdxSeparator,
    input_path: &Path,
    on_progress: impl FnMut(f32),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Separation> {
    let mix = load_stereo_44100(input_path)?;
    crate::cancel::check(cancel)?;
    let result = separator
        .separate(&mix, on_progress, cancel)
        .context("vocal separation failed")?;
    Ok(Separation {
        sample_rate: MODEL_SAMPLE_RATE,
        instrumental: result.instrumental,
        vocals: result.vocals,
    })
}

/// Separates `input_path` and writes just the vocals stem out to a fresh
/// temp WAV file, returning its path - used by `align.rs`'s auto-align
/// (via `main.rs`'s `start_word_alignment`) to run forced alignment
/// against isolated vocals instead of the full mix, since the CTC speech
/// model aligns more reliably without instrumentation underneath the
/// singing. `model` is auto-align's own selectable "vocal isolation
/// model" (defaults to [`MdxModel::InstHq3`], same as everything else -
/// see that enum's docs), independent of [`load_separator`]'s own fixed
/// choice for the general export checkboxes. The caller owns the
/// returned path and is responsible for deleting it once alignment is
/// done with it (this doesn't clean up after itself, the same way
/// `write_stem_to_file`'s own intermediate `.wav.tmp` only cleans up the
/// one it makes internally, not this one).
pub fn separate_vocals_to_temp_wav(
    input_path: &Path,
    model: MdxModel,
    on_progress: impl FnMut(f32),
) -> Result<PathBuf> {
    let mut separator = load_separator_with_model(model)?;
    // Auto-align has no Cancel button: nothing ever sets this.
    let never = std::sync::atomic::AtomicBool::new(false);
    let separation = separate(&mut separator, input_path, on_progress, &never)?;
    let tmp_path = std::env::temp_dir().join(format!(
        "abyssal-cdg-align-vocals-{}.wav",
        std::process::id()
    ));
    write_stem_to_file(&separation.vocals, separation.sample_rate, &tmp_path)?;
    Ok(tmp_path)
}

/// How far each "keep original vocals" section is widened before its
/// start, in seconds - a tapped line start tends to land a little after
/// the first consonant, so without this the very start of the word would
/// still be removed.
pub const KEEP_PAD_BEFORE: f64 = 0.15;
/// How far each kept section is widened after its end, in seconds -
/// speech tails off (breath, reverb) past where the end was tapped.
pub const KEEP_PAD_AFTER: f64 = 0.25;
/// Length of the fade in and out of the original vocals at each edge of a
/// kept section, in seconds. A hard switch would click; this is short
/// enough not to be heard as a fade.
const KEEP_FADE: f64 = 0.04;

/// The sections of a song where vocal removal should leave the original
/// voice in (spoken parts, samples, backing vocals the singer won't
/// perform), in seconds. Only buildable through [`KeepRanges::new`], which
/// pads, sorts and merges them, so [`mix_keep_ranges`] can rely on the
/// sections never overlapping - not even their fades.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeepRanges(Vec<(f64, f64)>);

impl KeepRanges {
    /// Builds the final sections from raw `(start, end)` pairs, in any
    /// order: each is widened by [`KEEP_PAD_BEFORE`]/[`KEEP_PAD_AFTER`]
    /// (never below 0), then any that overlap or sit too close for their
    /// fades not to overlap (under 2 × [`KEEP_FADE`] apart) are merged
    /// into one. Pairs that aren't finite or don't run forwards
    /// (`end <= start`) are dropped. Ends past the song's length are fine -
    /// [`mix_keep_ranges`] clamps to the audio.
    pub fn new(raw: impl IntoIterator<Item = (f64, f64)>) -> Self {
        let mut padded: Vec<(f64, f64)> = raw
            .into_iter()
            .filter(|&(s, e)| s.is_finite() && e.is_finite() && e > s)
            .map(|(s, e)| ((s - KEEP_PAD_BEFORE).max(0.0), e + KEEP_PAD_AFTER))
            .collect();
        padded.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut merged: Vec<(f64, f64)> = Vec::with_capacity(padded.len());
        for (s, e) in padded {
            match merged.last_mut() {
                Some(last) if s - last.1 < 2.0 * KEEP_FADE => last.1 = last.1.max(e),
                _ => merged.push((s, e)),
            }
        }
        Self(merged)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn as_slice(&self) -> &[(f64, f64)] {
        &self.0
    }
}

/// The instrumental stem with the original vocals faded back in over each
/// of `ranges` - what "remove vocals" exports once some sections are
/// marked to keep their voice. Each section gets the full vocals from its
/// start to its end, plus a [`KEEP_FADE`] linear fade in just before and
/// out just after.
///
/// With [`MdxModel::InstHq3`] (what every export uses) the vocals stem is
/// the mix minus the instrumental (see `mdx.rs`), so inside a kept section
/// this is the original mix exactly, and a linear fade keeps the level
/// steady across the edge since the two parts always sum back to the mix.
///
/// Only the kept sections (and their fades) are touched, so this costs a
/// copy of the instrumental plus work proportional to the kept audio, not
/// the whole song. Empty `ranges` returns the instrumental unchanged.
pub fn mix_keep_ranges(sep: &Separation, ranges: &KeepRanges) -> [Vec<f32>; 2] {
    let mut out = sep.instrumental.clone();
    let rate = f64::from(sep.sample_rate);
    let fade = (KEEP_FADE * rate).round() as usize;
    let to_sample = |t: f64| (t * rate).round() as usize;

    for (out_ch, vox_ch) in out.iter_mut().zip(&sep.vocals) {
        let len = out_ch.len().min(vox_ch.len());
        for &(start, end) in ranges.as_slice() {
            let s = to_sample(start);
            let e = to_sample(end);
            // Fade in over [s - fade, s), full over [s, e), fade out over
            // [e, e + fade). Each fade's gain steps by 1/fade per sample,
            // reaching 1 at s and 0 at e + fade.
            let first = s.saturating_sub(fade);
            let last = e.saturating_add(fade).min(len);
            for n in first..last {
                let gain = if n < s {
                    (n + fade - s) as f32 / fade as f32
                } else if n < e {
                    1.0
                } else {
                    1.0 - (n - e) as f32 / fade as f32
                };
                out_ch[n] += gain * vox_ch[n];
            }
        }
    }
    out
}

/// Writes one stem to `output_path` (format inferred from its extension -
/// `.wav` is written directly, anything else is converted from an
/// intermediate WAV via `ffmpeg`, the same one the video exporter already
/// depends on).
pub fn write_stem_to_file(
    stem: &[Vec<f32>; 2],
    sample_rate: u32,
    output_path: &Path,
) -> Result<()> {
    let ext = output_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("wav")
        .to_ascii_lowercase();

    if ext == "wav" {
        write_wav(stem, sample_rate, output_path)
    } else {
        let tmp = output_path.with_extension("wav.tmp");
        write_wav(stem, sample_rate, &tmp)?;
        let result = encode_via_ffmpeg(&tmp, output_path, &ext);
        let _ = std::fs::remove_file(&tmp);
        result
    }
}

fn write_wav(stem: &[Vec<f32>; 2], sample_rate: u32, path: &Path) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .with_context(|| format!("failed to create {}", path.display()))?;
    for (&l, &r) in stem[0].iter().zip(stem[1].iter()) {
        writer.write_sample(l)?;
        writer.write_sample(r)?;
    }
    writer
        .finalize()
        .with_context(|| format!("failed to finalize {}", path.display()))?;
    Ok(())
}

/// Converts a WAV to another format via `ffmpeg` - this app still shells
/// out to it for video export (see `video.rs`), so this doesn't add a new
/// runtime dependency, just reuses the one that's still there until that's
/// addressed separately. ffmpeg reads any input format, so the MP3+G zip
/// export also uses this to turn a non-MP3 source song into an `.mp3`.
pub fn encode_via_ffmpeg(wav_path: &Path, output_path: &Path, ext: &str) -> Result<()> {
    run_ffmpeg_audio(wav_path, output_path, ext, &[])
}

/// Writes `input` (any format ffmpeg reads) to `output_wav` as a 32-bit
/// float WAV with `secs` of silence added at the start - the export
/// lead-in (see `lyrics::LeadInSettings`). Every channel is delayed by the
/// same whole number of milliseconds.
pub fn pad_with_silence(input: &Path, output_wav: &Path, secs: f64) -> Result<()> {
    let ms = (secs * 1000.0).round().max(0.0) as u64;
    run_ffmpeg_audio(
        input,
        output_wav,
        "wav",
        &[
            "-af".to_string(),
            format!("adelay=delays={ms}:all=1"),
            "-c:a".to_string(),
            "pcm_f32le".to_string(),
        ],
    )
}

fn run_ffmpeg_audio(input: &Path, output_path: &Path, ext: &str, extra: &[String]) -> Result<()> {
    let mut cmd = crate::ffmpeg_path::command()?;
    cmd.args(["-y", "-i"]).arg(input);
    // Audio only: a source song with embedded cover art (an "attached pic"
    // stream in a FLAC/M4A) would otherwise be mapped into the output as a
    // video stream, and the mp3 muxer then wants a PNG encoder that some
    // ffmpeg builds don't ship - "Encoder not found".
    cmd.args(["-map", "0:a:0", "-vn"]);
    cmd.args(extra);
    if ext == "mp3" {
        cmd.args(["-b:a", "320k"]);
    }
    cmd.arg(output_path);

    let output = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .context("failed to launch ffmpeg")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.lines().rev().take(20).collect::<Vec<_>>().join("\n");
        anyhow::bail!("ffmpeg failed to encode {}:\n{tail}", output_path.display());
    }
    Ok(())
}

/// Decodes `path` fully to 44.1kHz stereo `f32` samples in `[-1.0, 1.0]`,
/// resampling if the source isn't already at that rate and duplicating a
/// mono source to both channels.
fn load_stereo_44100(path: &Path) -> Result<[Vec<f32>; 2]> {
    let source = crate::audio::open_decoder(path)?;
    let channels = source.channels().max(1) as usize;
    let sample_rate = source.sample_rate().max(1);

    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut frame = vec![0f32; channels];
    let mut pos = 0usize;
    for sample in source {
        frame[pos] = sample as f32 / i16::MAX as f32;
        pos += 1;
        if pos < channels {
            continue;
        }
        pos = 0;
        if channels == 1 {
            left.push(frame[0]);
            right.push(frame[0]);
        } else {
            left.push(frame[0]);
            right.push(frame[1]);
        }
    }

    if sample_rate == MODEL_SAMPLE_RATE {
        Ok([left, right])
    } else {
        resample_to_44100(left, right, sample_rate)
    }
}

fn resample_to_44100(left: Vec<f32>, right: Vec<f32>, rate_in: u32) -> Result<[Vec<f32>; 2]> {
    let len = left.len();
    let channel_data = [left, right];
    let input = SequentialSliceOfVecs::new(&channel_data, 2, len)
        .map_err(|e| anyhow::anyhow!("failed to wrap input audio for resampling: {e}"))?;

    let mut resampler = Fft::<f32>::new_custom(
        rate_in as usize,
        MODEL_SAMPLE_RATE as usize,
        4096,
        1,
        2,
        WindowFunction::BlackmanHarris2,
        FixedSync::Both,
    )
    .map_err(|e| anyhow::anyhow!("failed to build resampler: {e}"))?;

    let output = resampler
        .process_all(&input, len, None)
        .map_err(|e| anyhow::anyhow!("resampling failed: {e}"))?;
    let frames = output.frames();
    let interleaved = output.take_data();

    let mut out_left = Vec::with_capacity(frames);
    let mut out_right = Vec::with_capacity(frames);
    for i in 0..frames {
        out_left.push(interleaved[i * 2]);
        out_right.push(interleaved[i * 2 + 1]);
    }
    Ok([out_left, out_right])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A low test rate keeps the numbers readable: at 1kHz one sample is
    /// 1ms and [`KEEP_FADE`] is 40 samples.
    const TEST_RATE: u32 = 1_000;

    fn test_separation(instrumental: Vec<f32>, vocals: Vec<f32>) -> Separation {
        Separation {
            sample_rate: TEST_RATE,
            instrumental: [instrumental.clone(), instrumental],
            vocals: [vocals.clone(), vocals],
        }
    }

    /// Raw pairs that `KeepRanges::new` turns into exactly `(start, end)`,
    /// so mixing tests can reason about unpadded sections.
    fn unpadded(start: f64, end: f64) -> KeepRanges {
        KeepRanges::new([(start + KEEP_PAD_BEFORE, end - KEEP_PAD_AFTER)])
    }

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn keep_ranges_pad_each_section() {
        let r = KeepRanges::new([(10.0, 12.0)]);
        let [(s, e)] = r.as_slice() else {
            panic!("expected one section, got {r:?}")
        };
        assert_close(*s, 10.0 - KEEP_PAD_BEFORE);
        assert_close(*e, 12.0 + KEEP_PAD_AFTER);
    }

    #[test]
    fn keep_ranges_never_start_before_zero() {
        let r = KeepRanges::new([(0.05, 1.0)]);
        assert_eq!(r.as_slice()[0].0, 0.0);
    }

    #[test]
    fn keep_ranges_sort_and_merge_overlaps() {
        let r = KeepRanges::new([(20.0, 25.0), (1.0, 3.0), (2.0, 4.0)]);
        assert_eq!(r.as_slice().len(), 2);
        assert_close(r.as_slice()[0].0, 1.0 - KEEP_PAD_BEFORE);
        assert_close(r.as_slice()[0].1, 4.0 + KEEP_PAD_AFTER);
        assert_close(r.as_slice()[1].0, 20.0 - KEEP_PAD_BEFORE);
    }

    #[test]
    fn keep_ranges_merge_when_fades_would_overlap() {
        let pads = KEEP_PAD_BEFORE + KEEP_PAD_AFTER;
        // After padding, these sit 1.5 fades apart - their fades would
        // overlap, so they become one section.
        let close = KeepRanges::new([(1.0, 2.0), (2.0 + pads + 1.5 * KEEP_FADE, 3.0)]);
        assert_eq!(close.as_slice().len(), 1);
        // 3 fades apart leaves room for both fades: kept separate.
        let apart = KeepRanges::new([(1.0, 2.0), (2.0 + pads + 3.0 * KEEP_FADE, 3.0)]);
        assert_eq!(apart.as_slice().len(), 2);
    }

    #[test]
    fn keep_ranges_drop_invalid_pairs() {
        let r = KeepRanges::new([
            (5.0, 5.0),
            (6.0, 4.0),
            (f64::NAN, 1.0),
            (1.0, f64::INFINITY),
        ]);
        assert!(r.is_empty());
    }

    #[test]
    fn mix_with_no_ranges_is_the_instrumental() {
        let sep = test_separation(vec![0.1, -0.2, 0.3], vec![0.5, 0.5, 0.5]);
        let out = mix_keep_ranges(&sep, &KeepRanges::default());
        assert_eq!(out, sep.instrumental);
    }

    #[test]
    fn mix_restores_the_original_inside_and_leaves_the_rest() {
        // A made-up "song" whose stems differ at every sample.
        let n = 2_000;
        let inst: Vec<f32> = (0..n).map(|i| (i as f32 * 0.37).sin() * 0.4).collect();
        let vox: Vec<f32> = (0..n).map(|i| (i as f32 * 0.11).cos() * 0.3).collect();
        let sep = test_separation(inst.clone(), vox.clone());
        // 0.5s-1.0s = samples 500..1000; fades over 460..500 and 1000..1040.
        let out = mix_keep_ranges(&sep, &unpadded(0.5, 1.0));

        for ch in &out {
            for i in (0..460).chain(1040..n) {
                assert_eq!(ch[i], inst[i], "sample {i} should be instrumental only");
            }
            for i in 500..1000 {
                assert!(
                    (ch[i] - (inst[i] + vox[i])).abs() < 1e-6,
                    "sample {i} should be the original mix"
                );
            }
        }
    }

    #[test]
    fn mix_fades_in_and_out_smoothly() {
        // Silent instrumental, constant vocals: the output is the gain.
        let n = 2_000;
        let sep = test_separation(vec![0.0; n], vec![1.0; n]);
        let gain = &mix_keep_ranges(&sep, &unpadded(0.5, 1.0))[0];
        let fade = (KEEP_FADE * f64::from(TEST_RATE)).round() as usize;
        let max_step = 1.0 / fade as f32 + 1e-6;

        assert_eq!(gain[500 - fade - 1], 0.0);
        assert_eq!(gain[500], 1.0);
        assert_eq!(gain[999], 1.0);
        assert_eq!(gain[1000 + fade], 0.0);
        for w in gain.windows(2) {
            assert!((w[1] - w[0]).abs() <= max_step, "gain jumped {w:?}");
        }
        assert!(gain[460..=500].windows(2).all(|w| w[1] >= w[0]));
        assert!(gain[999..=1040].windows(2).all(|w| w[1] <= w[0]));
    }

    #[test]
    fn mix_clamps_sections_to_the_audio() {
        let n = 1_000;
        let sep = test_separation(vec![0.0; n], vec![1.0; n]);
        // Starts at 0 (fade-in cut short), ends past the song, and one
        // section entirely after it.
        let ranges = KeepRanges::new([(0.0, 0.3), (0.8, 5.0), (9.0, 10.0)]);
        let out = mix_keep_ranges(&sep, &ranges);
        assert_eq!(out[0].len(), n);
        assert_eq!(out[0][0], 1.0);
        assert_eq!(out[0][n - 1], 1.0);
    }

    /// Phase 0's listening check: separates a real song and writes an
    /// instrumental with the original voice kept over one section, so the
    /// fades and padding can be judged by ear. Needs the real separation
    /// model (see `real_model_smoke_test`), so not run by default. Run with:
    ///   KEEP_TEST_AUDIO=/path/song.mp3 KEEP_TEST_START=180 KEEP_TEST_END=240 \
    ///   cargo test --release vocals::tests::keep_ranges_listening_check -- --ignored --nocapture
    /// Several sections: KEEP_TEST_RANGES="12.5-14,180-240" instead of
    /// START/END. Writes next to the song as `<name>.keep-test.wav`.
    #[test]
    #[ignore]
    fn keep_ranges_listening_check() {
        let audio = PathBuf::from(
            std::env::var("KEEP_TEST_AUDIO").expect("set KEEP_TEST_AUDIO to a song file"),
        );
        let secs = |name: &str| -> f64 {
            std::env::var(name)
                .unwrap_or_else(|_| panic!("set {name} (seconds)"))
                .parse()
                .unwrap_or_else(|_| panic!("{name} must be a number of seconds"))
        };
        let raw: Vec<(f64, f64)> = match std::env::var("KEEP_TEST_RANGES") {
            Ok(list) => list
                .split(',')
                .map(|r| {
                    let (s, e) = r.split_once('-').expect("ranges look like 12.5-14");
                    (s.trim().parse().unwrap(), e.trim().parse().unwrap())
                })
                .collect(),
            Err(_) => vec![(secs("KEEP_TEST_START"), secs("KEEP_TEST_END"))],
        };
        let ranges = KeepRanges::new(raw);
        eprintln!("keeping original vocals over {:?}", ranges.as_slice());

        let mut separator = load_separator().expect("model should load");
        let sep = separate(
            &mut separator,
            &audio,
            |p| eprint!("\rseparating: {:.0}%", p * 100.0),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .expect("separation should succeed");
        eprintln!();

        let out_path = audio.with_extension("keep-test.wav");
        write_stem_to_file(&mix_keep_ranges(&sep, &ranges), sep.sample_rate, &out_path)
            .expect("writing the result should succeed");
        eprintln!("wrote {}", out_path.display());
    }

    #[test]
    fn missing_input_file_fails_cleanly_instead_of_panicking() {
        let missing_in = Path::new("/nonexistent/definitely-not-a-real-file.wav");
        assert!(load_stereo_44100(missing_in).is_err());
    }

    #[test]
    fn write_stem_to_file_round_trips_through_wav() {
        let stem = [vec![0.0f32, 0.5, -0.5, 1.0], vec![0.0f32, -0.5, 0.5, -1.0]];
        let path = std::env::temp_dir().join(format!(
            "abyssal-cdg-vocals-test-write-{}.wav",
            std::process::id()
        ));
        write_stem_to_file(&stem, 44_100, &path).unwrap();

        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, 44_100);
        let samples: Vec<f32> = reader.samples::<f32>().map(|s| s.unwrap()).collect();
        assert_eq!(samples, vec![0.0, 0.0, 0.5, -0.5, -0.5, 0.5, 1.0, -1.0]);

        let _ = std::fs::remove_file(&path);
    }

    /// Regression test for the v0.2.7 MP3+G zip failure: a FLAC with
    /// embedded cover art (an "attached pic" mjpeg stream) made ffmpeg try
    /// to carry the picture into the .mp3 via a PNG encoder this app's
    /// LGPL ffmpeg build doesn't include - "Encoder not found". Needs the
    /// real bundled/cached ffmpeg, so not run by default. Run with:
    ///   cargo test --release vocals::tests::encode_ignores_embedded_cover_art -- --ignored --nocapture
    #[test]
    #[ignore]
    fn encode_ignores_embedded_cover_art() {
        let dir =
            std::env::temp_dir().join(format!("abyssal-cdg-cover-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cover = dir.join("cover.jpg");
        let flac = dir.join("song.flac");
        let mp3 = dir.join("song.mp3");
        let run = |args: &[&str], out_path: &Path| {
            let out = crate::ffmpeg_path::command()
                .unwrap()
                .args(["-nostdin", "-y", "-loglevel", "error"])
                .args(args)
                .arg(out_path)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let cover_str = cover.to_str().unwrap();
        run(
            &["-f", "lavfi", "-i", "testsrc=s=64x64:d=1", "-frames:v", "1"],
            &cover,
        );
        run(
            &[
                "-f",
                "lavfi",
                "-i",
                "sine=d=2",
                "-i",
                cover_str,
                "-map",
                "0:a",
                "-map",
                "1:v",
                "-c:v",
                "copy",
                "-disposition:v",
                "attached_pic",
                "-c:a",
                "flac",
            ],
            &flac,
        );

        encode_via_ffmpeg(&flac, &mp3, "mp3").expect("cover art must not break the MP3 encode");
        assert!(std::fs::metadata(&mp3).unwrap().len() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The export lead-in's padding: exactly `secs` of silence first, then
    /// the original audio, in a WAV the separation decoder can read. Needs
    /// the real bundled/cached ffmpeg, so not run by default. Run with:
    ///   cargo test vocals::tests::pad_with_silence_prepends_exact_silence -- --ignored
    #[test]
    #[ignore]
    fn pad_with_silence_prepends_exact_silence() {
        let dir = std::env::temp_dir().join(format!("abyssal-cdg-pad-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tone.wav");
        let padded = dir.join("padded.wav");
        let sr = 44_100usize;
        let tone: Vec<f32> = (0..sr)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / sr as f32).sin() * 0.5)
            .collect();
        write_wav(&[tone.clone(), tone], sr as u32, &src).unwrap();

        pad_with_silence(&src, &padded, 1.5).unwrap();
        let [left, right] = load_stereo_44100(&padded).unwrap();
        let lead = sr * 3 / 2;
        assert_eq!(left.len(), lead + sr, "1.5s of silence + the 1s tone");
        assert_eq!(right.len(), left.len());
        assert!(left[..lead].iter().all(|&v| v == 0.0));
        assert!(left[lead..].iter().any(|&v| v.abs() > 0.4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// End-to-end smoke test against the *real* ONNX model - not run by
    /// default (`cargo test`) since it needs the real ~65MB model file
    /// available (bundled resource or already cached - see
    /// `model_assets.rs`) and takes real CPU time to run inference.
    /// Doesn't judge separation quality (this uses a synthetic tone mix,
    /// not real music/vocals the model was trained on) - just that the
    /// full pipeline (model load, chunked STFT/ISTFT, overlap-add,
    /// subtraction) runs to completion on real weights without producing
    /// NaNs, silence, or a length mismatch. Run with:
    ///   cargo test --release vocals::tests::real_model_smoke_test -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_model_smoke_test() {
        let sample_rate = 44_100usize;
        let seconds = 12usize;
        let n = sample_rate * seconds;
        let mut left = Vec::with_capacity(n);
        let mut right = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sample_rate as f32;
            // A low tone (stand-in for instrumentation) plus a higher,
            // amplitude-modulated tone (stand-in for a vocal-like element)
            // - not real music, just enough spectral structure to exercise
            // every stage of the pipeline meaningfully.
            let bass = (2.0 * std::f32::consts::PI * 110.0 * t).sin() * 0.3;
            let lead = (2.0 * std::f32::consts::PI * 660.0 * t).sin()
                * (0.5 + 0.5 * (2.0 * std::f32::consts::PI * 3.0 * t).sin())
                * 0.3;
            left.push(bass + lead);
            right.push(bass * 0.9 + lead * 1.1);
        }

        let mut separator = load_separator().expect("model should load");
        let mix = [left.clone(), right.clone()];
        let result = separator
            .separate(
                &mix,
                |p| eprintln!("progress: {:.1}%", p * 100.0),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .expect("separation should succeed");

        assert_eq!(result.instrumental[0].len(), n);
        assert_eq!(result.vocals[0].len(), n);

        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        let mix_rms = rms(&left);
        let inst_rms = rms(&result.instrumental[0]);
        let vox_rms = rms(&result.vocals[0]);
        eprintln!(
            "mix RMS: {mix_rms:.4}, instrumental RMS: {inst_rms:.4}, vocals RMS: {vox_rms:.4}"
        );

        for ch in [
            &result.instrumental[0],
            &result.instrumental[1],
            &result.vocals[0],
            &result.vocals[1],
        ] {
            assert!(ch.iter().all(|v| v.is_finite()), "output contains NaN/Inf");
        }
        assert!(inst_rms > 1e-4, "instrumental stem is silent");
        assert!(vox_rms > 1e-4, "vocals stem is silent");
    }
}
