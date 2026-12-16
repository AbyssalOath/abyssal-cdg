//! The tap-along test for the screen delay: the speakers play a steady
//! click, the operator taps along, and how late the taps are says how late
//! the speakers are. Pure logic, plus the clicks' sound; `player.rs` plays
//! it and `night.rs` draws it.

use super::settings::MAX_SCREEN_DELAY_MS;

/// Seconds between clicks: easy to tap to, and longer than the latest tap
/// still counted for its own click (see [`lateness`]).
pub const BEAT: f64 = 0.8;
pub const RATE: u32 = 44_100;
const CLICKS: usize = 40;
/// The first taps only find the beat.
const WARM_UP: usize = 2;
/// Taps needed, the first ones included.
pub const TAPS: usize = 12;
/// A tap up to this early belongs to the click coming.
const EARLY: f64 = 0.2;
/// Taps usually this far (or more) from their middle: not a steady beat.
const UNEVEN: f64 = 0.06;

/// The clicks (mono, at [`RATE`]), the first one a beat in.
pub fn clicks() -> Vec<i16> {
    let at = |beat: usize| (beat as f64 * BEAT * RATE as f64) as usize;
    let mut pcm = vec![0i16; at(CLICKS + 2)];
    for beat in 1..=CLICKS {
        for (i, s) in pcm[at(beat)..][..RATE as usize / 40].iter_mut().enumerate() {
            let t = i as f64 / RATE as f64;
            let v = (std::f64::consts::TAU * 1500.0 * t).sin() * (-t * 200.0).exp();
            *s = (v * 24_000.0) as i16;
        }
    }
    pcm
}

/// How late a tap is after its click, in seconds (a little early is
/// negative), when the clicks' sound had got to `pos`. `None` before the
/// first click.
fn lateness(pos: f64) -> Option<f64> {
    (pos >= BEAT - EARLY).then(|| (pos + EARLY).rem_euclid(BEAT) - EARLY)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The delay to suggest, in milliseconds.
    Delay(u32),
    /// Later than the longest delay there is.
    TooLate,
    Uneven,
    /// The clicks ended first.
    TooFew,
}

#[derive(Default)]
pub struct TapTest {
    late: Vec<f64>,
    pub outcome: Option<Outcome>,
}

impl TapTest {
    /// A tap, when the clicks' sound had got to `pos` seconds.
    pub fn tap(&mut self, pos: f64) {
        if self.outcome.is_some() {
            return;
        }
        self.late.extend(lateness(pos));
        if self.late.len() >= TAPS {
            self.outcome = Some(outcome(&self.late[WARM_UP..]));
        }
    }

    pub fn taps(&self) -> usize {
        self.late.len()
    }
}

fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let mid = v.len() / 2;
    if v.len() % 2 == 1 {
        v[mid]
    } else {
        (v[mid - 1] + v[mid]) / 2.0
    }
}

/// Medians, so one or two stray taps don't count.
fn outcome(late: &[f64]) -> Outcome {
    let mid = median(late);
    let off: Vec<f64> = late.iter().map(|l| (l - mid).abs()).collect();
    if median(&off) > UNEVEN {
        return Outcome::Uneven;
    }
    // To the slider's 10 ms.
    let ms = (mid.max(0.0) * 100.0).round() as u32 * 10;
    if ms > MAX_SCREEN_DELAY_MS {
        Outcome::TooLate
    } else {
        Outcome::Delay(ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Taps along, each `late(i)` seconds after its click.
    fn run(late: impl Fn(usize) -> f64) -> Option<Outcome> {
        let mut t = TapTest::default();
        for i in 0..TAPS {
            assert_eq!(t.outcome, None);
            t.tap((i + 1) as f64 * BEAT + late(i));
        }
        t.outcome
    }

    #[test]
    fn steady_taps_give_the_delay() {
        assert_eq!(run(|_| 0.2), Some(Outcome::Delay(200)));
        assert_eq!(run(|_| 0.0), Some(Outcome::Delay(0)));
        // A little early (people often are): no delay.
        assert_eq!(run(|_| -0.04), Some(Outcome::Delay(0)));
        // Human taps, a bad start and one stray tap.
        let wobble = [0.5, -0.1, 0.17, 0.2, 0.22, 0.19, 0.55, 0.21, 0.18, 0.2];
        assert_eq!(
            run(|i| wobble.get(i).copied().unwrap_or(0.2)),
            Some(Outcome::Delay(200))
        );
    }

    #[test]
    fn taps_that_say_nothing_are_reported() {
        assert_eq!(run(|_| 0.55), Some(Outcome::TooLate));
        assert_eq!(run(|i| (i % 5) as f64 * 0.12), Some(Outcome::Uneven));
        // Before the first click: not counted.
        let mut t = TapTest::default();
        t.tap(0.1);
        assert_eq!(t.taps(), 0);
    }

    #[test]
    fn the_clicks_are_on_the_beat() {
        let pcm = clicks();
        let first = pcm.iter().position(|s| s.abs() > 1000).unwrap();
        assert!((first as f64 / RATE as f64 - BEAT).abs() < 0.002);
        // Plenty more clicks than taps needed.
        assert!(pcm.len() as f64 / RATE as f64 > BEAT * (TAPS * 2) as f64);
    }
}
