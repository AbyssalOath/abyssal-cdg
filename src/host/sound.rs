//! Sound settings for a venue's speakers and mixer, applied to everything
//! the player plays, as it plays: change one and it's heard at once, even
//! in the middle of a song.
//!
//! - **Mono**: both speakers get the same mix (left and right averaged),
//!   for one speaker, or one mixer channel. Songs, music and sound
//!   effects alike.
//! - **Tone**: bass, middle and treble, for songs only (background music
//!   and effects are left alone). Three filters like a mixer channel's: a
//!   low shelf at 120 Hz, a bell at 1 kHz and a high shelf at 6 kHz
//!   (Robert Bristow-Johnson's "Audio EQ Cookbook" formulas). Turned up,
//!   the loudest moments could go past what can be played, so those are
//!   rounded off gently instead of cracking.
//!
//! [`Shaped`] wraps a sound; [`Shape`] is the settings it reads, shared
//! with the player that changes them.

use rodio::source::SeekError;
use rodio::Source;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The most each tone control turns up or down, in dB.
pub const MAX_TONE_DB: i8 = 12;

/// Where each tone control works, in Hz.
const BASS_HZ: f64 = 120.0;
const MIDDLE_HZ: f64 = 1000.0;
const TREBLE_HZ: f64 = 6000.0;
/// How wide the middle control's bell is.
const MIDDLE_Q: f64 = 0.7;
/// Above this (of full scale) turned-up sound is rounded off.
const KNEE: f32 = 0.85;

/// Bass, middle and treble for songs, in dB each way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tone {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub bass: i8,
    #[serde(default)]
    pub middle: i8,
    #[serde(default)]
    pub treble: i8,
}

impl Tone {
    /// In range.
    pub fn clamped(self) -> Tone {
        let c = |d: i8| d.clamp(-MAX_TONE_DB, MAX_TONE_DB);
        Tone {
            on: self.on,
            bass: c(self.bass),
            middle: c(self.middle),
            treble: c(self.treble),
        }
    }

    /// Whether it changes anything.
    pub fn active(self) -> bool {
        self.on && (self.bass != 0 || self.middle != 0 || self.treble != 0)
    }

    fn pack(self) -> u32 {
        u32::from_le_bytes([
            self.on as u8,
            self.bass as u8,
            self.middle as u8,
            self.treble as u8,
        ])
    }

    fn unpack(v: u32) -> Tone {
        let [on, b, m, t] = v.to_le_bytes();
        Tone {
            on: on != 0,
            bass: b as i8,
            middle: m as i8,
            treble: t as i8,
        }
    }
}

/// The settings every [`Shaped`] sound reads, shared.
#[derive(Clone, Default)]
pub struct Shape(Arc<Inner>);

#[derive(Default)]
struct Inner {
    mono: AtomicBool,
    tone: AtomicU32,
}

impl Shape {
    pub fn set_mono(&self, on: bool) {
        self.0.mono.store(on, Ordering::Relaxed);
    }

    pub fn mono(&self) -> bool {
        self.0.mono.load(Ordering::Relaxed)
    }

    pub fn set_tone(&self, tone: Tone) {
        self.0.tone.store(tone.clamped().pack(), Ordering::Relaxed);
    }

    pub fn tone(&self) -> Tone {
        Tone::unpack(self.0.tone.load(Ordering::Relaxed))
    }
}

/// One filter (a biquad, direct form I), on one channel.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }

    /// New settings, keeping what it's heard (no click).
    fn set(&mut self, (b, a): ([f64; 3], [f64; 2])) {
        self.b = b;
        self.a = a;
    }
}

#[derive(Clone, Copy)]
enum Kind {
    LowShelf,
    Bell,
    HighShelf,
}

/// The cookbook's coefficients, divided through by a0.
fn coefficients(kind: Kind, hz: f64, db: f64, rate: f64) -> ([f64; 3], [f64; 2]) {
    let a = 10f64.powf(db / 40.0);
    let w = 2.0 * std::f64::consts::PI * (hz / rate).min(0.49);
    let (sin, cos) = w.sin_cos();
    let (b0, b1, b2, a0, a1, a2) = match kind {
        Kind::Bell => {
            let alpha = sin / (2.0 * MIDDLE_Q);
            (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            )
        }
        Kind::LowShelf | Kind::HighShelf => {
            // Shelf slope 1.
            let alpha = sin / 2.0 * 2f64.sqrt();
            let k = 2.0 * a.sqrt() * alpha;
            match kind {
                Kind::LowShelf => (
                    a * ((a + 1.0) - (a - 1.0) * cos + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - k),
                    (a + 1.0) + (a - 1.0) * cos + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - k,
                ),
                _ => (
                    a * ((a + 1.0) + (a - 1.0) * cos + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - k),
                    (a + 1.0) - (a - 1.0) * cos + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - k,
                ),
            }
        }
    };
    ([b0 / a0, b1 / a0, b2 / a0], [a1 / a0, a2 / a0])
}

/// Turned-up sound past [`KNEE`] rounded off towards full scale, never
/// past it.
fn round_off(x: f32) -> i16 {
    let full = 32767.0;
    let v = x.abs() / full;
    let v = if v <= KNEE {
        v
    } else {
        KNEE + (1.0 - KNEE) * ((v - KNEE) / (1.0 - KNEE)).tanh()
    };
    (v * full).copysign(x).round() as i16
}

/// A sound with the [`Shape`] applied: mono to everything, the tone to
/// songs (`song`).
pub struct Shaped<S> {
    src: S,
    shape: Shape,
    song: bool,
    /// The frame being handed out, and the next sample of it.
    out: Vec<i16>,
    pos: usize,
    /// Its channels and rate.
    channels: u16,
    rate: u32,
    /// The tone the filters are set for (packed), and the filters: bass,
    /// middle and treble, per channel.
    tuned: Option<(u32, u16, u32)>,
    filters: Vec<[Biquad; 3]>,
}

impl<S: Source<Item = i16>> Shaped<S> {
    pub fn new(src: S, shape: Shape, song: bool) -> Shaped<S> {
        let (channels, rate) = (src.channels().max(1), src.sample_rate().max(1));
        Shaped {
            src,
            shape,
            song,
            out: Vec::new(),
            pos: 0,
            channels,
            rate,
            tuned: None,
            filters: Vec::new(),
        }
    }

    /// The filters set for `tone` (keeping their state when only the
    /// settings move).
    fn tune(&mut self, tone: Tone) {
        let key = (tone.pack(), self.channels, self.rate);
        if self.tuned == Some(key) {
            return;
        }
        let ch = self.channels as usize;
        if self
            .tuned
            .is_none_or(|(_, c, r)| c != self.channels || r != self.rate)
        {
            self.filters = vec![[Biquad::default(); 3]; ch];
        }
        let rate = self.rate as f64;
        let set = [
            coefficients(Kind::LowShelf, BASS_HZ, tone.bass as f64, rate),
            coefficients(Kind::Bell, MIDDLE_HZ, tone.middle as f64, rate),
            coefficients(Kind::HighShelf, TREBLE_HZ, tone.treble as f64, rate),
        ];
        for f in &mut self.filters {
            for (q, s) in f.iter_mut().zip(set) {
                q.set(s);
            }
        }
        self.tuned = Some(key);
    }

    /// Reads and shapes the next frame. False at the end.
    fn fill(&mut self) -> bool {
        let (channels, rate) = (self.src.channels().max(1), self.src.sample_rate().max(1));
        if (channels, rate) != (self.channels, self.rate) {
            (self.channels, self.rate) = (channels, rate);
            self.tuned = None;
        }
        let ch = channels as usize;
        self.out.clear();
        self.pos = 0;
        for _ in 0..ch {
            match self.src.next() {
                Some(s) => self.out.push(s),
                None => break,
            }
        }
        if self.out.is_empty() {
            return false;
        }
        let tone = self.shape.tone();
        if self.song && tone.active() && self.out.len() == ch {
            self.tune(tone);
            for (s, f) in self.out.iter_mut().zip(&mut self.filters) {
                let mut x = *s as f64;
                for q in f.iter_mut() {
                    x = q.run(x);
                }
                *s = round_off(x as f32);
            }
        } else if self.tuned.is_some() {
            // Turned off: start afresh next time it's on.
            self.tuned = None;
        }
        if self.shape.mono() && self.out.len() > 1 {
            let sum: i32 = self.out.iter().map(|&s| s as i32).sum();
            let avg = (sum / self.out.len() as i32) as i16;
            self.out.iter_mut().for_each(|s| *s = avg);
        }
        true
    }
}

impl<S: Source<Item = i16>> Iterator for Shaped<S> {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.pos >= self.out.len() && !self.fill() {
            return None;
        }
        let s = self.out[self.pos];
        self.pos += 1;
        Some(s)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let (lo, hi) = self.src.size_hint();
        let held = self.out.len() - self.pos;
        (lo + held, hi.map(|h| h + held))
    }
}

impl<S: Source<Item = i16>> Source for Shaped<S> {
    fn current_frame_len(&self) -> Option<usize> {
        let held = self.out.len() - self.pos;
        match self.src.current_frame_len() {
            Some(n) => Some(n + held),
            None if held > 0 => Some(held),
            None => None,
        }
    }

    fn channels(&self) -> u16 {
        if self.pos < self.out.len() {
            self.channels
        } else {
            self.src.channels()
        }
    }

    fn sample_rate(&self) -> u32 {
        if self.pos < self.out.len() {
            self.rate
        } else {
            self.src.sample_rate()
        }
    }

    fn total_duration(&self) -> Option<Duration> {
        self.src.total_duration()
    }

    fn try_seek(&mut self, to: Duration) -> Result<(), SeekError> {
        self.src.try_seek(to)?;
        self.out.clear();
        self.pos = 0;
        self.tuned = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::buffer::SamplesBuffer;

    const RATE: u32 = 44_100;

    fn sine(hz: f64, secs: f64, level: f64) -> Vec<i16> {
        (0..(secs * RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                (level * 32767.0 * (2.0 * std::f64::consts::PI * hz * t).sin()) as i16
            })
            .collect()
    }

    fn rms(s: &[i16]) -> f64 {
        (s.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
    }

    /// How much `tone` turns a sine at `hz` up or down, in dB (a song).
    fn gain_db(tone: Tone, hz: f64) -> f64 {
        let input = sine(hz, 0.5, 0.1);
        let shape = Shape::default();
        shape.set_tone(tone);
        let out: Vec<i16> =
            Shaped::new(SamplesBuffer::new(1, RATE, input.clone()), shape, true).collect();
        // After the filters settle.
        let skip = RATE as usize / 10;
        20.0 * (rms(&out[skip..]) / rms(&input[skip..])).log10()
    }

    #[test]
    fn off_changes_nothing() {
        let input: Vec<i16> = sine(440.0, 0.1, 0.5)
            .into_iter()
            .zip(sine(660.0, 0.1, 0.3))
            .flat_map(|(l, r)| [l, r])
            .collect();
        let shape = Shape::default();
        shape.set_tone(Tone {
            on: false,
            bass: 12,
            middle: -12,
            treble: 6,
        });
        let out: Vec<i16> =
            Shaped::new(SamplesBuffer::new(2, RATE, input.clone()), shape, true).collect();
        assert_eq!(out, input);
    }

    #[test]
    fn each_control_works_where_it_should() {
        let t = |bass, middle, treble| Tone {
            on: true,
            bass,
            middle,
            treble,
        };
        let near = |got: f64, want: f64| assert!((got - want).abs() < 1.0, "{got} vs {want}");
        // Bass: the lows turned up by about all of it, the highs not.
        near(gain_db(t(12, 0, 0), 40.0), 12.0);
        near(gain_db(t(12, 0, 0), 5000.0), 0.0);
        // Middle: at 1 kHz, and not far below or above.
        near(gain_db(t(0, 6, 0), 1000.0), 6.0);
        near(gain_db(t(0, 6, 0), 60.0), 0.0);
        near(gain_db(t(0, 6, 0), 15000.0), 0.0);
        // Treble: the highs down, the lows untouched.
        near(gain_db(t(0, 0, -12), 15000.0), -12.0);
        near(gain_db(t(0, 0, -12), 200.0), 0.0);
        // All flat: nothing.
        near(gain_db(t(0, 0, 0), 1000.0), 0.0);
    }

    #[test]
    fn music_and_effects_keep_their_tone() {
        let input = sine(60.0, 0.2, 0.2);
        let shape = Shape::default();
        shape.set_tone(Tone {
            on: true,
            bass: 12,
            middle: 0,
            treble: 0,
        });
        let out: Vec<i16> =
            Shaped::new(SamplesBuffer::new(1, RATE, input.clone()), shape, false).collect();
        assert_eq!(out, input);
    }

    #[test]
    fn turned_up_loud_sound_is_rounded_off_not_cracked() {
        let input = sine(50.0, 0.3, 0.9);
        let shape = Shape::default();
        shape.set_tone(Tone {
            on: true,
            bass: 12,
            middle: 0,
            treble: 0,
        });
        let out: Vec<i16> = Shaped::new(SamplesBuffer::new(1, RATE, input), shape, true).collect();
        // No wrapping round to the other side: a sine stays smooth, its
        // steps no bigger than a 50 Hz wave at full scale takes.
        let biggest = out
            .windows(2)
            .map(|w| (w[1] as i32 - w[0] as i32).abs())
            .max()
            .unwrap();
        assert!(biggest < 1000, "{biggest}");
        assert!(out.iter().any(|&s| s > 30000));
    }

    #[test]
    fn mono_mixes_both_sides_and_changes_as_it_plays() {
        let input: Vec<i16> = [1000i16, 0].repeat(4);
        let shape = Shape::default();
        let mut s = Shaped::new(SamplesBuffer::new(2, RATE, input), shape.clone(), false);
        let first: Vec<i16> = s.by_ref().take(4).collect();
        assert_eq!(first, [1000, 0, 1000, 0]);
        shape.set_mono(true);
        let rest: Vec<i16> = s.collect();
        assert_eq!(rest, [500, 500, 500, 500]);
        // One channel already: as it is.
        let shape = Shape::default();
        shape.set_mono(true);
        let one: Vec<i16> =
            Shaped::new(SamplesBuffer::new(1, RATE, vec![7, -7]), shape, false).collect();
        assert_eq!(one, [7, -7]);
    }

    #[test]
    fn seeking_goes_through() {
        let input: Vec<i16> = (0..11_025).map(|i| i as i16).collect();
        let mut s = Shaped::new(SamplesBuffer::new(1, RATE, input), Shape::default(), true);
        s.next();
        s.try_seek(Duration::from_millis(100)).unwrap();
        assert_eq!(s.next(), Some(4410));
    }

    #[test]
    fn settings_out_of_range_are_brought_in() {
        let shape = Shape::default();
        shape.set_tone(Tone {
            on: true,
            bass: 100,
            middle: -100,
            treble: 3,
        });
        let t = shape.tone();
        assert_eq!((t.bass, t.middle, t.treble), (12, -12, 3));
        assert!(t.on && t.active());
        assert!(!Tone::default().active());
    }
}
