//! Plays a song turned up past what its peaks allow, without distorting:
//! the loudest moments are eased down just enough, and just in time.
//!
//! The whole song is in memory, so the limiter reads a few milliseconds
//! ahead of what it plays: no delay, and seeking stays exact. The gain is
//! already on its way down when a peak arrives and recovers slowly after,
//! both channels together. While nothing would distort, every sample comes
//! out as it went in.

use super::loudness::{factor, PEAK};
use rodio::source::SeekError;
use rodio::Source;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// How far ahead it looks, and so how long it takes to ease down.
const AHEAD_SECS: f32 = 0.005;
/// How long it takes to recover (to about a third of the way left).
const RECOVER_SECS: f32 = 0.15;

/// How much the song is turned up after the limiter (its sink's volume), as
/// a factor. 0: the limiter is off.
#[derive(Clone, Default)]
pub struct Drive(Arc<AtomicU32>);

impl Drive {
    pub fn set(&self, factor: f32) {
        self.0.store(factor.to_bits(), Ordering::Relaxed);
    }

    /// The highest a sample may be, of 32768. (Not turned up: anything.)
    fn ceiling(&self) -> f32 {
        let up = f32::from_bits(self.0.load(Ordering::Relaxed));
        if up > 1.0 {
            32768.0 * factor(PEAK as f32) / up
        } else {
            f32::INFINITY
        }
    }
}

/// A song's sound, limited.
pub struct Limited {
    audio: Arc<Vec<i16>>,
    channels: u16,
    rate: u32,
    drive: Drive,
    /// The frame playing, the channel of it that's next, and its gain.
    frame: usize,
    channel: usize,
    gain: f32,
    ahead: usize,
    recover: f32,
    /// The peaks from here to `ahead` frames on that no later one tops:
    /// (frame, height), the highest first.
    peaks: VecDeque<(usize, f32)>,
    /// The first frame not looked at yet.
    seen: usize,
    /// The gain wanted in each of the last `ahead` frames, and their sum.
    /// Their average is the gain used.
    recent: VecDeque<f32>,
    sum: f64,
    held: f32,
}

impl Limited {
    pub fn new(audio: Arc<Vec<i16>>, channels: u16, rate: u32, drive: Drive) -> Limited {
        let ahead = ((rate as f32 * AHEAD_SECS) as usize).max(1);
        let mut l = Limited {
            audio,
            channels: channels.max(1),
            rate: rate.max(1),
            drive,
            frame: 0,
            channel: 0,
            gain: 1.0,
            ahead,
            recover: 1.0 - (-1.0 / (rate.max(1) as f32 * RECOVER_SECS)).exp(),
            peaks: VecDeque::new(),
            seen: 0,
            recent: VecDeque::with_capacity(ahead + 1),
            sum: 0.0,
            held: 1.0,
        };
        l.go_to(0);
        l
    }

    fn frames(&self) -> usize {
        self.audio.len() / self.channels as usize
    }

    /// Plays from `frame` on.
    fn go_to(&mut self, frame: usize) {
        self.channel = 0;
        self.peaks.clear();
        self.recent.clear();
        self.recent.extend(std::iter::repeat_n(1.0, self.ahead));
        self.sum = self.ahead as f64;
        self.held = 1.0;
        // Run up to it, for a peak right there.
        let from = frame.saturating_sub(self.ahead);
        self.seen = from;
        self.frame = from;
        // (At the very start there's less to run over: stand there longer.)
        for _ in frame - from..self.ahead {
            self.work_out();
        }
        for f in from..=frame {
            self.frame = f;
            self.work_out();
        }
    }

    /// The gain for the current frame.
    fn work_out(&mut self) {
        let ch = self.channels as usize;
        let last = (self.frame + self.ahead).min(self.frames());
        while self.seen < last {
            let samples = &self.audio[self.seen * ch..][..ch];
            let high = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32;
            while self.peaks.back().is_some_and(|p| p.1 <= high) {
                self.peaks.pop_back();
            }
            self.peaks.push_back((self.seen, high));
            self.seen += 1;
        }
        while self.peaks.front().is_some_and(|p| p.0 < self.frame) {
            self.peaks.pop_front();
        }
        let high = self.peaks.front().map_or(0.0, |p| p.1).max(1.0);
        let most = (self.drive.ceiling() / high).min(1.0);
        self.held = (self.held + (1.0 - self.held) * self.recover).min(most);
        // Every gain averaged here was worked out with this frame in view,
        // so none of them, nor their average, lets it past the ceiling.
        self.recent.push_back(self.held);
        self.sum += self.held as f64 - self.recent.pop_front().unwrap_or(1.0) as f64;
        self.gain = (self.sum / self.ahead as f64) as f32;
    }
}

impl Iterator for Limited {
    type Item = i16;

    fn next(&mut self) -> Option<i16> {
        if self.frame >= self.frames() {
            return None;
        }
        let ch = self.channels as usize;
        let s = self.audio[self.frame * ch + self.channel];
        let out = (s as f32 * self.gain).round() as i16;
        self.channel += 1;
        if self.channel == ch {
            self.channel = 0;
            self.frame += 1;
            self.work_out();
        }
        Some(out)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let ch = self.channels as usize;
        let left = (self.frames() * ch).saturating_sub(self.frame * ch + self.channel);
        (left, Some(left))
    }
}

impl Source for Limited {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn total_duration(&self) -> Option<Duration> {
        let secs = self.frames() as f64 / self.rate as f64;
        Some(Duration::from_secs_f64(secs))
    }

    fn try_seek(&mut self, to: Duration) -> Result<(), SeekError> {
        let frame = (to.as_secs_f64() * self.rate as f64) as usize;
        self.go_to(frame.min(self.frames()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Two seconds of a quiet stereo tone with loud bursts, one at the very
    /// start and one at the very end.
    fn bursts() -> Arc<Vec<i16>> {
        let frames = RATE as usize * 2;
        let audio = (0..frames * 2).map(|i| {
            let f = i / 2;
            let x = (f as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin();
            let loud = f % 20_000 < 900 || f + 300 > frames;
            // The bursts are on the left only.
            (x * if loud && i % 2 == 0 {
                32_000.0
            } else {
                4_000.0
            }) as i16
        });
        Arc::new(audio.collect())
    }

    fn drive(up: f32) -> Drive {
        let d = Drive::default();
        d.set(up);
        d
    }

    #[test]
    fn nothing_changes_until_it_would_distort() {
        let audio = bursts();
        for up in [0.0, 0.5, 1.0] {
            let out: Vec<i16> = Limited::new(audio.clone(), 2, RATE, drive(up)).collect();
            assert!(out == *audio, "{up}");
        }
        // Turned up, but with room for it.
        let quiet: Arc<Vec<i16>> = Arc::new(audio.iter().map(|s| s / 8).collect());
        let out: Vec<i16> = Limited::new(quiet.clone(), 2, RATE, drive(4.0)).collect();
        assert!(out == *quiet);
    }

    #[test]
    fn peaks_stay_under_and_the_rest_is_left_alone() {
        let audio = bursts();
        for up in [1.5, 2.5, 4.0] {
            let out: Vec<i16> = Limited::new(audio.clone(), 2, RATE, drive(up)).collect();
            assert_eq!(out.len(), audio.len());
            let top = 32768.0 * factor(PEAK as f32) / up;
            let high = out.iter().map(|s| s.unsigned_abs()).max().unwrap() as f32;
            assert!(high <= top + 1.0 && high > top * 0.97, "{up}: {high} {top}");
            // Between bursts, long after one: as it was, or so near
            // (half a dB) that nobody hears it.
            let calm = 19_500 * 2..19_700 * 2;
            for (a, b) in audio[calm.clone()].iter().zip(&out[calm]) {
                assert!(
                    (a - b).abs() as f32 <= a.abs() as f32 * 0.06 + 1.0,
                    "{a} {b}"
                );
            }
            // Eased in, not switched: the gain never jumps.
            let gains: Vec<f32> = (0..audio.len() / 2)
                .filter(|f| audio[f * 2 + 1].abs() > 2_000)
                .map(|f| out[f * 2 + 1] as f32 / audio[f * 2 + 1] as f32)
                .collect();
            for g in gains.windows(2) {
                assert!((g[0] - g[1]).abs() < 0.2, "{up}: {g:?}");
            }
        }
    }

    #[test]
    fn seeking_lands_on_the_frame_and_stays_under() {
        let audio = bursts();
        let mut l = Limited::new(audio.clone(), 2, RATE, drive(4.0));
        // Into the middle of a burst, from the middle of a frame.
        l.next();
        l.try_seek(Duration::from_secs_f64(20_400.5 / RATE as f64))
            .unwrap();
        assert_eq!(l.size_hint().0, audio.len() - 20_400 * 2);
        let top = 32768.0 * factor(PEAK as f32) / 4.0;
        assert!(l.by_ref().all(|s| s.unsigned_abs() as f32 <= top + 1.0));
        // Past the end, and nothing at all.
        l.try_seek(Duration::from_secs(99)).unwrap();
        assert_eq!(l.next(), None);
        let mut none = Limited::new(Arc::default(), 2, RATE, drive(4.0));
        assert_eq!(none.next(), None);
        assert_eq!(
            Limited::new(audio, 2, RATE, drive(1.0)).total_duration(),
            Some(Duration::from_secs(2))
        );
    }

    #[test]
    fn turning_it_up_while_it_plays_applies() {
        let audio = bursts();
        let d = drive(1.0);
        let mut l = Limited::new(audio.clone(), 2, RATE, d.clone());
        let first: Vec<i16> = l.by_ref().take(20_000).collect();
        assert!(first == audio[..20_000]);
        d.set(4.0);
        let top = 32768.0 * factor(PEAK as f32) / 4.0;
        // (Within the few milliseconds it looks ahead.)
        assert!(l.skip(1_000).all(|s| s.unsigned_abs() as f32 <= top + 1.0));
    }
}
