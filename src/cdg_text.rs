//! Lyric text for the `.cdg` drawn with a real (outline) font instead of
//! the classic pixel font in `font.rs`.
//!
//! A CD+G picture is 300x216 pixels in 6x12 tiles, and every one of its 16
//! palette colours is already in use (see `export.rs`), so text can't have
//! smoothed edges: each pixel is either text or background. This module
//! rasterizes a line with `ab_glyph` and keeps a pixel where the glyph
//! covers at least half of it, then cuts the result into tiles.
//!
//! What a laid-out line has to respect, and how:
//!
//! - **The wipe goes a tile column (6 px) at a time**, and a tile has one
//!   text colour, so no tile column may hold pixels of two words: the next
//!   word would light up early. Words are a normal space apart, except a
//!   word whose first lit pixel would share a tile column with the previous
//!   word's last one is pushed right to the next tile column.
//! - **Letters start on whole pixels**, so the same letter always comes out
//!   the same (at fractional positions it would rasterize differently each
//!   time, which looks ragged at this size).
//! - **Size**: as big as the band allows (2 tile rows = 24 px for the
//!   current line), shrinking for a long line down to [`MIN_BAND_PX`];
//!   `export.rs` wraps a line that doesn't fit even then.
//!
//! The smooth font is used for 2-row bands only. 1-row rows (the next-line
//! preview, the backing row, the artist and legend) are too small for an
//! outline font to beat the pixel font, so they keep it, unless the text
//! has letters the pixel font can't draw (Cyrillic, Greek...): then this
//! module draws that row too, rather than leave gaps.

use ab_glyph::{Font, FontArc, GlyphId, PxScale, ScaleFont};
use std::ops::Range;
use std::sync::OnceLock;

use crate::cdg::{TilePixels, BLANK_TILE, SAFE_COLS};

/// Which font the `.cdg`'s text is drawn in. Saved per project; the
/// classic pixel font for every project saved before this existed, and for
/// new ones.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum CdgFont {
    /// The pixel font in `font.rs`: one character per tile.
    #[default]
    Classic,
    /// DejaVu Sans Bold, bundled with the app.
    DejaVuSansBold,
}

impl CdgFont {
    /// Every choice, for the export settings. Only fonts that stay readable
    /// at CD+G size with no smoothing belong here: check a new one with
    /// several lyric lines at [`MIN_BAND_PX`] and in a 2-row band first.
    pub const ALL: [CdgFont; 2] = [CdgFont::Classic, CdgFont::DejaVuSansBold];

    pub fn label(self) -> &'static str {
        match self {
            CdgFont::Classic => "Classic pixel font",
            CdgFont::DejaVuSansBold => "Smooth: DejaVu Sans Bold",
        }
    }

    /// The outline font (with Chinese, Japanese and Korean added, see
    /// `font_fallback.rs`), or `None` for the classic pixel font.
    fn face(self) -> Option<&'static FontArc> {
        static DEJAVU: OnceLock<Option<FontArc>> = OnceLock::new();
        match self {
            CdgFont::Classic => None,
            CdgFont::DejaVuSansBold => DEJAVU
                .get_or_init(|| {
                    FontArc::try_from_slice(crate::video::DEJAVU_BOLD)
                        .ok()
                        .map(crate::font_fallback::with_cjk)
                })
                .as_ref(),
        }
    }

    /// The font `text` is actually drawn in: this one, except that the
    /// classic pixel font hands a line with characters it can't draw
    /// (Chinese, Japanese, Korean, Cyrillic, Greek...) to the smooth font,
    /// rather than leave gaps.
    pub fn for_text(self, text: &str) -> CdgFont {
        if self.is_classic() && !crate::font::cdg_unsupported_chars(text).is_empty() {
            CdgFont::DejaVuSansBold
        } else {
            self
        }
    }

    pub fn is_classic(self) -> bool {
        self == CdgFont::Classic
    }
}

/// The smallest a line in a 2-row band may shrink to before it's wrapped
/// onto two lines instead (in pixels of font size; the band is 24 px).
pub const MIN_BAND_PX: f32 = 13.0;
/// The same for a 1-row row (12 px).
const MIN_ROW_PX: f32 = 8.0;
/// How much of a pixel a glyph has to cover for it to be drawn.
const COVERAGE: f32 = 0.5;
/// The same for Chinese, Japanese and Korean, whose strokes are thinner
/// and more detailed: at 0.5 the voicing marks (が) and short strokes (う,
/// ラ) were lost.
/// (Compared at 0.5, 0.35, 0.25 and 0.15: 0.3 keeps every stroke without
/// running them together.)
const CJK_COVERAGE: f32 = 0.3;

/// The coverage `ch` is drawn from.
fn coverage_for(ch: char) -> f32 {
    if ch as u32 >= 0x2E80 {
        CJK_COVERAGE
    } else {
        COVERAGE
    }
}
const SAFE_WIDTH: f32 = SAFE_COLS as f32 * 6.0;

/// A line rasterized into tiles, ready for `export.rs`'s `LineLayout`.
pub struct RenderedLine {
    /// The first tile column, within the safe area.
    pub start_col: u8,
    /// `tiles[row][col]`, `col` counted from `start_col`.
    pub tiles: Vec<Vec<TilePixels>>,
    /// The tile columns (from `start_col`) each character of the text has
    /// pixels in; empty for spaces and anything clipped off the end.
    pub char_cols: Vec<Range<usize>>,
}

/// `face`'s glyph for `ch`, or for [`crate::font::fallback_char`]'s plain
/// stand-in when the font has none (the same rule as the video export).
fn glyph(face: &FontArc, ch: char) -> GlyphId {
    let id = face.glyph_id(ch);
    if id.0 != 0 || ch.is_whitespace() {
        return id;
    }
    crate::font::fallback_char(ch)
        .map(|c| face.glyph_id(c))
        .filter(|g| g.0 != 0)
        .unwrap_or(id)
}

/// Pen position of each character (whole pixels, relative to the line's
/// first tile column) and the line's width, at `size`.
fn layout(face: &FontArc, size: f32, text: &str) -> (Vec<f32>, f32) {
    let scale = PxScale::from(size);
    let sf = face.as_scaled(scale);
    let space = sf.h_advance(face.glyph_id(' '));
    let mut pens = Vec::with_capacity(text.chars().count());
    let mut pen = 0.0f32;
    let mut prev_ink_end: Option<i32> = None;
    let mut first_word = true;
    for word in text.split(' ') {
        if word.is_empty() {
            // `text` is normalized (single spaces), so only a lone space
            // at the very start or end lands here.
            pens.push(pen);
            continue;
        }
        if !first_word {
            pens.push(pen); // the space before this word
        }
        // The word on its own: whole-pixel pens and its lit extent.
        let mut x = 0.0f32;
        let mut glyphs = Vec::new();
        let (mut ink_l, mut ink_r) = (i32::MAX, i32::MIN);
        let mut prev = None;
        for ch in word.chars() {
            let id = glyph(face, ch);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            let gx = x.round();
            glyphs.push(gx);
            if let Some(o) =
                face.outline_glyph(id.with_scale_and_position(scale, ab_glyph::point(gx, 0.0)))
            {
                let b = o.px_bounds();
                ink_l = ink_l.min(b.min.x as i32);
                ink_r = ink_r.max(b.max.x as i32);
            }
            x += sf.h_advance(id);
            prev = Some(id);
        }
        let mut origin = if first_word {
            0.0
        } else {
            (pen + space).round()
        };
        if let (Some(end), true) = (prev_ink_end, ink_l != i32::MAX) {
            let first = origin as i32 + ink_l;
            let last_tile = (end - 1).div_euclid(6);
            if first.div_euclid(6) <= last_tile {
                origin += ((last_tile + 1) * 6 - first) as f32;
            }
        }
        pens.extend(glyphs.into_iter().map(|gx| origin + gx));
        if ink_r != i32::MIN {
            prev_ink_end = Some(origin as i32 + ink_r);
        }
        pen = origin + x;
        first_word = false;
    }
    (pens, pen)
}

/// The biggest size `text` can be drawn at in a `rows`-tall band, and
/// whether it fits the screen's width at that size (if not, it's the
/// smallest size allowed, and the end will be clipped).
fn pick_size(face: &FontArc, text: &str, rows: u8) -> (f32, bool) {
    let probe = face.as_scaled(PxScale::from(100.0));
    let height_per_px = (probe.ascent() - probe.descent()) / 100.0;
    let band = rows as f32 * 12.0;
    let max = (band / height_per_px * 2.0).floor() / 2.0;
    let min = if rows >= 2 { MIN_BAND_PX } else { MIN_ROW_PX };
    let mut size = max;
    loop {
        if layout(face, size, text).1 <= SAFE_WIDTH {
            return (size, true);
        }
        if size - 0.5 < min {
            return (min, false);
        }
        size -= 0.5;
    }
}

/// Whether `text` (normalized: single spaces) fits on one line of a
/// `rows`-tall band in `font` without going below the smallest size.
/// Always true for the classic font, which `export.rs` measures itself.
pub fn fits(font: CdgFont, text: &str, rows: u8) -> bool {
    match font.face() {
        Some(face) => pick_size(face, text, rows).1,
        None => true,
    }
}

/// Characters of `text` that `font` can't draw, even with
/// [`crate::font::fallback_char`]'s stand-ins - for the export checklist.
/// The classic font hands what it can't draw to the smooth font (see
/// [`CdgFont::for_text`]).
pub fn unsupported_chars(font: CdgFont, text: &str) -> Vec<char> {
    let Some(face) = font.for_text(text).face() else {
        return crate::font::cdg_unsupported_chars(text);
    };
    let mut out = Vec::new();
    for ch in text.chars() {
        if !ch.is_control() && glyph(face, ch).0 == 0 && !ch.is_whitespace() && !out.contains(&ch) {
            out.push(ch);
        }
    }
    out
}

/// Whether `text` should get a 2-row band even where the screen normally
/// gives it one row (the next-line preview, the artist and the voices on
/// the title card): Chinese, Japanese and Korean are barely readable 12
/// pixels tall, a CD+G row's height.
pub fn wants_two_rows(text: &str) -> bool {
    text.chars()
        .any(|c| c as u32 >= 0x2E80 && c.is_alphanumeric())
}

/// Draws `text` (normalized: single spaces) in a `rows`-tall band, centred
/// on whole tile columns. `None` for the classic font.
pub fn render(font: CdgFont, text: &str, rows: u8) -> Option<RenderedLine> {
    let face = font.face()?;
    let rows = rows.max(1);
    let (size, _) = pick_size(face, text, rows);
    let scale = PxScale::from(size);
    let sf = face.as_scaled(scale);
    let (pens, width) = layout(face, size, text);
    let cols = ((width / 6.0).ceil() as usize).clamp(1, SAFE_COLS as usize);
    let start_col = ((SAFE_COLS as usize - cols) / 2) as u8;
    let band_h = rows as usize * 12;
    let (w_px, h_px) = (cols * 6, band_h);
    let baseline = ((band_h as f32 - (sf.ascent() - sf.descent())) / 2.0 + sf.ascent()).round();

    let mut lit = vec![false; w_px * h_px];
    let mut char_cols = Vec::with_capacity(pens.len());
    for (ch, &pen) in text.chars().zip(pens.iter()) {
        let mut ink = (usize::MAX, 0usize);
        if !ch.is_whitespace() {
            let cover = coverage_for(ch);
            let g = glyph(face, ch).with_scale_and_position(scale, ab_glyph::point(pen, baseline));
            if let Some(o) = face.outline_glyph(g) {
                let b = o.px_bounds();
                o.draw(|gx, gy, c| {
                    if c < cover {
                        return;
                    }
                    let x = b.min.x as i32 + gx as i32;
                    let y = b.min.y as i32 + gy as i32;
                    if x < 0 || y < 0 || x as usize >= w_px || y as usize >= h_px {
                        return;
                    }
                    let (x, y) = (x as usize, y as usize);
                    lit[y * w_px + x] = true;
                    ink = (ink.0.min(x / 6), ink.1.max(x / 6 + 1));
                });
            }
        }
        char_cols.push(if ink.0 == usize::MAX {
            0..0
        } else {
            ink.0..ink.1
        });
    }

    let tiles = (0..rows as usize)
        .map(|r| {
            (0..cols)
                .map(|c| {
                    let mut tile = BLANK_TILE;
                    for (y, row) in tile.iter_mut().enumerate() {
                        for x in 0..6 {
                            if lit[(r * 12 + y) * w_px + c * 6 + x] {
                                *row |= 1 << (5 - x); // bit 5 = leftmost
                            }
                        }
                    }
                    tile
                })
                .collect()
        })
        .collect();
    Some(RenderedLine {
        start_col,
        tiles,
        char_cols,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMOOTH: CdgFont = CdgFont::DejaVuSansBold;

    fn words_cols(line: &RenderedLine, text: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut i = 0;
        for w in text.split(' ') {
            let n = w.chars().count();
            let cols = &line.char_cols[i..i + n];
            let lo = cols.iter().filter(|r| !r.is_empty()).map(|r| r.start).min();
            let hi = cols.iter().filter(|r| !r.is_empty()).map(|r| r.end).max();
            if let (Some(lo), Some(hi)) = (lo, hi) {
                out.push(lo..hi);
            }
            i += n + 1;
        }
        out
    }

    #[test]
    fn the_classic_font_is_the_default_and_draws_nothing_here() {
        assert_eq!(CdgFont::default(), CdgFont::Classic);
        assert!(render(CdgFont::Classic, "Hello", 2).is_none());
        assert!(fits(CdgFont::Classic, &"x".repeat(200), 2));
    }

    #[test]
    fn no_tile_column_holds_two_words() {
        // The wipe lights a whole tile column: a column shared by two
        // words would light the next word's first pixels early.
        for text in [
            "Dancing in the neon rain",
            "We kept the radio on till the morning came",
            "I, a, it, if, of, lil' ol' me",
        ] {
            for rows in [1, 2] {
                let line = render(SMOOTH, text, rows).unwrap();
                let words = words_cols(&line, text);
                for pair in words.windows(2) {
                    assert!(pair[0].end <= pair[1].start, "{text:?}: {pair:?}");
                }
            }
        }
    }

    #[test]
    fn a_line_is_as_big_as_the_band_allows_and_shrinks_to_fit() {
        let face = SMOOTH.face().unwrap();
        let (short, fits_short) = pick_size(face, "Dancing in the neon rain", 2);
        let (long, fits_long) = pick_size(face, "We kept the radio on till the morning came", 2);
        assert!(fits_short && fits_long);
        assert!(short >= 20.0, "{short}");
        assert!(long < short && long >= MIN_BAND_PX, "{long}");
        // Far too long: the smallest size, and `fits` says wrap it.
        let huge = "word ".repeat(30);
        assert!(!fits(SMOOTH, huge.trim(), 2));
        assert_eq!(pick_size(face, huge.trim(), 2), (MIN_BAND_PX, false));
    }

    #[test]
    fn a_line_stays_inside_the_screen_and_its_band() {
        let text = "Déjà vu, señorita, ¿qué pasó? Привет";
        let line = render(SMOOTH, text, 2).unwrap();
        assert_eq!(line.tiles.len(), 2);
        let cols = line.tiles[0].len();
        assert!(line.start_col as usize + cols <= SAFE_COLS as usize);
        assert_eq!(line.char_cols.len(), text.chars().count());
        // Something is drawn, and the bits stay within the 6-pixel tile.
        assert!(line.tiles.iter().flatten().any(|t| t != &BLANK_TILE));
        assert!(line
            .tiles
            .iter()
            .flatten()
            .flatten()
            .all(|row| row & 0xC0 == 0));
        // Everything clipped off a too-long line just has no columns.
        let huge = "word ".repeat(30);
        let line = render(SMOOTH, huge.trim(), 2).unwrap();
        assert_eq!(line.tiles[0].len(), SAFE_COLS as usize);
        assert!(line.char_cols.last().unwrap().is_empty());
    }

    #[test]
    fn the_same_letter_comes_out_the_same() {
        // Whole-pixel pens: "o" drawn twice has the same pixels.
        let line = render(SMOOTH, "oo oo", 1).unwrap();
        let col = |i: usize| line.char_cols[i].clone();
        assert_eq!(col(0).len(), col(3).len());
    }

    #[test]
    fn chinese_japanese_and_korean_get_two_rows() {
        for t in ["月亮", "by 邓丽君", "きょう", "사랑해"] {
            assert!(wants_two_rows(t), "{t}");
        }
        for t in ["Hello", "Привет", "by Toto 🎤", "「」"] {
            assert!(!wants_two_rows(t), "{t}");
        }
    }

    #[test]
    fn how_many_chinese_characters_fit_a_row() {
        let n = (1..60)
            .take_while(|&n| fits(SMOOTH, &"爱".repeat(n), 2))
            .last()
            .unwrap();
        // FEATURES.md says "about 25".
        assert!((23..=27).contains(&n), "{n}");
    }

    #[test]
    fn the_smooth_font_draws_what_the_pixel_font_cannot() {
        assert_eq!(
            crate::font::cdg_unsupported_chars("Привет"),
            vec!['П', 'р', 'и', 'в', 'е', 'т']
        );
        assert!(unsupported_chars(SMOOTH, "Привет, Ελλάδα, Déjà").is_empty());
        assert!(unsupported_chars(SMOOTH, "愛してる 사랑해 x").is_empty());
        // The classic font hands such lines to the smooth font.
        assert!(unsupported_chars(CdgFont::Classic, "Привет 愛").is_empty());
        assert_eq!(CdgFont::Classic.for_text("Привет"), SMOOTH);
        assert_eq!(CdgFont::Classic.for_text("Hello"), CdgFont::Classic);
        // Nothing draws these (emoji): still reported.
        assert_eq!(unsupported_chars(CdgFont::Classic, "hi 🎤"), vec!['🎤']);
    }
}
