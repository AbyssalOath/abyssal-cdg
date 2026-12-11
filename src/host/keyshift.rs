//! Key change and tempo for Host mode: a song's audio, moved up or down by
//! a few semitones without changing its speed, and/or played a little
//! faster or slower without changing its key.
//!
//! The whole song is processed at once, on a background thread (the host
//! player keeps every song's audio in memory anyway, see `player.rs`):
//!
//! 1. **Time-stretch** with a phase vocoder: the audio is cut into
//!    overlapping windows, each is turned into frequencies (FFT), and the
//!    windows are put back together further apart (or closer), with each
//!    frequency's phase advanced to match, so it sounds continuous. Phases
//!    are "locked" to the nearest peak (identity phase locking, Laroche and
//!    Dolson 1999), which keeps instruments from sounding smeared.
//! 2. **Resample** with a windowed-sinc filter, which changes the pitch and
//!    the length together, back to the length wanted.
//!
//! So a key change of `k` semitones stretches by `p = 2^(k/12)` and then
//! resamples by `p`: same length, pitch times `p`. A tempo of `t` stretches
//! by `1/t` and doesn't resample. Both together: stretch by `p/t`, resample
//! by `p`.

use realfft::num_complex::Complex32;
use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};

/// Semitones each way.
pub const MAX_KEY: i8 = 6;
/// Tempo limits and step, in percent.
pub const MIN_TEMPO: u8 = 75;
pub const MAX_TEMPO: u8 = 125;
pub const TEMPO_STEP: u8 = 5;

/// FFT size and synthesis hop: 4096 samples is ~93 ms at 44.1 kHz, long
/// enough for bass notes; a hop of a quarter window keeps it smooth.
const N: usize = 4096;
const HOP: usize = N / 4;
/// Resampler filter half-width, in zero crossings.
const SINC_ZEROS: usize = 16;
/// Kernel table resolution: entries per input sample.
const TABLE_RES: usize = 512;

/// A song's key and tempo, as the host set them for a singer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adjust {
    /// Semitones up (positive) or down.
    #[serde(default)]
    pub key: i8,
    /// Percent of the original speed.
    #[serde(default = "full_speed")]
    pub tempo: u8,
}

fn full_speed() -> u8 {
    100
}

impl Default for Adjust {
    fn default() -> Self {
        Adjust { key: 0, tempo: 100 }
    }
}

impl Adjust {
    pub fn is_none(&self) -> bool {
        *self == Adjust::default()
    }

    /// Kept within the limits.
    pub fn clamped(self) -> Self {
        Adjust {
            key: self.key.clamp(-MAX_KEY, MAX_KEY),
            tempo: self.tempo.clamp(MIN_TEMPO, MAX_TEMPO),
        }
    }

    /// Playback speed as a factor (1.0 = as recorded).
    pub fn speed(&self) -> f64 {
        self.tempo as f64 / 100.0
    }

    /// "+2", "-1" or "0" (for buttons).
    pub fn key_label(&self) -> String {
        match self.key {
            0 => "0".into(),
            k if k > 0 => format!("+{k}"),
            k => format!("{k}"),
        }
    }
}

/// `pcm` (interleaved, `channels` of them) in another key and/or tempo.
/// `None` if `cancel` was set meanwhile. The result is `1/speed` times as
/// long.
pub fn process(
    pcm: &[i16],
    channels: u16,
    adjust: Adjust,
    cancel: &AtomicBool,
) -> Option<Vec<i16>> {
    let adjust = adjust.clamped();
    if adjust.is_none() {
        return Some(pcm.to_vec());
    }
    let ch = channels.max(1) as usize;
    let frames = pcm.len() / ch;
    let pitch = 2f64.powf(adjust.key as f64 / 12.0);
    let speed = adjust.speed();
    let stretch = pitch / speed;
    let target = (frames as f64 / speed).round() as usize;
    let one = |c: usize| -> Option<Vec<f32>> {
        let x: Vec<f32> = (0..frames)
            .map(|i| pcm[i * ch + c] as f32 / 32768.0)
            .collect();
        let mut y = if (stretch - 1.0).abs() > 1e-9 {
            time_stretch(&x, stretch, cancel)?
        } else {
            x
        };
        if adjust.key != 0 {
            y = resample(&y, pitch, target, cancel)?;
        }
        y.resize(target, 0.0);
        Some(y)
    };
    // Channels are independent: one thread each.
    let out_channels: Vec<Vec<f32>> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..ch).map(|c| s.spawn(move || one(c))).collect();
        jobs.into_iter()
            .map(|j| j.join().ok().flatten())
            .collect::<Option<Vec<_>>>()
    })?;
    let mut out = Vec::with_capacity(target * ch);
    for i in 0..target {
        for y in &out_channels {
            out.push((y[i] * 32768.0).round().clamp(-32768.0, 32767.0) as i16);
        }
    }
    Some(out)
}

fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos())
        .collect()
}

/// Wraps a phase to -pi..pi.
fn wrap(p: f32) -> f32 {
    p - 2.0 * PI * ((p + PI) / (2.0 * PI)).floor()
}

/// `x` made `alpha` times as long, at the same pitch.
fn time_stretch(x: &[f32], alpha: f64, cancel: &AtomicBool) -> Option<Vec<f32>> {
    let out_len = (x.len() as f64 * alpha).round() as usize;
    let analysis_hop = HOP as f64 / alpha;
    let bins = N / 2 + 1;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let ifft = planner.plan_fft_inverse(N);
    let win = hann(N);
    // Frame k is centred on input sample k * analysis_hop and output sample
    // k * HOP; `buf` is the output shifted by N/2, so frames start at k*HOP.
    let frames = out_len / HOP + 3;
    let mut buf = vec![0f32; frames * HOP + N];
    let mut wsum = vec![0f32; frames * HOP + N];
    let mut time = vec![0f32; N];
    let mut spec = fft.make_output_vec();
    let mut mag = vec![0f32; bins];
    let mut phase = vec![0f32; bins];
    let mut prev_phase = vec![0f32; bins];
    let mut syn = vec![0f32; bins];
    let mut peaks: Vec<usize> = Vec::with_capacity(bins / 4);
    let mut prev_pos = 0i64;
    for k in 0..frames {
        if k % 64 == 0 && cancel.load(Ordering::Relaxed) {
            return None;
        }
        let pos = (k as f64 * analysis_hop).round() as i64;
        let start = pos - (N / 2) as i64;
        for (i, t) in time.iter_mut().enumerate() {
            let j = start + i as i64;
            *t = if j >= 0 && (j as usize) < x.len() {
                x[j as usize] * win[i]
            } else {
                0.0
            };
        }
        fft.process(&mut time, &mut spec).ok()?;
        for b in 0..bins {
            mag[b] = spec[b].norm();
            phase[b] = spec[b].arg();
        }
        if k == 0 {
            syn.copy_from_slice(&phase);
        } else {
            let dt = (pos - prev_pos).max(1) as f32;
            // Each bin's true frequency, from how far its phase moved.
            let advance = |b: usize| {
                let omega = 2.0 * PI * b as f32 / N as f32;
                let dphi = wrap(phase[b] - prev_phase[b] - omega * dt);
                (omega + dphi / dt) * HOP as f32
            };
            peaks.clear();
            for b in 2..bins.saturating_sub(2) {
                let m = mag[b];
                if m > mag[b - 1] && m >= mag[b + 1] && m > mag[b - 2] && m >= mag[b + 2] {
                    peaks.push(b);
                }
            }
            if peaks.is_empty() {
                for (b, s) in syn.iter_mut().enumerate() {
                    *s = wrap(*s + advance(b));
                }
            } else {
                // Peaks move on by their own frequency; every other bin
                // keeps its phase relation to the peak it belongs to.
                let mut new_syn = vec![0f32; bins];
                for &p in &peaks {
                    new_syn[p] = wrap(syn[p] + advance(p));
                }
                let mut pi = 0;
                for b in 0..bins {
                    while pi + 1 < peaks.len() && b > (peaks[pi] + peaks[pi + 1]) / 2 {
                        pi += 1;
                    }
                    let p = peaks[pi];
                    if b != p {
                        new_syn[b] = wrap(new_syn[p] + phase[b] - phase[p]);
                    }
                }
                syn = new_syn;
            }
        }
        for b in 0..bins {
            spec[b] = Complex32::from_polar(mag[b], syn[b]);
        }
        spec[0].im = 0.0;
        spec[bins - 1].im = 0.0;
        ifft.process(&mut spec, &mut time).ok()?;
        let at = k * HOP;
        for i in 0..N {
            let w = win[i];
            buf[at + i] += time[i] * w / N as f32;
            wsum[at + i] += w * w;
        }
        prev_phase.copy_from_slice(&phase);
        prev_pos = pos;
    }
    let half = N / 2;
    Some(
        (0..out_len)
            .map(|i| {
                let w = wsum[half + i];
                if w > 1e-3 {
                    buf[half + i] / w
                } else {
                    0.0
                }
            })
            .collect(),
    )
}

/// Reads `x` at steps of `ratio` (above 1: shorter and higher), giving
/// `len` samples. A windowed-sinc filter, low-passed when shrinking so
/// nothing folds back as noise.
fn resample(x: &[f32], ratio: f64, len: usize, cancel: &AtomicBool) -> Option<Vec<f32>> {
    let cutoff = (1.0 / ratio).min(1.0);
    // Half-width in input samples.
    let half = SINC_ZEROS as f64 / cutoff;
    let table_len = (half * TABLE_RES as f64).ceil() as usize + 2;
    let kernel: Vec<f32> = (0..table_len)
        .map(|i| {
            let t = i as f64 / TABLE_RES as f64;
            if t >= half {
                return 0.0;
            }
            let s = cutoff * t;
            let sinc = if s.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * s).sin() / (std::f64::consts::PI * s)
            };
            // Blackman window over -half..half.
            let u = t / half;
            let w = 0.42
                + 0.5 * (std::f64::consts::PI * u).cos()
                + 0.08 * (2.0 * std::f64::consts::PI * u).cos();
            (cutoff * sinc * w) as f32
        })
        .collect();
    let tap = |t: f64| -> f32 {
        let f = t.abs() * TABLE_RES as f64;
        let i = f as usize;
        if i + 1 >= kernel.len() {
            return 0.0;
        }
        let frac = (f - i as f64) as f32;
        kernel[i] * (1.0 - frac) + kernel[i + 1] * frac
    };
    let mut out = Vec::with_capacity(len);
    for n in 0..len {
        if n % 65536 == 0 && cancel.load(Ordering::Relaxed) {
            return None;
        }
        let centre = n as f64 * ratio;
        let lo = (centre - half).ceil().max(0.0) as usize;
        let hi = ((centre + half).floor() as usize).min(x.len().saturating_sub(1));
        let mut acc = 0f32;
        if lo <= hi {
            for (j, &v) in x.iter().enumerate().take(hi + 1).skip(lo) {
                acc += v * tap(centre - j as f64);
            }
        }
        out.push(acc);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// A stereo sine (different levels in each channel, to catch mix-ups).
    fn sine(freq: f64, secs: f64) -> Vec<i16> {
        let n = (RATE as f64 * secs) as usize;
        (0..n)
            .flat_map(|i| {
                let v = (2.0 * std::f64::consts::PI * freq * i as f64 / RATE as f64).sin();
                [(v * 12000.0) as i16, (v * 6000.0) as i16]
            })
            .collect()
    }

    /// One channel's frequency, from upward zero crossings in the middle
    /// (the ends fade in and out), and its peak level there.
    fn measure(pcm: &[i16], channel: usize) -> (f64, i16) {
        let x: Vec<i16> = pcm.iter().skip(channel).step_by(2).copied().collect();
        let (a, b) = (x.len() / 4, x.len() * 3 / 4);
        let mid = &x[a..b];
        let ups: Vec<usize> = (1..mid.len())
            .filter(|&i| mid[i - 1] < 0 && mid[i] >= 0)
            .collect();
        let cycles = (ups.len() - 1) as f64;
        let secs = (ups[ups.len() - 1] - ups[0]) as f64 / RATE as f64;
        (cycles / secs, mid.iter().map(|v| v.abs()).max().unwrap())
    }

    fn run(adjust: Adjust) -> Vec<i16> {
        process(&sine(440.0, 2.0), 2, adjust, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn key_changes_the_pitch_not_the_length() {
        for (key, want) in [(2, 493.88), (-3, 369.99), (6, 622.25), (-6, 311.13)] {
            let out = run(Adjust { key, tempo: 100 });
            assert_eq!(out.len(), sine(440.0, 2.0).len(), "key {key}");
            let (f, peak) = measure(&out, 0);
            assert!(
                (f - want).abs() < want * 0.004,
                "key {key}: {f} Hz, want {want}"
            );
            // About as loud as before, and the right channel stays quieter.
            assert!((10_000..14_000).contains(&peak), "key {key}: level {peak}");
            let (f2, peak2) = measure(&out, 1);
            assert!((f2 - want).abs() < want * 0.004);
            assert!((peak2 as f64 / peak as f64 - 0.5).abs() < 0.05);
        }
    }

    #[test]
    fn tempo_changes_the_length_not_the_pitch() {
        for tempo in [80u8, 120] {
            let out = run(Adjust { key: 0, tempo });
            let want_len = (88_200.0 * 100.0 / tempo as f64).round() as usize * 2;
            assert_eq!(out.len(), want_len, "tempo {tempo}");
            let (f, peak) = measure(&out, 0);
            assert!((f - 440.0).abs() < 2.0, "tempo {tempo}: {f} Hz");
            assert!(
                (10_000..14_000).contains(&peak),
                "tempo {tempo}: level {peak}"
            );
        }
        // Both at once.
        let out = run(Adjust { key: -2, tempo: 90 });
        assert_eq!(out.len(), 98_000 * 2);
        let (f, _) = measure(&out, 0);
        assert!((f - 392.0).abs() < 2.0, "{f} Hz");
    }

    #[test]
    fn nothing_to_do_and_cancelling() {
        let pcm = sine(440.0, 0.5);
        let same = process(&pcm, 2, Adjust::default(), &AtomicBool::new(false)).unwrap();
        assert_eq!(same, pcm);
        let stop = AtomicBool::new(true);
        assert!(process(&pcm, 2, Adjust { key: 1, tempo: 100 }, &stop).is_none());
        assert_eq!(
            Adjust { key: 9, tempo: 200 }.clamped(),
            Adjust { key: 6, tempo: 125 }
        );
        assert_eq!(
            Adjust {
                key: -2,
                tempo: 100
            }
            .key_label(),
            "-2"
        );
        assert_eq!(Adjust { key: 3, tempo: 100 }.key_label(), "+3");
        // Saved shows from before have no key: they read as unchanged.
        let a: Adjust = serde_json::from_str("{}").unwrap();
        assert!(a.is_none());
    }
}
