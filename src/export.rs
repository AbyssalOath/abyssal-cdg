//! Turns timed lyrics into an actual CDG byte stream.
//!
//! Layout: two text rows are used for the current line's own words - a
//! "current" row (starting at row 6, a 2-row-tall band so it can render at
//! 2x size when it fits) plus, below it, a dim single-row "preview" of the
//! next line (row 10). A backing/echo vocal (row 8, see
//! [`crate::lyrics::BackingVocal`]), if the current line has one, gets its
//! own row directly under the current line's band, with its own
//! independent word-wipe running concurrently with the current line's own -
//! see [`HighlightEvent`] for how the two wipes get interleaved correctly.
//! Also: a title/artist intro card (rows 1-4) at the very start, and a "get
//! ready" countdown row (row 13) during long instrumental breaks. Each
//! line's words light up left-to-right in sync with its estimated singing
//! duration (a classic color-wipe), using [`crate::lyrics::word_timings`].
//!
//! That's the [`CdgLayout::Classic`] layout. The page layouts
//! ([`CdgLayout::Page3`]/[`CdgLayout::Page4`]) instead show 3 or 4 lines
//! at once, stacked in fixed "slots" (see [`PageGeometry`]), the classic
//! professional karaoke look: the page is drawn when its first line starts,
//! and as each line finishes being sung, its slot is erased and refilled
//! with the line that many lines ahead - so the next few lines are always
//! readable in advance. A countdown break ends the page; the next line
//! starts a fresh one from the top slot. The refills are drawn in the gaps
//! between wipe steps (see [`BackingLane::background`]), so they never
//! push a highlight late. Backing vocals get a row below the page.
//!
//! In every layout, a main line too long for one row (more than
//! [`SAFE_COLS`] characters) is wrapped onto consecutive lines at a word
//! boundary first (see [`wrap_for_cdg`]) instead of being cut off.
//!
//! Text size: CDG's native font is only 6 pixels wide, which reads as
//! quite small/blocky on modern displays. Since the format's canvas is a
//! fixed 300x216 pixels no matter what (there's no "resolution setting" -
//! see `video.rs` for an HD/4K alternative), we make the best of it: the
//! current line renders at 2x size (each character spanning a 2x2 grid of
//! tiles) whenever it's short enough to fit, and automatically falls back
//! to normal size for longer lines so nothing runs off-screen or clips. A
//! backing-track line always renders at 1x - a smaller, visually secondary
//! row. With a smooth [`CdgFont`] (see `cdg_text.rs`), the 2-row bands are
//! drawn in a real font instead, at whatever size fits; either way a line
//! arrives here as a [`LineLayout`] of ready-made tiles.
//!
//! Color palette: the CDG format gives us 16 color slots, and all 16 are
//! used: 8 for background/voice text colors (loaded via the low CLUT,
//! completely full: background + 3 voices x 2 colors + preview), and 8
//! more for the title/artist card plus the "screaming", "default" and
//! "backing" voice color pairs (loaded via the high CLUT, also full). There
//! is no room left for another voice color pair.

use crate::cdg::{CdgColor, CdgWriter, TilePixels, BLANK_TILE, SAFE_COLS};
pub use crate::cdg_text::CdgFont;
use crate::font;
use crate::lyrics::{
    backing_display_windows, countdown_window, effective_singer_label, intro_countdown_window,
    singer_legend, word_timings, CountdownMode, LeadInMode, LeadInSettings, Singer, TimedLine,
    TimingSettings, SUNG_LINGER_SECS,
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The current line gets a 2-row-tall band so it can use 2x-scaled text.
const TITLE_ROW: u8 = 1;
const ARTIST_ROW: u8 = 4;
/// Row for the singer color legend (e.g. "Male  Female"), shown alongside
/// the title/artist card for songs with more than one voice color in play.
const LEGEND_ROW: u8 = 5;
const CURRENT_ROW: u8 = 6;
/// The backing track (see [`crate::lyrics::LyricLine::is_backing`])
/// renders here, directly beneath the current line's own band, always at
/// 1x scale - a smaller row for what's meant to read as a secondary voice,
/// with its own independent word-wipe running concurrently with whatever
/// main line is playing. This row is owned entirely by the backing track's
/// own schedule (see [`BackingLane`]), independent of the main lines'
/// loop, since a backing line can start/end anywhere relative to them.
/// Free during normal singing (rows 8-9, 11-12, and 14-15 are all
/// otherwise unused outside the title card), so this doesn't crowd
/// anything else out.
const BACKING_ROW: u8 = 8;
/// The next-line preview: one row (10), or rows 10-11 for a line in
/// Chinese, Japanese or Korean ([`crate::cdg_text::wants_two_rows`]).
const PREVIEW_ROW: u8 = 10;
const PREVIEW_ROWS: u8 = 2;
const COUNTDOWN_ROW: u8 = 13;

/// How the `.cdg` screen is laid out - see the module docs. Saved per
/// project; `Classic` for every project saved before this existed.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum CdgLayout {
    /// The current line plus a dim preview of the next one.
    #[default]
    Classic,
    /// 3 lines on screen at once, refilled as they're sung.
    Page3,
    /// 4 lines on screen at once, refilled as they're sung.
    Page4,
}

impl CdgLayout {
    pub const ALL: [CdgLayout; 3] = [CdgLayout::Classic, CdgLayout::Page3, CdgLayout::Page4];

    pub fn label(self) -> &'static str {
        match self {
            CdgLayout::Classic => "2 lines (current + next)",
            CdgLayout::Page3 => "3-line page",
            CdgLayout::Page4 => "4-line page",
        }
    }

    fn page(self) -> Option<&'static PageGeometry> {
        match self {
            CdgLayout::Classic => None,
            CdgLayout::Page3 => Some(&PAGE3),
            CdgLayout::Page4 => Some(&PAGE4),
        }
    }
}

/// Where a page layout's lines go: one 2-row band per slot (room for 2x
/// text), with a blank row between slots, and the backing lane's own row.
/// [`COUNTDOWN_ROW`] stays where it is in every layout - no slot or
/// backing row uses it, so the countdown dots never collide with a page
/// being drawn early.
struct PageGeometry {
    slots: &'static [u8],
    backing_row: u8,
}

/// Rows 2-3, 5-6, 8-9; backing at 11 - roughly centered above the countdown.
const PAGE3: PageGeometry = PageGeometry {
    slots: &[2, 5, 8],
    backing_row: 11,
};
/// Rows 1-2, 4-5, 7-8, 10-11; backing at 14 (just under the countdown row,
/// which is empty while lines are being sung).
const PAGE4: PageGeometry = PageGeometry {
    slots: &[1, 4, 7, 10],
    backing_row: 14,
};

/// Preferred (largest) scale for the title card and current line; both
/// fall back to 1x automatically if the text is too long to fit at this size.
const PREFERRED_SCALE: u8 = 2;

// Low CLUT (palette indices 0-7):
const BG: u8 = 0;
const MALE_UNSUNG: u8 = 1;
const MALE_HIGHLIGHT: u8 = 2;
const FEMALE_UNSUNG: u8 = 3;
const FEMALE_HIGHLIGHT: u8 = 4;
const DUET_UNSUNG: u8 = 5;
const DUET_HIGHLIGHT: u8 = 6;
const PREVIEW: u8 = 7;
// High CLUT (palette indices 8-15, loaded separately; all 8 used):
const TITLE: u8 = 8;
const ARTIST: u8 = 9;
const SCREAMING_UNSUNG: u8 = 10;
const SCREAMING_HIGHLIGHT: u8 = 11;
const DEFAULT_UNSUNG: u8 = 12;
const DEFAULT_HIGHLIGHT: u8 = 13;
const BACKING_UNSUNG: u8 = 14;
const BACKING_HIGHLIGHT: u8 = 15;

/// A fully customizable set of on-screen colors. All defaults produce the
/// classic white/yellow karaoke look; duet voices get their own color pair
/// so singers can tell at a glance whose line is whose.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub background: CdgColor,
    /// Color for a line whose singer hasn't been manually set - defaults to
    /// the same look as `male_unsung`/`male_highlight`, but independently
    /// adjustable (e.g. to match a background image/video's palette).
    pub default_unsung: CdgColor,
    pub default_highlight: CdgColor,
    pub male_unsung: CdgColor,
    pub male_highlight: CdgColor,
    pub female_unsung: CdgColor,
    pub female_highlight: CdgColor,
    pub duet_unsung: CdgColor,
    pub duet_highlight: CdgColor,
    /// Color for the dimmed next-line preview and unlit countdown markers.
    pub preview: CdgColor,
    pub title: CdgColor,
    pub artist: CdgColor,
    pub screaming_unsung: CdgColor,
    pub screaming_highlight: CdgColor,
    /// Color pair for [`Singer::Backing`] - the default voice of a
    /// backing-track line.
    pub backing_unsung: CdgColor,
    pub backing_highlight: CdgColor,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            background: CdgColor::new(0, 0, 2),
            default_unsung: CdgColor::new(14, 14, 14),
            default_highlight: CdgColor::new(15, 15, 0),
            male_unsung: CdgColor::new(14, 14, 14),
            male_highlight: CdgColor::new(15, 15, 0),
            female_unsung: CdgColor::new(10, 10, 15),
            female_highlight: CdgColor::new(15, 5, 15),
            // Duet sings in sky blue (not orange): orange vs Male's yellow
            // is near-indistinguishable with red-green color blindness, the
            // most common kind; blue vs yellow reads for everyone.
            duet_unsung: CdgColor::new(10, 15, 10),
            duet_highlight: CdgColor::new(4, 11, 15),
            preview: CdgColor::new(6, 6, 9),
            title: CdgColor::new(15, 15, 15),
            artist: CdgColor::new(9, 9, 12),
            // Pale pink upcoming (the old dark red, 9/2/1, was ~2.5:1 against
            // the background - hard to read) wiping to bright red.
            screaming_unsung: CdgColor::new(15, 11, 10),
            screaming_highlight: CdgColor::new(15, 3, 0),
            backing_unsung: CdgColor::new(8, 11, 13),
            backing_highlight: CdgColor::new(0, 15, 15),
        }
    }
}

impl Palette {
    /// A high-visibility preset - near-black background, pure white/yellow
    /// text - aimed at looking good on an older or washed-out TV/projector
    /// rather than a nicer-looking monitor.
    pub fn high_contrast() -> Self {
        Self {
            background: CdgColor::new(0, 0, 0),
            default_unsung: CdgColor::new(7, 7, 7),
            default_highlight: CdgColor::new(15, 15, 0),
            male_unsung: CdgColor::new(7, 7, 7),
            male_highlight: CdgColor::new(15, 15, 0),
            female_unsung: CdgColor::new(6, 6, 9),
            female_highlight: CdgColor::new(0, 15, 15),
            duet_unsung: CdgColor::new(7, 9, 6),
            duet_highlight: CdgColor::new(15, 8, 0),
            preview: CdgColor::new(8, 8, 8),
            title: CdgColor::new(15, 15, 15),
            artist: CdgColor::new(11, 11, 11),
            screaming_unsung: CdgColor::new(15, 10, 10),
            screaming_highlight: CdgColor::new(15, 0, 0),
            backing_unsung: CdgColor::new(6, 8, 9),
            backing_highlight: CdgColor::new(0, 15, 8),
        }
    }

    /// A warm preset - deep purple background, orange/pink/gold text.
    pub fn sunset() -> Self {
        Self {
            background: CdgColor::new(2, 0, 3),
            default_unsung: CdgColor::new(9, 6, 10),
            default_highlight: CdgColor::new(15, 9, 2),
            male_unsung: CdgColor::new(9, 6, 10),
            male_highlight: CdgColor::new(15, 9, 2),
            female_unsung: CdgColor::new(10, 6, 9),
            female_highlight: CdgColor::new(15, 3, 8),
            duet_unsung: CdgColor::new(10, 7, 6),
            duet_highlight: CdgColor::new(15, 12, 0),
            preview: CdgColor::new(7, 4, 8),
            title: CdgColor::new(15, 10, 4),
            artist: CdgColor::new(11, 7, 9),
            screaming_unsung: CdgColor::new(14, 9, 10),
            screaming_highlight: CdgColor::new(15, 2, 3),
            backing_unsung: CdgColor::new(8, 7, 11),
            backing_highlight: CdgColor::new(13, 8, 15),
        }
    }

    /// A cool preset - deep navy background, cyan/blue/teal text.
    pub fn ocean() -> Self {
        Self {
            background: CdgColor::new(0, 1, 3),
            default_unsung: CdgColor::new(6, 9, 11),
            default_highlight: CdgColor::new(0, 14, 15),
            male_unsung: CdgColor::new(6, 9, 11),
            male_highlight: CdgColor::new(0, 14, 15),
            female_unsung: CdgColor::new(7, 8, 12),
            female_highlight: CdgColor::new(4, 10, 15),
            duet_unsung: CdgColor::new(6, 11, 9),
            duet_highlight: CdgColor::new(0, 15, 9),
            preview: CdgColor::new(5, 7, 9),
            title: CdgColor::new(14, 15, 15),
            artist: CdgColor::new(9, 11, 13),
            screaming_unsung: CdgColor::new(10, 10, 15),
            screaming_highlight: CdgColor::new(9, 0, 15),
            backing_unsung: CdgColor::new(6, 10, 8),
            backing_highlight: CdgColor::new(12, 15, 15),
        }
    }

    /// A near-black preset - blood-red unsung text against a solid black
    /// background, warm gold for the sung/highlight wipe. The red/gold pair
    /// is deliberately a *lightness* contrast (dark vs. bright), not a hue
    /// contrast - it stays distinguishable under deuteranopia, protanopia,
    /// and tritanopia alike, unlike a same-brightness red-vs-green pairing
    /// (the one combination that fails hardest for the most common forms of
    /// color blindness). Every other voice pair here follows the same
    /// principle (a clearly dim tone vs. a clearly bright one) and
    /// deliberately avoids a green-vs-red axis entirely, rather than just
    /// avoiding it for the default voice.
    ///
    /// CDG colors are 4 bits per channel (0-15), so this only ever
    /// *approximates* exact hex values - `CdgColor::new(8, 0, 0)` (the
    /// closest 4-bit step to `#8B0000`) renders as `#880000`, off by a few
    /// values per channel at most. Every preset here has the same ceiling;
    /// it's not specific to this one.
    pub fn abyssal() -> Self {
        Self {
            background: CdgColor::new(0, 0, 0),
            // Blood red (~#BB0000) -> warm gold (~#FFB000). Every upcoming
            // color in this preset is scaled up (same hue) just enough to
            // reach ~3:1 contrast on the black background - still dark and
            // moody, but readable on a TV across a room.
            default_unsung: CdgColor::new(11, 0, 0),
            default_highlight: CdgColor::new(15, 10, 0),
            male_unsung: CdgColor::new(11, 0, 0),
            male_highlight: CdgColor::new(15, 10, 0),
            // Violet -> bright magenta - same dark/bright split as the
            // default pair, on a blue-red axis with no green component at
            // all, so it can't be confused with the red/gold pair even
            // under red-green color blindness.
            female_unsung: CdgColor::new(7, 4, 11),
            // (A touch brighter than the original (15, 3, 10) so it stays
            // clearly brighter than the brightened violet above.)
            female_highlight: CdgColor::new(15, 5, 12),
            // Teal -> bright cyan - a blue-green pair (green only ever
            // shows up paired against *more blue-green*, never against red).
            duet_unsung: CdgColor::new(3, 6, 6),
            duet_highlight: CdgColor::new(2, 15, 14),
            // Dark brick -> stark white - the largest possible
            // lightness jump, and no hue reliance whatsoever.
            screaming_unsung: CdgColor::new(11, 2, 2),
            screaming_highlight: CdgColor::new(15, 15, 15),
            // Olive-brown -> pale straw - another dark/bright split,
            // on a yellow axis distinct from the gold default highlight by
            // being much paler.
            backing_unsung: CdgColor::new(7, 5, 1),
            backing_highlight: CdgColor::new(15, 15, 9),
            // Dim red-grey - still the faintest text on screen, matching
            // every other preset's "preview" being a dim tone near its own
            // background, but legible (~1.8:1).
            preview: CdgColor::new(6, 2, 2),
            // Warm cream (ties into the gold accent) for the title, dimmer
            // for the artist line underneath - same relationship every
            // other preset uses between the two.
            title: CdgColor::new(15, 14, 12),
            artist: CdgColor::new(9, 6, 5),
        }
    }

    fn low_clut(&self) -> [CdgColor; 8] {
        [
            self.background,
            self.male_unsung,
            self.male_highlight,
            self.female_unsung,
            self.female_highlight,
            self.duet_unsung,
            self.duet_highlight,
            self.preview,
        ]
    }

    fn high_clut(&self) -> [CdgColor; 8] {
        [
            self.title,
            self.artist,
            self.screaming_unsung,
            self.screaming_highlight,
            self.default_unsung,
            self.default_highlight,
            self.backing_unsung,
            self.backing_highlight,
        ]
    }

    /// (unsung color index, highlight color index) for a given singer.
    fn singer_colors(&self, s: Singer) -> (u8, u8) {
        match s {
            Singer::Default => (DEFAULT_UNSUNG, DEFAULT_HIGHLIGHT),
            Singer::Male => (MALE_UNSUNG, MALE_HIGHLIGHT),
            Singer::Female => (FEMALE_UNSUNG, FEMALE_HIGHLIGHT),
            Singer::Duet => (DUET_UNSUNG, DUET_HIGHLIGHT),
            Singer::Screaming => (SCREAMING_UNSUNG, SCREAMING_HIGHLIGHT),
            Singer::Backing => (BACKING_UNSUNG, BACKING_HIGHLIGHT),
        }
    }
}

/// A line laid out on the `.cdg`'s tile grid, already drawn into tiles -
/// so drawing it, wiping it and comparing it with the screen work the same
/// whichever font made it (see [`layout_line`]).
struct LineLayout {
    start_col: u8,
    /// Words re-joined with a single space - this is what's actually drawn,
    /// and what the timing units' char offsets index into, so the two always
    /// agree regardless of whatever whitespace was in the original text.
    text: String,
    /// `tiles[row][col]`, `col` counted from `start_col`: 1 row, or 2 for
    /// a line drawn at 2x (pixel font) or in a 2-row band (smooth font).
    tiles: Vec<Vec<TilePixels>>,
    /// The tile columns (counted from `start_col`) of each char of `text`.
    /// With the pixel font every char has its own `scale` columns, blank
    /// for a space; with a smooth font, the columns it has pixels in (none
    /// for a space).
    char_cols: Vec<std::ops::Range<usize>>,
}

impl LineLayout {
    /// How many tile rows the line takes.
    fn rows(&self) -> u8 {
        self.tiles.len() as u8
    }

    fn cols(&self) -> usize {
        self.tiles.first().map_or(0, Vec::len)
    }

    /// The tile columns the wipe goes through for the timing unit at chars
    /// `offset..offset + len`, left to right: its chars' columns that no
    /// earlier unit of the line took already (`taken`, one flag per
    /// column). With a smooth font, a syllable's last column can hold the
    /// next syllable's first pixels; each column is still drawn once.
    /// Chars clipped off the end of a too-long line have no columns.
    fn unit_cols(&self, offset: usize, len: usize, taken: &mut Vec<bool>) -> Vec<usize> {
        let ncols = self.cols();
        taken.resize(ncols, false);
        let mut out = Vec::new();
        for range in self.char_cols.iter().skip(offset).take(len) {
            for c in range.clone() {
                if c < ncols && !taken[c] {
                    taken[c] = true;
                    out.push(c);
                }
            }
        }
        out
    }
}

/// One tile column's scheduled highlight redraw on the current line's
/// band (a 2x character has two, so the wipe moves through it in two steps
/// - see [`unit_wipe`]).
struct HighlightEvent {
    at: f64,
    /// Tile column of the line (from its `start_col`).
    col: usize,
    highlight_idx: u8,
}

/// The color wipe through one timing unit's tile columns `cols` (see
/// [`LineLayout::unit_cols`]): `(at, column)` for each, left to right,
/// with column `j` of `n` lighting at `start + (end - start) * j / n` - so
/// the first column lights exactly when the unit starts and the wipe
/// crosses the unit over `[start, end)` (its `highlight_at`..`held_until`,
/// the same window the video's continuous wipe uses), instead of the whole
/// word changing color at once. Each tile is still drawn exactly once -
/// the packet count is the same as lighting the word in one go, just
/// spread over its duration.
fn unit_wipe(start: f64, end: f64, cols: &[usize]) -> Vec<(f64, usize)> {
    let n = cols.len();
    let dur = (end - start).max(0.0);
    cols.iter()
        .enumerate()
        .map(|(j, &c)| (start + dur * j as f64 / n as f64, c))
        .collect()
}

/// Something the backing lane (see [`BACKING_ROW`]) needs to do at a given
/// time - see [`BackingLane`].
enum BackingOp {
    /// Draw backing line `k`'s whole text in its unsung color.
    Show(usize),
    /// Highlight one tile column of backing line `k`.
    Highlight {
        k: usize,
        col: usize,
        color: u8,
    },
    Clear,
}

/// The backing track's own pre-computed draw schedule. `CdgWriter::advance_to`
/// is monotonic-only-forward (a target earlier than the writer's current
/// position silently no-ops), and backing lines start/end independently of
/// the main lines - so rather than trying to fit them into the main loop,
/// every backing-lane operation is computed up front and time-sorted here,
/// and *every* forward step the main loop takes goes through
/// [`Self::advance`], which first emits whatever backing operations fall
/// before that point. The two schedules interleave exactly as they would in
/// real time.
///
/// It also carries [`Self::background`]: low-priority tile writes (a page
/// layout's slot refills) that go out in place of filler packets whenever
/// the writer is advanced - in the gaps between wipe steps - instead of
/// all at once ahead of a line, where they'd make it late.
struct BackingLane {
    layouts: Vec<LineLayout>,
    unsung: Vec<u8>,
    ops: Vec<(f64, BackingOp)>,
    next: usize,
    /// The row backing lines draw on ([`BACKING_ROW`], or a page layout's
    /// own [`PageGeometry::backing_row`]).
    row: u8,
    /// Pending low-priority tile writes, already diffed against the
    /// screen. Nothing else may draw to their tiles until they're written
    /// (or dropped, when whatever they'd draw gets cleared anyway).
    background: std::collections::VecDeque<TileWrite>,
}

impl BackingLane {
    fn new(track: &[TimedLine], palette: &Palette, row: u8, font: CdgFont) -> Self {
        let windows = backing_display_windows(track);
        let mut layouts = Vec::with_capacity(track.len());
        let mut unsung = Vec::with_capacity(track.len());
        let mut ops: Vec<(f64, BackingOp)> = Vec::new();
        for (k, (line, &(show, hide))) in track.iter().zip(windows.iter()).enumerate() {
            let layout = layout_line(&line.text, 1, font);
            let (unsung_idx, highlight_idx) = palette.singer_colors(line.singer);
            if hide > show {
                ops.push((show, BackingOp::Show(k)));
                // Per timing unit (syllables of `beau|ti|ful` separately).
                let spans = crate::lyrics::word_char_spans(&line.text);
                let mut taken = Vec::new();
                for (tw, &(offset, len)) in word_timings(line).iter().zip(spans.iter()) {
                    let cols = layout.unit_cols(offset, len, &mut taken);
                    for (at, col) in unit_wipe(tw.highlight_at, tw.held_until, &cols) {
                        // Wipe steps that would only land after this line
                        // has already lost the lane (cut short by the next
                        // backing line) must not draw over that line's text.
                        if at >= hide {
                            continue;
                        }
                        ops.push((
                            at.max(show),
                            BackingOp::Highlight {
                                k,
                                col,
                                color: highlight_idx,
                            },
                        ));
                    }
                }
                ops.push((hide, BackingOp::Clear));
            }
            layouts.push(layout);
            unsung.push(unsung_idx);
        }
        // Stable sort - ops pushed in order for line k all precede line
        // k+1's at the same instant, so a line's Clear at exactly the next
        // line's Show time still runs first.
        ops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Self {
            layouts,
            unsung,
            ops,
            next: 0,
            row,
            background: std::collections::VecDeque::new(),
        }
    }

    /// Advances `w` to `t`, emitting every pending backing-lane operation
    /// scheduled at or before `t` along the way (and background writes in
    /// the gaps between them).
    fn advance(&mut self, w: &mut CdgWriter, t: f64) {
        self.emit_until(w, t);
        drain_background(&mut self.background, w, t);
        w.advance_to(t);
    }

    /// Emits every pending operation scheduled at or before `t`, without
    /// moving the writer past the last one emitted.
    fn emit_until(&mut self, w: &mut CdgWriter, t: f64) {
        while let Some(&(at, _)) = self.ops.get(self.next) {
            if at > t {
                break;
            }
            drain_background(&mut self.background, w, at);
            w.advance_to(at);
            let row = self.row;
            match self.ops[self.next].1 {
                BackingOp::Show(k) => {
                    clear_row(w, row);
                    draw_row(w, row, &self.layouts[k], BG, self.unsung[k]);
                }
                BackingOp::Highlight { k, col, color } => {
                    draw_column(w, row, &self.layouts[k], col, BG, color);
                }
                BackingOp::Clear => clear_row(w, row),
            }
            self.next += 1;
        }
    }
}

/// Writes queued background tiles in place of the filler packets that
/// would otherwise pad the stream up to `until` - never past it, so a
/// timed write scheduled at `until` still lands on time.
fn drain_background(
    queue: &mut std::collections::VecDeque<TileWrite>,
    w: &mut CdgWriter,
    until: f64,
) {
    let until_packets = (until * crate::cdg::PACKETS_PER_SEC).round() as usize;
    while w.len_packets() < until_packets {
        let Some((r, c, c0, c1, px)) = queue.pop_front() else {
            break;
        };
        w.tile_block(r, c, c0, c1, &px);
    }
}

/// A main line, split into lines that each fit one `.cdg` row: a line
/// longer than [`SAFE_COLS`] characters (with the pixel font; with a
/// smooth font, one that doesn't fit at [`crate::cdg_text::MIN_BAND_PX`])
/// is split at the word boundary
/// nearest its middle ([`crate::lyrics::best_split_word`] - the same point
/// the checklist's "Split line" fix uses), or, with no space to break at,
/// between two Chinese or Japanese characters
/// ([`crate::lyrics::best_split_in_word`]), repeatedly, until every piece
/// fits or can't be broken (it still gets clipped). The user's lyrics are untouched; this only changes what the
/// `.cdg` draws.
///
/// Every piece's units are pinned (as manual start/end overrides) to the
/// original line's resolved word timing, so the wipe is exactly what it
/// would have been on one line. A piece runs from its first unit's start
/// to the next piece's start (the last keeps the line's own end and
/// `sing_end`), and the pieces after the first suppress the countdown -
/// they're one sung line, never a break, so no blank screen or page
/// change lands between them.
fn wrap_for_cdg(line: &TimedLine, font: CdgFont) -> Vec<TimedLine> {
    let shown = crate::lyrics::normalize_text(&line.text);
    let drawn = font.for_text(&shown);
    let fits = if drawn.is_classic() {
        shown.chars().count() <= SAFE_COLS as usize
    } else {
        crate::cdg_text::fits(drawn, &shown, PREFERRED_SCALE)
    };
    // At a space; else, for Chinese and Japanese, between two characters.
    let split = if fits {
        None
    } else {
        let words: Vec<&str> = line.text.split_whitespace().collect();
        crate::lyrics::best_split_word(&line.text)
            .map(|k| (words[..k].join(" "), words[k..].join(" ")))
            .or_else(|| {
                crate::lyrics::best_split_in_word(&line.text)
                    .map(|(w, off)| crate::lyrics::split_text_in_word(&line.text, w, off))
            })
    };
    let Some((first_text, second_text)) = split else {
        return vec![line.clone()];
    };
    let units_before = crate::lyrics::timing_units(&first_text).len();
    let timings = word_timings(line);
    let pinned = |range: std::ops::Range<usize>| -> (Vec<Option<f64>>, Vec<Option<f64>>) {
        timings[range]
            .iter()
            .map(|t| (Some(t.highlight_at), Some(t.held_until)))
            .unzip()
    };
    let split_time = timings
        .get(units_before)
        .map_or(line.sing_end, |t| t.highlight_at)
        .clamp(line.start, line.end);

    let mut first = line.clone();
    first.text = first_text;
    first.end = split_time;
    first.sing_end = timings[..units_before]
        .last()
        .map_or(split_time, |t| t.held_until)
        .clamp(line.start, split_time);
    (first.word_overrides, first.word_end_overrides) = pinned(0..units_before);

    let mut second = line.clone();
    second.text = second_text;
    second.start = split_time;
    second.sing_end = line.sing_end.clamp(split_time, line.end);
    second.starts_new_block = false;
    second.countdown_mode = CountdownMode::Suppress;
    (second.word_overrides, second.word_end_overrides) = pinned(units_before..timings.len());

    let mut out = wrap_for_cdg(&first, font);
    out.extend(wrap_for_cdg(&second, font));
    out
}

/// Lay out `text` in a `rows`-tall band (2 for the current line, the title
/// and the page slots; 1 for everything else), in `font`:
///
/// - the classic pixel font ([`pixel_layout`]): 2x when it fits a 2-row
///   band, otherwise 1x;
/// - a smooth font (`cdg_text.rs`): always in a 2-row band. A 1-row row
///   keeps the pixel font, which reads better that small, unless the text
///   has characters the pixel font can't draw.
///
/// A line with characters the pixel font can't draw (Chinese, Japanese,
/// Korean, Cyrillic...) is drawn in the smooth font even when the classic
/// one is chosen ([`CdgFont::for_text`]).
fn layout_line(text: &str, rows: u8, font: CdgFont) -> LineLayout {
    // Display text: single spaces, syllable marks (`beau|ti|ful`) removed.
    let joined = crate::lyrics::normalize_text(text);
    // Lines the pixel font can't draw go to the smooth font.
    let font = font.for_text(&joined);
    let smooth = !font.is_classic()
        && !joined.is_empty()
        && (rows >= 2 || !crate::font::cdg_unsupported_chars(&joined).is_empty());
    if smooth {
        if let Some(r) = crate::cdg_text::render(font, &joined, rows) {
            return LineLayout {
                start_col: r.start_col,
                text: joined,
                tiles: r.tiles,
                char_cols: r.char_cols,
            };
        }
    }
    pixel_layout(joined, rows)
}

/// Lay out `joined` in the pixel font at `preferred_scale`, automatically
/// falling back to 1x if the text is too long to fit the 48-column canvas
/// at that size (this is the "shrink if it starts clipping" behavior).
fn pixel_layout(joined: String, preferred_scale: u8) -> LineLayout {
    let char_len = joined.chars().count();
    let preferred_scale = preferred_scale.max(1);

    let scale = if char_len > 0 && char_len as u32 * preferred_scale as u32 <= SAFE_COLS as u32 {
        preferred_scale
    } else {
        1
    };

    let cols_used = char_len as u32 * scale as u32;
    let start_col = ((SAFE_COLS as i32 - cols_used as i32) / 2).max(0) as u8;

    // Last-resort safety net: even at 1x, an extremely long line gets clipped
    // rather than overflowing the canvas.
    let clipped: String = if scale == 1 && char_len > SAFE_COLS as usize {
        joined.chars().take(SAFE_COLS as usize).collect()
    } else {
        joined
    };

    let s = scale as usize;
    let chars: Vec<char> = clipped.chars().collect();
    let mut tiles = vec![vec![BLANK_TILE; chars.len() * s]; s];
    for (i, &ch) in chars.iter().enumerate() {
        for (tr, tile_row) in font::glyph_tile_scaled(ch, scale).iter().enumerate() {
            for (tc, tile) in tile_row.iter().enumerate() {
                tiles[tr][i * s + tc] = *tile;
            }
        }
    }
    LineLayout {
        start_col,
        text: clipped,
        tiles,
        char_cols: (0..chars.len()).map(|i| i * s..(i + 1) * s).collect(),
    }
}

/// Draw a whole laid-out line at `band_row` (a 2-row line covers
/// `band_row + 1` too), one character at a time: its tile columns, top row
/// first. With a smooth font, columns that belong to no character are
/// blank and skipped.
fn draw_row(w: &mut CdgWriter, band_row: u8, layout: &LineLayout, color0: u8, color1: u8) {
    let mut drawn = vec![false; layout.cols()];
    for range in &layout.char_cols {
        draw_char_cols(
            w,
            band_row,
            layout,
            range.clone(),
            &mut drawn,
            color0,
            color1,
        );
    }
}

/// Draws tile columns `range` of `layout` (those not yet `drawn`), every
/// row of each.
fn draw_char_cols(
    w: &mut CdgWriter,
    band_row: u8,
    layout: &LineLayout,
    range: std::ops::Range<usize>,
    drawn: &mut [bool],
    color0: u8,
    color1: u8,
) {
    let cols: Vec<usize> = range.filter(|&c| c < drawn.len() && !drawn[c]).collect();
    for (tr, tile_row) in layout.tiles.iter().enumerate() {
        for &c in &cols {
            let col = layout.start_col as usize + c;
            if col < SAFE_COLS as usize {
                w.tile_block(band_row + tr as u8, col as u8, color0, color1, &tile_row[c]);
            }
        }
    }
    for c in cols {
        drawn[c] = true;
    }
}

/// Draws one tile column `col` of the line, every row of it - one step of
/// the wipe.
fn draw_column(
    w: &mut CdgWriter,
    band_row: u8,
    layout: &LineLayout,
    col: usize,
    color0: u8,
    color1: u8,
) {
    let mut drawn = vec![false; layout.cols()];
    draw_char_cols(
        w,
        band_row,
        layout,
        col..col + 1,
        &mut drawn,
        color0,
        color1,
    );
}

/// Builds the legend's display text (e.g. "Male  Female") plus a
/// per-character foreground color index (spaces get a throwaway index,
/// since [`draw_legend_row`] skips drawing whitespace). Each singer's label
/// uses their *unsung* (upcoming) color index, not their highlight one -
/// same reasoning as `video.rs`'s own `legend_text_and_colors`: the legend
/// appears before anything has been sung, so the highlight color (only
/// ever seen once a line is already playing) isn't what the viewer is
/// actually about to see.
fn legend_text_and_colors(
    palette: &Palette,
    singers: &[(Singer, Option<String>)],
) -> (String, Vec<u8>) {
    // Each label already as the layout will draw it (single spaces, no
    // syllable marks - see `layout_line`), joined by one space: the colors
    // are per character of the drawn text, so the two must match exactly.
    // (Up to 0.3.6 labels were joined by two spaces, which the layout
    // collapsed, shifting every later color by one: letters went missing.)
    let mut text = String::new();
    let mut colors = Vec::new();
    for (singer, custom_name) in singers {
        let label = crate::lyrics::normalize_text(effective_singer_label(*singer, custom_name));
        if label.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
            colors.push(BG);
        }
        let (unsung, _) = palette.singer_colors(*singer);
        colors.extend(std::iter::repeat_n(unsung, label.chars().count()));
        text.push_str(&label);
    }
    (text, colors)
}

/// Draws a legend line laid out like [`draw_row`], but with each
/// character's foreground color taken from `colors` individually instead of
/// a single color for the whole line - so each singer's label can be shown
/// in that singer's own highlight color.
fn draw_legend_row(w: &mut CdgWriter, band_row: u8, layout: &LineLayout, colors: &[u8]) {
    let mut drawn = vec![false; layout.cols()];
    for (char_idx, ch) in layout.text.chars().enumerate() {
        if ch.is_whitespace() {
            continue;
        }
        let color1 = colors.get(char_idx).copied().unwrap_or(BG);
        let range = layout.char_cols.get(char_idx).cloned().unwrap_or(0..0);
        draw_char_cols(w, band_row, layout, range, &mut drawn, BG, color1);
    }
}

fn clear_row(w: &mut CdgWriter, row: u8) {
    for col in 0..SAFE_COLS {
        w.tile_block(row, col, BG, BG, &BLANK_TILE);
    }
}

/// Clear a `height`-row-tall band (used for the current line and title,
/// which may have been drawn at 2x scale by a previous line/card).
fn clear_band(w: &mut CdgWriter, band_row: u8, height: u8) {
    for r in 0..height {
        clear_row(w, band_row + r);
    }
}

/// One pending tile write: (row, col, color0, color1, pixels).
type TileWrite = (u8, u8, u8, u8, TilePixels);

/// The tile writes needed to make the `rows`-tall band at `band_row` show
/// exactly `layout` in `color1` (or nothing, for `None`) with blank
/// background everywhere else - only tiles that actually differ from
/// what's on screen now (see [`CdgWriter::tile_differs`]). Writing a new
/// line over the old one this way, instead of clearing the whole band and
/// then drawing, costs only the tiles that change - and knowing the count
/// up front lets the caller start early enough to finish on time.
fn band_writes(
    w: &CdgWriter,
    band_row: u8,
    rows: u8,
    layout: Option<&LineLayout>,
    color1: u8,
) -> Vec<TileWrite> {
    let cols = SAFE_COLS as usize;
    let mut grid: Vec<(u8, TilePixels)> = vec![(BG, BLANK_TILE); cols * rows as usize];
    if let Some(layout) = layout {
        for (tr, tile_row) in layout.tiles.iter().enumerate().take(rows as usize) {
            for (c, tile) in tile_row.iter().enumerate() {
                let col = layout.start_col as usize + c;
                if col < cols {
                    grid[tr * cols + col] = (color1, *tile);
                }
            }
        }
    }
    grid.into_iter()
        .enumerate()
        .map(|(i, (c1, px))| (band_row + (i / cols) as u8, (i % cols) as u8, BG, c1, px))
        .filter(|&(r, c, c0, c1, px)| w.tile_differs(r, c, c0, c1, &px))
        .collect()
}

fn apply_writes(w: &mut CdgWriter, writes: &[TileWrite]) {
    for (r, c, c0, c1, px) in writes {
        w.tile_block(*r, *c, *c0, *c1, px);
    }
}

/// How long (seconds from t=0) the title/artist intro card should be shown,
/// given the timed lines. Exposed so the live preview can match the export
/// exactly. Capped so it never eats into the first line's start time.
pub fn title_card_end(timed_lines: &[TimedLine]) -> f64 {
    match timed_lines.first() {
        Some(first) => first.start.min(TITLE_CARD_SECS),
        None => 4.0,
    }
}

/// How long the title/artist intro card is shown when the first line
/// starts late enough to allow it (see [`title_card_end`]).
pub const TITLE_CARD_SECS: f64 = 5.0;

/// The first line has to start at least this late for the title card to
/// show in full *and* the intro countdown to show (it needs
/// `countdown_gap_threshold` seconds from the start of the song, and may
/// run under the card - see `lyrics::intro_countdown_window`). Songs whose
/// first line starts sooner get the Auto lead-in.
pub fn lead_in_threshold(timing: &TimingSettings) -> f64 {
    TITLE_CARD_SECS.max(timing.countdown_gap_threshold)
}

/// Seconds of silence an export adds to the start of the song (0.0 for
/// none), given the lead-in setting and when the first main line starts.
/// Auto adds [`LeadInSettings::clamped_secs`] only when the first line
/// starts before [`lead_in_threshold`]; a song with a long enough
/// instrumental intro already has room for the card and countdown.
pub fn lead_in_secs(
    settings: &LeadInSettings,
    first_line_start: Option<f64>,
    timing: &TimingSettings,
) -> f64 {
    match (settings.mode, first_line_start) {
        (LeadInMode::Auto, Some(start)) if start < lead_in_threshold(timing) => {
            settings.clamped_secs()
        }
        _ => 0.0,
    }
}

/// The extension of the paired audio file when it's re-encoded with a
/// lead-in: the source's own format where the bundled ffmpeg has a good
/// encoder for it, MP3 otherwise (Ogg - ffmpeg's built-in Vorbis encoder
/// is experimental).
pub fn lead_in_audio_ext(audio_path: &Path) -> &'static str {
    let ext = audio_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "wav" => "wav",
        "flac" => "flac",
        "m4a" => "m4a",
        "aac" => "aac",
        _ => "mp3",
    }
}

/// Where the paired audio goes next to `sibling_path` (see
/// [`paired_audio_path`]) - with a lead-in, it's a re-encode, possibly in a
/// different format (see [`lead_in_audio_ext`]).
pub fn paired_audio_path_for_export(
    audio_path: &Path,
    sibling_path: &Path,
    with_lead_in: bool,
) -> PathBuf {
    if with_lead_in {
        sibling_path.with_extension(lead_in_audio_ext(audio_path))
    } else {
        paired_audio_path(audio_path, sibling_path)
    }
}

/// How long after the last line (main or backing) finishes the outro card
/// appears - a beat to let the last line register first.
pub const OUTRO_GAP_SECS: f64 = 1.5;
/// The outro card is only shown if it would be up for at least this long -
/// a song that ends right after its last line has no room for one.
pub const MIN_OUTRO_SECS: f64 = 2.0;

/// A resolved outro card, ready to draw: shown over `[start, end)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Outro {
    pub start: f64,
    pub end: f64,
    /// The card's text lines (see `OutroSettings::text_lines`).
    pub lines: Vec<String>,
    /// Also show the title and "by artist" (when the project has them).
    pub show_title: bool,
}

/// When the outro card shows: from [`OUTRO_GAP_SECS`] after the last main
/// or backing line finishes being sung, to the end of the song - or
/// `None` if there are no lines, or less than [`MIN_OUTRO_SECS`] left.
pub fn outro_window(
    timed_lines: &[TimedLine],
    backing_track: &[TimedLine],
    total_duration: f64,
) -> Option<(f64, f64)> {
    let last = timed_lines
        .iter()
        .chain(backing_track)
        .map(|l| l.sing_end)
        .fold(None, |acc: Option<f64>, e| {
            Some(acc.map_or(e, |a| a.max(e)))
        })?;
    let start = last + OUTRO_GAP_SECS;
    (total_duration - start >= MIN_OUTRO_SECS).then_some((start, total_duration))
}

/// The [`Outro`] to draw for these settings, or `None` if it's turned off,
/// has nothing to show, or doesn't fit (see [`outro_window`]).
pub fn resolve_outro(
    settings: &crate::lyrics::OutroSettings,
    timed_lines: &[TimedLine],
    backing_track: &[TimedLine],
    total_duration: f64,
    has_title_or_artist: bool,
) -> Option<Outro> {
    if !settings.enabled {
        return None;
    }
    let lines = settings.text_lines();
    let show_title = settings.show_title && has_title_or_artist;
    if lines.is_empty() && !show_title {
        return None;
    }
    let (start, end) = outro_window(timed_lines, backing_track, total_duration)?;
    Some(Outro {
        start,
        end,
        lines,
        show_title,
    })
}

/// The `.cdg` outro card: every row cleared, then the text lines (the
/// first at 2x if it fits), then the title (2x if it fits) and "by artist",
/// stacked and roughly centered in the safe area. Written as a diff against
/// the screen (see [`band_writes`]), so it only costs the tiles that change.
fn draw_cdg_outro(
    w: &mut CdgWriter,
    outro: &Outro,
    title: Option<&str>,
    artist: Option<&str>,
    font: CdgFont,
) {
    // (text, preferred scale, color index)
    let mut items: Vec<(String, u8, u8)> = Vec::new();
    for (k, line) in outro.lines.iter().enumerate() {
        items.push((
            line.clone(),
            if k == 0 { PREFERRED_SCALE } else { 1 },
            TITLE,
        ));
    }
    if outro.show_title {
        if let Some(t) = title {
            items.push((t.to_string(), PREFERRED_SCALE, TITLE));
        }
        if let Some(a) = artist {
            items.push((format!("by {a}"), 1, ARTIST));
        }
    }
    let layouts: Vec<(LineLayout, u8)> = items
        .iter()
        .map(|(text, scale, color)| (layout_line(text, *scale, font), *color))
        .collect();
    // One blank row between items; center the whole stack vertically.
    let height: u8 = layouts
        .iter()
        .map(|(l, _)| l.rows() + 1)
        .sum::<u8>()
        .saturating_sub(1);
    let safe_rows = crate::cdg::SAFE_ROWS;
    let mut row = safe_rows.saturating_sub(height) / 2;
    let mut covered = [false; crate::cdg::SAFE_ROWS as usize];
    for (layout, color) in &layouts {
        let rows = layout.rows();
        if row + rows > safe_rows {
            break;
        }
        let writes = band_writes(w, row, rows, Some(layout), *color);
        apply_writes(w, &writes);
        for r in row..row + rows {
            covered[r as usize] = true;
        }
        row += rows + 1;
    }
    for r in 0..safe_rows {
        if !covered[r as usize] {
            let writes = band_writes(w, r, 1, None, BG);
            apply_writes(w, &writes);
        }
    }
}

/// Where a lyrics/CDG file's paired audio file needs to live for
/// "MP3+G"-style pickup by karaoke players (also the convention LRC and
/// UltraStar players/games expect - a same-named audio file in the same
/// folder): the *same* directory and base filename as `sibling_path`,
/// keeping `audio_path`'s own extension (despite the "MP3+G" convention's
/// name, most players accept whatever format the audio actually is - it
/// doesn't have to literally be re-encoded to `.mp3`).
pub fn paired_audio_path(audio_path: &Path, sibling_path: &Path) -> PathBuf {
    let ext = audio_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp3");
    sibling_path.with_extension(ext)
}

/// Copies `audio_path` to sit next to `sibling_path` (see
/// [`paired_audio_path`]) so the pair is ready for pickup by a karaoke
/// player/game without a manual copy or rename. A no-op (not an error) if
/// the audio is already exactly there - e.g. re-exporting into the same
/// folder the audio already lives in, under a name that already matches.
pub fn copy_paired_audio(audio_path: &Path, sibling_path: &Path) -> Result<PathBuf> {
    let dest = paired_audio_path(audio_path, sibling_path);
    let already_there = std::fs::canonicalize(audio_path)
        .ok()
        .zip(std::fs::canonicalize(&dest).ok())
        .is_some_and(|(a, b)| a == b);
    if already_there {
        return Ok(dest);
    }
    std::fs::copy(audio_path, &dest)
        .with_context(|| format!("failed to copy audio to {}", dest.display()))?;
    Ok(dest)
}

/// Column positions for the 4 countdown markers, chosen for exact
/// left-right symmetry around the canvas's true center (23.5 within the
/// 0..47 safe-column span - an even number of columns has no single center
/// column, so a naive "center +/- offset" scheme using round-number offsets
/// drifts half a tile off true center; these four were picked to mirror
/// exactly: reflecting 18 around 23.5 gives 29, and reflecting 22 gives 25).
fn countdown_columns() -> [u8; 4] {
    [18, 22, 25, 29]
}

fn draw_countdown_dot(w: &mut CdgWriter, col: u8, color1: u8) {
    w.tile_block(COUNTDOWN_ROW, col, BG, color1, &font::glyph_tile('o'));
}

/// Schedules the 4 countdown dots to light up one per quarter of the
/// window, each staying lit through to `cd_end` - so by the final quarter
/// all 4 are already lit and stay that way, rather than the last dot only
/// lighting up for a single instant exactly as the next line begins (which
/// is effectively invisible).
fn schedule_countdown_dots(
    w: &mut CdgWriter,
    lane: &mut BackingLane,
    cd_start: f64,
    cd_end: f64,
    lit_color: u8,
) {
    lane.advance(w, cd_start);
    let cols = countdown_columns();
    for &col in &cols {
        draw_countdown_dot(w, col, PREVIEW);
    }
    for (k, &col) in cols.iter().enumerate() {
        let t = cd_start + (k as f64) * (cd_end - cd_start) / 4.0;
        lane.advance(w, t);
        draw_countdown_dot(w, col, lit_color);
    }
}

/// Clears the title/artist intro card's rows. The artist and the voices
/// legend can take two rows each ([`card_rows`]), so rows 4-7 may hold
/// them: rows beyond the usual two are only cleared where they're drawn on.
fn clear_title_card(w: &mut CdgWriter) {
    clear_band(w, TITLE_ROW, PREFERRED_SCALE);
    clear_row(w, ARTIST_ROW);
    clear_row(w, LEGEND_ROW);
    let extra = band_writes(w, LEGEND_ROW + 1, 2, None, BG);
    apply_writes(w, &extra);
}

/// The title card's artist and legend rows: each 1 row, or 2 for text in
/// Chinese, Japanese or Korean; the legend goes under the artist. Returns
/// (artist rows, legend row, legend rows).
fn card_rows(artist: Option<&str>, legend: &str) -> (u8, u8, u8) {
    let two = |t: &str| {
        if crate::cdg_text::wants_two_rows(t) {
            2
        } else {
            1
        }
    };
    let artist_rows = artist.map_or(1, two);
    (artist_rows, ARTIST_ROW + artist_rows, two(legend))
}

/// Clears whatever the `rows`-tall band at `row` shows, tile by tile only
/// where something's drawn (a full clear costs a packet per tile).
fn clear_drawn(w: &mut CdgWriter, row: u8, rows: u8) {
    let writes = band_writes(w, row, rows, None, BG);
    apply_writes(w, &writes);
}

/// Rows the next-line preview's text takes.
fn preview_rows(text: &str) -> u8 {
    if crate::cdg_text::wants_two_rows(text) {
        2
    } else {
        1
    }
}

/// [`schedule_countdown_dots`] for the intro countdown, which can overlap
/// the title card: when `card_clear_at` is given, the card is cleared at
/// that time, in order with the dots (the writer only moves forward).
fn schedule_intro_countdown(
    w: &mut CdgWriter,
    lane: &mut BackingLane,
    cd_start: f64,
    cd_end: f64,
    lit_color: u8,
    card_clear_at: Option<f64>,
) {
    let mut card_clear_at = card_clear_at;
    let mut clear_card_by = |w: &mut CdgWriter, lane: &mut BackingLane, t: f64| {
        if let Some(at) = card_clear_at.filter(|&at| at <= t) {
            lane.advance(w, at);
            clear_title_card(w);
            card_clear_at = None;
        }
    };
    clear_card_by(w, lane, cd_start);
    lane.advance(w, cd_start);
    let cols = countdown_columns();
    for &col in &cols {
        draw_countdown_dot(w, col, PREVIEW);
    }
    for (k, &col) in cols.iter().enumerate() {
        let t = cd_start + (k as f64) * (cd_end - cd_start) / 4.0;
        clear_card_by(w, lane, t);
        lane.advance(w, t);
        draw_countdown_dot(w, col, lit_color);
    }
    // A card still up after the last dot lit (it ends before `cd_end`).
    clear_card_by(w, lane, f64::INFINITY);
}

/// A page layout's slot row for line `i` (see [`PageGeometry`]): lines fill
/// the slots top to bottom from the first line of their page, wrapping
/// around - line `k` of a page reuses the slot line `k - n` just left.
fn page_slot(page: &PageGeometry, page_first: &[usize], i: usize) -> u8 {
    page.slots[(i - page_first[i]) % page.slots.len()]
}

/// What a page layout's slot for line `i` shows before it's sung: its
/// layout and unsung color.
fn page_line(
    timed_lines: &[TimedLine],
    i: usize,
    palette: &Palette,
    font: CdgFont,
) -> (LineLayout, u8) {
    let line = &timed_lines[i];
    (
        layout_line(&line.text, PREFERRED_SCALE, font),
        palette.singer_colors(line.singer).0,
    )
}

/// The page layouts' equivalent of the classic layout's line-start draw:
/// gets line `i` on screen by `line.start` (writing early by however long
/// the drawing takes) and returns its slot row.
///
/// - First line of a page: the whole screen becomes the new page - its
///   first `n` lines in their slots, every other row blank (title card,
///   countdown, whatever's left), except the backing row. If drawing all of
///   that ahead of time would have to start before the writer's current
///   position, only the first line (and the clears) go ahead of time and
///   the other slots are queued as background writes.
/// - Any other line: it's already on screen (drawn with the page, or by a
///   refill queued when the line `n` before it finished) - any refills
///   still queued are flushed now, so it's guaranteed there, and then the
///   slot of the line that was just sung gets refilled with the line `n`
///   ahead (or blanked, at the end of the page) in the background.
#[allow(clippy::too_many_arguments)]
fn page_line_start(
    w: &mut CdgWriter,
    lane: &mut BackingLane,
    page: &PageGeometry,
    timed_lines: &[TimedLine],
    page_first: &[usize],
    i: usize,
    palette: &Palette,
    font: CdgFont,
) -> u8 {
    let n = page.slots.len();
    let pps = crate::cdg::PACKETS_PER_SEC;
    let start = timed_lines[i].start;
    let slot = page_slot(page, page_first, i);
    if page_first[i] == i {
        lane.background.clear();
        let mut urgent: Vec<TileWrite> = Vec::new();
        let mut rest: Vec<TileWrite> = Vec::new();
        let mut slot_rows = vec![false; crate::cdg::SAFE_ROWS as usize];
        for k in 0..n {
            let row = page.slots[k];
            slot_rows[row as usize] = true;
            slot_rows[row as usize + 1] = true;
            let line = (i + k < timed_lines.len() && page_first[i + k] == i)
                .then(|| page_line(timed_lines, i + k, palette, font));
            let writes = band_writes(
                w,
                row,
                PREFERRED_SCALE,
                line.as_ref().map(|(l, _)| l),
                line.as_ref().map_or(BG, |&(_, c)| c),
            );
            if k == 0 {
                urgent.extend(writes);
            } else {
                rest.extend(writes);
            }
        }
        for row in 0..crate::cdg::SAFE_ROWS {
            if !slot_rows[row as usize] && row != page.backing_row {
                urgent.extend(band_writes(w, row, 1, None, BG));
            }
        }
        let all_ahead = start - (urgent.len() + rest.len()) as f64 / pps;
        if all_ahead >= w.current_time_secs() {
            urgent.append(&mut rest);
        }
        lane.advance(w, (start - urgent.len() as f64 / pps).max(0.0));
        apply_writes(w, &urgent);
        lane.background.extend(rest);
    } else {
        let mut writes: Vec<TileWrite> = lane.background.drain(..).collect();
        // Normally nothing: the line was drawn by its refill.
        let (layout, unsung) = page_line(timed_lines, i, palette, font);
        let queued: std::collections::HashSet<(u8, u8)> =
            writes.iter().map(|t| (t.0, t.1)).collect();
        writes.extend(
            band_writes(w, slot, PREFERRED_SCALE, Some(&layout), unsung)
                .into_iter()
                .filter(|t| !queued.contains(&(t.0, t.1))),
        );
        lane.advance(w, (start - writes.len() as f64 / pps).max(0.0));
        apply_writes(w, &writes);

        let prev = i - 1;
        let refill = prev + n;
        let next = (refill < timed_lines.len() && page_first[refill] == page_first[prev])
            .then(|| page_line(timed_lines, refill, palette, font));
        let refill_writes = band_writes(
            w,
            page_slot(page, page_first, prev),
            PREFERRED_SCALE,
            next.as_ref().map(|(l, _)| l),
            next.as_ref().map_or(BG, |&(_, c)| c),
        );
        lane.background.extend(refill_writes);
    }
    slot
}

/// Same as [`render_cdg_with_settings`], using [`TimingSettings::default`] -
/// kept as its own entry point so the many existing callers/tests that
/// don't care about custom timing settings don't all need updating just
/// because this setting now exists. Real production code calls
/// `render_cdg_with_settings` directly (see `main.rs`), so this is only
/// reached by tests in a normal (non-test) build - same reasoning as
/// `TimedLine::new`'s own `#[allow(dead_code)]` in `lyrics.rs`.
#[allow(dead_code)]
pub fn render_cdg(
    timed_lines: &[TimedLine],
    total_duration: f64,
    palette: &Palette,
    title: Option<&str>,
    artist: Option<&str>,
) -> Vec<u8> {
    render_cdg_with_settings(
        timed_lines,
        &[],
        total_duration,
        palette,
        title,
        artist,
        &TimingSettings::default(),
        None,
        CdgLayout::Classic,
        CdgFont::Classic,
    )
}

/// Render a complete karaoke CDG stream, padded to `total_duration` seconds.
/// `backing_track` is the resolved backing track (see
/// [`crate::lyrics::resolve_backing_track`]), drawn on its own row
/// concurrently with `timed_lines` (the main track), laid out per `layout`
/// with text in `font`.
#[allow(clippy::too_many_arguments)]
pub fn render_cdg_with_settings(
    timed_lines: &[TimedLine],
    backing_track: &[TimedLine],
    total_duration: f64,
    palette: &Palette,
    title: Option<&str>,
    artist: Option<&str>,
    timing_settings: &TimingSettings,
    outro: Option<&Outro>,
    layout: CdgLayout,
    font: CdgFont,
) -> Vec<u8> {
    let wrapped: Vec<TimedLine> = timed_lines
        .iter()
        .flat_map(|l| wrap_for_cdg(l, font))
        .collect();
    let timed_lines = wrapped.as_slice();
    let mut w = CdgWriter::new();
    let page = layout.page();
    let backing_row = page.map_or(BACKING_ROW, |p| p.backing_row);
    let mut lane = BackingLane::new(backing_track, palette, backing_row, font);
    // Page layouts: the first line of each line's page (a page runs from
    // one countdown break to the next - the same breaks the loop below
    // blanks the screen for).
    let mut page_first: Vec<usize> = Vec::with_capacity(timed_lines.len());
    for i in 0..timed_lines.len() {
        let starts_page = i == 0
            || countdown_window(
                &timed_lines[i - 1],
                timed_lines[i].countdown_mode,
                timing_settings,
            )
            .is_some();
        page_first.push(if starts_page { i } else { page_first[i - 1] });
    }

    w.load_color_table(&palette.low_clut(), false);
    w.load_color_table(&palette.high_clut(), true);
    w.memory_preset(BG);
    w.border_preset(BG);

    if let Some(t) = title {
        draw_row(
            &mut w,
            TITLE_ROW,
            &layout_line(t, PREFERRED_SCALE, font),
            BG,
            TITLE,
        );
    }
    let legend_singers = singer_legend(timed_lines, backing_track);
    let (legend_text, legend_colors) = legend_text_and_colors(palette, &legend_singers);
    let (artist_rows, legend_row, legend_rows) = card_rows(artist, &legend_text);
    if let Some(a) = artist {
        draw_row(
            &mut w,
            ARTIST_ROW,
            &layout_line(&format!("by {a}"), artist_rows, font),
            BG,
            ARTIST,
        );
    }
    if !legend_singers.is_empty() {
        draw_legend_row(
            &mut w,
            legend_row,
            &layout_line(&legend_text, legend_rows, font),
            &legend_colors,
        );
    }
    // Only actually spend stream time on the title-card rows (and the wipe
    // that clears them) when there's something to show there - with no
    // title/artist/legend, there's nothing to clear, and forcing the stream
    // forward to `card_end` would pad the file with dead air even for a
    // song with no lyric lines at all.
    let card_end = title_card_end(timed_lines);
    let has_card = title.is_some() || artist.is_some() || !legend_singers.is_empty();
    // When the first line starts right as the card ends (a first line
    // within the card's 5 seconds), clearing the card is folded into that
    // line's own early-start batch below instead - clearing it *at* the
    // line's start would push the line's own drawing late.
    let card_clear_with_first_line = has_card
        && timed_lines
            .first()
            .is_some_and(|first| card_end >= first.start);
    let clear_card = has_card && !card_clear_with_first_line;

    // The intro "get ready" countdown before the first line (see
    // `lyrics::intro_countdown_window`) - not gated on title/artist being
    // present, since a long instrumental intro deserves it either way. It
    // can start while the title card is still up (its dots are on their own
    // row, below the card), so the card's clear is slotted in among the
    // dots in time order.
    let intro_countdown = timed_lines
        .first()
        .and_then(|first| intro_countdown_window(first, timing_settings).map(|cd| (first, cd)));
    match intro_countdown {
        Some((first, (cd_start, cd_end))) => {
            let (_, highlight_idx) = palette.singer_colors(first.singer);
            let card_clear_at = clear_card.then_some(card_end);
            schedule_intro_countdown(
                &mut w,
                &mut lane,
                cd_start,
                cd_end,
                highlight_idx,
                card_clear_at,
            );
            // No clear at `cd_end`: the first line's own early-start batch
            // clears the dots (classic: COUNTDOWN_ROW; pages: every row
            // outside the slots), like after a mid-song countdown. Moving
            // the stream to `cd_end` first would draw the line late.
        }
        None if clear_card => {
            lane.advance(&mut w, card_end);
            clear_title_card(&mut w);
        }
        None => {}
    }

    for (i, line) in timed_lines.iter().enumerate() {
        let (unsung_idx, highlight_idx) = palette.singer_colors(line.singer);
        let layout = layout_line(&line.text, PREFERRED_SCALE, font);

        // Everything that must be on screen when this line starts: the line
        // itself (written over whatever the band showed - see
        // `band_writes`), the countdown dots gone, and (first line only)
        // the title card gone. A CDG stream draws one tile per 1/300s, so
        // start that many packets *before* `line.start` - otherwise the
        // line (and its first word's highlight, queued behind it) would
        // land late by however long the drawing takes.
        let band_row = match page {
            None => {
                let mut writes =
                    band_writes(&w, CURRENT_ROW, PREFERRED_SCALE, Some(&layout), unsung_idx);
                writes.extend(band_writes(&w, COUNTDOWN_ROW, 1, None, BG));
                if i == 0 && card_clear_with_first_line {
                    writes.extend(band_writes(&w, TITLE_ROW, PREFERRED_SCALE, None, BG));
                    // Rows 4-5: the artist and legend (or a 2-row artist).
                    // Rows 6-7 (a 2-row legend's) are the current line's
                    // band, which `band_writes` above already redraws.
                    writes.extend(band_writes(&w, ARTIST_ROW, 2, None, BG));
                }
                let lead = writes.len() as f64 / crate::cdg::PACKETS_PER_SEC;
                lane.advance(&mut w, (line.start - lead).max(0.0));
                apply_writes(&mut w, &writes);
                CURRENT_ROW
            }
            Some(page) => page_line_start(
                &mut w,
                &mut lane,
                page,
                timed_lines,
                &page_first,
                i,
                palette,
                font,
            ),
        };

        // The dim next-line preview isn't needed at the line's exact start,
        // so it's drawn just after the first word lights (below) rather
        // than delaying that first highlight.
        let next_layout = timed_lines
            .get(i + 1)
            .map(|next| layout_line(&next.text, preview_rows(&next.text), font));
        let mut preview_drawn = false;

        // Per timing unit (syllables of `beau|ti|ful` separately).
        let spans = crate::lyrics::word_char_spans(&line.text);
        let words = word_timings(line);
        let mut taken = Vec::new();
        let mut events: Vec<HighlightEvent> = Vec::new();
        for (tw, &(offset, len)) in words.iter().zip(spans.iter()) {
            let cols = layout.unit_cols(offset, len, &mut taken);
            for (at, col) in unit_wipe(tw.highlight_at, tw.held_until, &cols) {
                events.push(HighlightEvent {
                    at,
                    col,
                    highlight_idx,
                });
            }
        }
        // Manual word overrides can put words slightly out of order -
        // `advance_to` only moves forward, so emit in time order.
        events.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
        let first_at = events.first().map(|e| e.at);
        for ev in &events {
            if page.is_none() && !preview_drawn && Some(ev.at) != first_at {
                let writes =
                    band_writes(&w, PREVIEW_ROW, PREVIEW_ROWS, next_layout.as_ref(), PREVIEW);
                apply_writes(&mut w, &writes);
                preview_drawn = true;
            }
            lane.advance(&mut w, ev.at);
            draw_column(&mut w, band_row, &layout, ev.col, BG, ev.highlight_idx);
        }

        if page.is_none() && !preview_drawn {
            let writes = band_writes(&w, PREVIEW_ROW, PREVIEW_ROWS, next_layout.as_ref(), PREVIEW);
            apply_writes(&mut w, &writes);
        }

        let next_countdown_mode = timed_lines
            .get(i + 1)
            .map(|n| n.countdown_mode)
            .unwrap_or_default();
        if let Some((cd_start, cd_end)) =
            countdown_window(line, next_countdown_mode, timing_settings)
        {
            // There's a real musical break before the next line - don't
            // leave its dim preview sitting on screen for the whole break;
            // clear it as soon as this line is done being sung, so the
            // screen reads as "done, waiting" and then the countdown dots,
            // rather than showing a line that's still a break away.
            if page.is_none() {
                lane.advance(&mut w, line.sing_end);
                clear_row(&mut w, PREVIEW_ROW);
                clear_drawn(&mut w, PREVIEW_ROW + 1, PREVIEW_ROWS - 1);
            }

            // Let the just-finished line linger fully highlighted for a
            // bit, then clear it too (or immediately, if the break is short
            // enough that the countdown starts before the linger would
            // finish) - so a long break just shows a blank screen until the
            // countdown appears, instead of sitting there the whole time.
            let blank_at = (line.sing_end + SUNG_LINGER_SECS).min(cd_start);
            lane.advance(&mut w, blank_at);
            match page {
                None => clear_band(&mut w, CURRENT_ROW, PREFERRED_SCALE),
                Some(page) => {
                    // Whatever refills haven't gone out yet would only be
                    // erased again - drop them and clear the whole page.
                    lane.background.clear();
                    for &slot in page.slots {
                        let writes = band_writes(&w, slot, PREFERRED_SCALE, None, BG);
                        apply_writes(&mut w, &writes);
                    }
                }
            }

            // Only actually draw the countdown dots if there's a real next
            // line to count into - for the last line of the song, this same
            // "long gap" is just trailing silence after the song ends, with
            // nothing to cue the singer to get ready for. The screen still
            // blanks during that silence (above); it just doesn't show dots
            // counting down to a line that doesn't exist.
            if let Some(next) = timed_lines.get(i + 1) {
                let (_, next_highlight_idx) = palette.singer_colors(next.singer);
                schedule_countdown_dots(&mut w, &mut lane, cd_start, cd_end, next_highlight_idx);
            }
        }
    }

    // The outro card replaces everything on screen once the last line
    // (main and backing) is done - see `outro_window`.
    if let Some(outro) = outro {
        lane.advance(&mut w, outro.start);
        lane.background.clear(); // the outro redraws every row anyway
        draw_cdg_outro(&mut w, outro, title, artist, font);
    }

    // Whatever's left of the backing lane after the main track's last
    // step - but nothing past the end of the song itself, which would only
    // pad the file with an extra clear after the audio has stopped.
    let song_end = total_duration.max(w.current_time_secs());
    lane.emit_until(&mut w, song_end);
    w.pad_until(total_duration.max(w.current_time_secs()));
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pictures of a `.cdg` with Chinese, Japanese and Korean lines, both
    /// fonts, to look at: `SHOW_DIR=<folder> cargo test -- --ignored
    /// --nocapture cjk_cdg_pictures`. Each picture is 3x size.
    #[test]
    #[ignore]
    fn cjk_cdg_pictures() {
        let dir = std::path::PathBuf::from(std::env::var("SHOW_DIR").unwrap());
        let texts = [
            ("月亮代表我的心", 2.0),
            ("你问我爱你有多深", 6.0),
            ("きょうは「ラーメン」が食べたい", 10.0),
            ("사랑해 너를 사랑해", 14.0),
            ("Hello 你好 world", 18.0),
        ];
        let lines: Vec<TimedLine> = texts
            .iter()
            .map(|&(t, at)| TimedLine::new(t.to_string(), at, at + 3.5, Singer::Default))
            .collect();
        for font in [CdgFont::Classic, CdgFont::DejaVuSansBold] {
            let bytes = render_cdg_with_settings(
                &lines,
                &[],
                23.0,
                &Palette::default(),
                Some("月亮代表我的心"),
                Some("邓丽君"),
                &TimingSettings::default(),
                None,
                CdgLayout::Classic,
                font,
            );
            let mut play = crate::cdg_decode::CdgPlayback::new(bytes);
            let times: Vec<f64> = match std::env::var("TIMES") {
                Ok(v) => v.split(',').map(|x| x.parse().unwrap()).collect(),
                Err(_) => vec![1.0, 3.8, 7.5, 11.5, 15.5, 19.5],
            };
            for t in times {
                play.seek(t);
                let rgba = play.rgba();
                let img = image::RgbaImage::from_raw(300, 216, rgba).unwrap();
                let big =
                    image::imageops::resize(&img, 900, 648, image::imageops::FilterType::Nearest);
                let name = format!(
                    "{}-{t:04.1}.png",
                    if font.is_classic() {
                        "classic"
                    } else {
                        "smooth"
                    }
                );
                big.save(dir.join(name)).unwrap();
            }
        }
    }

    use crate::lyrics::countdown_window_between;

    #[test]
    fn lead_in_only_for_songs_whose_lyrics_start_too_soon() {
        let timing = TimingSettings::default();
        let auto = LeadInSettings::default();
        assert_eq!(auto.secs, 5.0);
        let threshold = lead_in_threshold(&timing);
        assert_eq!(
            threshold, 5.0,
            "the card's 5s, and the default countdown gap"
        );
        assert_eq!(lead_in_secs(&auto, Some(0.3), &timing), 5.0);
        assert_eq!(lead_in_secs(&auto, Some(4.99), &timing), 5.0);
        // A first line at 5s+ already fits the card and countdown.
        assert_eq!(lead_in_secs(&auto, Some(5.0), &timing), 0.0);
        assert_eq!(lead_in_secs(&auto, Some(30.0), &timing), 0.0);
        // Nothing timed yet, or Off: none.
        assert_eq!(lead_in_secs(&auto, None, &timing), 0.0);
        assert_eq!(
            lead_in_secs(&LeadInSettings::off(), Some(0.3), &timing),
            0.0
        );
        // The length is clamped.
        let long = LeadInSettings {
            secs: 500.0,
            ..auto
        };
        assert_eq!(lead_in_secs(&long, Some(0.0), &timing), 30.0);
        // A higher countdown threshold raises the bar.
        let strict = TimingSettings {
            countdown_gap_threshold: 8.0,
            ..timing
        };
        assert_eq!(lead_in_threshold(&strict), 8.0);
        assert_eq!(lead_in_secs(&auto, Some(6.0), &strict), 5.0);
    }

    #[test]
    fn default_lead_in_gives_the_card_and_a_countdown_under_it() {
        // Lyrics right at the start: after the 5s lead-in, the card shows
        // for its full 5s and the countdown runs under its last 4.
        let timing = TimingSettings::default();
        let lead = lead_in_secs(&LeadInSettings::default(), Some(0.0), &timing);
        let first = TimedLine::new("go".to_string(), lead, lead + 2.0, Singer::Default);
        assert_eq!(
            title_card_end(std::slice::from_ref(&first)),
            TITLE_CARD_SECS
        );
        assert_eq!(intro_countdown_window(&first, &timing), Some((1.0, 5.0)));
        // Without it: no room for the countdown.
        let unpadded = TimedLine::new("go".to_string(), 0.3, 2.0, Singer::Default);
        assert_eq!(intro_countdown_window(&unpadded, &timing), None);
        // A first line at 7s (no lead-in needed) gets one too, from 3s -
        // it used to be measured from the card's end and miss out.
        let seven = TimedLine::new("go".to_string(), 7.0, 9.0, Singer::Default);
        assert_eq!(intro_countdown_window(&seven, &timing), Some((3.0, 7.0)));
    }

    #[test]
    fn cdg_intro_countdown_runs_under_the_title_card() {
        use crate::cdg_decode::CdgPlayback;
        let mut l = crate::lyrics::LyricLine::new("hello there");
        l.sing_end_override = Some(7.0);
        let first = TimedLine::from_line(&l, 5.3, 7.0);
        let bytes = render_cdg(&[first], 9.0, &Palette::default(), Some("My Song"), None);
        let mut pb = CdgPlayback::new(bytes);
        let mut frame = |t: f64| {
            pb.seek(t);
            pb.rgba()
        };
        let diff =
            |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
        let card_only = frame(1.0); // countdown starts at 1.3
        let card_and_dots = frame(2.0);
        let dots_lit_more = frame(4.5);
        let card_gone = frame(5.15);
        assert!(
            diff(&card_only, &card_and_dots) > 0,
            "dots appear under the card"
        );
        assert!(diff(&card_and_dots, &dots_lit_more) > 0, "dots count down");
        assert!(diff(&dots_lit_more, &card_gone) > 300, "card cleared at 5s");
    }

    #[test]
    fn lead_in_paired_audio_keeps_formats_ffmpeg_encodes_well() {
        let p = |s: &str| lead_in_audio_ext(Path::new(s));
        assert_eq!(p("/m/a.MP3"), "mp3");
        assert_eq!(p("/m/a.flac"), "flac");
        assert_eq!(p("/m/a.wav"), "wav");
        assert_eq!(p("/m/a.m4a"), "m4a");
        assert_eq!(p("/m/a.aac"), "aac");
        assert_eq!(p("/m/a.ogg"), "mp3");
        assert_eq!(p("/m/noext"), "mp3");
        let sib = Path::new("/out/Song.cdg");
        assert_eq!(
            paired_audio_path_for_export(Path::new("/m/a.ogg"), sib, true),
            PathBuf::from("/out/Song.mp3")
        );
        assert_eq!(
            paired_audio_path_for_export(Path::new("/m/a.ogg"), sib, false),
            PathBuf::from("/out/Song.ogg")
        );
    }

    #[test]
    fn outro_window_follows_the_last_line_main_or_backing() {
        let mut a = TimedLine::new("a".to_string(), 1.0, 5.0, Singer::Default);
        a.sing_end = 4.0;
        let mut back = TimedLine::new("b".to_string(), 3.0, 8.0, Singer::Backing);
        back.sing_end = 7.0;
        assert_eq!(outro_window(&[], &[], 60.0), None);
        assert_eq!(outro_window(&[a.clone()], &[], 60.0), Some((5.5, 60.0)));
        // A backing line finishing later pushes it back.
        assert_eq!(outro_window(&[a.clone()], &[back], 60.0), Some((8.5, 60.0)));
        // Under MIN_OUTRO_SECS left: no card.
        assert_eq!(outro_window(&[a.clone()], &[], 7.0), None);
        assert_eq!(outro_window(&[a], &[], 7.5), Some((5.5, 7.5)));
    }

    #[test]
    fn resolve_outro_respects_settings() {
        let mut a = TimedLine::new("a".to_string(), 1.0, 5.0, Singer::Default);
        a.sing_end = 4.0;
        let mut s = crate::lyrics::OutroSettings::default();
        assert_eq!(
            resolve_outro(&s, &[a.clone()], &[], 60.0, true),
            None,
            "off by default"
        );
        s.enabled = true;
        let o = resolve_outro(&s, &[a.clone()], &[], 60.0, true).unwrap();
        assert_eq!(o.lines, vec!["Thanks for singing!".to_string()]);
        assert!(o.show_title);
        // No title/artist to show and no text: nothing to draw.
        s.text = "  \n ".to_string();
        assert_eq!(resolve_outro(&s, &[a.clone()], &[], 60.0, false), None);
        // Text is trimmed and capped.
        s.text = " one \n\ntwo\nthree\nfour".to_string();
        let o = resolve_outro(&s, &[a], &[], 60.0, false).unwrap();
        assert_eq!(o.lines, vec!["one", "two", "three"]);
        assert!(!o.show_title);
    }
    use crate::lyrics::resolve_timing;
    use crate::lyrics::LyricLine;

    #[test]
    fn paired_audio_path_keeps_the_audios_own_extension() {
        let cdg = Path::new("/music/karaoke/My Song.cdg");
        assert_eq!(
            paired_audio_path(Path::new("/downloads/original.mp3"), cdg),
            PathBuf::from("/music/karaoke/My Song.mp3")
        );
        assert_eq!(
            paired_audio_path(Path::new("/downloads/original.flac"), cdg),
            PathBuf::from("/music/karaoke/My Song.flac")
        );
        // No extension at all on the source - falls back to .mp3, matching
        // the "MP3+G" convention's usual name.
        assert_eq!(
            paired_audio_path(Path::new("/downloads/original"), cdg),
            PathBuf::from("/music/karaoke/My Song.mp3")
        );
    }

    #[test]
    fn copy_paired_audio_copies_to_the_expected_name() {
        let dir = std::env::temp_dir().join(format!(
            "abyssal-cdg-export-test-copy-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let audio_src = dir.join("source.wav");
        std::fs::write(&audio_src, b"fake audio bytes").unwrap();
        let cdg_path = dir.join("karaoke.cdg");

        let dest = copy_paired_audio(&audio_src, &cdg_path).unwrap();
        assert_eq!(dest, dir.join("karaoke.wav"));
        assert!(dest.exists());
        assert_eq!(std::fs::read(&dest).unwrap(), b"fake audio bytes");
        // The source must be untouched (this is a copy, not a move).
        assert!(audio_src.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_paired_audio_is_a_no_op_when_already_in_place() {
        let dir = std::env::temp_dir().join(format!(
            "abyssal-cdg-export-test-noop-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // The audio is already sitting exactly where pairing would put it.
        let audio_path = dir.join("karaoke.mp3");
        std::fs::write(&audio_path, b"already here").unwrap();
        let cdg_path = dir.join("karaoke.cdg");

        let dest = copy_paired_audio(&audio_path, &cdg_path).unwrap();
        assert_eq!(dest, audio_path);
        assert_eq!(std::fs::read(&dest).unwrap(), b"already here");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_valid_packet_stream() {
        let mut lines = vec![
            LyricLine::new("hello world"),
            LyricLine::new("second line here"),
        ];
        lines[0].start = Some(0.5);
        lines[1].start = Some(3.0);
        let timed = resolve_timing(&lines, Some(6.0));
        let bytes = render_cdg(&timed, 6.0, &Palette::default(), None, None);
        assert_eq!(bytes.len() % 24, 0);
        assert!(bytes.len() / 24 >= (6.0 * crate::cdg::PACKETS_PER_SEC) as usize);
    }

    #[test]
    fn empty_lines_still_produce_valid_padded_stream() {
        let bytes = render_cdg(&[], 3.0, &Palette::default(), None, None);
        assert_eq!(bytes.len() % 24, 0);
        assert_eq!(
            bytes.len() / 24,
            (3.0 * crate::cdg::PACKETS_PER_SEC) as usize
        );
    }

    #[test]
    fn title_and_artist_do_not_panic_and_extend_stream() {
        let mut lines = vec![LyricLine::new("hello world")];
        lines[0].start = Some(2.0);
        let timed = resolve_timing(&lines, Some(6.0));
        let bytes = render_cdg(
            &timed,
            6.0,
            &Palette::default(),
            Some("My Song"),
            Some("An Artist"),
        );
        assert_eq!(bytes.len() % 24, 0);
    }

    #[test]
    fn long_gap_produces_more_packets_than_a_tight_song_of_equal_length() {
        // Sanity check that countdown drawing doesn't break padding/timing.
        let mut lines = vec![LyricLine::new("hi"), LyricLine::new("there")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(20.0); // huge gap -> triggers countdown
        let timed = resolve_timing(&lines, Some(22.0));
        let bytes = render_cdg(&timed, 22.0, &Palette::default(), None, None);
        assert_eq!(
            bytes.len() / 24,
            (22.0 * crate::cdg::PACKETS_PER_SEC) as usize
        );
    }

    #[test]
    fn duet_lines_render_without_panicking() {
        let mut lines = vec![LyricLine::new("his line"), LyricLine::new("her line")];
        lines[0].start = Some(0.0);
        lines[0].singer = crate::lyrics::Singer::Male;
        lines[1].start = Some(3.0);
        lines[1].singer = crate::lyrics::Singer::Female;
        let timed = resolve_timing(&lines, Some(6.0));
        let bytes = render_cdg(&timed, 6.0, &Palette::default(), None, None);
        assert_eq!(bytes.len() % 24, 0);
    }

    #[test]
    fn duet_legend_renders_without_title_or_artist() {
        // No title/artist given - the singer-color legend alone should
        // still trigger the intro-card timing (advance + clear rows)
        // without panicking.
        let mut lines = vec![LyricLine::new("his line"), LyricLine::new("her line")];
        lines[0].start = Some(0.0);
        lines[0].singer = crate::lyrics::Singer::Male;
        lines[1].start = Some(3.0);
        lines[1].singer = crate::lyrics::Singer::Female;
        let timed = resolve_timing(&lines, Some(6.0));
        assert_eq!(
            crate::lyrics::singer_legend(&timed, &[]).len(),
            2,
            "a two-voice song should get a legend"
        );
        let bytes = render_cdg(&timed, 6.0, &Palette::default(), None, None);
        assert_eq!(bytes.len() % 24, 0);
    }

    #[test]
    fn every_legend_letter_gets_its_singers_color() {
        let singers = vec![
            (Singer::Default, None),
            (Singer::Male, None),
            (Singer::Female, Some("Ann  Marie|Lee".to_string())),
            (Singer::Backing, None),
        ];
        let palette = Palette::default();
        let (text, colors) = legend_text_and_colors(&palette, &singers);
        for font in CdgFont::ALL {
            let layout = layout_line(&text, 1, font);
            assert_eq!(layout.text, text, "the layout draws exactly this text");
        }
        assert_eq!(text.chars().count(), colors.len());
        // No letter is drawn in the background color (invisible).
        for (ch, &c) in text.chars().zip(&colors) {
            assert!(ch == ' ' || c != BG, "{text:?}: {ch:?} is invisible");
        }
        assert!(text.contains("Ann MarieLee"), "{text}");
    }

    #[test]
    fn single_voice_song_gets_no_legend() {
        let mut lines = vec![LyricLine::new("hello"), LyricLine::new("world")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(3.0);
        let timed = resolve_timing(&lines, Some(6.0));
        assert!(crate::lyrics::singer_legend(&timed, &[]).is_empty());
        let bytes = render_cdg(&timed, 6.0, &Palette::default(), None, None);
        assert_eq!(bytes.len() % 24, 0);
    }

    #[test]
    fn screaming_lines_render_without_panicking() {
        let mut lines = vec![LyricLine::new("normal line"), LyricLine::new("AAAAAH")];
        lines[0].start = Some(0.0);
        lines[0].singer = crate::lyrics::Singer::Male;
        lines[1].start = Some(3.0);
        lines[1].singer = crate::lyrics::Singer::Screaming;
        let timed = resolve_timing(&lines, Some(6.0));
        let bytes = render_cdg(
            &timed,
            6.0,
            &Palette::default(),
            Some("Title"),
            Some("Artist"),
        );
        assert_eq!(bytes.len() % 24, 0);
    }

    #[test]
    fn high_clut_stays_within_the_8_color_budget() {
        // The high CLUT instruction only carries 8 colors per load - this
        // just asserts the array we build is exactly that size, so a future
        // 5th color category can't silently overflow it unnoticed.
        let high = Palette::default().high_clut();
        assert_eq!(high.len(), 8);
        // Currently: title, artist, screaming_unsung, screaming_highlight,
        // default_unsung, default_highlight, backing_unsung,
        // backing_highlight - all 8 used, nothing left free.
    }

    #[test]
    fn abyssal_preset_stays_within_the_clut_budgets() {
        let p = Palette::abyssal();
        assert_eq!(p.low_clut().len(), 8);
        assert_eq!(p.high_clut().len(), 8);
    }

    #[test]
    fn abyssal_preset_matches_the_requested_colors_as_closely_as_4_bit_allows() {
        // background #000000, unsung/default ~#BB0000 (originally #8B0000,
        // brightened for ~3:1 readability on black - see the preset's own
        // comments), highlight #FFB000 - confirms the nearest-4-bit-step
        // math is actually what's encoded, not just what the comment claims.
        let p = Palette::abyssal();
        assert_eq!((p.background.r, p.background.g, p.background.b), (0, 0, 0));
        assert_eq!(
            (p.default_unsung.r, p.default_unsung.g, p.default_unsung.b),
            (11, 0, 0)
        );
        assert_eq!(
            (
                p.default_highlight.r,
                p.default_highlight.g,
                p.default_highlight.b
            ),
            (15, 10, 0)
        );
        // Male mirrors Default, matching every other preset's own convention.
        assert_eq!(p.male_unsung.r, p.default_unsung.r);
        assert_eq!(p.male_highlight.r, p.default_highlight.r);
    }

    #[test]
    fn abyssal_preset_every_voice_pair_is_a_lightness_contrast() {
        // The whole point of this preset: every unsung/highlight pair
        // should read as "clearly dim" vs. "clearly bright" (a lightness
        // difference), not rely on a same-brightness hue distinction (the
        // failure mode for red-green color blindness). Approximated with
        // the standard luma formula, applied to the 4-bit-per-channel
        // values scaled to 0-255 (matching what actually gets rendered).
        fn luma(c: CdgColor) -> f32 {
            let (r, g, b) = (c.r as f32 * 17.0, c.g as f32 * 17.0, c.b as f32 * 17.0);
            0.299 * r + 0.587 * g + 0.114 * b
        }
        let p = Palette::abyssal();
        let pairs = [
            ("default", p.default_unsung, p.default_highlight),
            ("male", p.male_unsung, p.male_highlight),
            ("female", p.female_unsung, p.female_highlight),
            ("duet", p.duet_unsung, p.duet_highlight),
            ("screaming", p.screaming_unsung, p.screaming_highlight),
            ("backing", p.backing_unsung, p.backing_highlight),
        ];
        for (name, unsung, highlight) in pairs {
            assert!(
                luma(highlight) - luma(unsung) >= 40.0,
                "{name}: highlight should read clearly brighter than unsung \
                 (unsung luma {:.0}, highlight luma {:.0})",
                luma(unsung),
                luma(highlight)
            );
        }
    }

    #[test]
    fn unit_wipe_spreads_across_the_unit() {
        // "ab" at 2x over 8.0..9.0: 4 tile columns, a quarter second apart,
        // the first exactly at the unit's start.
        let layout = layout_line("xyz ab", 2, CdgFont::Classic);
        let cols = layout.unit_cols(4, 2, &mut Vec::new());
        assert_eq!(cols, vec![8, 9, 10, 11]);
        assert_eq!(
            unit_wipe(8.0, 9.0, &cols),
            vec![(8.0, 8), (8.25, 9), (8.5, 10), (8.75, 11)]
        );
        // 1x: one step per character.
        assert_eq!(unit_wipe(1.0, 2.0, &[0, 1]), vec![(1.0, 0), (1.5, 1)]);
        // Zero-length unit lights all at once, never before its start.
        assert!(unit_wipe(5.0, 4.0, &[0, 1, 2])
            .iter()
            .all(|&(at, _)| at == 5.0));
    }

    #[test]
    fn a_smooth_font_wipes_each_tile_column_once() {
        // Syllables can share a tile column; it goes to the first.
        let layout = layout_line("beautiful day", 2, CdgFont::DejaVuSansBold);
        let mut taken = Vec::new();
        let units = [(0, 4), (4, 2), (6, 3), (10, 3)];
        let cols: Vec<Vec<usize>> = units
            .iter()
            .map(|&(o, n)| layout.unit_cols(o, n, &mut taken))
            .collect();
        let all: Vec<usize> = cols.iter().flatten().copied().collect();
        let mut sorted = all.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(all, sorted, "left to right, each once: {cols:?}");
        assert!(cols.iter().all(|c| !c.is_empty()));
        assert_eq!(layout.rows(), 2);
    }

    #[test]
    fn short_line_uses_preferred_scale() {
        let layout = layout_line("Hello world", 2, CdgFont::Classic);
        assert_eq!(layout.rows(), 2);
        assert_eq!(layout.text, "Hello world");
    }

    #[test]
    fn long_line_falls_back_to_scale_1() {
        // 25 chars * scale 2 = 50 > 48 safe columns, so this must fall back.
        let text = "This line is exactly too long";
        assert!(text.chars().count() * 2 > SAFE_COLS as usize);
        let layout = layout_line(text, 2, CdgFont::Classic);
        assert_eq!(layout.rows(), 1);
        assert_eq!(layout.text, text);
    }

    #[test]
    fn extremely_long_line_still_clips_safely_even_at_scale_1() {
        let text = "a".repeat(200);
        let layout = layout_line(&text, 2, CdgFont::Classic);
        assert_eq!(layout.rows(), 1);
        assert_eq!(layout.text.chars().count(), SAFE_COLS as usize);
    }

    #[test]
    fn very_long_lines_render_without_panicking_at_any_scale() {
        let mut lines = vec![
            LyricLine::new("short"),
            LyricLine::new("This is a deliberately very long lyric line meant to force the automatic fallback to normal-sized text so it never runs off the edge of the screen"),
        ];
        lines[0].start = Some(0.0);
        lines[1].start = Some(3.0);
        let timed = resolve_timing(&lines, Some(8.0));
        let bytes = render_cdg(
            &timed,
            8.0,
            &Palette::default(),
            Some("A Title That Is Also Somewhat Long For A Title"),
            Some("Artist"),
        );
        assert_eq!(bytes.len() % 24, 0);
    }

    #[test]
    fn countdown_columns_are_symmetric_around_true_center() {
        // True center of the 0..47 safe-column span is 23.5 (48 columns has
        // no single center column). Reflecting each column around 23.5
        // should map the set onto itself.
        let cols = countdown_columns();
        let mut reflected: Vec<i32> = cols.iter().map(|&c| 47 - c as i32).collect();
        reflected.sort();
        let mut original: Vec<i32> = cols.iter().map(|&c| c as i32).collect();
        original.sort();
        assert_eq!(
            reflected, original,
            "columns aren't symmetric around true center"
        );
    }

    #[test]
    fn intro_countdown_triggers_only_on_long_gap() {
        let settings = TimingSettings::default();
        let auto = CountdownMode::Auto;
        assert!(countdown_window_between(5.0, 25.0, auto, &settings).is_some()); // 20s gap
        assert!(countdown_window_between(5.0, 7.0, auto, &settings).is_none()); // 2s gap, too short
    }

    #[test]
    fn long_intro_renders_countdown_without_panicking() {
        let mut lines = vec![LyricLine::new("first line"), LyricLine::new("second line")];
        lines[0].start = Some(25.0); // long intro before this
        lines[1].start = Some(28.0);
        let timed = resolve_timing(&lines, Some(31.0));
        let bytes = render_cdg(
            &timed,
            31.0,
            &Palette::default(),
            Some("Title"),
            Some("Artist"),
        );
        assert_eq!(bytes.len() % 24, 0);
        assert_eq!(
            bytes.len() / 24,
            (31.0 * crate::cdg::PACKETS_PER_SEC) as usize
        );
    }

    #[test]
    fn long_intro_renders_countdown_even_without_title_or_artist() {
        // Regression: the intro "get ready" countdown must not depend on a
        // title/artist card being present - a long instrumental intro
        // deserves it either way (see also video.rs, which never gated it
        // on the title card).
        let mut lines = vec![LyricLine::new("first line")];
        lines[0].start = Some(20.0); // long intro, no title/artist given
        let timed = resolve_timing(&lines, Some(22.0));
        let bytes = render_cdg(&timed, 22.0, &Palette::default(), None, None);
        let tile_block_count = bytes.chunks(24).filter(|p| p[1] == 6).count();
        assert!(
            tile_block_count > 0,
            "expected countdown dots to be drawn even without a title card"
        );
    }

    /// Counts tile-block packets that actually draw a lit/unlit countdown
    /// dot glyph at the countdown row (as opposed to the blank-tile packets
    /// that clear that row between lines).
    fn countdown_dot_packet_count(bytes: &[u8]) -> usize {
        // Packet layout: byte 1 = instruction, bytes 4..20 = instruction
        // data (row is data[2] -> packet byte 6, pixels are data[4..16] ->
        // packet bytes 8..20) - see `CdgWriter::push_packet`/`tile_block`.
        let countdown_row = COUNTDOWN_ROW + crate::cdg::SAFE_ROW_OFFSET;
        bytes
            .chunks(24)
            .filter(|p| p[1] == 6 && p[6] == countdown_row && p[8..20].iter().any(|&b| b != 0))
            .count()
    }

    #[test]
    fn no_countdown_after_the_last_line_even_with_a_long_silent_tail() {
        // Regression: a long stretch of silence after the *last* line (e.g.
        // a long instrumental outro) must not trigger the countdown - there's
        // no next line to count into, so the dots would be promising
        // something that never actually happens.
        let mut lines = vec![LyricLine::new("hi")];
        lines[0].start = Some(0.0);
        let timed = resolve_timing(&lines, Some(30.0)); // huge trailing silence
        let bytes = render_cdg(&timed, 30.0, &Palette::default(), None, None);
        assert_eq!(
            countdown_dot_packet_count(&bytes),
            0,
            "no countdown dots should be drawn after the last line"
        );
    }

    #[test]
    fn countdown_still_shows_for_a_real_mid_song_gap() {
        // Sanity check alongside the test above: only the end-of-song case
        // changed - a long gap *between* two real lines still gets dots.
        let mut lines = vec![LyricLine::new("hi"), LyricLine::new("there")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(20.0); // huge mid-song gap
        let timed = resolve_timing(&lines, Some(22.0));
        let bytes = render_cdg(&timed, 22.0, &Palette::default(), None, None);
        assert!(
            countdown_dot_packet_count(&bytes) > 0,
            "expected countdown dots for a real mid-song gap"
        );
    }

    /// Counts tile-block packets that draw non-blank content at `row`
    /// (packet-relative, i.e. already offset by `SAFE_ROW_OFFSET`) -
    /// generalizes [`countdown_dot_packet_count`] to any row.
    fn non_blank_draws_at_row(bytes: &[u8], row: u8) -> usize {
        let packet_row = row + crate::cdg::SAFE_ROW_OFFSET;
        bytes
            .chunks(24)
            .filter(|p| p[1] == 6 && p[6] == packet_row && p[8..20].iter().any(|&b| b != 0))
            .count()
    }

    fn render_with_backing(lines: &[LyricLine], total: f64) -> Vec<u8> {
        let settings = TimingSettings::default();
        let timed = crate::lyrics::resolve_timing_with_settings(lines, Some(total), &settings);
        let backing = crate::lyrics::resolve_backing_track(lines, &settings);
        render_cdg_with_settings(
            &timed,
            &backing,
            total,
            &Palette::default(),
            None,
            None,
            &settings,
            None,
            CdgLayout::Classic,
            CdgFont::Classic,
        )
    }

    fn backing_line(text: &str, start: f64, end: f64) -> LyricLine {
        let mut l = LyricLine::new(text);
        l.is_backing = true;
        l.start = Some(start);
        l.sing_end_override = Some(end);
        l.singer = Singer::Backing;
        l
    }

    #[test]
    fn a_backing_line_draws_on_its_own_row() {
        let mut lines = vec![LyricLine::new("hello world"), backing_line("hey", 1.0, 3.0)];
        lines[0].start = Some(0.0);
        let bytes = render_with_backing(&lines, 10.0);
        assert_eq!(bytes.len() % 24, 0);
        assert!(
            non_blank_draws_at_row(&bytes, BACKING_ROW) > 0,
            "expected the backing line to actually draw something on its row"
        );
    }

    #[test]
    fn a_song_without_backing_lines_draws_nothing_on_the_backing_row() {
        let mut lines = vec![LyricLine::new("hello world")];
        lines[0].start = Some(0.0);
        let bytes = render_with_backing(&lines, 10.0);
        assert_eq!(non_blank_draws_at_row(&bytes, BACKING_ROW), 0);
    }

    #[test]
    fn a_backing_line_spanning_several_main_lines_renders_validly() {
        // Starts during main line 1, runs all the way through main line 3 -
        // impossible with the old host-bounded echo.
        let mut lines = vec![
            LyricLine::new("one"),
            backing_line("a long scream over everything", 0.5, 11.0),
            LyricLine::new("two"),
            LyricLine::new("three"),
        ];
        lines[0].start = Some(0.0);
        lines[2].start = Some(4.0);
        lines[3].start = Some(8.0);
        let bytes = render_with_backing(&lines, 15.0);
        assert_eq!(bytes.len() % 24, 0);
        // Every main line still draws, and so does the backing line.
        assert!(non_blank_draws_at_row(&bytes, BACKING_ROW) > 0);
        assert!(non_blank_draws_at_row(&bytes, CURRENT_ROW) > 0);
    }

    #[test]
    fn backing_lines_render_even_with_no_main_track_playing() {
        let lines = vec![backing_line("only me", 2.0, 4.0)];
        let bytes = render_with_backing(&lines, 6.0);
        assert!(non_blank_draws_at_row(&bytes, BACKING_ROW) > 0);
    }

    #[test]
    fn a_backing_line_uses_its_own_singers_colors() {
        let build = |backing_singer: Singer| {
            let mut lines = vec![LyricLine::new("hello world"), backing_line("hey", 1.0, 3.0)];
            lines[0].start = Some(0.0);
            lines[0].singer = Singer::Male;
            lines[1].singer = backing_singer;
            render_with_backing(&lines, 10.0)
        };
        assert_ne!(build(Singer::Duet), build(Singer::Backing));
    }

    #[test]
    fn the_backing_voice_has_its_own_clut_slots() {
        let p = Palette::default();
        assert_eq!(
            p.singer_colors(Singer::Backing),
            (BACKING_UNSUNG, BACKING_HIGHLIGHT)
        );
        assert_eq!(p.high_clut()[6].r, p.backing_unsung.r);
        assert_eq!(p.high_clut()[7].b, p.backing_highlight.b);
    }

    // ---- Page layouts ----

    fn render_layout(lines: &[LyricLine], total: f64, layout: CdgLayout) -> Vec<u8> {
        let settings = TimingSettings::default();
        let timed = crate::lyrics::resolve_timing_with_settings(lines, Some(total), &settings);
        let backing = crate::lyrics::resolve_backing_track(lines, &settings);
        render_cdg_with_settings(
            &timed,
            &backing,
            total,
            &Palette::default(),
            None,
            None,
            &settings,
            None,
            layout,
            CdgFont::Classic,
        )
    }

    fn timed_lines(texts_and_starts: &[(&str, f64)]) -> Vec<LyricLine> {
        texts_and_starts
            .iter()
            .map(|&(t, s)| {
                let mut l = LyricLine::new(t);
                l.start = Some(s);
                l
            })
            .collect()
    }

    /// The decoded screen at `t`: for each safe row, whether anything
    /// other than background is drawn on it.
    fn inked_rows(bytes: &[u8], t: f64) -> Vec<bool> {
        let mut pb = crate::cdg_decode::CdgPlayback::new(bytes.to_vec());
        pb.seek(t);
        let rgba = pb.rgba();
        let px = |x: usize, y: usize| &rgba[(y * crate::cdg_decode::WIDTH + x) * 4..][..4];
        let bg = px(0, 0).to_vec();
        (0..crate::cdg::SAFE_ROWS as usize)
            .map(|r| {
                let y0 = (r + crate::cdg::SAFE_ROW_OFFSET as usize) * 12;
                (y0..y0 + 12).any(|y| (6..294).any(|x| px(x, y) != bg.as_slice()))
            })
            .collect()
    }

    /// The decoded pixels of one safe row at `t`.
    fn row_pixels(bytes: &[u8], t: f64, row: u8) -> Vec<u8> {
        let mut pb = crate::cdg_decode::CdgPlayback::new(bytes.to_vec());
        pb.seek(t);
        let rgba = pb.rgba();
        let y0 = (row + crate::cdg::SAFE_ROW_OFFSET) as usize * 12;
        rgba[y0 * crate::cdg_decode::WIDTH * 4..(y0 + 12) * crate::cdg_decode::WIDTH * 4].to_vec()
    }

    fn five_lines() -> Vec<LyricLine> {
        timed_lines(&[
            ("one two three", 1.0),
            ("four five six", 4.0),
            ("seven eight", 7.0),
            ("nine ten", 10.0),
            ("eleven twelve", 13.0),
        ])
    }

    #[test]
    fn page_layout_shows_the_upcoming_lines_in_their_slots() {
        let bytes = render_layout(&five_lines(), 20.0, CdgLayout::Page4);
        let rows = inked_rows(&bytes, 2.0);
        for slot in PAGE4.slots {
            assert!(
                rows[*slot as usize],
                "slot at row {slot} should show a line"
            );
        }
        // Nothing where the classic layout's preview would be... other
        // than the page's own slots.
        assert!(!rows[COUNTDOWN_ROW as usize]);
        // The 3-line page: exactly its 3 slots.
        let bytes = render_layout(&five_lines(), 20.0, CdgLayout::Page3);
        let rows = inked_rows(&bytes, 2.0);
        let inked: Vec<usize> = (0..rows.len()).filter(|&r| rows[r]).collect();
        assert_eq!(inked, vec![2, 3, 5, 6, 8, 9], "3-line page rows (2x text)");
    }

    #[test]
    fn page_layout_refills_a_sung_lines_slot_with_the_line_n_ahead() {
        let lines = five_lines();
        let bytes = render_layout(&lines, 20.0, CdgLayout::Page4);
        let top = PAGE4.slots[0];
        // While line 1 is sung, slot 0 holds line 1 ("one two three")...
        let during_first = row_pixels(&bytes, 2.0, top);
        // ...and once line 2 has started, line 5 ("eleven twelve") instead.
        let after = row_pixels(&bytes, 5.5, top);
        assert_ne!(during_first, after, "slot 0 should have been refilled");
        assert!(
            inked_rows(&bytes, 5.5)[top as usize],
            "...with the 5th line, not blanked"
        );
        // Line 2's slot has no line 6 to take - it's blanked once line 3
        // starts.
        assert!(inked_rows(&bytes, 6.5)[PAGE4.slots[1] as usize]);
        assert!(!inked_rows(&bytes, 8.0)[PAGE4.slots[1] as usize]);
    }

    #[test]
    fn page_layout_starts_a_fresh_page_after_a_countdown_break() {
        let lines = timed_lines(&[
            ("before the break", 1.0),
            ("still before", 4.0),
            ("after the break", 30.0),
            ("last one", 33.0),
        ]);
        let bytes = render_layout(&lines, 40.0, CdgLayout::Page4);
        // Before the break: lines 1-2 in slots 0-1, and the post-break
        // lines aren't shown a break early.
        let rows = inked_rows(&bytes, 2.0);
        assert!(rows[1] && rows[4]);
        assert!(!rows[7] && !rows[10]);
        // Mid-break: the page is gone.
        let rows = inked_rows(&bytes, 15.0);
        assert!(PAGE4.slots.iter().all(|&s| !rows[s as usize]));
        // After: line 3 starts the new page at the top.
        let rows = inked_rows(&bytes, 30.5);
        assert!(rows[1] && rows[4], "new page from the top slot");
        assert!(!rows[7] && !rows[10]);
    }

    #[test]
    fn page_layout_first_highlight_is_on_time() {
        // A full page of long-ish 2x lines starting at 0.5s: the first line
        // (~0.2s of tiles) fits ahead of time, the whole page (~0.8s)
        // doesn't - so the first line must go first and the rest fill in
        // behind it.
        let lines = timed_lines(&[
            ("first line of the page", 0.5),
            ("second line of the page", 3.0),
            ("third line of the page", 6.0),
            ("fourth line of the page", 9.0),
        ]);
        let bytes = render_layout(&lines, 15.0, CdgLayout::Page4);
        let top = PAGE4.slots[0];
        let before = row_pixels(&bytes, 0.49, top);
        let after = row_pixels(&bytes, 0.52, top);
        assert!(
            inked_rows(&bytes, 0.49)[top as usize],
            "line drawn before it starts"
        );
        assert_ne!(before, after, "first wipe step lands at the line's start");
        // And the rest of the page does show up shortly after.
        let rows = inked_rows(&bytes, 2.5);
        assert!(PAGE4.slots.iter().all(|&s| rows[s as usize]));
    }

    #[test]
    fn page_layout_backing_lines_get_a_row_below_the_page() {
        let mut lines = five_lines();
        lines.insert(1, backing_line("ooh", 2.0, 3.5));
        for layout in [CdgLayout::Page3, CdgLayout::Page4] {
            let bytes = render_layout(&lines, 20.0, layout);
            let row = layout.page().unwrap().backing_row;
            assert!(non_blank_draws_at_row(&bytes, row) > 0, "{layout:?}");
            assert!(inked_rows(&bytes, 3.0)[row as usize], "{layout:?}");
        }
    }

    #[test]
    fn every_layout_renders_a_valid_stream_for_awkward_songs() {
        let mut lines = timed_lines(&[
            ("x", 0.0),
            (
                "a line far too long to fit on the cdg screen at any size whatsoever",
                0.5,
            ),
            ("tight", 0.8),
            ("beau|ti|ful", 1.0),
            ("after a gap", 25.0),
        ]);
        lines.insert(2, backing_line("echo", 0.5, 26.0));
        for layout in CdgLayout::ALL {
            let bytes = render_layout(&lines, 40.0, layout);
            assert_eq!(bytes.len() % 24, 0);
            assert_eq!(
                bytes.len() / 24,
                40 * 300,
                "{layout:?} padded to the song length"
            );
            let bytes = render_layout(&[], 5.0, layout);
            assert_eq!(bytes.len() / 24, 5 * 300);
        }
    }

    // ---- Wrapping long lines ----

    fn unit_times(lines: &[TimedLine]) -> Vec<(f64, f64)> {
        lines
            .iter()
            .flat_map(|l| {
                word_timings(l)
                    .into_iter()
                    .map(|t| (t.highlight_at, t.held_until))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    fn a_line_that_fits_is_not_wrapped() {
        let text = format!("{} {}", "a".repeat(23), "b".repeat(24)); // 48
        let line = TimedLine::new(text, 1.0, 5.0, Singer::Default);
        let out = wrap_for_cdg(&line, CdgFont::Classic);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, line.text);
        assert_eq!(out[0].word_overrides, line.word_overrides, "left untouched");
    }

    #[test]
    fn a_long_line_wraps_at_its_middle_word_keeping_its_timing() {
        let mut l =
            LyricLine::new("this line is much too long to fit on a single cdg row so it wr|aps");
        // One manual word start/end, which must survive the split.
        l.word_overrides = vec![None, None, Some(2.0)];
        l.word_end_overrides = vec![None, None, Some(2.6)];
        let line = TimedLine::from_line(&l, 1.0, 9.0);
        let pieces = wrap_for_cdg(&line, CdgFont::Classic);
        assert_eq!(pieces.len(), 2);
        for p in &pieces {
            assert!(crate::lyrics::normalize_text(&p.text).chars().count() <= SAFE_COLS as usize);
        }
        // Same words, split near the middle (33 / 32 chars displayed).
        assert_eq!(pieces[0].text, "this line is much too long to fit");
        assert_eq!(pieces[1].text, "on a single cdg row so it wr|aps");
        // Exactly the same wipe, unit for unit (syllables included).
        assert_eq!(unit_times(&pieces), unit_times(std::slice::from_ref(&line)));
        // The pieces tile the original window.
        assert_eq!(pieces[0].start, line.start);
        assert_eq!(pieces[0].end, pieces[1].start);
        assert_eq!(pieces[1].start, word_timings(&line)[8].highlight_at);
        assert_eq!(pieces[1].end, line.end);
        assert_eq!(pieces[1].sing_end, line.sing_end);
        // No countdown/page break between them; the first keeps its own.
        assert_eq!(pieces[0].countdown_mode, line.countdown_mode);
        assert_eq!(pieces[1].countdown_mode, CountdownMode::Suppress);
    }

    #[test]
    fn a_very_long_line_wraps_more_than_once_and_one_huge_word_cannot() {
        let line = TimedLine::new("word ".repeat(25), 0.0, 10.0, Singer::Default); // 124
        let pieces = wrap_for_cdg(&line, CdgFont::Classic);
        assert_eq!(pieces.len(), 4);
        assert!(pieces
            .iter()
            .all(|p| p.text.chars().count() <= SAFE_COLS as usize));
        assert_eq!(unit_times(&pieces), unit_times(std::slice::from_ref(&line)));

        let huge = TimedLine::new("x".repeat(60), 0.0, 5.0, Singer::Default);
        let out = wrap_for_cdg(&huge, CdgFont::Classic);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, huge.text);
    }

    #[test]
    fn a_long_chinese_line_wraps_between_characters_keeping_its_timing() {
        let text = "月亮代表我的心你问我爱你有多深".repeat(2); // 30 characters
        let line = TimedLine::new(text.clone(), 1.0, 9.0, Singer::Default);
        for font in [CdgFont::Classic, CdgFont::DejaVuSansBold] {
            let pieces = wrap_for_cdg(&line, font);
            assert_eq!(pieces.len(), 2, "{font:?}");
            assert_eq!(pieces[0].text, "月亮代表我的心你问我爱你有多深");
            assert_eq!(format!("{}{}", pieces[0].text, pieces[1].text), text);
            for p in &pieces {
                assert!(crate::cdg_text::fits(CdgFont::DejaVuSansBold, &p.text, 2));
            }
            // Exactly the same wipe, character for character.
            assert_eq!(unit_times(&pieces), unit_times(std::slice::from_ref(&line)));
        }
    }

    #[test]
    fn chinese_previews_take_two_rows_and_leave_nothing_behind() {
        let lines = timed_lines(&[
            ("月亮代表我的心", 1.0),
            ("你问我爱你有多深", 4.0),
            ("hello there", 7.0),
            ("bye now", 10.0),
        ]);
        let bytes = render_layout(&lines, 14.0, CdgLayout::Classic);
        // The Chinese preview: rows 10 and 11.
        let rows = inked_rows(&bytes, 1.6);
        assert!(
            rows[PREVIEW_ROW as usize] && rows[PREVIEW_ROW as usize + 1],
            "{rows:?}"
        );
        // The English preview after it: row 10 only, row 11 cleared.
        let rows = inked_rows(&bytes, 4.6);
        assert!(rows[PREVIEW_ROW as usize], "{rows:?}");
        assert!(!rows[PREVIEW_ROW as usize + 1], "{rows:?}");
        // Nothing reaches the countdown row or the backing row.
        for t in [1.6, 4.6] {
            let rows = inked_rows(&bytes, t);
            assert!(!rows[COUNTDOWN_ROW as usize] && !rows[BACKING_ROW as usize]);
        }
    }

    #[test]
    fn a_chinese_artist_and_the_voices_take_two_rows_on_the_title_card() {
        let mut lines = timed_lines(&[("月亮代表我的心", 7.0), ("你问我爱你有多深", 10.0)]);
        lines[0].singer = Singer::Male;
        lines[1].singer = Singer::Female;
        let settings = TimingSettings::default();
        let timed = crate::lyrics::resolve_timing_with_settings(&lines, Some(14.0), &settings);
        let bytes = render_cdg_with_settings(
            &timed,
            &[],
            14.0,
            &Palette::default(),
            Some("月亮代表我的心"),
            Some("邓丽君"),
            &settings,
            None,
            CdgLayout::Classic,
            CdgFont::Classic,
        );
        let rows = inked_rows(&bytes, 0.5);
        // Title 1-2, a blank row, artist 4-5, the legend (English) at 6.
        assert!(rows[1] && rows[2] && !rows[3], "{rows:?}");
        assert!(rows[4] && rows[5] && rows[6] && !rows[7], "{rows:?}");
        // All of it gone once the card's done, before the first line.
        let rows = inked_rows(&bytes, 6.0);
        assert!((1..=7).all(|r| !rows[r]), "{rows:?}");
    }

    #[test]
    fn a_wrapped_line_draws_on_two_rows_in_every_layout() {
        let lines = timed_lines(&[(
            "this line is much too long to fit on a single cdg row so it wraps",
            1.0,
        )]);
        // Classic: the first half is the current line, the second half its
        // preview - then the second half becomes the current line.
        let bytes = render_layout(&lines, 12.0, CdgLayout::Classic);
        let rows = inked_rows(&bytes, 1.5);
        assert!(rows[CURRENT_ROW as usize] && rows[PREVIEW_ROW as usize]);
        // Page: the two halves in the first two slots.
        let bytes = render_layout(&lines, 12.0, CdgLayout::Page4);
        let rows = inked_rows(&bytes, 1.5);
        assert!(rows[PAGE4.slots[0] as usize] && rows[PAGE4.slots[1] as usize]);
        assert!(!rows[PAGE4.slots[2] as usize]);
    }
}
