//! A small PDF writer: text in DejaVu Sans (regular and bold, the fonts the
//! app already ships), lines, and gray levels - what the songbook needs,
//! nothing more.
//!
//! Text is written by glyph id (`Identity-H`) with the fonts embedded, so
//! any character DejaVu has prints right (accents, Cyrillic, Greek...); a
//! `ToUnicode` map keeps it searchable and copyable in PDF viewers. Fonts
//! are embedded whole (not subset): ~0.8 MB compressed for both.
//!
//! What DejaVu hasn't got is written with the app's Chinese, Japanese and
//! Korean font. That one is huge, so only the characters used go in, and
//! nothing at all if there are none.

use ab_glyph::{Font as _, FontRef};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use subsetter::GlyphRemapper;

static REGULAR: &[u8] = include_bytes!("../../assets/fonts/dejavu/DejaVuSans.ttf");
static BOLD: &[u8] = include_bytes!("../../assets/fonts/dejavu/DejaVuSans-Bold.ttf");

/// The place of the font for Chinese, Japanese and Korean in `Doc::fonts`.
const CJK: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
}

struct Font {
    data: &'static [u8],
    face: FontRef<'static>,
    name: &'static str,
    /// Glyphs used, with the character each stands for (for `ToUnicode`).
    used: BTreeMap<u16, char>,
    /// Glyph and advance (1000 per em) per character: measuring is most of
    /// the work for a big songbook.
    cache: std::cell::RefCell<std::collections::HashMap<char, (u16, f32)>>,
}

impl Font {
    fn new(data: &'static [u8], name: &'static str) -> Font {
        Font {
            data,
            face: FontRef::try_from_slice(data).expect("bundled font"),
            name,
            used: BTreeMap::new(),
            cache: Default::default(),
        }
    }

    /// Glyph and advance for `c`.
    fn metrics(&self, c: char) -> (u16, f32) {
        if let Some(m) = self.cache.borrow().get(&c) {
            return *m;
        }
        let g = self.glyph(c);
        let m = (g, self.advance(g));
        self.cache.borrow_mut().insert(c, m);
        m
    }

    fn upm(&self) -> f32 {
        self.face.units_per_em().unwrap_or(2048.0)
    }

    fn has(&self, c: char) -> bool {
        self.face.glyph_id(c).0 != 0
    }

    /// The glyph for `c` ('?' if the font hasn't got it).
    fn glyph(&self, c: char) -> u16 {
        match self.face.glyph_id(c).0 {
            0 if c != '?' => self.face.glyph_id('?').0,
            g => g,
        }
    }

    /// Advance in PDF text units (1000 per em).
    fn advance(&self, gid: u16) -> f32 {
        self.face.h_advance_unscaled(ab_glyph::GlyphId(gid)) * 1000.0 / self.upm()
    }
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Pen {
    pub width: f32,
    /// 0 = black, 1 = white.
    pub gray: f32,
    pub dashed: bool,
}

pub struct Doc {
    /// Regular, bold, and [`CJK`].
    fonts: [Font; 3],
    /// The CJK font's glyphs as numbered in the part that's embedded.
    cjk: GlyphRemapper,
    pages: Vec<String>,
    pub width: f32,
    pub height: f32,
    title: String,
}

fn n(v: f32) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

impl Doc {
    /// A document with pages `width` x `height` points (1/72 inch).
    pub fn new(width: f32, height: f32, title: &str) -> Doc {
        Doc {
            fonts: [
                Font::new(REGULAR, "DejaVuSans"),
                Font::new(BOLD, "DejaVuSans-Bold"),
                Font::new(crate::ui_fonts::CJK, "ABYSSL+NotoSansCJKsc-Regular"),
            ],
            cjk: GlyphRemapper::new(),
            pages: Vec::new(),
            width,
            height,
            title: title.to_string(),
        }
    }

    /// Which font has `c`.
    fn font_for(&self, w: Weight, c: char) -> usize {
        // (Nearly always: DejaVu has all of these.)
        if c < '\u{1100}' || self.fonts[w as usize].has(c) || !self.fonts[CJK].has(c) {
            w as usize
        } else {
            CJK
        }
    }

    /// The width of `c`, in 1/1000 of the font size.
    fn advance(&self, w: Weight, c: char) -> f32 {
        self.fonts[self.font_for(w, c)].metrics(c).1
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn new_page(&mut self) {
        self.pages.push(String::new());
    }

    fn page(&mut self) -> &mut String {
        if self.pages.is_empty() {
            self.new_page();
        }
        self.pages.last_mut().expect("a page")
    }

    /// Width of `text` in points.
    pub fn width_of(&self, w: Weight, size: f32, text: &str) -> f32 {
        text.chars().map(|c| self.advance(w, c)).sum::<f32>() * size / 1000.0
    }

    /// `text`, shortened with "…" to fit `max` points.
    pub fn fit(&self, w: Weight, size: f32, text: &str, max: f32) -> String {
        if self.width_of(w, size, text) <= max {
            return text.to_string();
        }
        // The longest start of the text that fits with "…" after it.
        let room = max * 1000.0 / size - self.advance(w, '…');
        let mut used = 0.0;
        let mut end = 0;
        for (i, c) in text.char_indices() {
            used += self.advance(w, c);
            if used > room {
                break;
            }
            end = i + c.len_utf8();
        }
        let start = text[..end].trim_end();
        if start.is_empty() {
            String::new()
        } else {
            format!("{start}…")
        }
    }

    /// Writes `text` with its baseline at `y` points from the *top* of the
    /// page. `gray`: 0 = black, 1 = white.
    pub fn text(&mut self, w: Weight, size: f32, x: f32, y: f32, gray: f32, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut x = x;
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            // As far as one font goes.
            let font = self.font_for(w, first);
            let end = rest
                .char_indices()
                .find(|&(_, c)| self.font_for(w, c) != font)
                .map_or(rest.len(), |(i, _)| i);
            let (run, after) = rest.split_at(end);
            self.run(w, font, size, x, y, gray, run);
            x += self.width_of(w, size, run);
            rest = after;
        }
    }

    /// Writes text that's all in one font.
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, w: Weight, font: usize, size: f32, x: f32, y: f32, gray: f32, text: &str) {
        let f = &mut self.fonts[font];
        let mut hex = String::with_capacity(text.len() * 4);
        for c in text.chars() {
            let mut g = f.metrics(c).0;
            f.used.entry(g).or_insert(c);
            if font == CJK {
                g = self.cjk.remap(g);
            }
            let _ = write!(hex, "{g:04X}");
        }
        // There's no bold CJK font: its characters get an outline instead.
        let bold = font == CJK && w == Weight::Bold;
        let (before, after) = if bold {
            let thick = format!("q {} G {} w [] 0 d 2 Tr ", n(gray), n(size * 0.03));
            (thick, " Q")
        } else {
            (String::new(), "")
        };
        let y = self.height - y;
        let op = format!(
            "{before}{} g BT /F{} {} Tf 1 0 0 1 {} {} Tm <{hex}> Tj ET{after}\n",
            n(gray),
            font + 1,
            n(size),
            n(x),
            n(y)
        );
        self.page().push_str(&op);
    }

    /// A straight line (`y` from the top of the page).
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, pen: Pen) {
        let h = self.height;
        let dash = if pen.dashed { "[3 3] 0 d" } else { "[] 0 d" };
        let op = format!(
            "{} G {} w {dash} {} {} m {} {} l S\n",
            n(pen.gray),
            n(pen.width),
            n(x1),
            n(h - y1),
            n(x2),
            n(h - y2)
        );
        self.page().push_str(&op);
    }

    /// The finished PDF file.
    pub fn finish(mut self) -> Vec<u8> {
        if self.pages.is_empty() {
            self.new_page();
        }
        // The CJK font is the last one: left out if it isn't needed.
        let nfonts = self.fonts.len() - usize::from(self.fonts[CJK].used.is_empty());
        let first_page = 4 + 5 * nfonts;
        let page_ids: Vec<usize> = (0..self.pages.len()).map(|k| first_page + 2 * k).collect();
        let mut objs: Vec<(usize, Vec<u8>)> = Vec::new();
        let kids: Vec<String> = page_ids.iter().map(|id| format!("{id} 0 R")).collect();
        objs.push((1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()));
        objs.push((
            2,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {} >>",
                kids.join(" "),
                page_ids.len()
            )
            .into_bytes(),
        ));
        objs.push((
            3,
            format!(
                "<< /Title {} /Producer {} >>",
                text_string(&self.title),
                text_string("Abyssal CDG Creator")
            )
            .into_bytes(),
        ));
        let mut font_refs = String::new();
        for (i, f) in self.fonts[..nfonts].iter().enumerate() {
            let base = 4 + 5 * i;
            let _ = write!(font_refs, "/F{} {base} 0 R ", i + 1);
            let part = (i == CJK).then_some(&self.cjk);
            objs.extend(font_objects(f, part, base));
        }
        for (k, content) in self.pages.iter().enumerate() {
            let id = page_ids[k];
            objs.push((
                id,
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] \
                     /Resources << /Font << {font_refs}>> >> /Contents {} 0 R >>",
                    n(self.width),
                    n(self.height),
                    id + 1
                )
                .into_bytes(),
            ));
            objs.push((id + 1, stream("", content.as_bytes())));
        }
        objs.sort_by_key(|(id, _)| *id);

        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (id, body) in &objs {
            offsets.push(out.len());
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
        for o in offsets {
            let _ = writeln!(tail, "{o:010} 00000 n ");
        }
        let _ = write!(
            tail,
            "trailer\n<< /Size {} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        );
        out.extend_from_slice(tail.as_bytes());
        out
    }
}

/// A PDF text string (UTF-16BE with a byte order mark, as hex).
fn text_string(s: &str) -> String {
    let mut hex = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(hex, "{u:04X}");
    }
    hex.push('>');
    hex
}

/// A compressed stream object; `extra` goes in its dictionary.
fn stream(extra: &str, data: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    let _ = z.write_all(data);
    let packed = z.finish().unwrap_or_default();
    let mut out = format!(
        "<< /Length {} /Filter /FlateDecode {extra}>>\nstream\n",
        packed.len()
    )
    .into_bytes();
    out.extend_from_slice(&packed);
    out.extend_from_slice(b"\nendstream");
    out
}

/// The five objects of one embedded font, numbered from `base`: the
/// Type0 font, its CID font, descriptor, font file and ToUnicode map.
/// `part`: embed only the glyphs in it, under its numbers.
fn font_objects(f: &Font, part: Option<&GlyphRemapper>, base: usize) -> Vec<(usize, Vec<u8>)> {
    let scale = 1000.0 / f.upm();
    let ascent = f.face.ascent_unscaled() * scale;
    let descent = f.face.descent_unscaled() * scale;
    let mut widths = String::new();
    let mut used = BTreeMap::new();
    for (&g, &c) in &f.used {
        let id = part.and_then(|p| p.get(g)).unwrap_or(g);
        let _ = write!(widths, "{id} [{}] ", n(f.advance(g)));
        used.insert(id, c);
    }
    // (Noto's outlines are PostScript's, DejaVu's are TrueType's.)
    let (kind, map, key) = match part {
        Some(_) => ("CIDFontType0", "", "FontFile3"),
        None => ("CIDFontType2", "/CIDToGIDMap /Identity ", "FontFile2"),
    };
    let type0 = format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H \
         /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>",
        base + 1,
        base + 4,
        name = f.name
    );
    let cid = format!(
        "<< /Type /Font /Subtype /{kind} /BaseFont /{name} \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /FontDescriptor {} 0 R {map}/DW 1000 /W [{widths}] >>",
        base + 2,
        name = f.name
    );
    let desc = format!(
        "<< /Type /FontDescriptor /FontName /{name} /Flags 32 \
         /FontBBox [-1100 {d} 2000 {a}] /ItalicAngle 0 /Ascent {a} /Descent {d} \
         /CapHeight {cap} /StemV 80 /{key} {} 0 R >>",
        base + 3,
        name = f.name,
        a = n(ascent),
        d = n(descent),
        cap = n(ascent * 0.73)
    );
    let file = match part {
        Some(p) => stream("/Subtype /CIDFontType0C ", &cff_part(f.data, p)),
        None => stream(&format!("/Length1 {} ", f.data.len()), f.data),
    };
    vec![
        (base, type0.into_bytes()),
        (base + 1, cid.into_bytes()),
        (base + 2, desc.into_bytes()),
        (base + 3, file),
        (base + 4, stream("", to_unicode(&used).as_bytes())),
    ]
}

/// The outlines of `part`'s glyphs, as PDF wants them: the font's `CFF `
/// table on its own. Empty if that fails, and then viewers show a font of
/// their own.
fn cff_part(font: &[u8], part: &GlyphRemapper) -> Vec<u8> {
    let small = subsetter::subset(font, 0, part).unwrap_or_default();
    let num = |at: usize, len: usize| {
        let b = small.get(at..at + len)?;
        Some(b.iter().fold(0usize, |v, &b| v << 8 | b as usize))
    };
    let table = (0..num(4, 2).unwrap_or(0))
        .map(|i| 12 + 16 * i)
        .find(|&at| small.get(at..at + 4) == Some(b"CFF "));
    let place = table.and_then(|at| Some((num(at + 8, 4)?, num(at + 12, 4)?)));
    place
        .and_then(|(start, len)| small.get(start..start + len))
        .unwrap_or_default()
        .to_vec()
}

fn to_unicode(used: &BTreeMap<u16, char>) -> String {
    let mut s = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let pairs: Vec<(&u16, &char)> = used.iter().collect();
    for chunk in pairs.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for (g, c) in chunk {
            let mut u = String::new();
            for unit in c.encode_utf16(&mut [0u16; 2]) {
                let _ = write!(u, "{unit:04X}");
            }
            let _ = writeln!(s, "<{g:04X}> <{u}>");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use std::io::Read;

    /// Every object the cross-reference table points at really starts there.
    #[test]
    fn the_cross_reference_table_is_right() {
        let mut d = Doc::new(612.0, 792.0, "Test (1)");
        d.text(Weight::Bold, 20.0, 36.0, 60.0, 0.0, "Beyoncé - Déjà Vu");
        d.line(
            36.0,
            70.0,
            300.0,
            70.0,
            Pen {
                width: 0.5,
                gray: 0.5,
                dashed: true,
            },
        );
        d.new_page();
        d.text(Weight::Regular, 9.0, 36.0, 60.0, 0.4, "Ария · Ελλάδα");
        let pdf = d.finish();
        let text = String::from_utf8_lossy(&pdf);
        let startxref: usize = text
            .rsplit("startxref\n")
            .next()
            .and_then(|t| t.lines().next())
            .and_then(|l| l.parse().ok())
            .expect("startxref");
        // Byte offsets: slice the bytes (the text copy differs in length
        // wherever there's binary data).
        let tail = std::str::from_utf8(&pdf[startxref..]).expect("ASCII tail");
        assert!(tail.starts_with("xref\n"));
        let rows: Vec<&str> = tail
            .lines()
            .skip(3)
            .take_while(|l| l.ends_with(" n "))
            .collect();
        assert_eq!(
            rows.len(),
            4 + 5 * 2 + 2 * 2 - 1,
            "catalog, pages, info, 2 fonts, 2 pages"
        );
        for (i, row) in rows.iter().enumerate() {
            let off: usize = row[..10].parse().unwrap();
            let head = format!("{} 0 obj\n", i + 1);
            assert_eq!(
                &pdf[off..off + head.len()],
                head.as_bytes(),
                "object {}",
                i + 1
            );
        }
        assert!(text.contains("/Count 2"));
    }

    #[test]
    fn text_is_written_by_glyph_and_mapped_back_to_unicode() {
        let mut d = Doc::new(612.0, 792.0, "t");
        d.text(Weight::Regular, 9.0, 0.0, 10.0, 0.0, "Aé");
        let a = d.fonts[0].glyph('A');
        let e = d.fonts[0].glyph('é');
        assert!(a != 0 && e != 0);
        assert!(d.pages[0].contains(&format!("<{a:04X}{e:04X}>")));
        let cmap = to_unicode(&d.fonts[0].used);
        assert!(cmap.contains(&format!("<{e:04X}> <00E9>")));
        // A character DejaVu hasn't got prints as '?', not a blank box.
        assert_eq!(d.fonts[0].glyph('漢'), d.fonts[0].glyph('?'));
    }

    #[test]
    fn chinese_japanese_and_korean_are_embedded_as_far_as_used() {
        let plain = |text: &str| {
            let mut d = Doc::new(612.0, 792.0, "t");
            d.text(Weight::Bold, 9.0, 0.0, 10.0, 0.0, text);
            d
        };
        let without = plain("Teresa Teng").finish();
        assert!(!String::from_utf8_lossy(&without).contains("Noto"));
        let mut d = plain("Teresa Teng 鄧麗君 (live)");
        d.text(
            Weight::Regular,
            9.0,
            0.0,
            30.0,
            0.0,
            "月亮代表我的心 / 사랑 / さくら",
        );
        assert_eq!(d.fonts[CJK].used.len(), 15);
        // Three runs, one after the other.
        let runs: Vec<&str> = d.pages[0].lines().take(3).collect();
        assert!(runs[0].contains("/F2 ") && runs[1].contains("/F3 ") && runs[2].contains("/F2 "));
        assert!(runs[1].starts_with("q ") && runs[1].ends_with(" Q"));
        // Characters it knows aren't question marks, and are as wide as tall.
        assert_eq!(d.width_of(Weight::Regular, 10.0, "月亮"), 20.0);
        let part = cff_part(d.fonts[CJK].data, &d.cjk);
        assert!(!part.is_empty() && part.len() < 20_000, "{}", part.len());
        let with = d.finish();
        assert!(with.len() < without.len() + 30_000);
        let text = String::from_utf8_lossy(&with);
        assert!(text.contains("/CIDFontType0C") && text.contains("/FontFile3"));
        if let Ok(to) = std::env::var("ABYSSAL_TEST_PDF") {
            std::fs::write(to, &with).unwrap();
        }
        // Too long: cut to fit, as ever.
        let d = plain("t");
        let fit = d.fit(Weight::Regular, 9.0, "月亮代表我的心", 40.0);
        assert_eq!(fit, "月亮代…");
    }

    #[test]
    fn long_text_is_shortened_to_fit() {
        let d = Doc::new(612.0, 792.0, "t");
        let long = "Bohemian Rhapsody (Live at Wembley Stadium, 13 July 1985)";
        let fit = d.fit(Weight::Regular, 9.0, long, 120.0);
        assert!(fit.ends_with('…') && fit.len() < long.len());
        assert!(d.width_of(Weight::Regular, 9.0, &fit) <= 120.0);
        assert_eq!(d.fit(Weight::Regular, 9.0, "Africa", 120.0), "Africa");
    }

    #[test]
    fn streams_are_compressed_and_say_how_long_they_are() {
        let s = stream("", b"BT ET");
        let text = String::from_utf8_lossy(&s);
        let len: usize = text
            .split("/Length ")
            .nth(1)
            .and_then(|t| t.split(' ').next())
            .and_then(|t| t.parse().ok())
            .unwrap();
        let start = s.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
        let mut out = String::new();
        ZlibDecoder::new(&s[start..start + len])
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "BT ET");
        assert_eq!(&s[start + len..], b"\nendstream");
    }
}
