//! Renders an actual video file (MP4, H.264 + AAC) of the karaoke display,
//! at a real modern resolution with anti-aliased text - the "looks like a
//! KaraFun/karadeo.com video" export, as opposed to the legacy `.cdg`
//! format (which is hard-capped at 300x216 pixels; see `export.rs`).
//!
//! Unlike the CDG path (which only has room for a "current line" + a dim
//! one-line preview), video has plenty of room, so this shows a whole
//! group of consecutive lines at once - like a real karaoke video's verse
//! block - with already-sung lines fully colored, the active line
//! smoothly wiping left-to-right through its own words, and upcoming
//! lines dim. Lines are grouped into blocks of up to 5 at the same
//! "musical break" points used for the countdown indicator, so a block
//! always corresponds to one uninterrupted run of singing.
//!
//! Approach: render each frame as a raw RGB24 pixel buffer using `ab_glyph`
//! for text (embedded DejaVu Sans / DejaVu Sans Bold - see `assets/`,
//! bundled under the permissive Bitstream Vera license), then pipe frames
//! into an `ffmpeg` subprocess via stdin, muxed with the loaded audio file.
//! `ffmpeg` itself is bundled with the app rather than required on the
//! system PATH - see `ffmpeg_path.rs` for how it's located (and why the
//! H.264 encoder it uses, openh264, is resolved separately).

#[cfg(test)]
use crate::lyrics::MAX_BLOCK_LINES;
use crate::lyrics::{
    active_backing_line, backing_display_windows, backing_line_alpha, countdown_window,
    current_line_wipe_fraction, effective_singer_label, group_into_blocks, hide_upcoming_lines,
    intro_countdown_window, normalize_text, reveal_fade_alpha, rolling_preview_lines,
    singer_legend, slot_fade_alpha, sung_line_fade_alpha, Singer, TimedLine, TimingSettings,
};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;

static DEJAVU_REGULAR: &[u8] = include_bytes!("../assets/fonts/dejavu/DejaVuSans.ttf");
pub(crate) static DEJAVU_BOLD: &[u8] = include_bytes!("../assets/fonts/dejavu/DejaVuSans-Bold.ttf");

/// Shown under the title card (see `render_frame`) unless the user turns it
/// off - see [`crate::project::ProjectFile::show_credit`]. Never forced: the
/// toggle defaults on, but every project can opt out of it entirely.
pub(crate) const CREDIT_TEXT: &str =
    "Created with Abyssal CDG Creator - github.com/AbyssalOath/abyssal-cdg";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Resolution {
    Hd720,
    Hd1080,
    Uhd4k,
}

impl Resolution {
    /// Landscape (16:9) frame size - see [`VideoStyle::frame_size`] for
    /// the orientation-aware one actually rendered.
    pub fn dimensions(self) -> (u32, u32) {
        match self {
            Resolution::Hd720 => (1280, 720),
            Resolution::Hd1080 => (1920, 1080),
            Resolution::Uhd4k => (3840, 2160),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Resolution::Hd720 => "720p",
            Resolution::Hd1080 => "1080p",
            Resolution::Uhd4k => "4K",
        }
    }
}

/// Frame shape of the video export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Orientation {
    /// 16:9 - YouTube, TVs, karaoke screens.
    #[default]
    Landscape,
    /// 9:16 - YouTube Shorts, TikTok, Instagram Reels.
    Portrait,
}

/// Lyric size limits for [`VideoStyle::lyric_size_pct`].
pub const MIN_LYRIC_SIZE_PCT: u32 = 60;
pub const MAX_LYRIC_SIZE_PCT: u32 = 160;

/// Video-export look options beyond colors/background, saved with the
/// project. [`VideoStyle::default`] reproduces the video exactly as it
/// rendered before these options existed.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VideoStyle {
    pub orientation: Orientation,
    /// Lyric text size as a percentage of the normal size (lyric lines and
    /// the backing lane - not the title card).
    pub lyric_size_pct: u32,
    /// A dark outline around all text, for legibility over busy
    /// image/video backgrounds.
    pub outline: bool,
    /// A soft dark drop shadow under all text.
    pub shadow: bool,
    /// Fade the audio out over this many seconds at the end of the video
    /// (0 = no fade).
    pub fade_out_secs: f32,
}

impl Default for VideoStyle {
    fn default() -> Self {
        Self {
            orientation: Orientation::Landscape,
            lyric_size_pct: 100,
            outline: false,
            shadow: false,
            fade_out_secs: 0.0,
        }
    }
}

impl VideoStyle {
    /// The frame size actually rendered: `resolution`'s 16:9 size, swapped
    /// to 9:16 for [`Orientation::Portrait`].
    pub fn frame_size(&self, resolution: Resolution) -> (u32, u32) {
        let (w, h) = resolution.dimensions();
        match self.orientation {
            Orientation::Landscape => (w, h),
            Orientation::Portrait => (h, w),
        }
    }

    /// [`Self::lyric_size_pct`] as a multiplier, clamped to the allowed range.
    pub fn lyric_scale(&self) -> f32 {
        self.lyric_size_pct
            .clamp(MIN_LYRIC_SIZE_PCT, MAX_LYRIC_SIZE_PCT) as f32
            / 100.0
    }
}

/// Which video codec `render_video` encodes the exported `.mp4` with.
/// AV1 (via SVT-AV1 - see `scripts/build-ffmpeg.sh`) is the default: a
/// real quality-targeted (CRF) encoder, dramatically smaller files than
/// H.264 at the same visual quality for this app's own content (mostly-
/// static lyric text over a still/slow-moving background - measured
/// against real-world karaoke videos other tools produce, H.264 needed
/// several hundred MB for the same song AV1 covers in a few tens of MB).
/// H.264 (via openh264 - see `ffmpeg_path.rs`) is kept selectable for
/// compatibility: older devices/software that can't play AV1 yet, or a
/// downstream tool (a video editor, an older TV/set-top box) that expects
/// H.264 - at the cost of a much larger file for the same quality, which
/// the UI discloses right next to the option (see `main.rs`'s export
/// dialog), not silently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VideoCodec {
    #[default]
    Av1,
    H264,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::Av1 => "AV1 (smaller files)",
            VideoCodec::H264 => "H.264 (larger files, most compatible)",
        }
    }
}

/// A user-picked image or video shown behind the lyrics in the video export
/// (and the live preview) instead of a flat `palette.background` fill -
/// album art, a music video, etc. Never applies to the legacy `.cdg`
/// export, which is hard-capped at a 300x216, 16-color tile display with no
/// room for arbitrary imagery.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Background {
    /// A still image, scaled/cropped to fill the frame and held for the
    /// whole song.
    Image(std::path::PathBuf),
    /// A video, scaled/cropped to fill the frame and decoded frame-by-frame
    /// in step with the export; repeated if it's shorter than the song
    /// (each repeat skips the clip's fade-in, see [`fade_in_end`]).
    Video(std::path::PathBuf),
}

impl Background {
    pub fn path(&self) -> &Path {
        match self {
            Self::Image(p) | Self::Video(p) => p,
        }
    }

    /// Guesses which kind of background a file is from its extension -
    /// used by the "choose a background" file dialog, which accepts both
    /// kinds through one filter. `None` for an extension that's neither a
    /// still image nor a video format the export pipeline (`image` crate /
    /// `ffmpeg`) can actually read.
    pub fn from_path(path: std::path::PathBuf) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "tif" | "tiff" => {
                Some(Self::Image(path))
            }
            "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" => Some(Self::Video(path)),
            _ => None,
        }
    }
}

/// How a background image/video that doesn't already match the frame's
/// aspect ratio gets fit into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BackgroundFit {
    /// Scales up to completely fill the frame, cropping off whatever
    /// overflows (centered) - never distorts the image/video, but can crop
    /// off part of it. The default, and how most video editors handle a
    /// background clip that doesn't match the canvas.
    #[default]
    Cover,
    /// Scales down to fit entirely within the frame, padding the leftover
    /// space (letterboxed/pillarboxed, centered) with the palette's
    /// background color - nothing is ever cropped, at the cost of visible
    /// bars when the aspect ratios don't match.
    Contain,
}

impl BackgroundFit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cover => "Cover (fills the frame, may crop edges)",
            Self::Contain => "Contain (shows all of it, may add bars)",
        }
    }
}

/// Full 8-bit-per-channel color - video isn't limited to CDG's 4-bit
/// palette, so colors you pick in the UI are used at full fidelity here.
#[derive(Clone, Copy, Debug)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb8 {
    pub fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    fn lerp(self, other: Rgb8, t: f32) -> Rgb8 {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Rgb8::new(
            mix(self.r, other.r),
            mix(self.g, other.g),
            mix(self.b, other.b),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VideoPalette {
    pub background: Rgb8,
    /// Color for a line whose singer hasn't been manually set - defaults to
    /// the same look as `male_unsung`/`male_highlight`, but independently
    /// adjustable (e.g. to match a background image/video's palette).
    pub default_unsung: Rgb8,
    pub default_highlight: Rgb8,
    pub male_unsung: Rgb8,
    pub male_highlight: Rgb8,
    pub female_unsung: Rgb8,
    pub female_highlight: Rgb8,
    pub duet_unsung: Rgb8,
    pub duet_highlight: Rgb8,
    pub preview: Rgb8,
    pub title: Rgb8,
    pub artist: Rgb8,
    pub screaming_unsung: Rgb8,
    pub screaming_highlight: Rgb8,
    pub backing_unsung: Rgb8,
    pub backing_highlight: Rgb8,
}

impl VideoPalette {
    pub fn singer_colors(&self, s: Singer) -> (Rgb8, Rgb8) {
        match s {
            Singer::Default => (self.default_unsung, self.default_highlight),
            Singer::Male => (self.male_unsung, self.male_highlight),
            Singer::Female => (self.female_unsung, self.female_highlight),
            Singer::Duet => (self.duet_unsung, self.duet_highlight),
            Singer::Screaming => (self.screaming_unsung, self.screaming_highlight),
            Singer::Backing => (self.backing_unsung, self.backing_highlight),
        }
    }
}

/// A simple RGB24 frame buffer, row-major, top-to-bottom.
struct Canvas {
    w: usize,
    h: usize,
    buf: Vec<u8>,
    /// Text effects/sizing from [`VideoStyle`] - read by the text drawing
    /// functions so they don't each need extra parameters.
    style: VideoStyle,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            buf: vec![0u8; w * h * 3],
            style: VideoStyle::default(),
        }
    }

    /// The size unit all text and spacing scale from: the frame's *short*
    /// side - the height for 16:9 (so landscape output is unchanged), the
    /// width for 9:16, where scaling from the height would make every lyric
    /// line far too wide for the narrow frame.
    fn unit(&self) -> f32 {
        self.w.min(self.h) as f32
    }

    /// A lyric size (`fraction` of [`Self::unit`]) with the user's lyric
    /// size setting applied.
    fn lyric_px(&self, fraction: f32) -> f32 {
        self.unit() * fraction * self.style.lyric_scale()
    }

    fn fill(&mut self, color: Rgb8) {
        for px in self.buf.chunks_mut(3) {
            px[0] = color.r;
            px[1] = color.g;
            px[2] = color.b;
        }
    }

    /// Overwrites the whole canvas with an already-sized RGB24 buffer (row-
    /// major, top-to-bottom, exactly `w * h * 3` bytes) - used to drop a
    /// decoded background image/video frame in before drawing lyrics on top
    /// of it. Silently no-ops on a size mismatch (e.g. a background video's
    /// decoder came up short on its very last frame) rather than panicking
    /// mid-export; the canvas just keeps whatever was already in it.
    fn set_from_rgb24(&mut self, data: &[u8]) {
        if data.len() == self.buf.len() {
            self.buf.copy_from_slice(data);
        }
    }

    /// Blends a flat color across the *entire* canvas at `alpha` - used to
    /// dim an image/video background enough that lyric text drawn on top of
    /// it (via [`Canvas::blend_pixel`]) stays legible instead of fighting
    /// with busy/bright footage.
    fn dim(&mut self, color: Rgb8, alpha: f32) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        for px in self.buf.chunks_mut(3) {
            px[0] = (px[0] as f32 * (1.0 - a) + color.r as f32 * a).round() as u8;
            px[1] = (px[1] as f32 * (1.0 - a) + color.g as f32 * a).round() as u8;
            px[2] = (px[2] as f32 * (1.0 - a) + color.b as f32 * a).round() as u8;
        }
    }

    fn blend_pixel(&mut self, x: i32, y: i32, color: Rgb8, alpha: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let idx = (y as usize * self.w + x as usize) * 3;
        let a = alpha.clamp(0.0, 1.0);
        self.buf[idx] = (self.buf[idx] as f32 * (1.0 - a) + color.r as f32 * a).round() as u8;
        self.buf[idx + 1] =
            (self.buf[idx + 1] as f32 * (1.0 - a) + color.g as f32 * a).round() as u8;
        self.buf[idx + 2] =
            (self.buf[idx + 2] as f32 * (1.0 - a) + color.b as f32 * a).round() as u8;
    }
}

/// Draw a filled circle. Centers are rounded (not truncated) so dots that
/// land on a fractional pixel don't drift slightly off-center.
fn draw_filled_circle(canvas: &mut Canvas, cx: f32, cy: f32, radius: f32, color: Rgb8) {
    let cx_i = cx.round() as i32;
    let cy_i = cy.round() as i32;
    let r = radius.ceil() as i32;
    for dy in -r..=r {
        for dx in -r..=r {
            if (dx * dx + dy * dy) as f32 <= radius * radius {
                canvas.blend_pixel(cx_i + dx, cy_i + dy, color, 1.0);
            }
        }
    }
}

/// `font`'s glyph for `ch`, or - if the font has none (decorative fonts
/// like the bundled Nosifer/Creepster often lack curly quotes, long dashes
/// or accented letters) - its glyph for [`crate::font::fallback_char`]'s
/// plain stand-in, so the character still shows instead of vanishing.
/// Measuring and drawing both go through this, so widths stay consistent.
fn glyph_for(font: &FontArc, ch: char) -> ab_glyph::GlyphId {
    let gid = font.glyph_id(ch);
    if gid.0 != 0 || ch.is_whitespace() {
        return gid;
    }
    crate::font::fallback_char(ch)
        .map(|c| font.glyph_id(c))
        .filter(|g| g.0 != 0)
        .unwrap_or(gid)
}

fn measure_width(font: &FontArc, scale: PxScale, text: &str) -> f32 {
    let scaled = font.as_scaled(scale);
    text.chars()
        .map(|c| scaled.h_advance(glyph_for(font, c)))
        .sum()
}

/// Draws `text` centered at `center_x`, with one color per character
/// (`colors[i]` for the i-th char of `text`; if there are fewer colors
/// than characters, the last one is reused). Shrinks the font uniformly if
/// the line would be wider than `max_width` - the "adjust font size if it
/// starts clipping" behavior. `opacity` (0.0-1.0) multiplies into every
/// glyph pixel's own anti-aliasing coverage before blending - 1.0 for the
/// normal fully-opaque case, used at less than that for the fade in/out
/// transitions in `render_frame` (see [`crate::lyrics::sung_line_fade_alpha`]/
/// [`crate::lyrics::reveal_fade_alpha`]).
#[allow(clippy::too_many_arguments)]
fn draw_text_line_chars(
    canvas: &mut Canvas,
    font: &FontArc,
    scale_px: f32,
    center_x: f32,
    baseline_y: f32,
    text: &str,
    colors: &[Rgb8],
    max_width: f32,
    opacity: f32,
) {
    if text.is_empty() || opacity <= 0.0 {
        return;
    }
    let mut scale_px = scale_px;
    let mut scale = PxScale::from(scale_px);
    let total_w = measure_width(font, scale, text);
    if total_w > max_width && total_w > 0.0 {
        scale_px *= max_width / total_w;
        scale = PxScale::from(scale_px);
    }
    let final_w = measure_width(font, scale, text);

    let fallback = colors.last().copied().unwrap_or(Rgb8::new(255, 255, 255));
    let left_x = center_x - final_w / 2.0;
    draw_text_effects(canvas, font, scale, left_x, baseline_y, text, opacity);
    for_each_glyph_pixel(
        font,
        scale,
        left_x,
        baseline_y,
        text,
        |i, px, py, coverage| {
            let color = colors.get(i).copied().unwrap_or(fallback);
            canvas.blend_pixel(px, py, color, coverage * opacity);
        },
    );
}

/// Calls `f(char_index, x, y, coverage)` for every anti-aliased pixel of
/// `text` laid out from `left_x` on `baseline_y` - the one place glyphs are
/// positioned/rasterized, shared by the fill and effects passes so they
/// always line up.
fn for_each_glyph_pixel(
    font: &FontArc,
    scale: PxScale,
    left_x: f32,
    baseline_y: f32,
    text: &str,
    mut f: impl FnMut(usize, i32, i32, f32),
) {
    let scaled = font.as_scaled(scale);
    let mut x = left_x;
    for (i, ch) in text.chars().enumerate() {
        let gid = glyph_for(font, ch);
        let advance = scaled.h_advance(gid);
        if !ch.is_whitespace() {
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(x, baseline_y));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    f(
                        i,
                        bounds.min.x as i32 + gx as i32,
                        bounds.min.y as i32 + gy as i32,
                        coverage,
                    );
                });
            }
        }
        x += advance;
    }
}

/// Offsets (unit circle) the outline is stamped at - 16 directions so even
/// a thick 4K outline has no gaps on diagonals.
const OUTLINE_DIRECTIONS: usize = 16;

/// Draws the [`VideoStyle`] text effects - drop shadow, then outline - for a
/// whole line *before* its fill, so one letter's outline never paints over
/// a neighboring letter. Both are near-black, sized from the font size so
/// they look the same at 720p and 4K. No-op when both are off.
fn draw_text_effects(
    canvas: &mut Canvas,
    font: &FontArc,
    scale: PxScale,
    left_x: f32,
    baseline_y: f32,
    text: &str,
    opacity: f32,
) {
    let (outline, shadow) = (canvas.style.outline, canvas.style.shadow);
    if !outline && !shadow {
        return;
    }
    let dark = Rgb8::new(0, 0, 0);
    let stamp = |dx: i32, dy: i32, alpha: f32, canvas: &mut Canvas| {
        for_each_glyph_pixel(
            font,
            scale,
            left_x,
            baseline_y,
            text,
            |_, px, py, coverage| {
                canvas.blend_pixel(px + dx, py + dy, dark, coverage * alpha * opacity);
            },
        );
    };
    if shadow {
        let d = (scale.y * 0.06).round().max(1.0) as i32;
        stamp(d, d, 0.55, canvas);
    }
    if outline {
        let r = (scale.y * 0.05).max(1.0);
        for k in 0..OUTLINE_DIRECTIONS {
            let a = k as f32 / OUTLINE_DIRECTIONS as f32 * std::f32::consts::TAU;
            stamp(
                (a.cos() * r).round() as i32,
                (a.sin() * r).round() as i32,
                0.9,
                canvas,
            );
        }
    }
}

/// Draws `text` with a continuous left-to-right color wipe: pixels left of
/// the wipe boundary (`wipe_fraction` of the way across the line's own
/// rendered width) are `highlight`, pixels right of it are `unsung`, with a
/// few pixels of soft blending right at the boundary. Unlike coloring whole
/// characters at a time, this moves smoothly through every letter - including
/// mid-letter - as `wipe_fraction` increases, which is what actually reads
/// as "the color moving through the word" rather than words/letters
/// snapping to a new color.
#[allow(clippy::too_many_arguments)]
fn draw_text_line_wipe(
    canvas: &mut Canvas,
    font: &FontArc,
    scale_px: f32,
    center_x: f32,
    baseline_y: f32,
    text: &str,
    unsung: Rgb8,
    highlight: Rgb8,
    wipe_fraction: f32,
    max_width: f32,
) {
    if text.is_empty() {
        return;
    }
    let mut scale_px = scale_px;
    let mut scale = PxScale::from(scale_px);
    let total_w = measure_width(font, scale, text);
    if total_w > max_width && total_w > 0.0 {
        scale_px *= max_width / total_w;
        scale = PxScale::from(scale_px);
    }
    let final_w = measure_width(font, scale, text);

    let left_x = center_x - final_w / 2.0;
    let wipe_x = left_x + final_w * wipe_fraction.clamp(0.0, 1.0);
    // A few pixels of soft edge so the boundary doesn't look aliased -
    // scales gently with font size so it looks proportionate at 4K too.
    let blend_half_width = (scale_px * 0.035).max(1.5);

    draw_text_effects(canvas, font, scale, left_x, baseline_y, text, 1.0);
    for_each_glyph_pixel(
        font,
        scale,
        left_x,
        baseline_y,
        text,
        |_, px, py, coverage| {
            let dx = px as f32 - wipe_x;
            let blend_t = (dx / blend_half_width * 0.5 + 0.5).clamp(0.0, 1.0);
            let color = highlight.lerp(unsung, blend_t);
            canvas.blend_pixel(px, py, color, coverage);
        },
    );
}

/// Builds the singer-legend's display text (e.g. "Male   Female") plus a
/// per-character color to pass to [`draw_text_line_chars`] - each singer's
/// label is colored with that singer's own *unsung* (upcoming) color, not
/// their highlight color: the legend appears on the intro screen, before
/// any line has actually been sung, so the highlight color (only ever seen
/// once a line is already being sung) isn't what the viewer is about to
/// see - showing it here would defeat the legend's own purpose of "here's
/// the color to watch for."
fn legend_text_and_colors(
    palette: &VideoPalette,
    singers: &[(Singer, Option<String>)],
) -> (String, Vec<Rgb8>) {
    let mut text = String::new();
    let mut colors = Vec::new();
    for (i, (singer, custom_name)) in singers.iter().enumerate() {
        if i > 0 {
            text.push_str("   ");
            colors.extend([palette.preview; 3]);
        }
        let (unsung, _) = palette.singer_colors(*singer);
        let label = effective_singer_label(*singer, custom_name);
        text.push_str(label);
        colors.extend(std::iter::repeat_n(unsung, label.chars().count()));
    }
    (text, colors)
}

/// Convenience wrapper for a whole line in a single uniform color. See
/// [`draw_text_line_chars`] for what `opacity` does.
#[allow(clippy::too_many_arguments)]
fn draw_text_line_uniform(
    canvas: &mut Canvas,
    font: &FontArc,
    scale_px: f32,
    center_x: f32,
    baseline_y: f32,
    text: &str,
    color: Rgb8,
    max_width: f32,
    opacity: f32,
) {
    let colors = vec![color; text.chars().count().max(1)];
    draw_text_line_chars(
        canvas, font, scale_px, center_x, baseline_y, text, &colors, max_width, opacity,
    );
}

/// Number of countdown dots lit (0..=4) for a countdown window that runs
/// from `cd_start` to `cd_end`, at time `t`. Dot `k` (0-indexed) lights up
/// at the *start* of its quarter of the window and stays lit through to
/// `cd_end`, so all 4 are lit for the entire final quarter rather than dot
/// 4 only appearing for a single instant right as the next line begins.
fn countdown_lit_count(cd_start: f64, cd_end: f64, t: f64) -> usize {
    let frac = ((t - cd_start) / (cd_end - cd_start).max(0.001)).clamp(0.0, 1.0);
    ((frac * 4.0).floor() as i64 + 1).clamp(0, 4) as usize
}

fn draw_countdown_dots(
    canvas: &mut Canvas,
    w: f32,
    h: f32,
    lit: usize,
    lit_color: Rgb8,
    dim_color: Rgb8,
) {
    // Near the top, not the bottom - so it doesn't collide with the
    // upcoming line(s) now shown (see `render_frame`'s own `hide_upcoming`
    // logic) starting from the same moment the countdown itself begins,
    // for the singer to read ahead during the countdown rather than only
    // right as the words become live.
    let cy = h * 0.12;
    let radius = canvas.unit() * 0.012;
    let spacing = canvas.unit() * 0.05;
    for i in 0..4 {
        let cx = w / 2.0 + (i as f32 - 1.5) * spacing;
        let color = if i < lit { lit_color } else { dim_color };
        draw_filled_circle(canvas, cx, cy, radius, color);
    }
}

/// Draws `block`'s lines all in their own unsung/dim color, no wipe or
/// highlight - a preview of a block that hasn't started being sung yet.
/// Used for the very first block (before the intro countdown reaches it)
/// and, mid-song, for the block a countdown is counting down to when it's
/// a *different* block than the one that just finished singing - which is
/// the common case: a real gap almost always falls at a verse/chorus
/// boundary, so the line being counted into usually isn't part of the same
/// on-screen block at all (see `render_frame`'s own two call sites - a gap
/// *within* one block is handled separately, by simply not hiding that
/// block's own later slots once the countdown starts). `opacity` fades the
/// whole block in - see [`draw_text_line_chars`].
#[allow(clippy::too_many_arguments)]
fn draw_upcoming_block_preview(
    canvas: &mut Canvas,
    regular: &FontArc,
    timed_lines: &[TimedLine],
    block: &[usize],
    palette: &VideoPalette,
    w: f32,
    h: f32,
    max_width: f32,
    opacity: f32,
) {
    let line_height = canvas.lyric_px(0.11);
    let font_size = canvas.lyric_px(0.055);
    let total_height = block.len() as f32 * line_height;
    let start_y = h * 0.5 - total_height / 2.0 + line_height * 0.5;
    for (slot, &idx) in block.iter().enumerate() {
        let line = &timed_lines[idx];
        let text = normalize_text(&line.text);
        let y = start_y + slot as f32 * line_height;
        let (unsung, _) = palette.singer_colors(line.singer);
        draw_text_line_uniform(
            canvas,
            regular,
            font_size,
            w / 2.0,
            y,
            &text,
            unsung,
            max_width,
            opacity,
        );
    }
}

/// Vertical position (as a fraction of frame height) of the backing-track
/// lane's text baseline - below where even a full 5-line block reaches
/// (see `render_frame`'s block layout), so the two never collide. Shared
/// with the live preview in `main.rs`.
pub const BACKING_LANE_Y: f32 = 0.9;
/// Backing-track text size, as a fraction of frame height - a bit smaller
/// than a main line's (0.055) so it reads as the secondary voice.
pub const BACKING_LANE_FONT: f32 = 0.045;

/// Draws whichever backing-track line currently holds the backing lane
/// (see [`crate::lyrics::backing_display_windows`]), if any: its unsung
/// color while it's coming up, a word-wipe while it's sung, then its
/// highlight color fading out.
#[allow(clippy::too_many_arguments)]
fn draw_backing_lane(
    canvas: &mut Canvas,
    font: &FontArc,
    backing_track: &[TimedLine],
    palette: &VideoPalette,
    w: f32,
    h: f32,
    max_width: f32,
    t: f64,
) {
    let windows = backing_display_windows(backing_track);
    let Some(k) = active_backing_line(&windows, t) else {
        return;
    };
    let line = &backing_track[k];
    let text = normalize_text(&line.text);
    let (unsung, highlight) = palette.singer_colors(line.singer);
    let size = canvas.lyric_px(BACKING_LANE_FONT);
    let y = h * BACKING_LANE_Y;
    if t >= line.start && t < line.sing_end {
        let wipe = current_line_wipe_fraction(line, t);
        draw_text_line_wipe(
            canvas,
            font,
            size,
            w / 2.0,
            y,
            &text,
            unsung,
            highlight,
            wipe,
            max_width,
        );
    } else {
        let color = if t >= line.sing_end {
            highlight
        } else {
            unsung
        };
        let alpha = backing_line_alpha(line, windows[k], t);
        draw_text_line_uniform(
            canvas,
            font,
            size,
            w / 2.0,
            y,
            &text,
            color,
            max_width,
            alpha,
        );
    }
}

/// How long the outro card takes to fade in.
const OUTRO_FADE_SECS: f64 = 0.6;

/// The video outro card: its text lines (the first larger, bold), then -
/// if it includes them - the title and "by artist", stacked and centered
/// vertically, fading in over [`OUTRO_FADE_SECS`]. Sizes match the title
/// card's (see `render_frame`), from the frame's short side.
#[allow(clippy::too_many_arguments)]
fn draw_outro(
    canvas: &mut Canvas,
    regular: &FontArc,
    bold: &FontArc,
    outro: &crate::export::Outro,
    palette: &VideoPalette,
    title: Option<&str>,
    artist: Option<&str>,
    max_width: f32,
    t: f64,
) {
    let opacity = ((t - outro.start) / OUTRO_FADE_SECS).clamp(0.0, 1.0) as f32;
    let unit = canvas.unit();
    // (text, font, size, color)
    let mut items: Vec<(String, &FontArc, f32, Rgb8)> = Vec::new();
    for (k, line) in outro.lines.iter().enumerate() {
        if k == 0 {
            items.push((line.clone(), bold, unit * 0.08, palette.title));
        } else {
            items.push((line.clone(), regular, unit * 0.05, palette.title));
        }
    }
    if outro.show_title {
        if let Some(ti) = title {
            items.push((ti.to_string(), bold, unit * 0.06, palette.title));
        }
        if let Some(a) = artist {
            items.push((format!("by {a}"), regular, unit * 0.045, palette.artist));
        }
    }
    let gap = unit * 0.035;
    let total: f32 = items.iter().map(|(_, _, size, _)| size * 1.25).sum::<f32>()
        + gap * items.len().saturating_sub(1) as f32;
    let mut y = canvas.h as f32 * 0.5 - total / 2.0;
    let cx = canvas.w as f32 / 2.0;
    for (text, font, size, color) in &items {
        let line_h = size * 1.25;
        // Baseline sits ~80% of the way down each line's box.
        draw_text_line_uniform(
            canvas,
            font,
            *size,
            cx,
            y + line_h * 0.8,
            text,
            *color,
            max_width,
            opacity,
        );
        y += line_h + gap;
    }
}

/// Draws one frame's lyrics/title-card/countdown content onto `canvas`.
/// Does *not* touch the background - the caller fills `canvas` first,
/// either with `palette.background` (the plain solid-color look) or a
/// decoded image/video background frame (optionally dimmed), so this
/// function's `blend_pixel`-based text drawing composites correctly over
/// either one. See [`render_video`].
#[allow(clippy::too_many_arguments)]
fn render_frame(
    canvas: &mut Canvas,
    regular: &FontArc,
    bold: &FontArc,
    timed_lines: &[TimedLine],
    backing_track: &[TimedLine],
    blocks: &[Vec<usize>],
    palette: &VideoPalette,
    title: Option<&str>,
    artist: Option<&str>,
    card_end: f64,
    t: f64,
    timing_settings: &TimingSettings,
    show_credit: bool,
    outro: Option<&crate::export::Outro>,
) {
    let w = canvas.w as f32;
    let h = canvas.h as f32;
    let max_width = w * 0.92;

    // The backing track has its own fixed lane near the bottom of the
    // frame, independent of everything below (which has several early
    // returns) - a backing line can overlap any main line, a countdown, or
    // nothing at all, so it's drawn first, on its own schedule.
    draw_backing_lane(canvas, regular, backing_track, palette, w, h, max_width, t);

    // The outro card takes over the whole frame once the last line is done
    // (see `export::outro_window`).
    if let Some(outro) = outro {
        if t >= outro.start {
            draw_outro(
                canvas, regular, bold, outro, palette, title, artist, max_width, t,
            );
            return;
        }
    }

    let legend_singers = singer_legend(timed_lines, backing_track);
    let has_title_card = title.is_some() || artist.is_some() || !legend_singers.is_empty();
    if has_title_card && t < card_end {
        if let Some(ti) = title {
            draw_text_line_uniform(
                canvas,
                bold,
                canvas.unit() * 0.10,
                w / 2.0,
                h * 0.42,
                ti,
                palette.title,
                max_width,
                1.0,
            );
        }
        if let Some(a) = artist {
            let by = format!("by {a}");
            draw_text_line_uniform(
                canvas,
                regular,
                canvas.unit() * 0.05,
                w / 2.0,
                h * 0.52,
                &by,
                palette.artist,
                max_width,
                1.0,
            );
        }
        if !legend_singers.is_empty() {
            let (text, colors) = legend_text_and_colors(palette, &legend_singers);
            draw_text_line_chars(
                canvas,
                regular,
                canvas.unit() * 0.04,
                w / 2.0,
                h * 0.62,
                &text,
                &colors,
                max_width,
                1.0,
            );
        }
        if show_credit {
            draw_text_line_uniform(
                canvas,
                regular,
                canvas.unit() * 0.028,
                w / 2.0,
                h * 0.85,
                CREDIT_TEXT,
                palette.preview,
                max_width,
                1.0,
            );
        }
        // The intro countdown can start while the card is still up (see
        // `lyrics::intro_countdown_window`) - its dots sit near the top,
        // clear of the card's text. The first block's reveal waits for
        // the card to go, below.
        if let Some(first) = timed_lines.first().filter(|f| t < f.start) {
            if let Some((cd_start, cd_end)) = intro_countdown_window(first, timing_settings) {
                if t >= cd_start {
                    let (_, highlight) = palette.singer_colors(first.singer);
                    let lit = countdown_lit_count(cd_start, cd_end, t);
                    draw_countdown_dots(canvas, w, h, lit, highlight, palette.preview);
                }
            }
        }
        return;
    }

    // Before the first line starts (and after any title card): the same
    // "get ready" countdown used for mid-song breaks, instead of just
    // sitting on a blank screen.
    if let Some(first) = timed_lines.first() {
        if t < first.start {
            if let Some((cd_start, cd_end)) = intro_countdown_window(first, timing_settings) {
                if t >= cd_start {
                    let (_, highlight) = palette.singer_colors(first.singer);
                    let lit = countdown_lit_count(cd_start, cd_end, t);
                    draw_countdown_dots(canvas, w, h, lit, highlight, palette.preview);

                    // Reveal the first block's lines too, same idea as the
                    // mid-song countdown's reveal below - just for the
                    // very start of the song, which has no "current line"
                    // yet to hang a block off of.
                    let block = blocks
                        .iter()
                        .find(|b| b.contains(&0))
                        .cloned()
                        .unwrap_or_else(|| vec![0]);
                    draw_upcoming_block_preview(
                        canvas,
                        regular,
                        timed_lines,
                        &block,
                        palette,
                        w,
                        h,
                        max_width,
                        // Fades in from when it first appears: the
                        // countdown's start, or the card's end if the
                        // countdown began under the card.
                        reveal_fade_alpha(
                            if has_title_card {
                                cd_start.max(card_end)
                            } else {
                                cd_start
                            },
                            t,
                        ),
                    );
                }
            }
            return;
        }
    }

    let Some(current_idx) = timed_lines.iter().position(|l| t >= l.start && t < l.end) else {
        return;
    };
    let block = blocks
        .iter()
        .find(|b| b.contains(&current_idx))
        .cloned()
        .unwrap_or_else(|| vec![current_idx]);
    let slot_in_block = block.iter().position(|&i| i == current_idx).unwrap_or(0);

    // Once the current line is done being sung and there's a real musical
    // break before the next one (long enough to warrant the countdown
    // indicator below), hide the not-yet-started lines in this block
    // instead of leaving them sitting on screen the whole time - the screen
    // should read as "done, waiting", then, once the countdown itself
    // starts, both the dots *and* the upcoming line(s) appear together
    // (`hide_upcoming_lines` alone would keep them hidden for the whole
    // break, dots included - the `!cd_window.is_some_and(...)` below is
    // what makes them reappear exactly when the countdown does, not only
    // once the next line actually starts singing) so the singer can read
    // ahead during the countdown rather than only right as the words go
    // live. During a long enough break, the already-sung lines get
    // cleared too (after lingering for a bit) instead of sitting there
    // for the whole break.
    let next_countdown_mode = timed_lines
        .get(current_idx + 1)
        .map(|n| n.countdown_mode)
        .unwrap_or_default();
    let cd_window = countdown_window(
        &timed_lines[current_idx],
        next_countdown_mode,
        timing_settings,
    );

    // A real gap almost always falls at a verse/chorus boundary, so the
    // line the countdown is counting into usually starts a *different*
    // on-screen block than `current_idx`'s own - meaning there's nothing
    // in `block` (below) for the ordinary per-slot loop to reveal (by the
    // time the countdown is actually running, `blank_sung` below is
    // already guaranteed true, so that loop would draw nothing at all
    // either way). Preview the *next* block directly in that case, the
    // same way the intro countdown previews the very first one, instead of
    // rendering an empty leftover block under a countdown that's counting
    // into lines the viewer can't see anywhere on screen.
    let has_next_line = current_idx + 1 < timed_lines.len();
    if let Some((cd_start, cd_end)) = cd_window {
        if has_next_line && t >= cd_start {
            let next_idx = current_idx + 1;
            if !block.contains(&next_idx) {
                let next_singer = timed_lines[next_idx].singer;
                let (_, highlight) = palette.singer_colors(next_singer);
                let lit = countdown_lit_count(cd_start, cd_end, t);
                draw_countdown_dots(canvas, w, h, lit, highlight, palette.preview);

                let next_block = blocks
                    .iter()
                    .find(|b| b.contains(&next_idx))
                    .cloned()
                    .unwrap_or_else(|| vec![next_idx]);
                draw_upcoming_block_preview(
                    canvas,
                    regular,
                    timed_lines,
                    &next_block,
                    palette,
                    w,
                    h,
                    max_width,
                    reveal_fade_alpha(cd_start, t),
                );
                return;
            }
        }
    }

    let hide_upcoming_base = hide_upcoming_lines(
        &timed_lines[current_idx],
        t,
        next_countdown_mode,
        timing_settings,
    );
    // `Some(cd_start)` only once the countdown that reveals this block's
    // upcoming lines has actually started - used both to stop hiding them
    // (below) and, distinctly, to fade them in starting from that exact
    // moment rather than snapping straight to full opacity.
    let revealed_at = cd_window.and_then(|(cd_start, _)| (t >= cd_start).then_some(cd_start));
    let hide_upcoming = hide_upcoming_base && revealed_at.is_none();

    let line_height = canvas.lyric_px(0.11);
    let font_size = canvas.lyric_px(0.055);
    let total_height = block.len() as f32 * line_height;
    let start_y = h * 0.5 - total_height / 2.0 + line_height * 0.5;

    // Once a block's leading slots have fully faded (top to bottom, since
    // `slot_fade_alpha` is monotonic down a block), roll in a preview of
    // whatever comes right after this block into those now-empty rows
    // instead of leaving them blank until the next real line finally
    // starts - a continuous, KaraFun-style hand-off rather than a hard
    // cut, as long as the gap to what's rolled in is short enough that a
    // countdown wouldn't trigger for it anyway (a real countdown-worthy
    // gap is handled by the dedicated reveal logic above instead, not
    // blended with this).
    let freed_count = (0..=slot_in_block)
        .take_while(|&s| slot_fade_alpha(&timed_lines[block[s]], t) <= 0.0)
        .count();
    let rolling = rolling_preview_lines(timed_lines, &block, freed_count, timing_settings);

    for (slot, &idx) in block.iter().enumerate() {
        let y = start_y + slot as f32 * line_height;
        if slot < freed_count {
            if let Some(&roll_idx) = rolling.get(slot) {
                let roll_line = &timed_lines[roll_idx];
                let roll_text = normalize_text(&roll_line.text);
                let (roll_unsung, _) = palette.singer_colors(roll_line.singer);
                draw_text_line_uniform(
                    canvas,
                    regular,
                    font_size,
                    w / 2.0,
                    y,
                    &roll_text,
                    roll_unsung,
                    max_width,
                    1.0,
                );
            }
            continue;
        }
        let line = &timed_lines[idx];
        let text = normalize_text(&line.text);
        let (unsung, highlight) = palette.singer_colors(line.singer);

        match slot.cmp(&slot_in_block) {
            std::cmp::Ordering::Less => {
                // Already sung - full highlight color for a while, then
                // fades out on its own timer (see `sung_line_fade_alpha`)
                // rather than the whole block blanking at once on a single
                // collective cutoff - each line fades independently, top
                // to bottom, as its own linger runs out.
                let alpha = sung_line_fade_alpha(line.sing_end, t);
                if alpha > 0.0 {
                    draw_text_line_uniform(
                        canvas,
                        regular,
                        font_size,
                        w / 2.0,
                        y,
                        &text,
                        highlight,
                        max_width,
                        alpha,
                    );
                }
            }
            std::cmp::Ordering::Equal => {
                if t < line.sing_end {
                    let wipe_fraction = current_line_wipe_fraction(line, t);
                    draw_text_line_wipe(
                        canvas,
                        bold,
                        font_size * 1.05,
                        w / 2.0,
                        y,
                        &text,
                        unsung,
                        highlight,
                        wipe_fraction,
                        max_width,
                    );
                } else {
                    // Just finished - same fade-out treatment as an
                    // already-sung line above, using this line's own
                    // sing_end (it only just became "already sung" itself).
                    let alpha = sung_line_fade_alpha(line.sing_end, t);
                    if alpha > 0.0 {
                        draw_text_line_uniform(
                            canvas,
                            regular,
                            font_size,
                            w / 2.0,
                            y,
                            &text,
                            highlight,
                            max_width,
                            alpha,
                        );
                    }
                }
            }
            std::cmp::Ordering::Greater => {
                if !hide_upcoming {
                    // Fading in only applies to a line that was actually
                    // hidden and just got revealed by the countdown
                    // starting (`revealed_at`) - a line that was never
                    // hidden in the first place (a gap too short to
                    // warrant a countdown at all) has always been fully
                    // visible and shouldn't suddenly gain a fade-in.
                    let alpha = match revealed_at {
                        Some(reveal_at) if hide_upcoming_base => reveal_fade_alpha(reveal_at, t),
                        _ => 1.0,
                    };
                    if alpha > 0.0 {
                        draw_text_line_uniform(
                            canvas,
                            regular,
                            font_size,
                            w / 2.0,
                            y,
                            &text,
                            unsung,
                            max_width,
                            alpha,
                        );
                    }
                }
            }
        }
    }

    // Only draw the countdown if there's a real next line to count into -
    // for the last line of the song, a long gap here is just trailing
    // silence after the song ends, not a break before another line.
    let has_next_line = current_idx + 1 < timed_lines.len();
    if let Some((cd_start, cd_end)) = cd_window {
        if has_next_line && t >= cd_start {
            let next_singer = timed_lines
                .get(current_idx + 1)
                .map(|l| l.singer)
                .unwrap_or(timed_lines[current_idx].singer);
            let (_, highlight) = palette.singer_colors(next_singer);
            let lit = countdown_lit_count(cd_start, cd_end, t);
            draw_countdown_dots(canvas, w, h, lit, highlight, palette.preview);
        }
    }
}

/// Confirms `ffmpeg` is available, with a clear, actionable error message
/// if not (video export needs it; the `.cdg` path doesn't). See
/// `ffmpeg_path.rs` for how it's located.
pub fn check_ffmpeg_available() -> Result<()> {
    crate::ffmpeg_path::check_available()
}

/// An `ffmpeg` `-vf` filter chain that fits a `w`x`h` frame according to
/// `fit` - either "cover" (scale to fill, cropping the overflow, centered)
/// or "contain" (scale to fit within, padding the leftover space with
/// `pad_color`, centered). Never distorts the source's own aspect ratio
/// either way.
fn fit_filter(fit: BackgroundFit, w: u32, h: u32, pad_color: Rgb8) -> String {
    match fit {
        BackgroundFit::Cover => {
            format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}")
        }
        BackgroundFit::Contain => {
            let hex = format!(
                "0x{:02x}{:02x}{:02x}",
                pad_color.r, pad_color.g, pad_color.b
            );
            format!(
                "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color={hex}"
            )
        }
    }
}

/// Decodes and fits a still-image background to exactly `w * h * 3` RGB24
/// bytes, ready to hand to [`Canvas::set_from_rgb24`] once per export (a
/// static image is the same on every frame, so this only runs once). Also
/// used by the live preview to build the same background at preview
/// resolution.
pub(crate) fn load_image_background(
    path: &Path,
    w: u32,
    h: u32,
    fit: BackgroundFit,
    pad_color: Rgb8,
) -> Result<Vec<u8>> {
    let img = image::open(path)
        .with_context(|| format!("couldn't read background image {}", path.display()))?;
    let rgb = match fit {
        BackgroundFit::Cover => img
            .resize_to_fill(w, h, image::imageops::FilterType::Lanczos3)
            .to_rgb8(),
        BackgroundFit::Contain => {
            // `resize` (unlike `resize_to_fill`) scales down to fit
            // *within* the bounds, preserving aspect ratio, so the result
            // may come up short in one dimension - pasted centered onto a
            // pad_color-filled canvas of exactly w x h to make up the rest.
            let scaled = img
                .resize(w, h, image::imageops::FilterType::Lanczos3)
                .to_rgb8();
            let mut canvas = image::RgbImage::from_pixel(
                w,
                h,
                image::Rgb([pad_color.r, pad_color.g, pad_color.b]),
            );
            let x = ((w - scaled.width()) / 2) as i64;
            let y = ((h - scaled.height()) / 2) as i64;
            image::imageops::overlay(&mut canvas, &scaled, x, y);
            canvas
        }
    };
    Ok(rgb.into_raw())
}

/// Spawns a dedicated `ffmpeg` process that does nothing but decode a
/// background video to a raw RGB24 frame stream, already fit to `w`x`h`
/// (see [`BackgroundFit`]) and resampled to `fps` - so the main export loop
/// can just read `w * h * 3`-byte frames from its stdout in lockstep with
/// its own rendering, exactly like it already reads nothing at all for a
/// plain solid-color background.
///
/// It plays the clip once, from `start` seconds in, then exits. A video
/// shorter than the song is repeated by the export loop starting a new
/// decoder, rather than by `-stream_loop`, so that each repeat can start
/// after the clip's fade-in (see [`fade_in_end`]): looped from the very
/// start, a clip that fades in from black flashed black for a second or so
/// every time it came round again.
///
/// Its stderr is discarded: nothing reads it, and a full pipe would stall
/// the decoder (and the export) once a chatty file filled it.
fn spawn_background_video_decoder(
    path: &Path,
    start: f64,
    w: u32,
    h: u32,
    fps: u32,
    fit: BackgroundFit,
    pad_color: Rgb8,
) -> Result<std::process::Child> {
    let mut cmd = crate::ffmpeg_path::command()?;
    cmd.args(["-hwaccel", "none"]);
    if start > 0.0 {
        cmd.args(["-ss", &format!("{start:.3}")]);
    }
    cmd
        // `-hwaccel none`: a one-shot background-video decode piped into
        // another process never benefits from hardware acceleration in the
        // first place, so this is disabled outright rather than only for
        // specific codecs/machines. Belt-and-suspenders, not the fix for
        // AV1 specifically: a real AV1 background video used to hang here
        // ("Your platform doesn't support hardware accelerated AV1
        // decoding", retried hundreds of times) regardless of this flag -
        // this custom ffmpeg build's native "av1" decoder has no software
        // fallback of its own at all in this ffmpeg version (every pixel
        // format it can produce is gated behind a hwaccel it was never
        // compiled with, see scripts/build-ffmpeg.sh's own comments on
        // --enable-libdav1d), so no `-hwaccel` CLI flag could ever have
        // fixed it - the real fix was giving ffmpeg an actual software AV1
        // decoder (dav1d) to fall back to.
        .arg("-i")
        .arg(path)
        .args([
            "-vf",
            &format!("{},fps={fps}", fit_filter(fit, w, h, pad_color)),
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-an",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to launch ffmpeg to decode {}", path.display()))
}

/// Low-resolution frames of a background video, `w`x`h` RGB24 each, one
/// for each `step` seconds from its start (taken from about the middle of
/// that stretch), fit the way the export fits it -
/// for [`crate::readability`] to check the lyric colors against. Also where
/// the export's repeats of it start ([`measure_fade_in`]). Decodes at most
/// the first `max_secs`.
pub struct BackgroundSamples {
    pub w: usize,
    pub h: usize,
    pub step: f64,
    pub frames: Vec<Vec<u8>>,
    pub repeat_from: f64,
}

/// Samples `path` for [`BackgroundSamples`]. Slow for a long video (it
/// decodes all of it), so call it off the UI thread.
pub fn sample_background_video(
    path: &Path,
    w: u32,
    h: u32,
    step: f64,
    max_secs: f64,
    fit: BackgroundFit,
    pad_color: Rgb8,
) -> Result<BackgroundSamples> {
    let output = crate::ffmpeg_path::command()?
        .args(["-hwaccel", "none", "-t", &max_secs.to_string(), "-i"])
        .arg(path)
        .args([
            "-vf",
            &format!("{},fps=1/{step}", fit_filter(fit, w, h, pad_color)),
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-an",
            "-",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .with_context(|| format!("failed to launch ffmpeg to read {}", path.display()))?;
    let frame_len = w as usize * h as usize * 3;
    let frames: Vec<Vec<u8>> = output
        .stdout
        .chunks_exact(frame_len)
        .map(<[u8]>::to_vec)
        .collect();
    if frames.is_empty() {
        bail!("couldn't read any frames from {}", path.display());
    }
    let played = frames.len() as f64 * step;
    Ok(BackgroundSamples {
        w: w as usize,
        h: h as usize,
        step,
        repeat_from: measure_fade_in(path, played),
        frames,
    })
}

/// How much of a clip's start [`fade_in_end`] looks at, in seconds. Also
/// the most a repeat can skip.
const FADE_IN_WINDOW_SECS: f64 = 4.0;
/// Samples per second [`measure_fade_in`] takes.
const FADE_IN_SAMPLE_FPS: u32 = 10;

/// Where a clip's fade-in ends, in seconds, from the average brightness
/// (0-255) of its first frames, `fps` of them a second: 0.0 if it doesn't
/// start dark. A start counts as dark when it's under a third as bright as
/// the brightest moment in the window; the fade-in then ends at the first
/// frame that's at least 85% as bright as that. A clip that is dark all the
/// way through has nothing to skip.
fn fade_in_end(lumas: &[f32], fps: u32) -> f64 {
    let Some(&first) = lumas.first() else {
        return 0.0;
    };
    let peak = lumas.iter().copied().fold(0.0f32, f32::max);
    if peak < 24.0 || first >= peak / 3.0 {
        return 0.0;
    }
    let end = lumas.iter().position(|&l| l >= peak * 0.85).unwrap_or(0);
    end as f64 / fps.max(1) as f64
}

/// Measures where `path`'s fade-in ends (see [`fade_in_end`]), never past
/// half its length (`played`, in seconds, as the export saw it). Any
/// failure means no skip: the repeat then starts from the very beginning,
/// as it always used to.
fn measure_fade_in(path: &Path, played: f64) -> f64 {
    const W: usize = 32;
    const H: usize = 18;
    let Ok(mut cmd) = crate::ffmpeg_path::command() else {
        return 0.0;
    };
    let output = cmd
        .args([
            "-hwaccel",
            "none",
            "-t",
            &FADE_IN_WINDOW_SECS.to_string(),
            "-i",
        ])
        .arg(path)
        .args([
            "-vf",
            &format!("scale={W}:{H},fps={FADE_IN_SAMPLE_FPS}"),
            "-pix_fmt",
            "gray",
            "-f",
            "rawvideo",
            "-an",
            "-",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        return 0.0;
    };
    let lumas: Vec<f32> = output
        .stdout
        .as_chunks::<{ W * H }>()
        .0
        .iter()
        .map(|f| f.iter().map(|&b| b as f32).sum::<f32>() / f.len() as f32)
        .collect();
    fade_in_end(&lumas, FADE_IN_SAMPLE_FPS).min(played / 2.0)
}

/// Grabs a single early frame from a background video, fit to `w`x`h` (see
/// [`BackgroundFit`]), for the live in-app preview to show as a stand-in
/// for the real footage - full frame-accurate video playback inside that
/// small preview isn't worth the extra decoder/timing machinery it'd take,
/// when the actual export already plays the real video back in sync with
/// the song.
///
/// Tries a fraction of a second into the file first, not literal frame 0,
/// escalating through a few later points before finally trying frame 0
/// itself: some real-world files (confirmed directly - a video downloaded/
/// remuxed via a tool like `yt-dlp`, its container metadata naming Google
/// as the producer) have a leading stretch that fails to decode at all -
/// e.g. a title card or fade-in spliced in without a full re-encode,
/// leaving that whole stretch with different/incompatible stream
/// parameters from the rest of the file - which makes `-frames:v 1` with
/// no (or too small a) seek silently produce zero output frames, even
/// though the rest of the file decodes completely normally. A single fixed
/// seek offset isn't enough if that bad stretch runs longer than it - so
/// this escalates through a few points rather than trying just one, and
/// only genuinely fails once every one of them comes up empty.
const THUMBNAIL_SEEK_CASCADE: [Option<&str>; 5] =
    [Some("0.5"), Some("3"), Some("8"), Some("15"), None];

pub fn extract_video_background_thumbnail(
    path: &Path,
    w: u32,
    h: u32,
    fit: BackgroundFit,
    pad_color: Rgb8,
) -> Result<Vec<u8>> {
    check_ffmpeg_available()?;
    let expected_len = w as usize * h as usize * 3;
    let vf = fit_filter(fit, w, h, pad_color);

    let grab = |seek: Option<&str>| -> Result<std::process::Output> {
        let mut cmd = crate::ffmpeg_path::command()?;
        // `-hwaccel none`: see the matching comment on
        // `spawn_background_video_decoder`'s own identical flag - a
        // one-shot single-frame grab has no reason to want hardware
        // acceleration anyway, but this alone never fixed the real AV1
        // hang (see that comment for why: this build's ffmpeg had no
        // software AV1 decoder at all before --enable-libdav1d).
        cmd.args(["-hwaccel", "none", "-y"]);
        if let Some(seek) = seek {
            // Placed before `-i` for fast, keyframe-based input seeking -
            // this is a best-effort preview thumbnail, not a frame-exact
            // export, so an approximate seek is the right trade-off.
            cmd.args(["-ss", seek]);
        }
        cmd.arg("-i").arg(path).args([
            "-frames:v",
            "1",
            "-vf",
            &vf,
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ]);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .with_context(|| format!("failed to run ffmpeg on {}", path.display()))
    };

    let mut attempts = Vec::with_capacity(THUMBNAIL_SEEK_CASCADE.len());
    for seek in THUMBNAIL_SEEK_CASCADE {
        let output = grab(seek)?;
        if output.status.success() && output.stdout.len() >= expected_len {
            return Ok(output.stdout);
        }
        attempts.push((seek, output));
    }

    // Every attempt came up empty - report each one's stderr starting from
    // its "Input #0" line (where ffmpeg reports the actual detected codec/
    // duration/stream info for the source file), not just a fixed-size
    // tail: a real decoder error/warning appears *between* that line and
    // the final "Conversion failed!" summary, and a tail sized to safely
    // include it kept turning out too short across two rounds of this bug
    // already - ffmpeg's own version/build-config banner alone (which
    // always comes first, and has only grown release to release) can
    // already run 15-20 lines before "Input #0" even starts. Anchoring on
    // that literal marker instead of a line count can't be out-grown the
    // same way. Falls back to the whole thing if the marker's ever
    // missing (e.g. a truly malformed invocation that fails before even
    // opening the input), rather than showing nothing.
    let sections: Vec<String> = attempts
        .iter()
        .map(|(seek, output)| {
            let label = seek.map_or("from the start (frame 0)".to_string(), |s| {
                format!("seeked to {s}s")
            });
            let stderr = String::from_utf8_lossy(&output.stderr);
            let relevant = stderr
                .find("Input #0")
                .map_or(stderr.as_ref(), |i| &stderr[i..]);
            format!("--- {label} ---\n{}", relevant.trim_end())
        })
        .collect();
    bail!(
        "couldn't read a preview frame from {}:\n{}",
        path.display(),
        sections.join("\n")
    );
}

/// ffmpeg arguments fading the audio out over the last `fade_secs` of a
/// `total_duration`-second video (none when `fade_secs` is 0 or the song
/// length is unknown). The fade is clamped to the song's length.
fn audio_fade_args(fade_secs: f32, total_duration: f64) -> Vec<String> {
    let fade = (fade_secs as f64).min(total_duration);
    if fade <= 0.0 || !fade.is_finite() || total_duration <= 0.0 {
        return Vec::new();
    }
    vec![
        "-af".to_string(),
        format!("afade=t=out:st={:.3}:d={:.3}", total_duration - fade, fade),
    ]
}

/// Renders the full karaoke video to `output_path`, muxed with the audio
/// at `audio_path`. Calls `on_progress(0.0..=1.0)` periodically so the UI
/// can show a progress bar - this can take anywhere from several seconds to
/// a few minutes depending on song length and resolution.
///
/// `custom_font_bytes`, if `Some`, is used for *both* the regular and bold
/// text roles in place of the bundled DejaVu Sans/Sans Bold - `ab_glyph`
/// has no synthetic-bold support, and a system font's family (as
/// enumerated by `fonts.rs`) isn't guaranteed to include a genuine bold
/// sibling face, so reusing the one loaded face for both is the honest
/// simplification: the currently-singing line stays visually distinct via
/// its slightly larger size and the color wipe, just not a heavier weight.
/// `None` keeps today's exact behavior (bundled DejaVu, regular + true bold).
#[allow(clippy::too_many_arguments)]
pub fn render_video(
    timed_lines: &[TimedLine],
    backing_track: &[TimedLine],
    total_duration: f64,
    palette: &VideoPalette,
    title: Option<&str>,
    artist: Option<&str>,
    resolution: Resolution,
    codec: VideoCodec,
    fps: u32,
    audio_path: &Path,
    background: Option<&Background>,
    background_fit: BackgroundFit,
    background_dim: f32,
    custom_font_bytes: Option<Vec<u8>>,
    output_path: &Path,
    timing_settings: &TimingSettings,
    show_credit: bool,
    style: &VideoStyle,
    outro: Option<&crate::export::Outro>,
    mut on_progress: impl FnMut(f32),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<()> {
    check_ffmpeg_available()?;

    let (regular, bold) = match custom_font_bytes {
        Some(bytes) => {
            let font = FontArc::try_from_vec(bytes)
                .map_err(|_| anyhow!("failed to parse the selected custom font"))?;
            (font.clone(), font)
        }
        None => (
            FontArc::try_from_slice(DEJAVU_REGULAR)
                .context("failed to parse embedded regular font")?,
            FontArc::try_from_slice(DEJAVU_BOLD).context("failed to parse embedded bold font")?,
        ),
    };
    // Chinese, Japanese and Korean from the bundled font, whatever the
    // lyric font (see `font_fallback.rs`).
    let (regular, bold) = (
        crate::font_fallback::with_cjk(regular),
        crate::font_fallback::with_cjk(bold),
    );

    let (w, h) = style.frame_size(resolution);
    let card_end = crate::export::title_card_end(timed_lines);
    let blocks = group_into_blocks(timed_lines);
    let total_frames = ((total_duration * fps as f64).ceil() as u64).max(1);

    // Prepare whatever's going to fill the background of every frame, before
    // spawning the (potentially slow to start) encoder process.
    enum BackgroundSource {
        None,
        Image(Vec<u8>),
        Video {
            path: std::path::PathBuf,
            child: std::process::Child,
            stdout: std::process::ChildStdout,
            frame: Vec<u8>,
            scratch: Vec<u8>,
            got_first_frame: bool,
            /// Frames the current decoder has given (it plays the clip
            /// once; the next one repeats it).
            frames_this_pass: u64,
            /// Where repeats start, once the first pass has ended.
            repeat_from: Option<f64>,
            /// A repeat gave no frames at all: stop starting new ones and
            /// hold the last frame.
            gave_up: bool,
        },
    }
    impl BackgroundSource {
        /// Kills the background decoder's `ffmpeg` process and reaps it -
        /// otherwise it'd go on decoding once the main export loop stops
        /// reading its stdout, whether that's because the export finished
        /// or because it was aborted early.
        fn cleanup(&mut self) {
            if let Self::Video { child, .. } = self {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    let mut bg_source = match background {
        None => BackgroundSource::None,
        Some(Background::Image(path)) => BackgroundSource::Image(load_image_background(
            path,
            w,
            h,
            background_fit,
            palette.background,
        )?),
        Some(Background::Video(path)) => {
            let mut child = spawn_background_video_decoder(
                path,
                0.0,
                w,
                h,
                fps,
                background_fit,
                palette.background,
            )?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| anyhow!("failed to open background decoder's stdout"))?;
            let frame_len = w as usize * h as usize * 3;
            BackgroundSource::Video {
                path: path.clone(),
                child,
                stdout,
                frame: vec![0u8; frame_len],
                scratch: vec![0u8; frame_len],
                got_first_frame: false,
                frames_this_pass: 0,
                repeat_from: None,
                gave_up: false,
            }
        }
    };

    let codec_args: Vec<String> = match codec {
        VideoCodec::Av1 => {
            // SVT-AV1 (see scripts/build-ffmpeg.sh) - a real quality-
            // targeted (CRF) encoder, unlike openh264 below, so this
            // doesn't need a per-resolution bitrate guess at all: the same
            // CRF targets the same perceptual quality regardless of
            // resolution. crf=32 was picked for this app's own content
            // (mostly-static lyric text over a still/slow-moving
            // background - much lower complexity than typical video, so a
            // higher CRF than a general-purpose "VOD quality" preset like
            // 23-25 costs nothing visible here) but hasn't been tuned
            // against a real export yet - see this project's release
            // workflow for why nothing AV1-encoding-related can be
            // validated outside real CI. preset=6 is a middle-of-the-road
            // speed/compression trade-off (SVT-AV1's own range is 0
            // slowest/best to 13 fastest/worst) - exports aren't
            // real-time, so there's room to lean slower if 6 turns out
            // undercompressed, or faster if export time becomes the
            // bigger complaint.
            vec![
                "-c:v".to_string(),
                "libsvtav1".to_string(),
                "-preset".to_string(),
                "6".to_string(),
                "-crf".to_string(),
                "32".to_string(),
            ]
        }
        VideoCodec::H264 => {
            // openh264 (this app's bundled H.264 encoder - see
            // ffmpeg_path.rs for why it's openh264 rather than the
            // GPL-licensed x264 most ffmpeg builds default to) is a
            // simpler, bitrate-driven encoder without x264's (or
            // SVT-AV1's, above) CRF-style "target a perceptual quality"
            // mode, and its rate-distortion optimization is genuinely
            // weaker than x264's at the same bitrate - so this targets a
            // bitrate with real headroom above what the content needs,
            // rather than trying to replicate a CRF setting openh264 has
            // no real equivalent for. These numbers were originally set
            // much higher (32M/10M) before being measured against actual
            // exports: this app's video is overwhelmingly static/slow-
            // moving (large lyric text over a still or slow-moving
            // background, not fast-motion footage), so the old numbers
            // were producing needlessly huge files (measured: a
            // multi-minute export landing at several hundred MB) for no
            // visible quality gain - these are still generous for this
            // specific content, not a tight/risky cut. Kept selectable
            // (not replaced outright) purely for compatibility - see
            // `VideoCodec`'s own docs.
            let video_bitrate = match (w, h) {
                _ if w * h > 1920 * 1080 => "14M", // 4K
                _ if w * h > 1280 * 720 => "5M",   // 1080p (either orientation)
                _ => "3M",                         // 720p
            };
            vec![
                "-c:v".to_string(),
                "libopenh264".to_string(),
                "-b:v".to_string(),
                video_bitrate.to_string(),
                "-profile:v".to_string(),
                "high".to_string(),
            ]
        }
    };
    let mut child = crate::ffmpeg_path::command()?
        .args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            &fps.to_string(),
            "-i",
            "-",
            "-i",
        ])
        .arg(audio_path)
        .args(["-map", "0:v", "-map", "1:a"])
        .args(&codec_args)
        .args(audio_fade_args(style.fade_out_secs, total_duration))
        .args([
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-shortest",
        ])
        // No progress line: it'd only fill the pipe (the app shows its
        // own progress).
        .arg("-nostats")
        .arg(output_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to launch ffmpeg")?;
    // Read ffmpeg's messages as they come, keeping the last few for an
    // error, so a chatty ffmpeg can never fill the pipe and stall the
    // export (an older, single-threaded ffmpeg would stop encoding until
    // someone read it).
    let stderr_tail = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            const KEEP: usize = 16 * 1024;
            let mut tail: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = err.read(&mut buf) {
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > 2 * KEEP {
                    tail.drain(..tail.len() - KEEP);
                }
            }
            tail
        })
    });

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("failed to open ffmpeg stdin"))?;
    let mut canvas = Canvas::new(w as usize, h as usize);
    canvas.style = *style;

    let mut cancelled = false;
    for frame_idx in 0..total_frames {
        if crate::cancel::requested(cancel) {
            cancelled = true;
            break;
        }
        let t = frame_idx as f64 / fps as f64;

        let mut fatal_bg_error: Option<std::io::Error> = None;
        match &mut bg_source {
            BackgroundSource::None => canvas.fill(palette.background),
            BackgroundSource::Image(buf) => canvas.set_from_rgb24(buf),
            BackgroundSource::Video {
                path,
                child: decoder,
                stdout,
                frame: bg_frame,
                scratch,
                got_first_frame,
                frames_this_pass,
                repeat_from,
                gave_up,
            } => {
                // At most two tries: this pass's decoder, then (when it
                // has played the clip to the end) a new one repeating it.
                for _ in 0..2 {
                    if *gave_up {
                        break;
                    }
                    match stdout.read_exact(scratch) {
                        Ok(()) => {
                            std::mem::swap(bg_frame, scratch);
                            *got_first_frame = true;
                            *frames_this_pass += 1;
                            break;
                        }
                        // Only a failure to decode even the first frame
                        // is fatal.
                        Err(e) if !*got_first_frame => {
                            fatal_bg_error = Some(e);
                            break;
                        }
                        // A repeat that gave nothing would give nothing
                        // again: hold the last good frame from here on.
                        Err(_) if *frames_this_pass == 0 => {
                            *gave_up = true;
                            break;
                        }
                        // The clip ended: start it again, after its
                        // fade-in.
                        Err(_) => {
                            let _ = decoder.kill();
                            let _ = decoder.wait();
                            let played = *frames_this_pass as f64 / fps as f64;
                            let start =
                                *repeat_from.get_or_insert_with(|| measure_fade_in(path, played));
                            let next = spawn_background_video_decoder(
                                path,
                                start,
                                w,
                                h,
                                fps,
                                background_fit,
                                palette.background,
                            )
                            .ok()
                            .and_then(|mut c| c.stdout.take().map(|out| (c, out)));
                            match next {
                                Some((c, out)) => {
                                    *decoder = c;
                                    *stdout = out;
                                    *frames_this_pass = 0;
                                }
                                // Couldn't start it: hold the last frame.
                                None => *gave_up = true,
                            }
                        }
                    }
                }
                canvas.set_from_rgb24(bg_frame);
            }
        }
        if let Some(e) = fatal_bg_error {
            bg_source.cleanup();
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(output_path);
            return Err(anyhow!("couldn't decode the background video: {e}"));
        }
        if background.is_some() {
            canvas.dim(Rgb8::new(0, 0, 0), background_dim);
        }

        render_frame(
            &mut canvas,
            &regular,
            &bold,
            timed_lines,
            backing_track,
            &blocks,
            palette,
            title,
            artist,
            card_end,
            t,
            timing_settings,
            show_credit,
            outro,
        );
        if stdin.write_all(&canvas.buf).is_err() {
            break;
        }
        if frame_idx % (fps as u64).max(1) == 0 {
            on_progress(frame_idx as f32 / total_frames as f32);
        }
    }
    bg_source.cleanup();
    if cancelled {
        // Stop the encoder outright (closing its input would make it
        // finish the file), then remove the half-written video.
        let _ = child.kill();
        let _ = child.wait();
        drop(stdin);
        if let Some(t) = stderr_tail {
            let _ = t.join();
        }
        let _ = std::fs::remove_file(output_path);
        return Err(crate::cancel::Cancelled.into());
    }
    drop(stdin);
    on_progress(1.0);

    let status = child
        .wait()
        .context("failed waiting for ffmpeg to finish")?;
    let stderr_bytes = stderr_tail.and_then(|t| t.join().ok()).unwrap_or_default();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let tail: String = stderr
            .lines()
            .rev()
            .take(15)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        bail!("ffmpeg failed:\n{tail}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_style_keeps_landscape_sizes_and_portrait_swaps_dimensions() {
        let style = VideoStyle::default();
        assert_eq!(style.frame_size(Resolution::Hd1080), (1920, 1080));
        assert_eq!(style.frame_size(Resolution::Hd720), (1280, 720));
        let portrait = VideoStyle {
            orientation: Orientation::Portrait,
            ..style
        };
        assert_eq!(portrait.frame_size(Resolution::Hd1080), (1080, 1920));
        // Sizes come from the short side, so 1080p text is the same size
        // either way up.
        let land = Canvas::new(1920, 1080);
        let mut port = Canvas::new(1080, 1920);
        port.style = portrait;
        assert_eq!(land.lyric_px(0.055), port.lyric_px(0.055));
    }

    #[test]
    fn lyric_size_setting_scales_and_clamps() {
        let mut c = Canvas::new(1920, 1080);
        c.style.lyric_size_pct = 150;
        assert!((c.lyric_px(0.1) - 162.0).abs() < 0.01);
        c.style.lyric_size_pct = 5;
        assert!((c.lyric_px(0.1) - 108.0 * 0.6).abs() < 0.01);
    }

    #[test]
    fn text_effects_draw_dark_pixels_around_the_text() {
        let font = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let render = |outline: bool, shadow: bool| {
            let mut c = Canvas::new(200, 80);
            c.fill(Rgb8::new(128, 128, 128));
            c.style.outline = outline;
            c.style.shadow = shadow;
            draw_text_line_uniform(
                &mut c,
                &font,
                40.0,
                100.0,
                55.0,
                "Hi",
                Rgb8::new(255, 255, 255),
                190.0,
                1.0,
            );
            let dark = c.buf.chunks(3).filter(|p| p[0] < 60).count();
            let white = c.buf.chunks(3).filter(|p| p[0] > 250).count();
            (dark, white)
        };
        let (plain_dark, plain_white) = render(false, false);
        assert_eq!(plain_dark, 0);
        let (outline_dark, outline_white) = render(true, false);
        let (shadow_dark, _) = render(false, true);
        assert!(outline_dark > 50, "outline drew {outline_dark} dark px");
        assert!(shadow_dark > 20, "shadow drew {shadow_dark} dark px");
        // The fill is drawn on top, so the letters themselves stay intact.
        assert!(outline_white as f32 > plain_white as f32 * 0.8);
    }

    #[test]
    fn outro_card_replaces_the_lyrics_once_its_window_starts() {
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let mut line = TimedLine::new("Last line".to_string(), 1.0, 4.0, Singer::Default);
        line.sing_end = 3.0;
        let timed = vec![line];
        let blocks = group_into_blocks(&timed);
        let outro = crate::export::Outro {
            start: 4.5,
            end: 10.0,
            lines: vec!["Thanks for singing!".to_string()],
            show_title: true,
        };
        let render = |t: f64, outro: Option<&crate::export::Outro>| {
            let mut c = Canvas::new(320, 180);
            c.fill(Rgb8::new(0, 0, 0));
            render_frame(
                &mut c,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &test_palette(),
                Some("Song"),
                Some("Band"),
                0.5,
                t,
                &TimingSettings::default(),
                false,
                outro,
            );
            c.buf
        };
        // Before the window: identical to having no outro at all.
        assert_eq!(render(4.0, Some(&outro)), render(4.0, None));
        // Fully faded in: something is drawn, and it's not the lyrics frame.
        let with = render(6.0, Some(&outro));
        assert!(with.iter().any(|&b| b > 0));
        assert_ne!(with, render(6.0, None));
        // Fading in: dimmer than fully in.
        let sum = |b: &[u8]| b.iter().map(|&x| x as u64).sum::<u64>();
        let fading = render(4.5 + OUTRO_FADE_SECS / 2.0, Some(&outro));
        assert!(sum(&fading) < sum(&with) && sum(&fading) > 0);
    }

    #[test]
    fn audio_fade_args_cover_the_last_seconds() {
        assert!(audio_fade_args(0.0, 200.0).is_empty());
        assert_eq!(
            audio_fade_args(3.0, 200.0),
            vec!["-af", "afade=t=out:st=197.000:d=3.000"]
        );
        // Never longer than the song itself.
        assert_eq!(
            audio_fade_args(10.0, 4.0),
            vec!["-af", "afade=t=out:st=0.000:d=4.000"]
        );
    }
    use crate::lyrics::{resolve_timing, word_timings, LyricLine, Singer};

    #[test]
    fn missing_glyphs_fall_back_to_a_plain_stand_in() {
        let nosifer = FontArc::try_from_slice(include_bytes!(
            "../assets/fonts/nosifer/Nosifer-Regular.ttf"
        ))
        .unwrap();
        // Whatever the font does or doesn't have, a curly apostrophe/dash
        // must resolve to *some* real glyph rather than .notdef.
        for ch in ['\u{2019}', '\u{201C}', '\u{2014}', 'ő'] {
            assert_ne!(glyph_for(&nosifer, ch).0, 0, "{ch} resolved to .notdef");
        }
        // A glyph the font does have is used as-is.
        assert_eq!(glyph_for(&nosifer, 'A'), nosifer.glyph_id('A'));
    }

    #[test]
    fn background_from_path_recognizes_image_extensions_case_insensitively() {
        assert_eq!(
            Background::from_path(std::path::PathBuf::from("cover.PNG")),
            Some(Background::Image(std::path::PathBuf::from("cover.PNG")))
        );
        assert_eq!(
            Background::from_path(std::path::PathBuf::from("art.jpeg")),
            Some(Background::Image(std::path::PathBuf::from("art.jpeg")))
        );
    }

    #[test]
    fn background_from_path_recognizes_video_extensions() {
        assert_eq!(
            Background::from_path(std::path::PathBuf::from("clip.MP4")),
            Some(Background::Video(std::path::PathBuf::from("clip.MP4")))
        );
        assert_eq!(
            Background::from_path(std::path::PathBuf::from("clip.webm")),
            Some(Background::Video(std::path::PathBuf::from("clip.webm")))
        );
    }

    #[test]
    fn background_from_path_rejects_unsupported_or_missing_extensions() {
        assert_eq!(
            Background::from_path(std::path::PathBuf::from("notes.txt")),
            None
        );
        assert_eq!(
            Background::from_path(std::path::PathBuf::from("noext")),
            None
        );
    }

    #[test]
    fn background_path_returns_the_inner_path_for_either_kind() {
        let img = Background::Image(std::path::PathBuf::from("a.png"));
        let vid = Background::Video(std::path::PathBuf::from("b.mp4"));
        assert_eq!(img.path(), std::path::Path::new("a.png"));
        assert_eq!(vid.path(), std::path::Path::new("b.mp4"));
    }

    #[test]
    fn fit_filter_cover_scales_then_crops_to_the_target_size() {
        assert_eq!(
            fit_filter(BackgroundFit::Cover, 1920, 1080, Rgb8::new(0, 0, 0)),
            "scale=1920:1080:force_original_aspect_ratio=increase,crop=1920:1080"
        );
    }

    #[test]
    fn fit_filter_contain_scales_then_pads_with_the_given_color() {
        assert_eq!(
            fit_filter(BackgroundFit::Contain, 1920, 1080, Rgb8::new(18, 52, 86)),
            "scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2:color=0x123456"
        );
    }

    #[test]
    fn canvas_set_from_rgb24_replaces_the_buffer_on_a_matching_size() {
        let mut canvas = Canvas::new(2, 1);
        canvas.fill(Rgb8::new(1, 2, 3));
        let new_pixels = [10, 20, 30, 40, 50, 60];
        canvas.set_from_rgb24(&new_pixels);
        assert_eq!(canvas.buf, new_pixels);
    }

    #[test]
    fn canvas_set_from_rgb24_ignores_a_size_mismatch() {
        let mut canvas = Canvas::new(2, 1);
        canvas.fill(Rgb8::new(1, 2, 3));
        let wrong_size = [10, 20, 30];
        canvas.set_from_rgb24(&wrong_size);
        assert_eq!(canvas.buf, [1, 2, 3, 1, 2, 3]);
    }

    #[test]
    fn canvas_dim_blends_toward_the_scrim_color() {
        let mut canvas = Canvas::new(1, 1);
        canvas.fill(Rgb8::new(200, 200, 200));
        canvas.dim(Rgb8::new(0, 0, 0), 0.5);
        assert_eq!(canvas.buf, [100, 100, 100]);
    }

    #[test]
    fn canvas_dim_at_zero_alpha_is_a_no_op() {
        let mut canvas = Canvas::new(1, 1);
        canvas.fill(Rgb8::new(200, 100, 50));
        canvas.dim(Rgb8::new(0, 0, 0), 0.0);
        assert_eq!(canvas.buf, [200, 100, 50]);
    }

    #[test]
    fn legend_text_and_colors_uses_each_singers_unsung_color() {
        // The legend renders on the intro screen, before anything has been
        // sung yet - it must use each singer's *unsung* (upcoming) color,
        // not their highlight color, which the viewer never actually sees
        // until a line is already playing. Deliberately distinct from
        // male_unsung here (unlike some other fixtures in this file) so a
        // regression back to highlight would actually fail this test.
        let palette = VideoPalette {
            background: Rgb8::new(5, 5, 20),
            default_unsung: Rgb8::new(230, 230, 230),
            default_highlight: Rgb8::new(255, 220, 0),
            male_unsung: Rgb8::new(200, 200, 200),
            male_highlight: Rgb8::new(255, 220, 0),
            female_unsung: Rgb8::new(210, 210, 255),
            female_highlight: Rgb8::new(255, 90, 220),
            duet_unsung: Rgb8::new(200, 255, 200),
            duet_highlight: Rgb8::new(255, 150, 0),
            preview: Rgb8::new(110, 110, 160),
            title: Rgb8::new(255, 255, 255),
            artist: Rgb8::new(160, 160, 200),
            screaming_unsung: Rgb8::new(140, 30, 20),
            screaming_highlight: Rgb8::new(255, 60, 10),
            backing_unsung: Rgb8::new(140, 190, 220),
            backing_highlight: Rgb8::new(0, 255, 255),
        };
        let (text, colors) =
            legend_text_and_colors(&palette, &[(Singer::Male, None), (Singer::Female, None)]);
        assert_eq!(text, "Male   Female");
        assert_eq!(colors.len(), text.chars().count());
        // First char of "Male" should be the male unsung color...
        assert_eq!(colors[0].r, palette.male_unsung.r);
        assert_eq!(colors[0].g, palette.male_unsung.g);
        // ...and the first char of "Female" (after "Male" + 3 spaces) the
        // female unsung color.
        let female_start = "Male   ".chars().count();
        assert_eq!(colors[female_start].r, palette.female_unsung.r);
        assert_eq!(colors[female_start].g, palette.female_unsung.g);
    }

    /// Frames of a video with Chinese, Japanese and Korean lines, in the
    /// default font and Nosifer, to look at: `SHOW_DIR=<folder> cargo test
    /// -- --ignored cjk_video_frames`.
    #[test]
    #[ignore]
    fn cjk_video_frames() {
        let dir = std::path::PathBuf::from(std::env::var("SHOW_DIR").unwrap());
        let texts = [
            "月亮代表我的心",
            "きょうは「ラーメン」が食べたい",
            "사랑해 너를 사랑해",
            "Hello 你好 world",
        ];
        let mut lines: Vec<LyricLine> = texts.iter().map(|t| LyricLine::new(*t)).collect();
        for (i, l) in lines.iter_mut().enumerate() {
            l.start = Some(6.0 + i as f64 * 3.0);
        }
        let timed = resolve_timing(&lines, Some(20.0));
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let nosifer = FontArc::try_from_slice(include_bytes!(
            "../assets/fonts/nosifer/Nosifer-Regular.ttf"
        ))
        .unwrap();
        let fonts = [
            (
                "dejavu",
                FontArc::try_from_slice(DEJAVU_REGULAR).unwrap(),
                FontArc::try_from_slice(DEJAVU_BOLD).unwrap(),
            ),
            ("nosifer", nosifer.clone(), nosifer),
        ];
        let card_end = crate::export::title_card_end(&timed);
        for (name, regular, bold) in fonts {
            let (regular, bold) = (
                crate::font_fallback::with_cjk(regular),
                crate::font_fallback::with_cjk(bold),
            );
            for t in [2.0, 7.0, 10.5] {
                let mut canvas = Canvas::new(1280, 720);
                canvas.fill(palette.background);
                render_frame(
                    &mut canvas,
                    &regular,
                    &bold,
                    &timed,
                    &[],
                    &blocks,
                    &palette,
                    Some("月亮代表我的心"),
                    Some("邓丽君"),
                    card_end,
                    t,
                    &TimingSettings::default(),
                    false,
                    None,
                );
                image::RgbImage::from_raw(1280, 720, canvas.buf)
                    .unwrap()
                    .save(dir.join(format!("video-{name}-{t:04.1}.png")))
                    .unwrap();
            }
        }
    }

    #[test]
    fn intro_countdown_dots_draw_under_the_title_card() {
        // A first line at 5.3s (e.g. after a 5s lead-in): its countdown
        // runs 1.3-5.3s, while the card is up until 5s.
        let mut lines = vec![LyricLine::new("hello")];
        lines[0].start = Some(5.3);
        let timed = resolve_timing(&lines, Some(9.0));
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let (w, h) = (320usize, 180usize);
        let render_at = |t: f64| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                Some("Song"),
                None,
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            canvas
        };
        // Non-background pixels in the dots' band near the top (around
        // h * 0.12), clear of the card's text.
        let bg = [
            palette.background.r,
            palette.background.g,
            palette.background.b,
        ];
        let dots_band = |c: &Canvas| -> usize {
            c.buf[..w * (h * 20 / 100) * 3]
                .chunks(3)
                .filter(|p| *p != bg)
                .count()
        };
        assert_eq!(dots_band(&render_at(1.0)), 0, "before the countdown");
        assert!(dots_band(&render_at(3.0)) > 0, "dots under the card");
    }

    #[test]
    fn credit_line_only_draws_when_show_credit_is_true() {
        let mut lines = vec![LyricLine::new("hello")];
        lines[0].start = Some(20.0);
        let timed = resolve_timing(&lines, Some(22.0));
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed); // 5.0, title present
        let (w, h) = (320usize, 180usize);
        let credit_row_y = h as f32 * 0.85;

        let render_at = |show_credit: bool| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                Some("Song"),
                None,
                card_end,
                1.0, // within the title card (card_end = 5.0)
                &TimingSettings::default(),
                show_credit,
                None,
            );
            canvas
        };

        assert!(
            !row_has_non_background_pixel(&render_at(false), &palette, credit_row_y),
            "the credit line must not draw when show_credit is false"
        );
        assert!(
            row_has_non_background_pixel(&render_at(true), &palette, credit_row_y),
            "the credit line should draw under the title card when show_credit is true"
        );
    }

    #[test]
    fn lerp_interpolates_correctly() {
        let a = Rgb8::new(0, 0, 0);
        let b = Rgb8::new(200, 100, 50);
        let mid = a.lerp(b, 0.5);
        assert_eq!(mid.r, 100);
        assert_eq!(mid.g, 50);
        assert_eq!(mid.b, 25);
        assert_eq!(a.lerp(b, 0.0).r, 0);
        assert_eq!(a.lerp(b, 1.0).r, 200);
    }

    #[test]
    fn countdown_lit_count_fills_final_quarter_fully() {
        // Right up to (but not including) the transition, all 4 should be lit -
        // this is the fix for dot 4 previously only flashing for an instant.
        assert_eq!(countdown_lit_count(0.0, 4.0, 0.0), 1);
        assert_eq!(countdown_lit_count(0.0, 4.0, 0.99), 1);
        assert_eq!(countdown_lit_count(0.0, 4.0, 1.0), 2);
        assert_eq!(countdown_lit_count(0.0, 4.0, 2.0), 3);
        assert_eq!(countdown_lit_count(0.0, 4.0, 3.0), 4);
        assert_eq!(countdown_lit_count(0.0, 4.0, 3.99), 4);
    }

    #[test]
    fn blocks_split_on_explicit_block_boundaries() {
        // Simulates lyrics pasted as:
        //   a
        //   b
        //   c
        //   <blank line>
        //   d
        //   e
        let mut lines = vec![
            LyricLine::new("a"),
            LyricLine::new("b"),
            LyricLine::new("c"),
            LyricLine::new("d"),
            LyricLine::new("e"),
        ];
        lines[1].starts_new_block = false;
        lines[2].starts_new_block = false;
        // lines[3] ("d") keeps the default `true` - simulating the blank line before it.
        lines[4].starts_new_block = false;

        lines[0].start = Some(0.0);
        lines[1].start = Some(2.0);
        lines[2].start = Some(4.0);
        lines[3].start = Some(6.0); // note: no big timing gap here at all -
        lines[4].start = Some(8.0); // grouping should still split, since it's blank-line-driven now.
        let timed = resolve_timing(&lines, Some(10.0));
        let blocks = group_into_blocks(&timed);
        assert_eq!(blocks, vec![vec![0, 1, 2], vec![3, 4]]);
    }

    #[test]
    fn blocks_cap_at_max_lines() {
        let mut lines: Vec<LyricLine> = (0..8)
            .map(|i| LyricLine::new(format!("line {i}")))
            .collect();
        // Simulate one single unbroken run (no blank lines at all) - should
        // still get capped into chunks of at most MAX_BLOCK_LINES.
        for l in lines.iter_mut().skip(1) {
            l.starts_new_block = false;
        }
        for (i, l) in lines.iter_mut().enumerate() {
            l.start = Some(i as f64 * 2.0);
        }
        let timed = resolve_timing(&lines, Some(20.0));
        let blocks = group_into_blocks(&timed);
        for b in &blocks {
            assert!(b.len() <= MAX_BLOCK_LINES, "block too large: {b:?}");
        }
        // All 8 indices should still be covered, in order, no gaps/dupes.
        let flat: Vec<usize> = blocks.into_iter().flatten().collect();
        assert_eq!(flat, (0..8).collect::<Vec<_>>());
    }

    #[test]
    fn current_line_wipe_fraction_is_monotonic_non_decreasing() {
        let mut lines = vec![LyricLine::new("one two three four five")];
        lines[0].start = Some(0.0);
        let timed = resolve_timing(&lines, Some(10.0));
        let line = &timed[0];

        let mut last_frac = -1.0f32;
        for i in 0..=20 {
            let t = line.sing_end * (i as f64 / 20.0);
            let frac = current_line_wipe_fraction(line, t);
            assert!(
                frac >= last_frac,
                "wipe fraction should never decrease over time"
            );
            assert!(
                (0.0..=1.0).contains(&frac),
                "wipe fraction out of range: {frac}"
            );
            last_frac = frac;
        }
        // By sing_end, the wipe should have reached (or be very close to) the end.
        assert!(
            last_frac > 0.95,
            "expected wipe to be nearly/fully complete by sing_end, got {last_frac}"
        );
    }

    #[test]
    fn wipe_fraction_reaches_word_boundaries_at_word_start_times() {
        let mut lines = vec![LyricLine::new("aa bb cc")];
        lines[0].start = Some(0.0);
        let timed = resolve_timing(&lines, Some(10.0));
        let line = &timed[0];
        let words = word_timings(line);
        // At the exact moment the 2nd word starts, the wipe should have
        // reached exactly the char-fraction where the 2nd word begins.
        let frac_at_word2_start = current_line_wipe_fraction(line, words[1].highlight_at);
        let expected = 3.0 / 8.0; // "aa " is 3 chars out of "aa bb cc" (8 chars)
        assert!(
            (frac_at_word2_start - expected).abs() < 0.01,
            "got {frac_at_word2_start}, expected ~{expected}"
        );
    }

    #[test]
    fn render_video_smoke_test_with_blocks_and_intro_countdown() {
        // Just confirms the whole pipeline (blocks, intro countdown, wipe
        // rendering) runs without panicking across a realistic multi-line,
        // multi-block, duet song. Actual ffmpeg invocation is exercised
        // separately in manual testing since it needs a real audio file.
        let raw = "Siempre pasa\nCuando\nCierro los ojos\nNunca quiero";
        let mut lines = crate::lyrics::parse_pasted_lyrics(raw);
        let starts = [20.0, 22.5, 25.0, 27.5];
        for (l, s) in lines.iter_mut().zip(starts.iter()) {
            l.start = Some(*s);
        }
        lines[2].singer = Singer::Female;
        let timed = resolve_timing(&lines, Some(30.0));
        let blocks = group_into_blocks(&timed);
        assert_eq!(blocks, vec![vec![0, 1, 2, 3]]);

        let palette = VideoPalette {
            background: Rgb8::new(5, 5, 20),
            default_unsung: Rgb8::new(230, 230, 230),
            default_highlight: Rgb8::new(255, 220, 0),
            male_unsung: Rgb8::new(230, 230, 230),
            male_highlight: Rgb8::new(255, 220, 0),
            female_unsung: Rgb8::new(210, 210, 255),
            female_highlight: Rgb8::new(255, 90, 220),
            duet_unsung: Rgb8::new(200, 255, 200),
            duet_highlight: Rgb8::new(255, 150, 0),
            preview: Rgb8::new(110, 110, 160),
            title: Rgb8::new(255, 255, 255),
            artist: Rgb8::new(160, 160, 200),
            screaming_unsung: Rgb8::new(140, 30, 20),
            screaming_highlight: Rgb8::new(255, 60, 10),
            backing_unsung: Rgb8::new(140, 190, 220),
            backing_highlight: Rgb8::new(0, 255, 255),
        };
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed); // long intro before first line at 20.0
        let mut canvas = Canvas::new(320, 180);

        // Sample across the whole song including the intro countdown window.
        let mut t = 0.0;
        while t < 30.0 {
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                Some("T"),
                Some("A"),
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            t += 0.37;
        }
    }

    /// A clip that fades in from black: the fade-in ends where it's
    /// nearly as bright as it gets.
    #[test]
    fn fade_in_end_finds_where_a_fade_from_black_ends() {
        let mut lumas: Vec<f32> = (0..10).map(|i| i as f32 * 20.0).collect();
        lumas.extend([200.0; 30]);
        assert_eq!(fade_in_end(&lumas, 10), 0.9);
    }

    /// A clip that starts bright, or is dark all the way, skips nothing.
    #[test]
    fn fade_in_end_skips_nothing_without_a_dark_start() {
        assert_eq!(fade_in_end(&[180.0, 120.0, 200.0, 190.0], 10), 0.0);
        assert_eq!(fade_in_end(&[2.0, 5.0, 10.0, 12.0], 10), 0.0);
        assert_eq!(fade_in_end(&[], 10), 0.0);
    }

    /// End to end with real ffmpeg: a 2-second clip that fades in from
    /// black, behind a 7-second song. The song starts with the fade-in,
    /// then every repeat starts after it, so the picture never goes dark
    /// again. Run with `cargo test -- --ignored repeats_skip`.
    #[test]
    #[ignore]
    fn background_video_repeats_skip_its_fade_in() {
        let dir = std::env::temp_dir().join(format!("abyssal-bg-loop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let status = crate::ffmpeg_path::command()
            .unwrap()
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=white:s=320x180:r=30:d=2,fade=t=in:st=0:d=1")
            .args(["-c:v", "mpeg4", "-q:v", "2"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        let audio = dir.join("song.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 22_050,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&audio, spec).unwrap();
        for _ in 0..22_050 * 7 {
            wav.write_sample(0i16).unwrap();
        }
        wav.finalize().unwrap();

        let out = dir.join("out.mp4");
        render_video(
            &[],
            &[],
            7.0,
            &test_palette(),
            None,
            None,
            Resolution::Hd720,
            VideoCodec::H264,
            30,
            &audio,
            Some(&Background::Video(clip.clone())),
            BackgroundFit::Cover,
            0.0,
            None,
            &out,
            &TimingSettings::default(),
            false,
            &VideoStyle::default(),
            None,
            |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();

        let frames = crate::ffmpeg_path::command()
            .unwrap()
            .args(["-loglevel", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "scale=32:18",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap()
            .stdout;
        let lumas: Vec<f32> = frames
            .as_chunks::<{ 32 * 18 }>()
            .0
            .iter()
            .map(|f| f.iter().map(|&b| b as f32).sum::<f32>() / f.len() as f32)
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(lumas.len() >= 200, "only {} frames", lumas.len());
        assert!(lumas[0] < 60.0, "the song should start with the fade-in");
        let darkest_after = lumas[36..].iter().copied().fold(255.0f32, f32::min);
        assert!(
            darkest_after > 200.0,
            "went dark on a repeat: {darkest_after}"
        );
    }

    /// Real ffmpeg: a 5-second clip that fades in over its first second,
    /// sampled once a second for the hard-to-read check.
    #[test]
    #[ignore]
    fn sample_background_video_takes_one_frame_a_second() {
        let dir = std::env::temp_dir().join(format!("abyssal-bg-scan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mp4");
        let status = crate::ffmpeg_path::command()
            .unwrap()
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=white:s=320x180:r=30:d=5,fade=t=in:st=0:d=1")
            .args(["-c:v", "mpeg4", "-q:v", "2"])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        let samples = sample_background_video(
            &clip,
            64,
            36,
            1.0,
            1200.0,
            BackgroundFit::Cover,
            Rgb8::new(0, 0, 0),
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((samples.w, samples.h), (64, 36));
        assert!(
            (5..=6).contains(&samples.frames.len()),
            "{}",
            samples.frames.len()
        );
        assert!(samples.frames.iter().all(|f| f.len() == 64 * 36 * 3));
        // Taken from about the middle of the first second: mid-fade.
        assert!(samples.frames[0][0] < 200, "{}", samples.frames[0][0]);
        assert!(samples.frames[2][0] > 240);
        assert!(
            (0.5..=1.2).contains(&samples.repeat_from),
            "{}",
            samples.repeat_from
        );
    }

    /// Real ffmpeg: cancelling part-way stops the export with
    /// [`crate::cancel::Cancelled`] and leaves no half-written video.
    #[test]
    #[ignore]
    fn a_cancelled_video_export_stops_and_leaves_no_file() {
        let dir = std::env::temp_dir().join(format!("abyssal-cancel-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("song.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 22_050,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&audio, spec).unwrap();
        for _ in 0..22_050 * 60 {
            wav.write_sample(0i16).unwrap();
        }
        wav.finalize().unwrap();
        let out = dir.join("out.mp4");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut calls = 0;
        let started = std::time::Instant::now();
        let r = render_video(
            &[],
            &[],
            60.0,
            &test_palette(),
            None,
            None,
            Resolution::Hd720,
            VideoCodec::H264,
            30,
            &audio,
            None,
            BackgroundFit::Cover,
            0.0,
            None,
            &out,
            &TimingSettings::default(),
            false,
            &VideoStyle::default(),
            None,
            |_| {
                // Progress comes once a second of video: cancel after 3.
                calls += 1;
                if calls == 3 {
                    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
            &cancel,
        );
        let elapsed = started.elapsed();
        let e = r.expect_err("should stop");
        assert!(crate::cancel::is_cancelled(&e), "{e:#}");
        assert!(!out.exists(), "the half-written video should be gone");
        assert!(elapsed.as_secs() < 30, "took {elapsed:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real ffmpeg: when ffmpeg fails, its own message still reaches the
    /// error (its output is read as it comes, see `render_video`).
    #[test]
    #[ignore]
    fn a_failed_video_export_reports_what_ffmpeg_said() {
        let dir = std::env::temp_dir().join(format!("abyssal-fail-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("song.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 22_050,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(&audio, spec).unwrap();
        for _ in 0..22_050 {
            wav.write_sample(0i16).unwrap();
        }
        wav.finalize().unwrap();
        let out = dir.join("no-such-folder").join("out.mp4");
        let e = render_video(
            &[],
            &[],
            1.0,
            &test_palette(),
            None,
            None,
            Resolution::Hd720,
            VideoCodec::H264,
            30,
            &audio,
            None,
            BackgroundFit::Cover,
            0.0,
            None,
            &out,
            &TimingSettings::default(),
            false,
            &VideoStyle::default(),
            None,
            |_| {},
            &std::sync::atomic::AtomicBool::new(false),
        )
        .expect_err("can't write there");
        let text = format!("{e:#}");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("ffmpeg failed"), "{text}");
        assert!(text.contains("No such file or directory"), "{text}");
    }

    fn test_palette() -> VideoPalette {
        VideoPalette {
            background: Rgb8::new(5, 5, 20),
            default_unsung: Rgb8::new(230, 230, 230),
            default_highlight: Rgb8::new(255, 220, 0),
            male_unsung: Rgb8::new(230, 230, 230),
            male_highlight: Rgb8::new(255, 220, 0),
            female_unsung: Rgb8::new(210, 210, 255),
            female_highlight: Rgb8::new(255, 90, 220),
            duet_unsung: Rgb8::new(200, 255, 200),
            duet_highlight: Rgb8::new(255, 150, 0),
            preview: Rgb8::new(110, 110, 160),
            title: Rgb8::new(255, 255, 255),
            artist: Rgb8::new(160, 160, 200),
            screaming_unsung: Rgb8::new(140, 30, 20),
            screaming_highlight: Rgb8::new(255, 60, 10),
            backing_unsung: Rgb8::new(140, 190, 220),
            backing_highlight: Rgb8::new(0, 255, 255),
        }
    }

    /// True if the leftmost countdown dot's center pixel (see
    /// [`draw_countdown_dots`]'s geometry) is still exactly the background
    /// color - i.e. nothing was drawn there.
    fn countdown_dot_area_is_untouched(canvas: &Canvas, palette: &VideoPalette) -> bool {
        let w = canvas.w as f32;
        let h = canvas.h as f32;
        let cy = (h * 0.12).round() as usize;
        let cx = (w / 2.0 + (0.0 - 1.5) * (h * 0.05)).round() as usize;
        let idx = (cy * canvas.w + cx) * 3;
        canvas.buf[idx] == palette.background.r
            && canvas.buf[idx + 1] == palette.background.g
            && canvas.buf[idx + 2] == palette.background.b
    }

    /// True if any pixel in the horizontal row at `y` differs from the
    /// background color - i.e. something was actually drawn there.
    fn row_has_non_background_pixel(canvas: &Canvas, palette: &VideoPalette, y: f32) -> bool {
        let row = (y.round() as usize).min(canvas.h.saturating_sub(1));
        (0..canvas.w).any(|x| {
            let idx = (row * canvas.w + x) * 3;
            canvas.buf[idx] != palette.background.r
                || canvas.buf[idx + 1] != palette.background.g
                || canvas.buf[idx + 2] != palette.background.b
        })
    }

    /// The highest red-channel value anywhere in row `y` - used to gauge
    /// fade opacity without needing to know a font's exact glyph coverage
    /// at a specific pixel: `blend_pixel`'s blend is monotonic in opacity
    /// for any fixed coverage, so the most-covered pixel's own value still
    /// scales down as the text's overall opacity drops, even though
    /// *which* pixel that is doesn't change.
    fn max_red_in_row(canvas: &Canvas, y: f32) -> u8 {
        let row = (y.round() as usize).min(canvas.h.saturating_sub(1));
        (0..canvas.w)
            .map(|x| canvas.buf[(row * canvas.w + x) * 3])
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn a_backing_line_renders_in_its_own_lane_only_during_its_display_window() {
        let mut lines = vec![LyricLine::new("hello world"), LyricLine::new("next one")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(8.0);
        // Backing line spanning *across* both main lines - 6.0..10.0.
        let mut bl = LyricLine::new("hey there");
        bl.is_backing = true;
        bl.start = Some(6.0);
        bl.sing_end_override = Some(10.0);
        bl.singer = Singer::Backing;
        lines.push(bl);
        let settings = TimingSettings::default();
        let timed = resolve_timing(&lines, Some(20.0));
        let backing = crate::lyrics::resolve_backing_track(&lines, &settings);
        assert_eq!(timed.len(), 2);
        assert_eq!(backing.len(), 1);
        let blocks = group_into_blocks(&timed);

        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let (w, h) = (320usize, 180usize);
        // Text is drawn on a baseline, so look a little above it.
        let lane_y = h as f32 * (BACKING_LANE_Y - BACKING_LANE_FONT * 0.35);

        let render_at = |t: f64| {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &backing,
                &blocks,
                &palette,
                None,
                None,
                card_end,
                t,
                &settings,
                false,
                None,
            );
            canvas
        };

        // Well before its lead-in - nothing in the lane.
        assert!(!row_has_non_background_pixel(
            &render_at(2.0),
            &palette,
            lane_y
        ));
        // During its lead-in (shown early, unsung) and while sung, across
        // the main-line boundary at 8.0.
        assert!(row_has_non_background_pixel(
            &render_at(5.5),
            &palette,
            lane_y
        ));
        assert!(row_has_non_background_pixel(
            &render_at(7.0),
            &palette,
            lane_y
        ));
        assert!(row_has_non_background_pixel(
            &render_at(9.0),
            &palette,
            lane_y
        ));
        // Long after it's finished and lingered - gone again.
        assert!(!row_has_non_background_pixel(
            &render_at(14.0),
            &palette,
            lane_y
        ));
    }

    #[test]
    fn no_countdown_dots_after_the_last_line_even_with_a_long_silent_tail() {
        // Regression: a long stretch of silence after the *last* line (e.g.
        // a long instrumental outro) must not draw the countdown dots -
        // there's no next line to count into.
        let mut lines = vec![LyricLine::new("hi")];
        lines[0].start = Some(0.0);
        let timed = resolve_timing(&lines, Some(30.0)); // huge trailing silence
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let mut canvas = Canvas::new(320, 180);
        canvas.fill(palette.background);

        // "hi" sings for ~1.2s, so with a 30s total duration the countdown
        // window (were it not suppressed) would be [26.0, 30.0) - sample
        // well inside that window, still within the line's own [0, 30) span.
        render_frame(
            &mut canvas,
            &regular,
            &bold,
            &timed,
            &[],
            &blocks,
            &palette,
            None,
            None,
            card_end,
            28.0,
            &TimingSettings::default(),
            false,
            None,
        );

        assert!(
            countdown_dot_area_is_untouched(&canvas, &palette),
            "no countdown dot should be drawn after the last line"
        );
    }

    #[test]
    fn countdown_dots_still_show_for_a_real_mid_song_gap() {
        // Sanity check alongside the test above: only the end-of-song case
        // changed - a long gap *between* two real lines still draws dots.
        let mut lines = vec![LyricLine::new("hi"), LyricLine::new("there")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(20.0); // huge mid-song gap
        let timed = resolve_timing(&lines, Some(22.0));
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let mut canvas = Canvas::new(320, 180);
        canvas.fill(palette.background);

        render_frame(
            &mut canvas,
            &regular,
            &bold,
            &timed,
            &[],
            &blocks,
            &palette,
            None,
            None,
            card_end,
            18.0,
            &TimingSettings::default(),
            false,
            None,
        );

        assert!(
            !countdown_dot_area_is_untouched(&canvas, &palette),
            "expected a countdown dot to be drawn for a real mid-song gap"
        );
    }

    #[test]
    fn upcoming_line_stays_hidden_before_the_countdown_then_appears_once_it_starts() {
        // Same fixture as the test above (cd_start works out to 20.0 - 4.0 =
        // 16.0) - "there" (block slot 1, the not-yet-started line) should
        // still be hidden at t=10.0 (mid-gap, before the countdown itself
        // starts) but visible at t=18.0 (during the countdown), so the
        // singer can read it ahead of time rather than only once it starts
        // being sung. `LyricLine::new` defaults `starts_new_block` to true
        // (only `parse_pasted_lyrics` groups consecutive lines together),
        // so it's forced false here - otherwise these two end up in
        // separate one-line blocks regardless of the gap between them, and
        // "there" would never be part of the same rendered block as "hi"
        // for hide_upcoming to have any visible effect on.
        let mut lines = vec![LyricLine::new("hi"), LyricLine::new("there")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(20.0);
        lines[1].starts_new_block = false;
        let timed = resolve_timing(&lines, Some(22.0));
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let (w, h) = (320usize, 180usize);
        // Matches render_frame's own block-layout formula for a 2-line
        // block, slot 1 (the second line's row) - `y` there is a text
        // *baseline*, not a vertical center, so this samples a row a bit
        // above it (within the glyph body) rather than right on the
        // baseline itself, which "there" (no descenders) would put right
        // at the bottom edge of the ink, if not just past it.
        let line_height = h as f32 * 0.11;
        let font_size = h as f32 * 0.055;
        let start_y = h as f32 * 0.5 - line_height + line_height * 0.5;
        let upcoming_row_y = start_y + line_height - font_size * 0.4;

        let render_at = |t: f64| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                None,
                None,
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            canvas
        };

        let before_countdown = render_at(10.0);
        assert!(
            !row_has_non_background_pixel(&before_countdown, &palette, upcoming_row_y),
            "the upcoming line should still be hidden before the countdown starts"
        );

        let during_countdown = render_at(18.0);
        assert!(
            row_has_non_background_pixel(&during_countdown, &palette, upcoming_row_y),
            "the upcoming line should be revealed once the countdown starts"
        );
    }

    #[test]
    fn mid_song_countdown_reveals_the_next_line_even_when_it_starts_a_new_block() {
        // The realistic case (unlike the fixture above, `starts_new_block`
        // is left at its default `true` for both lines - see
        // `countdown_dots_still_show_for_a_real_mid_song_gap`, which uses
        // this same fixture and already confirms the dots show): a real
        // gap almost always falls at a section boundary, so "there" is in
        // a *different* one-line block than "hi" - group_into_blocks
        // gives [[0], [1]], not [[0, 1]]. The reveal must still work here,
        // not only when both happen to share one block.
        let mut lines = vec![LyricLine::new("hi"), LyricLine::new("there")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(20.0);
        let timed = resolve_timing(&lines, Some(22.0));
        let blocks = group_into_blocks(&timed);
        assert_eq!(
            blocks,
            vec![vec![0], vec![1]],
            "sanity check: separate blocks"
        );
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let (w, h) = (320usize, 180usize);
        // "there" ends up in its own single-line block, so its row is at
        // exactly h*0.5 (same formula as the intro test's single-line
        // fixture), not offset by a slot within a shared block.
        let font_size = h as f32 * 0.055;
        let next_line_row_y = h as f32 * 0.5 - font_size * 0.4;

        let render_at = |t: f64| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                None,
                None,
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            canvas
        };

        let before_countdown = render_at(10.0);
        assert!(
            !row_has_non_background_pixel(&before_countdown, &palette, next_line_row_y),
            "\"there\" should still be hidden before the countdown starts"
        );

        let during_countdown = render_at(18.0);
        assert!(
            row_has_non_background_pixel(&during_countdown, &palette, next_line_row_y),
            "\"there\" should be revealed once the countdown starts, even in its own block"
        );
    }

    #[test]
    fn already_sung_line_fades_out_gradually_instead_of_blanking_at_once() {
        // "there" doesn't start until t=20.0, so every sample time below
        // (all well under that) still has "hi" as the *current* line,
        // exercising the `Ordering::Equal` "just finished, now fading"
        // path rather than `Ordering::Less` - both call the exact same
        // `sung_line_fade_alpha`/render position, so this still directly
        // proves the fade is actually wired into rendering (its own pure
        // math is covered separately in lyrics.rs's tests).
        let mut lines = vec![LyricLine::new("hi"), LyricLine::new("there")];
        lines[0].start = Some(0.0);
        lines[1].start = Some(20.0);
        lines[1].starts_new_block = false;
        let timed = resolve_timing(&lines, Some(30.0));
        let sing_end = timed[0].sing_end;
        let blocks = group_into_blocks(&timed);
        assert_eq!(blocks, vec![vec![0, 1]], "sanity check: one shared block");
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let (w, h) = (320usize, 180usize);
        // Slot 0 of a 2-line block - see the shared block-layout formula
        // used throughout this file's own render_frame/draw_upcoming_block_preview.
        let line_height = h as f32 * 0.11;
        let font_size = h as f32 * 0.055;
        let start_y = h as f32 * 0.5 - line_height + line_height * 0.5;
        let already_sung_row_y = start_y - font_size * 0.4;

        let render_at = |t: f64| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                None,
                None,
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            canvas
        };

        let full = max_red_in_row(&render_at(sing_end + 0.1), already_sung_row_y);
        let midway = max_red_in_row(
            &render_at(
                sing_end
                    + crate::lyrics::SUNG_FADE_LINGER_SECS
                    + crate::lyrics::SUNG_FADE_DURATION_SECS / 2.0,
            ),
            already_sung_row_y,
        );
        let faded = max_red_in_row(
            &render_at(
                sing_end
                    + crate::lyrics::SUNG_FADE_LINGER_SECS
                    + crate::lyrics::SUNG_FADE_DURATION_SECS
                    + 1.0,
            ),
            already_sung_row_y,
        );

        assert!(
            full > midway,
            "expected the line to be more opaque right after finishing ({full}) than midway \
             through its fade ({midway})"
        );
        assert!(
            midway > faded,
            "expected the line to be more opaque midway through its fade ({midway}) than once \
             fully faded ({faded})"
        );
        assert_eq!(
            faded, palette.background.r,
            "expected the line to have faded all the way back to the background color"
        );
    }

    /// Builds the fixture `rolling_preview_rolls_into_a_freed_slot_across_a_short_gap`
    /// and its long-gap negative-control variant share: "hi" (slot 0)
    /// fully fades by t=5.25 (sing_end 1.0 + LINGER 2.5 + FADE 1.75), while
    /// "there" (slot 1, sing_end 2.5) is still current and only partway
    /// through its own fade at t=5.5 - so slot 0 is freed but slot 1 isn't,
    /// exactly the "top line gone, second line still fading" moment the
    /// rolling hand-off is for. `next_start` is the only difference between
    /// the short-gap (rolls in) and long-gap (doesn't) cases.
    fn rolling_preview_fixture(next_start: f64) -> (Vec<TimedLine>, Vec<Vec<usize>>) {
        let mut lines = vec![
            LyricLine::new("hi"),
            LyricLine::new("there"),
            LyricLine::new("friend"),
        ];
        lines[0].start = Some(0.0);
        lines[0].sing_end_override = Some(1.0);
        lines[1].start = Some(2.0);
        lines[1].sing_end_override = Some(2.5);
        lines[1].starts_new_block = false; // keep "hi"/"there" in one block
        lines[2].start = Some(next_start);
        let timed = resolve_timing(&lines, Some((next_start + 5.0).max(20.0)));
        let blocks = group_into_blocks(&timed);
        assert_eq!(
            blocks[0],
            vec![0, 1],
            "sanity check: \"hi\"/\"there\" share one block"
        );
        (timed, blocks)
    }

    #[test]
    fn rolling_preview_rolls_into_a_freed_slot_across_a_short_gap_but_not_a_long_one() {
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let (w, h) = (320usize, 180usize);
        let line_height = h as f32 * 0.11;
        let font_size = h as f32 * 0.055;
        // Slot 0 of a 2-line block - same formula used throughout this
        // file's own rendering and other tests.
        let start_y = h as f32 * 0.5 - line_height + line_height * 0.5;
        let slot0_row_y = start_y - font_size * 0.4;
        let t = 5.5;

        let render = |timed: &[TimedLine], blocks: &[Vec<usize>]| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            let card_end = crate::export::title_card_end(timed);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                timed,
                &[],
                blocks,
                &palette,
                None,
                None,
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            canvas
        };

        // Short gap: "there".sing_end (2.5) to "friend".start (7.0) is a
        // 4.5s gap - under the 5s countdown threshold, so "friend" should
        // roll into "hi"'s now-empty slot 0.
        let (short_timed, short_blocks) = rolling_preview_fixture(7.0);
        let short_canvas = render(&short_timed, &short_blocks);
        assert!(
            row_has_non_background_pixel(&short_canvas, &palette, slot0_row_y),
            "expected \"friend\" to roll into slot 0 across the short gap"
        );

        // Long gap: 20.0 - 2.5 = 17.5s - a real countdown-worthy gap, which
        // the dedicated reveal mechanism owns instead - slot 0 must stay
        // empty here, not also show a rolled-in preview.
        let (long_timed, long_blocks) = rolling_preview_fixture(20.0);
        let long_canvas = render(&long_timed, &long_blocks);
        assert!(
            !row_has_non_background_pixel(&long_canvas, &palette, slot0_row_y),
            "slot 0 should stay empty across a real countdown-worthy gap, not roll anything in"
        );
    }

    #[test]
    fn intro_countdown_also_reveals_the_first_line_once_it_starts() {
        // No title/artist/second-singer, so the title card never fires
        // (`has_title_card` is false) and this falls straight through to
        // the intro-countdown branch - card_end = first.start.min(5.0) = 5.0,
        // so cd_start works out to the same 20.0 - 4.0 = 16.0 as the
        // mid-song fixtures above.
        let mut lines = vec![LyricLine::new("hello")];
        lines[0].start = Some(20.0);
        let timed = resolve_timing(&lines, Some(22.0));
        let blocks = group_into_blocks(&timed);
        let palette = test_palette();
        let regular = FontArc::try_from_slice(DEJAVU_REGULAR).unwrap();
        let bold = FontArc::try_from_slice(DEJAVU_BOLD).unwrap();
        let card_end = crate::export::title_card_end(&timed);
        let (w, h) = (320usize, 180usize);
        // Single-line block, so render_frame's own start_y formula
        // collapses to exactly h*0.5 - sampled a bit above that (the
        // baseline itself) to land within the glyph body, same reasoning
        // as the mid-song reveal test above.
        let font_size = h as f32 * 0.055;
        let first_line_row_y = h as f32 * 0.5 - font_size * 0.4;

        let render_at = |t: f64| -> Canvas {
            let mut canvas = Canvas::new(w, h);
            canvas.fill(palette.background);
            render_frame(
                &mut canvas,
                &regular,
                &bold,
                &timed,
                &[],
                &blocks,
                &palette,
                None,
                None,
                card_end,
                t,
                &TimingSettings::default(),
                false,
                None,
            );
            canvas
        };

        let before_countdown = render_at(10.0);
        assert!(
            !row_has_non_background_pixel(&before_countdown, &palette, first_line_row_y),
            "the first line should still be hidden before the intro countdown starts"
        );

        let during_countdown = render_at(18.0);
        assert!(
            !countdown_dot_area_is_untouched(&during_countdown, &palette),
            "expected a countdown dot to be drawn during the intro countdown"
        );
        assert!(
            row_has_non_background_pixel(&during_countdown, &palette, first_line_row_y),
            "the first line should be revealed once the intro countdown starts"
        );
    }
}
