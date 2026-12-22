//! A lyric font with Chinese, Japanese and Korean added, for the exports
//! that draw their own text (the video, `video.rs`, and the smooth `.cdg`
//! text, `cdg_text.rs`).
//!
//! [`with_cjk`] wraps a font so that a character it has no glyph for, and
//! that has no plain stand-in ([`crate::font::fallback_char`]: curly quotes,
//! accented letters... keep their current treatment), comes from the
//! bundled Noto Sans CJK ([`crate::ui_fonts::CJK`]) instead, sized to the
//! lyric font's capitals: as tall next to them as next to DejaVu Sans's
//! (whose em they match). Matching the em alone made them tiny next to a
//! font with big capitals for its em, like Nosifer. To everything that
//! draws with it, it's one font.
//!
//! Glyph numbers are 16-bit and Noto Sans CJK alone has about 65,000
//! glyphs, so its glyphs can't simply be numbered after the lyric font's.
//! They get numbers as they're asked for instead: a song uses a few
//! hundred characters at most.

use ab_glyph::{v2, Font, FontArc, FontRef, GlyphId, Outline, OutlineCurve, Point, Rect};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// The bundled CJK font, parsed once.
fn cjk() -> &'static FontRef<'static> {
    static CJK: OnceLock<FontRef<'static>> = OnceLock::new();
    CJK.get_or_init(|| {
        FontRef::try_from_slice(crate::ui_fonts::CJK).expect("the bundled CJK font parses")
    })
}

/// `main`, with the bundled CJK font for the characters it lacks.
pub fn with_cjk(main: FontArc) -> FontArc {
    let cjk = cjk();
    // The lyric font's em, or the em its capitals would have in DejaVu.
    let em = match (cap_height(&main), main.units_per_em()) {
        (Some(cap), _) => Some(cap / DEJAVU_CAP),
        (None, em) => em,
    };
    let scale = match (em, cjk.units_per_em()) {
        (Some(m), Some(c)) if c > 0.0 && m > 0.0 => m / c,
        _ => 1.0,
    };
    let first = u16::try_from(main.glyph_count()).unwrap_or(u16::MAX);
    FontArc::new(WithCjk {
        main,
        cjk,
        scale,
        first,
        given: Mutex::new(Given::default()),
    })
}

/// DejaVu Sans's capital height, in ems (1493 of 2048).
const DEJAVU_CAP: f32 = 1493.0 / 2048.0;

/// How tall `font`'s capital H is, in its units.
fn cap_height(font: &FontArc) -> Option<f32> {
    let id = font.glyph_id('H');
    if id.0 == 0 {
        return None;
    }
    let b = font.outline(id)?.bounds;
    let h = (b.max.y - b.min.y).abs();
    (h > 0.0).then_some(h)
}

/// The CJK glyphs handed out so far.
#[derive(Default)]
struct Given {
    by_char: HashMap<char, GlyphId>,
    /// The CJK font's glyph for each number from `first` up.
    cjk_ids: Vec<GlyphId>,
}

struct WithCjk {
    main: FontArc,
    cjk: &'static FontRef<'static>,
    /// The lyric font's units per CJK font unit.
    scale: f32,
    /// The first number given to a CJK glyph.
    first: u16,
    given: Mutex<Given>,
}

impl WithCjk {
    /// The CJK font's glyph behind `id`, if it's one of those.
    fn cjk_glyph(&self, id: GlyphId) -> Option<GlyphId> {
        let k = id.0.checked_sub(self.first)? as usize;
        self.given.lock().ok()?.cjk_ids.get(k).copied()
    }

    fn scaled(&self, p: Point) -> Point {
        ab_glyph::point(p.x * self.scale, p.y * self.scale)
    }
}

impl Font for WithCjk {
    fn units_per_em(&self) -> Option<f32> {
        self.main.units_per_em()
    }
    fn ascent_unscaled(&self) -> f32 {
        self.main.ascent_unscaled()
    }
    fn descent_unscaled(&self) -> f32 {
        self.main.descent_unscaled()
    }
    fn line_gap_unscaled(&self) -> f32 {
        self.main.line_gap_unscaled()
    }
    fn italic_angle(&self) -> f32 {
        self.main.italic_angle()
    }

    fn glyph_id(&self, c: char) -> GlyphId {
        let id = self.main.glyph_id(c);
        if id.0 != 0 || c.is_whitespace() || crate::font::fallback_char(c).is_some() {
            return id;
        }
        let cjk_id = self.cjk.glyph_id(c);
        if cjk_id.0 == 0 {
            return id;
        }
        let Ok(mut given) = self.given.lock() else {
            return id;
        };
        if let Some(&g) = given.by_char.get(&c) {
            return g;
        }
        let Some(n) = (self.first as usize)
            .checked_add(given.cjk_ids.len())
            .and_then(|n| u16::try_from(n).ok())
        else {
            return id; // out of numbers: drawn as missing
        };
        given.cjk_ids.push(cjk_id);
        given.by_char.insert(c, GlyphId(n));
        GlyphId(n)
    }

    fn h_advance_unscaled(&self, id: GlyphId) -> f32 {
        match self.cjk_glyph(id) {
            Some(g) => self.cjk.h_advance_unscaled(g) * self.scale,
            None => self.main.h_advance_unscaled(id),
        }
    }
    fn h_side_bearing_unscaled(&self, id: GlyphId) -> f32 {
        match self.cjk_glyph(id) {
            Some(g) => self.cjk.h_side_bearing_unscaled(g) * self.scale,
            None => self.main.h_side_bearing_unscaled(id),
        }
    }
    fn v_advance_unscaled(&self, id: GlyphId) -> f32 {
        match self.cjk_glyph(id) {
            Some(g) => self.cjk.v_advance_unscaled(g) * self.scale,
            None => self.main.v_advance_unscaled(id),
        }
    }
    fn v_side_bearing_unscaled(&self, id: GlyphId) -> f32 {
        match self.cjk_glyph(id) {
            Some(g) => self.cjk.v_side_bearing_unscaled(g) * self.scale,
            None => self.main.v_side_bearing_unscaled(id),
        }
    }
    fn kern_unscaled(&self, first: GlyphId, second: GlyphId) -> f32 {
        if self.cjk_glyph(first).is_some() || self.cjk_glyph(second).is_some() {
            0.0
        } else {
            self.main.kern_unscaled(first, second)
        }
    }

    fn outline(&self, id: GlyphId) -> Option<Outline> {
        let Some(g) = self.cjk_glyph(id) else {
            return self.main.outline(id);
        };
        let o = self.cjk.outline(g)?;
        let p = |p: Point| self.scaled(p);
        Some(Outline {
            bounds: Rect {
                min: p(o.bounds.min),
                max: p(o.bounds.max),
            },
            curves: o
                .curves
                .into_iter()
                .map(|c| match c {
                    OutlineCurve::Line(a, b) => OutlineCurve::Line(p(a), p(b)),
                    OutlineCurve::Quad(a, b, c) => OutlineCurve::Quad(p(a), p(b), p(c)),
                    OutlineCurve::Cubic(a, b, c, d) => OutlineCurve::Cubic(p(a), p(b), p(c), p(d)),
                })
                .collect(),
        })
    }

    fn glyph_count(&self) -> usize {
        let given = self.given.lock().map(|g| g.cjk_ids.len()).unwrap_or(0);
        self.first as usize + given
    }

    /// The lyric font's own characters (nothing here lists them all).
    fn codepoint_ids(&self) -> ab_glyph::CodepointIdIter<'_> {
        self.main.codepoint_ids()
    }

    fn glyph_raster_image2(&self, id: GlyphId, pixel_size: u16) -> Option<v2::GlyphImage<'_>> {
        match self.cjk_glyph(id) {
            Some(_) => None,
            None => self.main.glyph_raster_image2(id, pixel_size),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_glyph::{PxScale, ScaleFont};

    fn dejavu() -> FontArc {
        FontArc::try_from_slice(crate::video::DEJAVU_BOLD).unwrap()
    }

    #[test]
    fn missing_characters_come_from_the_cjk_font() {
        let plain = dejavu();
        let font = with_cjk(dejavu());
        for c in "月亮代表我的心ひらカタ사랑해".chars() {
            assert_eq!(plain.glyph_id(c).0, 0, "{c}");
            let id = font.glyph_id(c);
            assert_ne!(id.0, 0, "{c}");
            assert!(font.outline(id).is_some(), "{c}");
            // The same number each time.
            assert_eq!(font.glyph_id(c), id);
        }
        // The lyric font's own letters are untouched...
        for c in "Aé?".chars() {
            assert_eq!(font.glyph_id(c), plain.glyph_id(c));
            assert_eq!(
                font.h_advance_unscaled(font.glyph_id(c)),
                plain.h_advance_unscaled(plain.glyph_id(c))
            );
        }
        // ...and so is the size of a line of them.
        assert_eq!(font.ascent_unscaled(), plain.ascent_unscaled());
    }

    #[test]
    fn a_cjk_character_is_about_an_em_wide_and_sits_on_the_line() {
        let font = with_cjk(dejavu());
        let sf = font.as_scaled(PxScale::from(40.0));
        let id = font.glyph_id('月');
        // Ideographs are one em wide: 40 px at this size.
        let em = 40.0 * font.units_per_em().unwrap() / font.height_unscaled();
        assert!((sf.h_advance(id) - em).abs() < 1.0, "{}", sf.h_advance(id));
        let o = font
            .outline_glyph(
                id.with_scale_and_position(PxScale::from(40.0), ab_glyph::point(0.0, 30.0)),
            )
            .unwrap();
        let b = o.px_bounds();
        // Drawn from above the baseline (y = 30) to just below it.
        assert!(
            b.min.y < 30.0 - em * 0.6 && b.max.y <= 30.0 + em * 0.2,
            "{b:?}"
        );
        assert!(b.width() > em * 0.6, "{b:?}");
    }

    #[test]
    fn they_stand_as_tall_next_to_any_font_s_capitals() {
        let nosifer = FontArc::try_from_slice(include_bytes!(
            "../assets/fonts/nosifer/Nosifer-Regular.ttf"
        ))
        .unwrap();
        for main in [dejavu(), nosifer] {
            let font = with_cjk(main);
            let tall = |c: char| {
                let b = font.outline(font.glyph_id(c)).unwrap().bounds;
                (b.max.y - b.min.y).abs()
            };
            let ratio = tall('国') / tall('H');
            assert!((1.1..1.4).contains(&ratio), "{ratio}");
        }
    }

    #[test]
    fn characters_with_a_plain_stand_in_keep_it() {
        // Nosifer has no curly quotes: they're still drawn as straight
        // ones in Nosifer, not in another font.
        let nosifer = FontArc::try_from_slice(include_bytes!(
            "../assets/fonts/nosifer/Nosifer-Regular.ttf"
        ))
        .unwrap();
        let font = with_cjk(nosifer.clone());
        assert_eq!(font.glyph_id('\u{201C}'), nosifer.glyph_id('\u{201C}'));
    }
}
