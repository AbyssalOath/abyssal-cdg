//! Will the lyrics be readable over a background video? The Colors panel
//! checks each text color against a plain background color; a video has no
//! one color, so this checks the colors against low-resolution samples of
//! the video ([`crate::video::BackgroundSamples`]), in the strip of the frame
//! where the lyrics are drawn, after the export's Dim scrim, and says when
//! in the song they'd be hard to read.
//!
//! For each sample it takes the strip's 10th and 90th percentile
//! brightness, so a few stray pixels don't count but a real bright or dark
//! patch does. A text color whose brightness falls between the two has
//! part of the strip about as bright as itself, so it's judged against its
//! own brightness, clamped to that range: the worst a sizable part of the
//! strip can do to it.

use crate::video::{BackgroundSamples, Rgb8, BACKING_LANE_FONT, BACKING_LANE_Y};

/// Where on the frame a text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// The main lyric block, around the middle of the frame.
    Lyrics,
    /// The backing vocals' line near the bottom.
    Backing,
}

/// One text color to check.
pub struct Text {
    /// How the warning names it ("Male sung text").
    pub label: String,
    pub color: Rgb8,
    /// The lowest contrast ratio that's fine (as in the Colors checks).
    pub min: f32,
    pub lane: Lane,
}

/// What [`warnings`] needs to know about the export.
pub struct Look {
    /// The Dim slider (0-1): how much the video is darkened.
    pub dim: f32,
    /// [`crate::video::VideoStyle::lyric_scale`].
    pub lyric_scale: f32,
}

/// When each lane has text on screen: `(from, to)` in seconds of the song.
pub struct Showing {
    pub lyrics: Vec<(f64, f64)>,
    pub backing: Vec<(f64, f64)>,
    /// The song's length.
    pub song_secs: f64,
}

/// A hard-to-read stretch must last at least this many samples to be
/// reported: a one-second flash isn't worth a warning.
const MIN_RUN_SAMPLES: usize = 2;
/// How many stretches a warning lists before "and N more".
const MAX_LISTED: usize = 3;

/// WCAG's linear-light value of each 8-bit sRGB level.
fn linear_table() -> [f32; 256] {
    let mut t = [0.0; 256];
    for (i, v) in t.iter_mut().enumerate() {
        let c = i as f32 / 255.0;
        *v = if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
    }
    t
}

fn luminance(lin: &[f32; 256], r: u8, g: u8, b: u8) -> f32 {
    0.2126 * lin[r as usize] + 0.7152 * lin[g as usize] + 0.0722 * lin[b as usize]
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The rows of a `h`-high sample that `lane` covers, for a sample whose
/// shorter side is `unit` pixels (lyric sizes are fractions of the shorter
/// side, see `video::Canvas::lyric_px`).
fn lane_rows(lane: Lane, h: usize, unit: f32, lyric_scale: f32) -> std::ops::Range<usize> {
    let (center, half) = match lane {
        // Up to five lines, 0.11 of the shorter side apart, centered.
        Lane::Lyrics => (h as f32 * 0.5, 2.5 * 0.11 * unit * lyric_scale),
        Lane::Backing => (
            h as f32 * BACKING_LANE_Y,
            BACKING_LANE_FONT * unit * lyric_scale,
        ),
    };
    let top = (center - half).floor().max(0.0) as usize;
    let bottom = ((center + half).ceil() as usize).min(h);
    top..bottom.max(top + 1).min(h)
}

/// The 10th and 90th percentile brightness of `lane`'s strip in each
/// sample, after the Dim scrim.
fn strip_ranges(samples: &BackgroundSamples, look: &Look, lane: Lane) -> Vec<(f32, f32)> {
    let lin = linear_table();
    let (w, h) = (samples.w, samples.h);
    let rows = lane_rows(lane, h, w.min(h) as f32, look.lyric_scale);
    // The lyrics are centered and at most 92% of the width.
    let cols = (w * 4 / 100)..(w - w * 4 / 100);
    let keep = 1.0 - look.dim.clamp(0.0, 1.0);
    let dimmed = |v: u8| (v as f32 * keep).round() as u8;
    samples
        .frames
        .iter()
        .map(|frame| {
            let mut lums: Vec<f32> = rows
                .clone()
                .flat_map(|y| cols.clone().map(move |x| (y * w + x) * 3))
                .filter_map(|i| frame.get(i..i + 3))
                .map(|p| luminance(&lin, dimmed(p[0]), dimmed(p[1]), dimmed(p[2])))
                .collect();
            if lums.is_empty() {
                return (0.0, 0.0);
            }
            let n = lums.len();
            let (lo_i, hi_i) = (n / 10, (n * 9 / 10).min(n - 1));
            let lo = *lums.select_nth_unstable_by(lo_i, f32::total_cmp).1;
            let hi = *lums.select_nth_unstable_by(hi_i, f32::total_cmp).1;
            (lo, hi)
        })
        .collect()
}

/// Which sample shows at `t` seconds into the song: the video plays once
/// from its start, then repeats from `repeat_from` (as the export plays it).
fn sample_at(samples: &BackgroundSamples, t: f64) -> usize {
    let len = samples.frames.len();
    let clip = len as f64 * samples.step;
    let from = if samples.repeat_from < clip {
        samples.repeat_from
    } else {
        0.0
    };
    let in_clip = if t < clip {
        t
    } else {
        from + (t - clip) % (clip - from)
    };
    ((in_clip / samples.step) as usize).min(len - 1)
}

/// `m:ss`.
fn clock(t: f64) -> String {
    let s = t.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A warning for each text that's hard to read over the video for a while,
/// listing when.
pub fn warnings(
    samples: &BackgroundSamples,
    look: &Look,
    texts: &[Text],
    showing: &Showing,
) -> Vec<String> {
    if samples.frames.is_empty() || samples.step <= 0.0 {
        return Vec::new();
    }
    let lin = linear_table();
    let lyrics = strip_ranges(samples, look, Lane::Lyrics);
    let backing = if texts.iter().any(|t| t.lane == Lane::Backing) {
        strip_ranges(samples, look, Lane::Backing)
    } else {
        Vec::new()
    };
    let steps = (showing.song_secs / samples.step).ceil() as usize;
    let mut out = Vec::new();
    for text in texts {
        let (ranges, windows) = match text.lane {
            Lane::Lyrics => (&lyrics, &showing.lyrics),
            Lane::Backing => (&backing, &showing.backing),
        };
        let own = luminance(&lin, text.color.r, text.color.g, text.color.b);
        let bad: Vec<bool> = (0..steps)
            .map(|i| {
                let t = i as f64 * samples.step;
                if !windows.iter().any(|&(a, b)| t >= a && t <= b) {
                    return false;
                }
                let (lo, hi) = ranges[sample_at(samples, t)];
                contrast(own, own.clamp(lo, hi)) < text.min
            })
            .collect();
        let mut runs: Vec<(f64, f64)> = Vec::new();
        let mut i = 0;
        while i < bad.len() {
            if !bad[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < bad.len() && bad[i] {
                i += 1;
            }
            if i - start >= MIN_RUN_SAMPLES {
                runs.push((start as f64 * samples.step, i as f64 * samples.step));
            }
        }
        if runs.is_empty() {
            continue;
        }
        let mut when: Vec<String> = runs
            .iter()
            .take(MAX_LISTED)
            .map(|&(a, b)| format!("{}-{}", clock(a), clock(b.min(showing.song_secs))))
            .collect();
        if runs.len() > MAX_LISTED {
            when.push(format!("and {} more times", runs.len() - MAX_LISTED));
        }
        out.push(format!(
            "{} may be hard to read over the background video at {}. Try Text outline, more \
             Dim, or another color.",
            text.label,
            when.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples whose every pixel is `levels[i]` gray, one a second.
    fn gray(levels: &[u8]) -> BackgroundSamples {
        let (w, h) = (64, 36);
        BackgroundSamples {
            w,
            h,
            step: 1.0,
            frames: levels.iter().map(|&v| vec![v; w * h * 3]).collect(),
            repeat_from: 0.0,
        }
    }

    fn look(dim: f32) -> Look {
        Look {
            dim,
            lyric_scale: 1.0,
        }
    }

    fn white_text() -> Text {
        Text {
            label: "Male upcoming text".into(),
            color: Rgb8::new(255, 255, 255),
            min: 3.0,
            lane: Lane::Lyrics,
        }
    }

    fn showing_all(secs: f64) -> Showing {
        Showing {
            lyrics: vec![(0.0, secs)],
            backing: vec![],
            song_secs: secs,
        }
    }

    /// White words over a stretch of white video are flagged, with when.
    #[test]
    fn white_text_over_a_bright_stretch_is_flagged_with_its_times() {
        let mut levels = vec![20u8; 10];
        levels.extend([250; 5]);
        levels.extend([20; 10]);
        let w = warnings(
            &gray(&levels),
            &look(0.0),
            &[white_text()],
            &showing_all(25.0),
        );
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("Male upcoming text"), "{}", w[0]);
        assert!(w[0].contains("0:10-0:15"), "{}", w[0]);
    }

    /// Enough Dim makes the same video fine.
    #[test]
    fn dim_fixes_it() {
        let levels = vec![250u8; 10];
        let w = warnings(
            &gray(&levels),
            &look(0.8),
            &[white_text()],
            &showing_all(10.0),
        );
        assert!(w.is_empty(), "{w:?}");
    }

    /// Bright video while no lyrics are on screen, or for only a second,
    /// isn't worth a warning.
    #[test]
    fn only_counts_while_lyrics_show_and_for_more_than_a_moment() {
        let mut levels = vec![250u8; 5];
        levels.extend([20; 5]);
        let showing = Showing {
            lyrics: vec![(5.0, 10.0)],
            backing: vec![],
            song_secs: 10.0,
        };
        assert!(warnings(&gray(&levels), &look(0.0), &[white_text()], &showing).is_empty());
        let mut levels = vec![20u8; 10];
        levels[4] = 250;
        assert!(warnings(
            &gray(&levels),
            &look(0.0),
            &[white_text()],
            &showing_all(10.0)
        )
        .is_empty());
    }

    /// A video shorter than the song repeats from `repeat_from`, so a bright
    /// stretch comes back later in the song.
    #[test]
    fn a_repeating_video_is_checked_where_it_repeats() {
        let mut s = gray(&[20, 20, 250, 250, 20]);
        s.repeat_from = 2.0;
        assert_eq!(sample_at(&s, 4.0), 4);
        assert_eq!(sample_at(&s, 5.0), 2);
        assert_eq!(sample_at(&s, 8.0), 2);
        let w = warnings(&s, &look(0.0), &[white_text()], &showing_all(11.0));
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("0:02-0:04, 0:05-0:07, 0:08-0:10"), "{}", w[0]);
    }

    /// Dark words have the opposite problem: a dark video.
    #[test]
    fn dark_text_over_a_dark_video_is_flagged() {
        let text = Text {
            label: "The next-line preview".into(),
            color: Rgb8::new(30, 30, 30),
            min: 1.8,
            lane: Lane::Lyrics,
        };
        let w = warnings(&gray(&[10; 6]), &look(0.0), &[text], &showing_all(6.0));
        assert_eq!(w.len(), 1);
    }

    /// The backing lane is checked against the bottom of the frame, not
    /// the middle.
    #[test]
    fn backing_text_is_checked_against_the_bottom_strip() {
        let (w, h) = (64usize, 36usize);
        let mut frame = vec![20u8; w * h * 3];
        let rows = lane_rows(Lane::Backing, h, h as f32, 1.0);
        for y in rows {
            frame[y * w * 3..(y + 1) * w * 3].fill(250);
        }
        let samples = BackgroundSamples {
            w,
            h,
            step: 1.0,
            frames: vec![frame; 4],
            repeat_from: 0.0,
        };
        let showing = Showing {
            lyrics: vec![(0.0, 4.0)],
            backing: vec![(0.0, 4.0)],
            song_secs: 4.0,
        };
        let backing = Text {
            lane: Lane::Backing,
            label: "Backing upcoming text".into(),
            ..white_text()
        };
        let out = warnings(&samples, &look(0.0), &[white_text(), backing], &showing);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].starts_with("Backing"));
    }
}
