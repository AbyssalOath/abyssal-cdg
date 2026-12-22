//! The sung melody, for UltraStar files: the pitch of every note, heard in
//! the separated vocals.
//!
//! [`track`] follows the voice's pitch every 10 ms with YIN (de Cheveigné
//! and Kawahara, 2002): the period is where the signal best matches itself
//! shifted, and how well it matches says how sure that is. Quiet frames
//! (what's left of the music in the vocals stem) and frames with no clear
//! period (breaths, "s" and "t") have no pitch.
//!
//! [`Melody::of`] then gives each timing unit (a word, a syllable, a
//! Chinese or Japanese character) its notes: the middle (median) of its
//! pitches, rounded to a semitone, and more than one note when the voice
//! moves to another note and stays there (a word sung over several notes),
//! which UltraStar writes as `~` notes. A unit with too little pitch of its
//! own takes its neighbour's; a line with hardly any (spoken, shouted,
//! rapped) is written as freestyle notes, which games don't score. A note
//! an octave away from all of its neighbours (the commonest mistake of
//! pitch trackers) is moved by the octave.

use crate::lyrics::TimedLine;

/// Seconds between pitch readings.
pub const HOP_SECS: f64 = 0.01;
/// The highest and lowest pitch looked for, in Hz: a bass's low E to a
/// soprano's high C, and some.
const MIN_HZ: f64 = 70.0;
const MAX_HZ: f64 = 1100.0;
/// How long the compared stretch of signal is.
const WINDOW_SECS: f64 = 0.032;
/// YIN's threshold: a period whose (normalised) mismatch is below this
/// counts.
const THRESHOLD: f32 = 0.15;
/// A reading with a mismatch above this is no pitch at all.
const MAX_MISMATCH: f32 = 0.3;
/// Frames this much quieter than the loud singing (in dB) have no pitch:
/// it's the music left in the vocals stem, or reverb.
const QUIET_DB: f32 = 30.0;
/// A unit needs this share of its time with a pitch for its own pitch.
const MIN_VOICED: f64 = 0.25;
/// A line with less than this share of its time with a pitch is freestyle.
const LINE_MIN_VOICED: f64 = 0.2;
/// The voice has to stay on a new note this long to make it a note of its
/// own (so vibrato and slides into a note don't).
const MIN_NOTE_SECS: f64 = 0.12;
/// ...and be this many semitones from the note it's on.
const MOVE_SEMITONES: f32 = 0.75;

/// The voice's pitch every [`HOP_SECS`], as a MIDI note number (60 is
/// middle C, with fractions), or `None` where there's none.
#[derive(Clone, Debug, Default)]
pub struct Pitches {
    pub frames: Vec<Option<f32>>,
}

impl Pitches {
    /// The same readings, `secs` later (an export's lead-in).
    pub fn delayed(mut self, secs: f64) -> Pitches {
        let n = (secs / HOP_SECS).round().max(0.0) as usize;
        self.frames.splice(0..0, std::iter::repeat_n(None, n));
        self
    }

    fn between(&self, start: f64, end: f64) -> &[Option<f32>] {
        let a = ((start / HOP_SECS).round().max(0.0) as usize).min(self.frames.len());
        let b = ((end / HOP_SECS).round().max(0.0) as usize).clamp(a, self.frames.len());
        &self.frames[a..b]
    }
}

/// The pitch of mono `samples` (at `rate` Hz), only where `spans` (start,
/// end in seconds) say there's singing: everywhere else has none, which
/// saves the time of looking.
pub fn track(samples: &[f32], rate: u32, spans: &[(f64, f64)]) -> Pitches {
    let rate_f = rate as f64;
    let hop = (HOP_SECS * rate_f).round() as usize;
    let window = (WINDOW_SECS * rate_f).round() as usize;
    let max_lag = (rate_f / MIN_HZ).ceil() as usize;
    let min_lag = (rate_f / MAX_HZ).floor().max(2.0) as usize;
    let n_frames = samples.len() / hop.max(1) + 1;
    let mut wanted = vec![false; n_frames];
    for &(s, e) in spans {
        let a = ((s / HOP_SECS).floor().max(0.0) as usize).min(n_frames);
        let b = ((e / HOP_SECS).ceil().max(0.0) as usize).min(n_frames);
        wanted[a..b].iter_mut().for_each(|w| *w = true);
    }

    // Each frame's loudness, to leave out the quiet ones.
    let rms = |at: usize| {
        let s = &samples[at.min(samples.len())..(at + window).min(samples.len())];
        if s.is_empty() {
            0.0
        } else {
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        }
    };
    let centre = |f: usize| (f * hop).saturating_sub(window / 2);
    let mut loud: Vec<f32> = (0..n_frames)
        .filter(|&f| wanted[f])
        .map(|f| rms(centre(f)))
        .filter(|&r| r > 0.0)
        .collect();
    loud.sort_by(f32::total_cmp);
    // The loud singing: near the top, but not a single loudest click.
    let reference = loud
        .get(loud.len().saturating_sub(1).min(loud.len() * 95 / 100))
        .copied()
        .unwrap_or(0.0);
    let floor = reference * 10f32.powf(-QUIET_DB / 20.0);

    let mut diff = vec![0f32; max_lag + 1];
    let frames = (0..n_frames)
        .map(|f| {
            if !wanted[f] {
                return None;
            }
            let at = centre(f);
            if at + window + max_lag > samples.len() || rms(at) < floor || floor <= 0.0 {
                return None;
            }
            let x = &samples[at..at + window + max_lag];
            yin(x, window, min_lag, max_lag, &mut diff).map(|lag| {
                let hz = rate_f / lag;
                (69.0 + 12.0 * (hz / 440.0).log2()) as f32
            })
        })
        .collect();
    Pitches {
        frames: cleaned(frames),
    }
}

/// Readings that jump away from the ones around them (within 50 ms
/// either side): an octave (or two) out is moved back, anything else more
/// than 2.5 semitones out is dropped. Where the voice really moves, the
/// readings either side of it agree with each other, so they stay.
fn cleaned(frames: Vec<Option<f32>>) -> Vec<Option<f32>> {
    let reach = 5;
    (0..frames.len())
        .map(|i| {
            let p = frames[i]?;
            let around: Vec<f32> = (i.saturating_sub(reach)..(i + reach + 1).min(frames.len()))
                .filter(|&j| j != i)
                .filter_map(|j| frames[j])
                .collect();
            if around.len() < 3 {
                return Some(p);
            }
            let m = median(&around)?;
            let d = p - m;
            if d.abs() <= 2.5 {
                return Some(p);
            }
            [-24.0f32, -12.0, 12.0, 24.0]
                .into_iter()
                .find(|o| (d - o).abs() < 1.0)
                .map(|o| p - o)
        })
        .collect()
}

/// How far the singing sits from concert pitch (A = 440 Hz), in
/// semitones (-0.5 to 0.5): the average distance from the nearest
/// semitone, as a direction around a circle (so 0.45 and -0.45 average to
/// 0.5, not 0), of the readings averaged over 0.2 s (a vibrato's swing).
/// 0 with less than 3 s of singing to go on, or when they don't agree.
fn tuning(frames: &[Option<f32>]) -> f32 {
    const SPAN: usize = 20;
    let (mut x, mut y, mut n) = (0f64, 0f64, 0usize);
    for w in frames.windows(SPAN) {
        let Some(sum) = w.iter().try_fold(0f64, |acc, p| p.map(|p| acc + p as f64)) else {
            continue;
        };
        let p = sum / SPAN as f64;
        let a = 2.0 * std::f64::consts::PI * (p - p.round());
        x += a.cos();
        y += a.sin();
        n += 1;
    }
    let agree = (x * x + y * y).sqrt() / n.max(1) as f64;
    if n < 300 || agree < 0.5 {
        return 0.0;
    }
    (y.atan2(x) / (2.0 * std::f64::consts::PI)) as f32
}

/// YIN on `x` (`window + max_lag` samples): the period in samples, with a
/// fraction, or `None` with no clear one.
fn yin(x: &[f32], window: usize, min_lag: usize, max_lag: usize, d: &mut [f32]) -> Option<f64> {
    let head = &x[..window];
    for lag in 1..=max_lag {
        let shifted = &x[lag..lag + window];
        d[lag] = head
            .iter()
            .zip(shifted)
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
    }
    // Normalised by the running mean, so a match at lag 0 doesn't count.
    d[0] = 1.0;
    let mut running = 0f32;
    for (lag, v) in d.iter_mut().enumerate().take(max_lag + 1).skip(1) {
        running += *v;
        *v = if running > 0.0 {
            *v * lag as f32 / running
        } else {
            1.0
        };
    }
    // The first dip under the threshold, down to its bottom; else the
    // deepest dip, if it's deep enough.
    let mut found = None;
    let mut lag = min_lag;
    while lag < max_lag {
        if d[lag] < THRESHOLD {
            while lag + 1 < max_lag && d[lag + 1] < d[lag] {
                lag += 1;
            }
            found = Some(lag);
            break;
        }
        lag += 1;
    }
    let lag = match found {
        Some(l) => l,
        None => {
            let l = (min_lag..max_lag).min_by(|&a, &b| d[a].total_cmp(&d[b]))?;
            if d[l] > MAX_MISMATCH {
                return None;
            }
            l
        }
    };
    // Between samples: the bottom of the parabola through the three.
    let (a, b, c) = (d[lag - 1], d[lag], d[lag + 1]);
    let bend = a - 2.0 * b + c;
    let shift = if bend > 0.0 {
        (0.5 * (a - c) / bend).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    Some(lag as f64 + shift as f64)
}

/// One UltraStar note: from `start` to `end` (seconds), at `pitch` (MIDI
/// note number), or freestyle (`None`: not scored).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f64,
    pub end: f64,
    pub pitch: Option<i32>,
}

/// The notes of every timing unit of every line: `lines[l][u]` are the
/// notes of line `l`'s unit `u` (in [`crate::lyrics::word_timings`]'
/// order), never empty, the first starting at the unit's start and the
/// last ending at its end.
#[derive(Clone, Debug, Default)]
pub struct Melody {
    pub lines: Vec<Vec<Vec<Note>>>,
}

impl Melody {
    /// The melody of `timed` in `pitches` (on the same clock).
    pub fn of(timed: &[TimedLine], pitches: &Pitches) -> Melody {
        let offset = tuning(&pitches.frames);
        // First every unit's own pieces, then fill the gaps and fix
        // octaves over the whole song (neighbours across lines count).
        let mut lines: Vec<Vec<Vec<Note>>> = Vec::with_capacity(timed.len());
        for line in timed {
            let words = crate::lyrics::word_timings(line);
            let voiced: f64 = words
                .iter()
                .map(|w| {
                    let f = pitches.between(w.highlight_at, w.held_until);
                    f.iter().filter(|p| p.is_some()).count() as f64
                })
                .sum();
            let frames: f64 = words
                .iter()
                .map(|w| ((w.held_until - w.highlight_at) / HOP_SECS).max(1.0))
                .sum();
            let freestyle = voiced / frames.max(1.0) < LINE_MIN_VOICED;
            lines.push(
                words
                    .iter()
                    .map(|w| {
                        let (s, e) = (w.highlight_at, w.held_until.max(w.highlight_at));
                        if freestyle {
                            return vec![Note {
                                start: s,
                                end: e,
                                pitch: None,
                            }];
                        }
                        unit_notes(pitches, s, e, offset)
                    })
                    .collect(),
            );
        }
        fix_octaves(&mut lines);
        fill_gaps(&mut lines);
        Melody { lines }
    }
}

/// A placeholder for "has a pitch, not worked out yet".
const UNKNOWN: i32 = i32::MIN;

/// The notes of one unit from `start` to `end`: its pitch, or the notes it
/// moves through. A unit with too little pitch of its own gets
/// [`UNKNOWN`], filled in by [`fill_gaps`].
fn unit_notes(pitches: &Pitches, start: f64, end: f64, offset: f32) -> Vec<Note> {
    let frames = pitches.between(start, end);
    let voiced: Vec<f32> = frames.iter().flatten().copied().collect();
    let whole = |pitch| {
        vec![Note {
            start,
            end,
            pitch: Some(pitch),
        }]
    };
    if frames.is_empty() || (voiced.len() as f64) < frames.len() as f64 * MIN_VOICED {
        return whole(UNKNOWN);
    }
    // Runs at one note: a new run starts when the voice has been
    // MOVE_SEMITONES away from the current run's note for MIN_NOTE_SECS.
    let min_frames = ((MIN_NOTE_SECS / HOP_SECS).round() as usize).max(1);
    let mut runs: Vec<(usize, usize)> = Vec::new(); // (first frame, end frame)
    let mut run_start = 0usize;
    let mut away_since: Option<usize> = None;
    let mut since_start: Vec<f32> = Vec::new();
    for (i, p) in frames.iter().enumerate() {
        let Some(p) = *p else { continue };
        let here = median(&since_start);
        match here {
            Some(m) if (p - m).abs() > MOVE_SEMITONES => {
                let from = *away_since.get_or_insert(i);
                if i + 1 - from >= min_frames && from - run_start >= min_frames {
                    runs.push((run_start, from));
                    run_start = from;
                    since_start = frames[from..=i].iter().flatten().copied().collect();
                    away_since = None;
                    continue;
                }
            }
            _ => away_since = None,
        }
        since_start.push(p);
    }
    runs.push((run_start, frames.len()));

    let n = runs.len();
    let notes: Vec<Note> = runs
        .iter()
        .enumerate()
        .map(|(k, &(a, b))| {
            let ps: Vec<f32> = frames[a..b].iter().flatten().copied().collect();
            Note {
                start: if k == 0 {
                    start
                } else {
                    start + a as f64 * HOP_SECS
                },
                end: if k + 1 == n {
                    end
                } else {
                    start + b as f64 * HOP_SECS
                },
                pitch: Some(median(&ps).map_or(UNKNOWN, |m| (m - offset).round() as i32)),
            }
        })
        .collect();
    merge_repeats(notes)
}

/// Neighbouring notes at the same pitch, as one.
fn merge_repeats(notes: Vec<Note>) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::with_capacity(notes.len());
    for n in notes {
        match out.last_mut() {
            Some(last) if last.pitch == n.pitch => last.end = n.end,
            _ => out.push(n),
        }
    }
    out
}

fn median(v: &[f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let m = s.len() / 2;
    Some(if s.len().is_multiple_of(2) {
        (s[m - 1] + s[m]) / 2.0
    } else {
        s[m]
    })
}

/// Every note with a known pitch, in order, as places in `lines`.
fn known(lines: &[Vec<Vec<Note>>]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for (l, units) in lines.iter().enumerate() {
        for (u, notes) in units.iter().enumerate() {
            for (k, n) in notes.iter().enumerate() {
                if n.pitch.is_some_and(|p| p != UNKNOWN) {
                    out.push((l, u, k));
                }
            }
        }
    }
    out
}

/// A note 9 or more semitones from the middle of the 8 known notes around
/// it moves by octaves towards it.
fn fix_octaves(lines: &mut [Vec<Vec<Note>>]) {
    let at = known(lines);
    let pitch = |lines: &[Vec<Vec<Note>>], i: usize| {
        let (l, u, k) = at[i];
        lines[l][u][k].pitch.unwrap()
    };
    let original: Vec<i32> = (0..at.len()).map(|i| pitch(lines, i)).collect();
    for i in 0..at.len() {
        let around: Vec<f32> = (i.saturating_sub(4)..(i + 5).min(at.len()))
            .filter(|&j| j != i)
            .map(|j| original[j] as f32)
            .collect();
        let Some(m) = median(&around) else { continue };
        let mut p = original[i];
        while (p as f32 - m) >= 9.0 {
            p -= 12;
        }
        while (m - p as f32) >= 9.0 {
            p += 12;
        }
        let (l, u, k) = at[i];
        lines[l][u][k].pitch = Some(p);
    }
    // Two notes in a row of one unit may now be the same.
    for units in lines.iter_mut() {
        for notes in units.iter_mut() {
            *notes = merge_repeats(std::mem::take(notes));
        }
    }
}

/// Units without a pitch of their own take the nearest known note's in
/// the same line (the one before, else the one after); a line with none
/// at all takes the song's nearest.
fn fill_gaps(lines: &mut [Vec<Vec<Note>>]) {
    let flat: Vec<(usize, i32)> = lines
        .iter()
        .enumerate()
        .flat_map(|(l, units)| {
            units
                .iter()
                .flatten()
                .filter_map(move |n| n.pitch.filter(|&p| p != UNKNOWN).map(|p| (l, p)))
        })
        .collect();
    for (l, units) in lines.iter_mut().enumerate() {
        let mut last: Option<i32> = None;
        let first_in_line = units
            .iter()
            .flatten()
            .find_map(|n| n.pitch.filter(|&p| p != UNKNOWN));
        let nearest_line = || {
            flat.iter()
                .min_by_key(|(fl, _)| fl.abs_diff(l))
                .map(|&(_, p)| p)
        };
        for notes in units.iter_mut() {
            for n in notes.iter_mut() {
                match n.pitch {
                    Some(UNKNOWN) => {
                        // No pitch anywhere in the song: middle C.
                        n.pitch = Some(last.or(first_in_line).or_else(nearest_line).unwrap_or(60));
                    }
                    Some(p) => last = Some(p),
                    None => {}
                }
            }
        }
    }
}

/// The 16 kHz mono vocals of a separation (see [`crate::vocals`]), for
/// [`track`].
pub fn vocals_16k(sep: &crate::vocals::Separation) -> anyhow::Result<Vec<f32>> {
    let [l, r] = &sep.vocals;
    let mono: Vec<f32> = l.iter().zip(r).map(|(a, b)| (a + b) / 2.0).collect();
    crate::align::to_16k(mono, sep.sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LyricLine;

    const RATE: u32 = 16_000;

    /// A sung-like tone: harmonics, a little vibrato, at MIDI note `midi`.
    fn voice(midi: f32, secs: f64, out: &mut Vec<f32>) {
        let hz = 440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0);
        let mut phase = out.len() as f64; // any start
        for i in 0..(secs * RATE as f64) as usize {
            let t = i as f64 / RATE as f64;
            let f = hz * (1.0 + 0.006 * (2.0 * std::f64::consts::PI * 5.5 * t).sin());
            phase += 2.0 * std::f64::consts::PI * f / RATE as f64;
            let s = (1..=6)
                .map(|h| (phase * h as f64).sin() / h as f64)
                .sum::<f64>();
            out.push((0.2 * s) as f32);
        }
    }

    fn silence(secs: f64, out: &mut Vec<f32>) {
        out.extend(std::iter::repeat_n(0.0, (secs * RATE as f64) as usize));
    }

    fn line(text: &str, start: f64, end: f64, words: &[(f64, f64)]) -> TimedLine {
        let mut l = LyricLine::new(text);
        l.start = Some(start);
        l.word_overrides = words.iter().map(|w| Some(w.0)).collect();
        l.word_end_overrides = words.iter().map(|w| Some(w.1)).collect();
        TimedLine::from_line(&l, start, end)
    }

    #[test]
    fn the_pitch_of_a_voice_is_heard() {
        for midi in [45.0, 52.3, 60.0, 67.0, 76.5, 84.0] {
            let mut s = Vec::new();
            voice(midi, 1.0, &mut s);
            let p = track(&s, RATE, &[(0.0, 1.0)]);
            let got: Vec<f32> = p.frames[5..90].iter().flatten().copied().collect();
            assert!(got.len() > 80, "{midi}: {} of 85", got.len());
            let m = median(&got).unwrap();
            assert!((m - midi).abs() < 0.15, "{midi}: {m}");
        }
    }

    #[test]
    fn silence_and_noise_have_no_pitch() {
        let mut s = Vec::new();
        voice(60.0, 1.0, &mut s);
        silence(1.0, &mut s);
        // Noise, as loud as the voice.
        let mut x = 12345u32;
        for _ in 0..RATE {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            s.push((x as f32 / u32::MAX as f32 - 0.5) * 0.5);
        }
        let p = track(&s, RATE, &[(0.0, 3.0)]);
        assert!(p.frames[110..190].iter().all(|f| f.is_none()));
        let noisy = p.frames[210..290].iter().filter(|f| f.is_some()).count();
        assert!(noisy < 8, "{noisy}");
        // Outside the spans: not looked at.
        let p = track(&s, RATE, &[(0.0, 0.5)]);
        assert!(p.frames[60..].iter().all(|f| f.is_none()));
    }

    #[test]
    fn each_word_gets_its_note_and_a_held_word_its_notes() {
        let mut s = Vec::new();
        silence(0.5, &mut s);
        voice(60.0, 0.5, &mut s); // "la" C4
        voice(64.0, 0.5, &mut s); // "la" E4
        voice(67.0, 0.6, &mut s); // "oh": G4 then A4 then G4
        voice(69.0, 0.6, &mut s);
        voice(67.0, 0.6, &mut s);
        silence(0.5, &mut s);
        let words = [(0.5, 1.0), (1.0, 1.5), (1.5, 3.3)];
        let timed = vec![line("la la oh", 0.5, 3.3, &words)];
        let p = track(&s, RATE, &[(0.5, 3.3)]);
        let m = Melody::of(&timed, &p);
        let pitches: Vec<Vec<i32>> = m.lines[0]
            .iter()
            .map(|ns| ns.iter().map(|n| n.pitch.unwrap()).collect())
            .collect();
        assert_eq!(pitches, vec![vec![60], vec![64], vec![67, 69, 67]]);
        // The notes cover each word, end to end, near where they change.
        let oh = &m.lines[0][2];
        assert_eq!(oh[0].start, 1.5);
        assert_eq!(oh[2].end, 3.3);
        assert!((oh[1].start - 2.1).abs() < 0.08, "{oh:?}");
        assert!((oh[2].start - 2.7).abs() < 0.08, "{oh:?}");
        for w in oh.windows(2) {
            assert_eq!(w[0].end, w[1].start);
        }
    }

    #[test]
    fn vibrato_and_a_slide_into_the_note_are_one_note() {
        let mut s = Vec::new();
        // A quick slide up from two semitones below, then a wide vibrato.
        for k in 0..8 {
            voice(58.0 + k as f32 * 0.25, 0.01, &mut s);
        }
        for k in 0..60 {
            let wobble = 0.6 * ((k as f32) * 0.7).sin();
            voice(60.0 + wobble, 0.02, &mut s);
        }
        let end = s.len() as f64 / RATE as f64;
        let timed = vec![line("oh", 0.0, end, &[(0.0, end)])];
        let m = Melody::of(&timed, &track(&s, RATE, &[(0.0, end)]));
        assert_eq!(m.lines[0][0].len(), 1, "{:?}", m.lines[0][0]);
        assert_eq!(m.lines[0][0][0].pitch, Some(60));
    }

    #[test]
    fn quiet_words_borrow_a_pitch_and_unsung_lines_are_freestyle() {
        let mut s = Vec::new();
        voice(62.0, 0.5, &mut s);
        silence(0.3, &mut s); // a word with no voice
        voice(65.0, 0.5, &mut s);
        silence(2.0, &mut s); // a whole line with none
        let timed = vec![
            line(
                "one two three",
                0.0,
                1.3,
                &[(0.0, 0.5), (0.5, 0.8), (0.8, 1.3)],
            ),
            line("spoken words", 1.5, 3.0, &[(1.5, 2.2), (2.2, 3.0)]),
        ];
        let p = track(&s, RATE, &[(0.0, 1.3), (1.5, 3.0)]);
        let m = Melody::of(&timed, &p);
        let first: Vec<Option<i32>> = m.lines[0].iter().map(|ns| ns[0].pitch).collect();
        assert_eq!(first, vec![Some(62), Some(62), Some(65)]);
        assert!(m.lines[1].iter().flatten().all(|n| n.pitch.is_none()));
    }

    #[test]
    fn stray_readings_are_moved_back_or_dropped_and_real_moves_stay() {
        let mut f: Vec<Option<f32>> = vec![Some(60.0); 20];
        f[5] = Some(72.1); // an octave up
        f[8] = Some(66.0); // nowhere near
        f.extend(vec![Some(64.0); 20]); // a real move, to E
        let c = cleaned(f);
        assert_eq!(c[5], Some(60.1));
        assert_eq!(c[8], None);
        assert!(c[18..22].iter().all(|p| p.is_some()), "{c:?}");
        assert_eq!(c[20], Some(64.0));
    }

    #[test]
    fn a_song_sung_sharp_is_rounded_from_its_own_tuning() {
        // Four seconds, all of it 45 hundredths of a semitone sharp.
        let mut s = Vec::new();
        let mut words = Vec::new();
        for k in 0..8 {
            voice([60.45, 62.45][k % 2], 0.5, &mut s);
            words.push((k as f64 * 0.5, k as f64 * 0.5 + 0.5));
        }
        let text = ["la"; 8].join(" ");
        let timed = vec![line(&text, 0.0, 4.0, &words)];
        let p = track(&s, RATE, &[(0.0, 4.0)]);
        let t = tuning(&p.frames);
        assert!((t - 0.45).abs() < 0.05, "{t}");
        let m = Melody::of(&timed, &p);
        let got: Vec<Option<i32>> = m.lines[0].iter().map(|ns| ns[0].pitch).collect();
        assert_eq!(got, [Some(60), Some(62)].repeat(4));
        // Too little to go on: no correction.
        assert_eq!(tuning(&p.frames[..250]), 0.0);
    }

    #[test]
    fn a_note_an_octave_out_is_brought_back() {
        let mut lines = vec![vec![
            vec![Note {
                start: 0.0,
                end: 1.0,
                pitch: Some(60),
            }],
            vec![Note {
                start: 1.0,
                end: 2.0,
                pitch: Some(62),
            }],
            vec![Note {
                start: 2.0,
                end: 3.0,
                pitch: Some(76),
            }], // E5, should be E4
            vec![Note {
                start: 3.0,
                end: 4.0,
                pitch: Some(62),
            }],
            vec![Note {
                start: 4.0,
                end: 5.0,
                pitch: Some(60),
            }],
            vec![Note {
                start: 5.0,
                end: 6.0,
                pitch: Some(67),
            }], // a real fifth leap
        ]];
        fix_octaves(&mut lines);
        let got: Vec<i32> = lines[0].iter().map(|ns| ns[0].pitch.unwrap()).collect();
        assert_eq!(got, vec![60, 62, 64, 62, 60, 67]);
    }

    /// `MELODY_DIR=<folder of song.vocals.wav + song.lines.csv>`: how the
    /// melody of real singing comes out. With no right answers to hand,
    /// two checks that would fail if the pitches were wrong:
    /// - the vocals made 3 semitones higher come out 3 semitones higher,
    ///   note for note;
    /// - the notes keep to one key: real melodies keep almost entirely to
    ///   the 7 notes of their scale, wrong pitches would spread over 12.
    #[test]
    #[ignore]
    fn the_melody_of_real_songs() {
        let dir = std::path::PathBuf::from(std::env::var("MELODY_DIR").unwrap());
        let mut csvs: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(".lines.csv"))
            .collect();
        csvs.sort();
        for csv in csvs {
            let stem = csv.to_string_lossy().replace(".lines.csv", "");
            let vocals =
                crate::align::load_mono_16k(std::path::Path::new(&format!("{stem}.vocals.wav")))
                    .unwrap();
            let lines: Vec<(LyricLine, f64, f64)> = std::fs::read_to_string(&csv)
                .unwrap()
                .lines()
                .skip(1)
                .filter_map(|row| {
                    let mut f = row.splitn(3, ',');
                    let (s, e, t) = (f.next()?, f.next()?, f.next()?);
                    let l = LyricLine::new(t.trim_matches('"'));
                    Some((l, s.parse().ok()?, e.parse().ok()?))
                })
                .collect();
            let timed: Vec<TimedLine> = lines
                .iter()
                .map(|(l, s, e)| TimedLine::from_line(l, *s, *e))
                .collect();
            let spans: Vec<(f64, f64)> = timed.iter().map(|t| (t.start, t.end)).collect();
            let t0 = std::time::Instant::now();
            let m = Melody::of(&timed, &track(&vocals, RATE, &spans));
            let took = t0.elapsed().as_secs_f64();

            let notes: Vec<Note> = m.lines.iter().flatten().flatten().copied().collect();
            let sung: Vec<&Note> = notes.iter().filter(|n| n.pitch.is_some()).collect();
            let units: usize = m.lines.iter().map(|l| l.len()).sum();
            let mut by_class = [0f64; 12];
            for n in &sung {
                by_class[n.pitch.unwrap().rem_euclid(12) as usize] += n.end - n.start;
            }
            let total: f64 = by_class.iter().sum();
            let major = [0, 2, 4, 5, 7, 9, 11];
            let in_key = (0..12)
                .map(|k| major.iter().map(|d| by_class[(k + d) % 12]).sum::<f64>())
                .fold(0.0, f64::max)
                / total;
            let ps: Vec<i32> = sung.iter().map(|n| n.pitch.unwrap()).collect();
            let (lo, hi) = (ps.iter().min().unwrap(), ps.iter().max().unwrap());
            let leaps = ps.windows(2).filter(|w| (w[0] - w[1]).abs() > 7).count();

            // 3 semitones up: the same samples, as if recorded at a higher
            // rate, back at 16 kHz - everything higher and a little faster.
            let up = 2f64.powf(3.0 / 12.0);
            let higher =
                crate::align::to_16k(vocals.clone(), (RATE as f64 * up).round() as u32).unwrap();
            // The same words, at the same moments of the faster singing.
            let fast: Vec<TimedLine> = lines
                .iter()
                .zip(&timed)
                .map(|((l, s, e), t)| {
                    let words = crate::lyrics::word_timings(t);
                    let mut l = l.clone();
                    l.word_overrides = words.iter().map(|w| Some(w.highlight_at / up)).collect();
                    l.word_end_overrides = words.iter().map(|w| Some(w.held_until / up)).collect();
                    TimedLine::from_line(&l, s / up, e / up)
                })
                .collect();
            let fspans: Vec<(f64, f64)> = fast.iter().map(|t| (t.start, t.end)).collect();
            let m2 = Melody::of(&fast, &track(&higher, RATE, &fspans));
            // The written pitch every 50 ms of singing, both ways.
            let at = |m: &Melody, t: f64| {
                m.lines
                    .iter()
                    .flatten()
                    .flatten()
                    .find(|n| n.start <= t && t < n.end)
                    .and_then(|n| n.pitch)
            };
            let (mut same, mut near, mut all) = (0, 0, 0);
            for n in &sung {
                let mut t = n.start + 0.025;
                while t < n.end {
                    if let Some(pb) = at(&m2, t / up) {
                        let d = pb - n.pitch.unwrap() - 3;
                        all += 1;
                        same += (d == 0) as usize;
                        near += (d.abs() <= 1) as usize;
                    }
                    t += 0.05;
                }
            }
            let same = same as f64 / all as f64;
            let near = near as f64 / all as f64;
            eprintln!(
                "{}: {units} units, {} notes ({} freestyle), range {lo}..{hi}, in one key \
                 {:.0}%, leaps over a fifth {leaps}, 3 up: the same {:.0}%, within a \
                 semitone {:.0}%, {took:.1}s",
                std::path::Path::new(&stem)
                    .file_name()
                    .unwrap()
                    .to_string_lossy(),
                notes.len(),
                notes.len() - sung.len(),
                in_key * 100.0,
                same * 100.0,
                near * 100.0,
            );
            // On the four Jamendo songs: in one key 79-95%, the same
            // 86-91%, within a semitone 93-96%.
            assert!(in_key > 0.75 && same > 0.8 && near > 0.9);
        }
    }
}
