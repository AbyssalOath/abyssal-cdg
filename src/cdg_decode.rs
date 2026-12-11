//! A small CD+Graphics *decoder*, for the live preview's ".cdg" mode: it
//! plays back the exact bytes `export::render_cdg_with_settings` would
//! write to the `.cdg` file, so what you see is what a karaoke player will
//! show - the 300x216 canvas, 16-color palette, 2x/1x text sizing and any
//! clipping - rather than the video-style preview's approximation.
//!
//! It's also Host mode's CD+G player, so it handles every instruction of
//! the format, not just the ones this app's encoder writes:
//! - memory preset, border preset, tile block (normal and XOR), load color
//!   table low/high;
//! - scroll preset / scroll copy: the whole screen moves 6 pixels sideways
//!   or 12 up/down (preset fills the uncovered strip with a color, copy
//!   wraps around), plus the fine offsets (0-5 across, 0-11 down) discs use
//!   to scroll smoothly between those steps - e.g. a title card rolling up
//!   (Pink Floyd "Time", Scandal "Goodbye To You": +1 offset per frame,
//!   then a 12-pixel scroll and the offset back to 0);
//! - define transparent color: remembered, but the picture stays opaque -
//!   it only matters when overlaying live video, which nothing here does.
//!
//! The border (outer 6 columns, 12 rows) is shown as one solid color, the
//! last border or memory preset's, as the format intends: discs that
//! scroll draw the next strip there before scrolling it in, and that work
//! in progress isn't meant to be seen (a player that shows the border's
//! memory shows half-drawn title cards along the edges). Files that don't
//! scroll hardly ever draw there - 1-7 stray tiles in 36 of 398 sampled.
//!
//! Ripped discs carry damaged packets (in a sample of 1,000 real files,
//! ~40 instruction numbers that don't exist turned up): unknown
//! instructions are ignored, every field is masked to its valid bits, and
//! nothing a packet says can index outside the screen - garbage in never
//! panics.
//!
//! [`CdgPlayback`] keeps a decoder snapshot every [`CHECKPOINT_PACKETS`]
//! packets, so jumping to any time (seeking, scrubbing backwards) decodes
//! at most a few seconds of packets instead of the whole song.

use crate::cdg::{PACKETS_PER_SEC, PACKET_SIZE};

pub const WIDTH: usize = 300;
pub const HEIGHT: usize = 216;

const CMD_CDG: u8 = 0x09;
const INST_MEMORY_PRESET: u8 = 1;
const INST_BORDER_PRESET: u8 = 2;
const INST_TILE_BLOCK: u8 = 6;
const INST_SCROLL_PRESET: u8 = 20;
const INST_SCROLL_COPY: u8 = 24;
const INST_DEFINE_TRANSPARENT: u8 = 28;
const INST_TILE_BLOCK_XOR: u8 = 38;
const INST_LOAD_CLUT_LOW: u8 = 30;
const INST_LOAD_CLUT_HIGH: u8 = 31;

/// Decoder snapshot spacing: 5 seconds of packets. A snapshot is ~65KB, so
/// a 4-minute song keeps ~3MB of them.
const CHECKPOINT_PACKETS: usize = 1500;

/// The border: the outer 6 columns and 12 rows each side. Only the middle
/// 288 x 192 is moved by the fine scroll offsets.
const BORDER_X: usize = 6;
const BORDER_Y: usize = 12;

/// The CDG screen state: one palette index per pixel plus the 16-entry
/// palette (as 8-bit RGB, expanded from CDG's 4-bit channels).
#[derive(Clone)]
pub struct CdgDecoder {
    pixels: Vec<u8>,
    palette: [[u8; 3]; 16],
    /// Fine scroll: the picture shows memory from this many pixels right
    /// of / below where it's drawn (0-5, 0-11).
    h_offset: usize,
    v_offset: usize,
    /// The color a video overlay would show through (not used for the
    /// picture itself).
    transparent: Option<u8>,
    /// The border's color (from the last border or memory preset).
    border: u8,
}

impl Default for CdgDecoder {
    fn default() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT],
            palette: [[0; 3]; 16],
            h_offset: 0,
            v_offset: 0,
            transparent: None,
            border: 0,
        }
    }
}

impl CdgDecoder {
    /// Applies one 24-byte packet. Non-CDG and unknown packets are no-ops.
    pub fn apply(&mut self, packet: &[u8]) {
        if packet.len() < PACKET_SIZE || packet[0] & 0x3F != CMD_CDG {
            return;
        }
        let data = &packet[4..20];
        match packet[1] & 0x3F {
            INST_MEMORY_PRESET => {
                self.border = data[0] & 0x0F;
                self.pixels.fill(self.border);
            }
            INST_BORDER_PRESET => {
                let c = data[0] & 0x0F;
                self.border = c;
                for y in 0..HEIGHT {
                    for x in 0..WIDTH {
                        if !(6..WIDTH - 6).contains(&x) || !(12..HEIGHT - 12).contains(&y) {
                            self.pixels[y * WIDTH + x] = c;
                        }
                    }
                }
            }
            inst @ (INST_TILE_BLOCK | INST_TILE_BLOCK_XOR) => {
                let color0 = data[0] & 0x0F;
                let color1 = data[1] & 0x0F;
                let row = (data[2] & 0x1F) as usize;
                let col = (data[3] & 0x3F) as usize;
                let (x0, y0) = (col * 6, row * 12);
                if x0 + 6 > WIDTH || y0 + 12 > HEIGHT {
                    return;
                }
                for (r, bits) in data[4..16].iter().enumerate() {
                    for c in 0..6 {
                        let on = bits & (0x20 >> c) != 0;
                        let color = if on { color1 } else { color0 };
                        let px = &mut self.pixels[(y0 + r) * WIDTH + x0 + c];
                        if inst == INST_TILE_BLOCK_XOR {
                            *px ^= color;
                        } else {
                            *px = color;
                        }
                    }
                }
            }
            inst @ (INST_LOAD_CLUT_LOW | INST_LOAD_CLUT_HIGH) => {
                let base = if inst == INST_LOAD_CLUT_HIGH { 8 } else { 0 };
                for i in 0..8 {
                    let b1 = data[i * 2] & 0x3F;
                    let b2 = data[i * 2 + 1] & 0x3F;
                    let r = (b1 >> 2) & 0x0F;
                    let g = ((b1 & 0x03) << 2) | ((b2 >> 4) & 0x03);
                    let b = b2 & 0x0F;
                    self.palette[base + i] = [r * 17, g * 17, b * 17];
                }
            }
            inst @ (INST_SCROLL_PRESET | INST_SCROLL_COPY) => {
                self.scroll(data, inst == INST_SCROLL_COPY);
            }
            INST_DEFINE_TRANSPARENT => self.transparent = Some(data[0] & 0x0F),
            _ => {}
        }
    }

    /// Scroll preset / copy. Data: fill color, then horizontal and vertical
    /// scroll bytes, each `00cc oooo`: `cc` 1 = right / down, 2 = left /
    /// up (6 or 12 pixels), `oooo` the new fine offset.
    fn scroll(&mut self, data: &[u8], copy: bool) {
        let fill = data[0] & 0x0F;
        let (h, v) = (data[1] & 0x3F, data[2] & 0x3F);
        let dx: isize = match (h & 0x30) >> 4 {
            1 => 6,
            2 => -6,
            _ => 0,
        };
        let dy: isize = match (v & 0x30) >> 4 {
            1 => 12,
            2 => -12,
            _ => 0,
        };
        // The masks allow 0-7 / 0-15; only 0-5 / 0-11 mean anything.
        self.h_offset = ((h & 0x07) as usize).min(BORDER_X - 1);
        self.v_offset = ((v & 0x0F) as usize).min(BORDER_Y - 1);
        if dx == 0 && dy == 0 {
            return;
        }
        // Row by row: each new row is an old one (or the fill color),
        // shifted sideways with the uncovered part filled or wrapped.
        let old = std::mem::replace(&mut self.pixels, vec![fill; WIDTH * HEIGHT]);
        let d = dx.unsigned_abs();
        for y in 0..HEIGHT {
            let sy = y as isize - dy;
            let sy = if (0..HEIGHT as isize).contains(&sy) {
                sy as usize
            } else if copy {
                sy.rem_euclid(HEIGHT as isize) as usize
            } else {
                continue; // stays the fill color
            };
            let src = &old[sy * WIDTH..(sy + 1) * WIDTH];
            let dst = &mut self.pixels[y * WIDTH..(y + 1) * WIDTH];
            if dx >= 0 {
                dst[d..].copy_from_slice(&src[..WIDTH - d]);
                if copy {
                    dst[..d].copy_from_slice(&src[WIDTH - d..]);
                }
            } else {
                dst[..WIDTH - d].copy_from_slice(&src[d..]);
                if copy {
                    dst[WIDTH - d..].copy_from_slice(&src[..d]);
                }
            }
        }
    }

    /// The palette index shown at (x, y): the border's solid color, the
    /// middle shifted by the fine scroll offsets (reading into the border's
    /// memory, wrapping around the screen).
    fn shown(&self, x: usize, y: usize) -> u8 {
        let inside =
            (BORDER_X..WIDTH - BORDER_X).contains(&x) && (BORDER_Y..HEIGHT - BORDER_Y).contains(&y);
        if !inside {
            return self.border;
        }
        let (sx, sy) = ((x + self.h_offset) % WIDTH, (y + self.v_offset) % HEIGHT);
        self.pixels[sy * WIDTH + sx]
    }

    /// The current screen as RGBA8, row-major, `WIDTH * HEIGHT * 4` bytes.
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(WIDTH * HEIGHT * 4);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let [r, g, b] = self.palette[self.shown(x, y) as usize & 0x0F];
                out.extend_from_slice(&[r, g, b, 255]);
            }
        }
        out
    }

    #[cfg(test)]
    fn pixel(&self, x: usize, y: usize) -> u8 {
        self.pixels[y * WIDTH + x]
    }
}

/// A rendered `.cdg` stream plus checkpoints, for showing the screen at
/// any playback time.
pub struct CdgPlayback {
    bytes: Vec<u8>,
    /// `checkpoints[k]` = decoder state after `k * CHECKPOINT_PACKETS` packets.
    checkpoints: Vec<CdgDecoder>,
    decoder: CdgDecoder,
    /// Packets applied to `decoder` so far.
    pos: usize,
}

impl CdgPlayback {
    /// Decodes `bytes` once end to end to build the checkpoints - meant to
    /// run on a background thread along with rendering the bytes.
    pub fn new(bytes: Vec<u8>) -> Self {
        let mut decoder = CdgDecoder::default();
        let mut checkpoints = vec![decoder.clone()];
        for (i, packet) in bytes.as_chunks::<PACKET_SIZE>().0.iter().enumerate() {
            decoder.apply(packet);
            if (i + 1) % CHECKPOINT_PACKETS == 0 {
                checkpoints.push(decoder.clone());
            }
        }
        Self {
            bytes,
            decoder: checkpoints[0].clone(),
            checkpoints,
            pos: 0,
        }
    }

    fn packet_count(&self) -> usize {
        self.bytes.len() / PACKET_SIZE
    }

    /// Advances (or rewinds, via the nearest checkpoint) to the screen as
    /// it is at `t` seconds - every packet *before* `t * 300` applied, the
    /// same moment a player would be showing. Returns the packet position,
    /// which callers can compare to skip re-uploading an unchanged frame.
    pub fn seek(&mut self, t: f64) -> usize {
        let target = ((t.max(0.0) * PACKETS_PER_SEC) as usize).min(self.packet_count());
        if target < self.pos || target - self.pos > CHECKPOINT_PACKETS {
            let k = (target / CHECKPOINT_PACKETS).min(self.checkpoints.len() - 1);
            self.decoder = self.checkpoints[k].clone();
            self.pos = k * CHECKPOINT_PACKETS;
        }
        for packet in self.bytes[self.pos * PACKET_SIZE..target * PACKET_SIZE]
            .as_chunks::<PACKET_SIZE>()
            .0
        {
            self.decoder.apply(packet);
        }
        self.pos = target;
        self.pos
    }

    pub fn rgba(&self) -> Vec<u8> {
        self.decoder.rgba()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdg::{CdgColor, CdgWriter, SAFE_COL_OFFSET, SAFE_ROW_OFFSET};

    #[test]
    fn decodes_palette_preset_and_tiles_written_by_our_encoder() {
        let mut w = CdgWriter::new();
        let mut low = [CdgColor::new(0, 0, 0); 8];
        low[1] = CdgColor::new(15, 8, 3);
        w.load_color_table(&low, false);
        w.memory_preset(0);
        let mut tile = [0u8; 12];
        tile[0] = 0b10_0000; // leftmost pixel of the top row
        w.tile_block(0, 0, 0, 1, &tile);
        let mut d = CdgDecoder::default();
        for p in w.into_bytes().as_chunks::<PACKET_SIZE>().0 {
            d.apply(p);
        }
        assert_eq!(d.palette[1], [255, 136, 51]);
        let (x, y) = (SAFE_COL_OFFSET as usize * 6, SAFE_ROW_OFFSET as usize * 12);
        assert_eq!(d.pixel(x, y), 1);
        assert_eq!(d.pixel(x + 1, y), 0);
        assert_eq!(d.pixel(x, y + 1), 0);
    }

    #[test]
    fn a_real_export_shows_lyrics_only_once_their_line_is_up() {
        use crate::export::{render_cdg, Palette};
        use crate::lyrics::{Singer, TimedLine};
        let lines = vec![TimedLine::new(
            "Hello world".to_string(),
            8.0,
            12.0,
            Singer::Default,
        )];
        let bytes = render_cdg(&lines, 15.0, &Palette::default(), None, None);
        let mut pb = CdgPlayback::new(bytes);
        let lit = |pb: &mut CdgPlayback, t: f64| {
            pb.seek(t);
            let bg = pb.decoder.pixel(WIDTH / 2, 2);
            pb.decoder.pixels.iter().filter(|&&p| p != bg).count()
        };
        assert_eq!(lit(&mut pb, 0.5), 0, "nothing drawn before the line");
        assert!(lit(&mut pb, 9.0) > 50, "line text drawn while it's sung");
    }

    #[test]
    fn syllable_marks_are_never_drawn_and_syllables_wipe_separately() {
        use crate::export::{render_cdg, Palette};
        use crate::lyrics::{LyricLine, TimedLine};
        let render = |text: &str, overrides: Vec<Option<f64>>| {
            let mut l = LyricLine::new(text);
            l.word_overrides = overrides;
            l.sing_end_override = Some(11.5);
            let tl = TimedLine::from_line(&l, 8.0, 12.0);
            CdgPlayback::new(render_cdg(&[tl], 15.0, &Palette::default(), None, None))
        };
        let mut marked = render("beau|ti|ful", vec![Some(8.0), Some(9.5), Some(10.5)]);
        let mut plain = render("beautiful", vec![Some(8.0)]);
        let frame = |pb: &mut CdgPlayback, t: f64| {
            pb.seek(t);
            pb.rgba()
        };
        // Fully sung, both look identical - the `|` marks are never drawn.
        assert!(
            frame(&mut marked, 12.5) == frame(&mut plain, 12.5),
            "a syllable mark was drawn"
        );
        // In between, the syllabified one wipes "beau", then "ti", then
        // "ful" in their own windows.
        let lit = |pb: &mut CdgPlayback, t: f64, full: &[u8]| {
            frame(pb, t)
                .chunks(4)
                .zip(full.chunks(4))
                .filter(|(a, b)| a == b)
                .count()
        };
        let full = frame(&mut plain, 12.5);
        let (a, b, c) = (
            lit(&mut marked, 9.3, &full),
            lit(&mut marked, 10.3, &full),
            lit(&mut marked, 11.6, &full),
        );
        assert!(a < b && b < c && c == full.len() / 4, "{a} {b} {c}");
        // The plain word wipes across its whole 8.0-11.5 window instead of
        // lighting all at once.
        let (p1, p2, p3) = (
            lit(&mut plain, 9.0, &full),
            lit(&mut plain, 10.0, &full),
            lit(&mut plain, 11.0, &full),
        );
        assert!(p1 < p2 && p2 < p3 && p3 < full.len() / 4, "{p1} {p2} {p3}");
    }

    /// Regression for lines landing ~0.65s late: each line must be fully
    /// drawn by its start time, and its first word start lighting within
    /// 0.2s. The first word (a second long) then wipes across - its last
    /// tile column lights ~0.94s in - and nothing changes after that until
    /// the second word at 1.0s; drawing that ran late would still be
    /// changing the screen in that gap.
    #[test]
    fn lines_are_drawn_by_their_start_and_first_word_lights_promptly() {
        use crate::export::{render_cdg, Palette};
        use crate::lyrics::{LyricLine, TimedLine};
        let mk = |text: &str, s: f64, e: f64, ov: Vec<Option<f64>>| {
            let mut l = LyricLine::new(text);
            l.word_overrides = ov;
            l.sing_end_override = Some(e);
            TimedLine::from_line(&l, s, e)
        };
        let cases: Vec<(&str, Vec<TimedLine>, Option<&str>, f64)> = vec![
            (
                "after an intro countdown",
                vec![mk("beautiful day", 8.0, 11.0, vec![Some(8.0), Some(9.0)])],
                None,
                8.0,
            ),
            (
                "first line under the title card",
                vec![mk("beautiful day", 2.5, 5.0, vec![Some(2.5), Some(3.5)])],
                Some("My Song Title"),
                2.5,
            ),
            (
                "back-to-back lines",
                vec![
                    mk(
                        "first line here ok",
                        1.0,
                        4.0,
                        vec![Some(1.0), Some(2.0), Some(3.0), Some(3.7)],
                    ),
                    mk(
                        "second line now",
                        4.0,
                        7.0,
                        vec![Some(4.0), Some(5.0), Some(6.0)],
                    ),
                ],
                None,
                4.0,
            ),
        ];
        for (name, lines, title, start) in cases {
            let mut pb =
                CdgPlayback::new(render_cdg(&lines, 12.0, &Palette::default(), title, None));
            let mut frame = |t: f64| {
                pb.seek(t);
                pb.rgba()
            };
            let diff =
                |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
            let before = frame(start - 0.6);
            let at_start = frame(start - 0.001);
            let first_word_lit = frame(start + 0.2);
            let mid_wipe = frame(start + 0.6);
            let wipe_done = frame(start + 0.96);
            let just_before_second = frame(start + 0.995);
            assert!(
                diff(&before, &at_start) > 300,
                "{name}: line not drawn by its start"
            );
            assert!(
                diff(&at_start, &first_word_lit) > 0,
                "{name}: first word didn't light"
            );
            assert!(
                diff(&first_word_lit, &mid_wipe) > 0,
                "{name}: first word lit all at once instead of wiping"
            );
            assert_eq!(
                diff(&wipe_done, &just_before_second),
                0,
                "{name}: screen still changing after the first word - drawing ran late"
            );
        }
    }

    #[test]
    fn cdg_outro_card_clears_the_lyrics_and_draws_its_text() {
        use crate::export::{render_cdg_with_settings, Outro, Palette};
        use crate::lyrics::{LyricLine, TimedLine, TimingSettings};
        let mut l = LyricLine::new("Last line of the song");
        l.sing_end_override = Some(4.0);
        let tl = TimedLine::from_line(&l, 1.0, 5.0);
        let render = |outro: Option<&Outro>| {
            CdgPlayback::new(render_cdg_with_settings(
                std::slice::from_ref(&tl),
                &[],
                12.0,
                &Palette::default(),
                Some("Song"),
                Some("Band"),
                &TimingSettings::default(),
                outro,
                crate::export::CdgLayout::Classic,
                crate::export::CdgFont::Classic,
            ))
        };
        let outro = Outro {
            start: 5.5,
            end: 12.0,
            lines: vec!["Thanks!".into()],
            show_title: true,
        };
        let mut with = render(Some(&outro));
        let mut without = render(None);
        let frame = |pb: &mut CdgPlayback, t: f64| {
            pb.seek(t);
            pb.rgba()
        };
        // Identical until the card is due.
        assert!(frame(&mut with, 5.4) == frame(&mut without, 5.4));
        // Then a different screen: the sung line is gone, the card is drawn.
        let card = frame(&mut with, 7.0);
        assert!(card != frame(&mut without, 7.0));
        let bg = card[..4].to_vec();
        assert!(card.chunks(4).filter(|p| *p != bg.as_slice()).count() > 300);
    }

    #[test]
    fn border_preset_only_touches_the_border() {
        let mut w = CdgWriter::new();
        w.memory_preset(2);
        w.border_preset(5);
        let mut d = CdgDecoder::default();
        for p in w.into_bytes().as_chunks::<PACKET_SIZE>().0 {
            d.apply(p);
        }
        assert_eq!(d.pixel(0, 0), 5);
        assert_eq!(d.pixel(WIDTH - 1, HEIGHT - 1), 5);
        assert_eq!(d.pixel(WIDTH / 2, HEIGHT / 2), 2);
    }

    #[test]
    fn seeking_backwards_and_forwards_matches_a_straight_decode() {
        // Two tile writes far apart in time, with checkpoints in between.
        let mut w = CdgWriter::new();
        w.memory_preset(0);
        w.tile_block(0, 0, 0, 3, &[0x3F; 12]);
        w.pad_until(12.0);
        w.tile_block(0, 0, 0, 7, &[0x3F; 12]);
        w.pad_until(20.0);
        let bytes = w.into_bytes();
        let mut pb = CdgPlayback::new(bytes);
        let (x, y) = (SAFE_COL_OFFSET as usize * 6, SAFE_ROW_OFFSET as usize * 12);
        let at = |pb: &mut CdgPlayback, t: f64| {
            pb.seek(t);
            pb.decoder.pixel(x, y)
        };
        assert_eq!(at(&mut pb, 15.0), 7);
        assert_eq!(at(&mut pb, 5.0), 3); // rewind via checkpoint
        assert_eq!(at(&mut pb, 11.99), 3);
        assert_eq!(at(&mut pb, 12.01), 7);
        assert_eq!(at(&mut pb, 0.0), 0); // nothing applied yet at t=0
        assert_eq!(at(&mut pb, 999.0), 7); // past the end clamps
    }

    /// A raw CD+G packet: instruction + up to 16 data bytes.
    fn pkt(inst: u8, data: &[u8]) -> [u8; PACKET_SIZE] {
        let mut p = [0u8; PACKET_SIZE];
        p[0] = CMD_CDG;
        p[1] = inst;
        p[4..4 + data.len()].copy_from_slice(data);
        p
    }

    /// A solid tile of `color` at block (row, col).
    fn tile(row: u8, col: u8, color: u8) -> [u8; PACKET_SIZE] {
        let mut d = [0u8; 16];
        d[1] = color;
        d[2] = row;
        d[3] = col;
        d[4..16].fill(0x3F);
        pkt(INST_TILE_BLOCK, &d)
    }

    #[test]
    fn scroll_copy_wraps_around_every_way() {
        let mut d = CdgDecoder::default();
        d.apply(&tile(0, 0, 5));
        // Left 6: the tile goes off the left edge and comes back on the right.
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0x20, 0]));
        assert_eq!(d.pixel(WIDTH - 6, 0), 5);
        assert_eq!(d.pixel(WIDTH - 1, 11), 5);
        assert_eq!(d.pixel(0, 0), 0);
        // Right 6: back where it was.
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0x10, 0]));
        assert_eq!(d.pixel(0, 0), 5);
        assert_eq!(d.pixel(WIDTH - 6, 0), 0);
        // Up 12: off the top, back in at the bottom; down 12 undoes it.
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0, 0x20]));
        assert_eq!(d.pixel(0, HEIGHT - 12), 5);
        assert_eq!(d.pixel(0, 0), 0);
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0, 0x10]));
        assert_eq!(d.pixel(5, 11), 5);
        assert_eq!(
            d.pixels.iter().filter(|&&p| p == 5).count(),
            6 * 12,
            "nothing lost"
        );
    }

    #[test]
    fn scroll_preset_fills_what_it_uncovers() {
        let mut d = CdgDecoder::default();
        d.apply(&tile(0, 0, 5));
        // Right 6 and down 12 at once, filling with color 3.
        d.apply(&pkt(INST_SCROLL_PRESET, &[3, 0x10, 0x10]));
        assert_eq!(d.pixel(6, 12), 5, "the tile moved right and down");
        assert_eq!(d.pixel(11, 23), 5);
        for (x, y) in [(0, 0), (5, 100), (200, 11), (0, 215)] {
            assert_eq!(d.pixel(x, y), 3, "uncovered at ({x}, {y})");
        }
        assert_eq!(d.pixel(100, 100), 0, "the rest just moved");
        assert_eq!(d.pixels.iter().filter(|&&p| p == 5).count(), 6 * 12);
    }

    #[test]
    fn fine_offsets_move_the_middle_but_not_the_border() {
        let mut d = CdgDecoder::default();
        d.apply(&pkt(INST_BORDER_PRESET, &[9]));
        d.apply(&tile(1, 1, 7)); // x 6..12, y 12..24: the middle's corner
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0x02, 0x03])); // offsets only
        assert_eq!(d.pixel(6, 12), 7, "memory doesn't move");
        // Shown from 2 right / 3 below: the tile appears 2 left / 3 up,
        // cut off by the border.
        assert_eq!(d.shown(6, 12), 7);
        assert_eq!(d.shown(9, 20), 7);
        assert_eq!(d.shown(10, 20), 0, "x 12 is past the tile");
        assert_eq!(d.shown(6, 21), 0, "y 24 is past the tile");
        assert_eq!(d.shown(0, 0), 9, "the border stays put");
        assert_eq!(d.shown(WIDTH - 1, HEIGHT - 1), 9);
        // Out-of-range offsets are capped (the masks allow 7 and 15).
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0x07, 0x0F]));
        assert_eq!((d.h_offset, d.v_offset), (5, 11));
        // And the picture uses them.
        let rgba = d.rgba();
        assert_eq!(rgba.len(), WIDTH * HEIGHT * 4);
    }

    #[test]
    fn a_smooth_roll_up_is_seamless() {
        // How real discs roll a title card up: offset 1..11, then a 12-pixel
        // scroll with the offset back at 0. Each step must show the picture
        // exactly one row further up - no jump at the scroll.
        let mut d = CdgDecoder::default();
        for row in 0..18u8 {
            for col in 0..50u8 {
                d.apply(&tile(row, col, (row * 3 + col) % 16));
            }
        }
        let rows = |d: &CdgDecoder| -> Vec<Vec<u8>> {
            (BORDER_Y..HEIGHT - BORDER_Y)
                .map(|y| {
                    (BORDER_X..WIDTH - BORDER_X)
                        .map(|x| d.shown(x, y))
                        .collect()
                })
                .collect()
        };
        let mut before = rows(&d);
        for step in 1..=24u8 {
            let off = step % 12;
            let v = if off == 0 { 0x20 } else { off };
            d.apply(&pkt(INST_SCROLL_COPY, &[0, 0, v]));
            let now = rows(&d);
            assert_eq!(now[..now.len() - 1], before[1..], "step {step}");
            before = now;
        }
    }

    #[test]
    fn transparent_color_is_remembered_and_changes_nothing_shown() {
        let mut d = CdgDecoder::default();
        d.apply(&tile(2, 2, 4));
        let shown = d.rgba();
        d.apply(&pkt(INST_DEFINE_TRANSPARENT, &[0x34]));
        assert_eq!(d.transparent, Some(4));
        assert_eq!(d.rgba(), shown);
    }

    /// Damaged rips: random packets (most claiming to be CD+G, so they
    /// reach every instruction with garbage data), odd file lengths, and
    /// seeks anywhere. Nothing may panic, and seeking must still land on
    /// exactly what playing straight through shows.
    #[test]
    fn garbage_never_panics_and_seeking_still_matches() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let packets = CHECKPOINT_PACKETS * 3 + 777;
        let mut bytes = Vec::with_capacity(packets * PACKET_SIZE + 13);
        for _ in 0..packets {
            let mut p = [0u8; PACKET_SIZE];
            for b in p.iter_mut() {
                *b = rnd() as u8;
            }
            if rnd() % 4 != 0 {
                p[0] = (p[0] & 0xC0) | CMD_CDG; // high bits are other subcode channels
                                                // Lean on the instructions that do something.
                let insts = [1, 2, 6, 20, 24, 28, 30, 31, 38];
                p[1] = (p[1] & 0xC0) | insts[rnd() as usize % insts.len()];
            }
            bytes.extend_from_slice(&p);
        }
        bytes.extend_from_slice(&[9, 6, 0, 0, 1, 2, 3]); // a cut-off last packet
        let mut straight = CdgDecoder::default();
        let mut pb = CdgPlayback::new(bytes.clone());
        let end = packets as f64 / PACKETS_PER_SEC;
        for &t in &[
            end * 0.9,
            0.5,
            end * 0.4,
            end + 100.0,
            -3.0,
            f64::NAN,
            end * 0.75,
        ] {
            pb.seek(t);
        }
        // Every so often: seek there from far away and compare.
        for (i, packet) in bytes.as_chunks::<PACKET_SIZE>().0.iter().enumerate() {
            straight.apply(packet);
            if (i + 1) % 1111 == 0 {
                let t = (i + 1) as f64 / PACKETS_PER_SEC;
                pb.seek(end); // far away first
                pb.seek(t);
                assert_eq!(pb.rgba(), straight.rgba(), "at packet {}", i + 1);
            }
        }
        // Short files: empty, and less than one packet.
        for len in [0, 5, PACKET_SIZE - 1] {
            let mut pb = CdgPlayback::new(bytes[..len].to_vec());
            pb.seek(1.0);
            assert_eq!(pb.rgba().len(), WIDTH * HEIGHT * 4);
        }
    }

    #[test]
    fn the_border_shows_its_color_not_whatever_was_drawn_there() {
        let mut d = CdgDecoder::default();
        d.apply(&pkt(INST_MEMORY_PRESET, &[2]));
        d.apply(&tile(0, 10, 5)); // into the top border (a scrolling disc's next strip)
        d.apply(&tile(5, 0, 5)); // and the left one
        assert_eq!(d.pixel(60, 0), 5, "it's in memory");
        assert_eq!(d.shown(60, 0), 2, "but the border shows the preset color");
        assert_eq!(d.shown(0, 70), 2);
        d.apply(&pkt(INST_BORDER_PRESET, &[7]));
        assert_eq!(d.shown(60, 0), 7);
        assert_eq!(d.shown(60, 100), 2, "the middle is untouched");
        d.apply(&tile(0, 10, 5)); // the border preset painted over it: again
                                  // Scrolling up 6 rows brings the top strip into view... from the
                                  // bottom of the screen: copy-scrolled up 12 it wraps to rows 204+,
                                  // and the fine offset shows it as the middle's last rows.
        d.apply(&pkt(INST_SCROLL_COPY, &[0, 0, 0x20 | 6]));
        assert_eq!(d.shown(60, HEIGHT - BORDER_Y - 1), 5);
    }
}
