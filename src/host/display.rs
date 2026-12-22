//! The singer screen: what the TV / projector shows. A window of its own
//! (made fullscreen on the TV), drawn with nothing but the picture - no
//! buttons, no mouse cursor. Between songs it shows who's up next; when
//! nothing's queued, the rotation and how to get on it.
//!
//! The same drawing is used for the small preview in the operator's
//! window, so what the operator sees is what the room sees.
//!
//! While a phone room is open, the "Up next" and idle screens also show
//! its QR code in a corner, so guests can join between songs (never over a
//! song's picture).

use super::layout::{self, Say, Word, WordLayout};
use super::reactions::{self, Tally};
use egui::{Align2, Color32, FontId, Rect, TextureHandle};

/// What's on the singer screen.
pub enum Screen<'a> {
    /// A song is playing: its picture (CDG graphics or video).
    Picture {
        tex: Option<&'a TextureHandle>,
        /// Why there's no picture, if there isn't one.
        error: Option<&'a str>,
        labels: Labels<'a>,
    },
    /// A song is loading or about to start.
    UpNext {
        singer: &'a str,
        /// Their photo, if they added one from their phone. Two, side by
        /// side, for a duet.
        photos: &'a [TextureHandle],
        title: &'a str,
        artist: &'a str,
        /// Seconds until it starts by itself.
        countdown: Option<u32>,
        /// A birthday or first time to celebrate (see `celebrate.rs`).
        cheers: &'a super::celebrate::Cheers,
    },
    /// A song just ended: the crowd's cheers for it.
    Cheers {
        singer: &'a str,
        song: &'a str,
        tally: Tally,
        /// Phones in the room.
        phones: usize,
    },
    /// Nothing playing: the next few singers, and the background music.
    Idle {
        next: &'a [String],
        music: Option<&'a str>,
    },
    /// Picking someone at random: the wheel (or reel) of names.
    Pick(super::wheel::View<'a>),
}

/// The small labels during a song, if the host wants them.
#[derive(Clone, Copy, Default)]
pub struct Labels<'a> {
    pub singing: Option<&'a str>,
    pub next: Option<&'a str>,
    /// The song has only just started. A picture that fills the screen (a
    /// video) has no room beside it, so there the labels show only now,
    /// before the words begin.
    pub intro: bool,
}

pub const ACCENT: Color32 = Color32::from_rgb(120, 200, 255);
/// A singer's photo on the "Up next" screen, as a share of the height, and
/// the gap between a duet's two.
const PHOTO_SIDE: f32 = 0.28;
const PHOTO_GAP: f32 = 0.04;

/// How wide `n` photos side by side are, as a share of the height.
fn photos_width(n: usize) -> f32 {
    n as f32 * PHOTO_SIDE + n.saturating_sub(1) as f32 * PHOTO_GAP
}

/// Centered text, smaller if it would be wider than 90% of the screen (a
/// duet's two long names).
pub fn text_to_fit(
    painter: &egui::Painter,
    rect: Rect,
    at: egui::Pos2,
    text: &str,
    mut font: FontId,
    color: Color32,
) -> Rect {
    let width = painter
        .layout_no_wrap(text.to_string(), font.clone(), color)
        .size()
        .x;
    let fits = rect.width() * 0.9;
    if width > fits {
        font.size *= fits / width;
    }
    painter.text(at, Align2::CENTER_CENTER, text, font, color)
}

/// The host's own look between songs (see `look.rs`).
pub struct Look<'a> {
    pub backdrop: Option<&'a TextureHandle>,
    /// The host's pictures over it, the last on top (see `collage.rs`).
    pub pictures: &'a [super::slides::Shown],
    /// The picture covers the screen (or all of it shows, with bars).
    pub fill: bool,
    pub brightness_pct: u8,
    /// Empty: none.
    pub title: &'a str,
    /// Say how to sign up.
    pub invite: bool,
    /// Where the words go while nobody's up.
    pub words: WordLayout,
    /// There's a scrolling line: the bottom is kept free for it.
    pub line: bool,
    /// There's a line of who's coming up during songs: the song is made
    /// smaller to leave the bottom free for it.
    pub ticker: bool,
    /// The picture and the line also show between two singers ("Up next"
    /// and the crowd's card), not only while nobody's up.
    pub between_singers: bool,
    /// How far everything stays from the edges, in percent of the screen,
    /// for a TV that cuts them off.
    pub margin_pct: u8,
    /// How dark the box behind words over a picture is, in percent. Lighter
    /// than [`BOX_PCT`], the letters get a dark outline as it fades.
    pub box_pct: u8,
}

impl Look<'_> {
    /// Whether the picture and the line show on this screen (never over a
    /// song).
    pub fn shows_on(&self, screen: &Screen) -> bool {
        match screen {
            Screen::Idle { .. } => true,
            Screen::UpNext { .. } | Screen::Cheers { .. } => self.between_singers,
            // The wheel has the screen to itself.
            Screen::Picture { .. } | Screen::Pick(_) => false,
        }
    }

    #[cfg(test)]
    pub fn plain() -> Look<'static> {
        Look {
            backdrop: None,
            pictures: &[],
            fill: true,
            brightness_pct: 100,
            title: "Karaoke",
            invite: true,
            words: WordLayout::default(),
            line: false,
            ticker: false,
            between_singers: false,
            margin_pct: 0,
            box_pct: BOX_PCT,
        }
    }
}

/// The box's darkness to begin with: words read on any picture.
pub const BOX_PCT: u8 = 73;

/// The part of the screen the TV really shows.
pub fn visible(rect: Rect, look: &Look) -> Rect {
    rect.shrink2(rect.size() * look.margin_pct.min(MAX_MARGIN_PCT) as f32 / 100.0)
}

/// The widest margin offered.
pub const MAX_MARGIN_PCT: u8 = 10;

/// Where the scrolling line goes.
pub fn line_band(rect: Rect, look: &Look) -> Rect {
    let rect = visible(rect, look);
    let top = rect.bottom() - rect.height() * super::look::LINE_HEIGHT;
    Rect::from_min_max(egui::pos2(rect.left(), top), rect.max)
}

/// Where the line of who's coming up goes during songs.
pub fn ticker_band(rect: Rect, look: &Look) -> Rect {
    let rect = visible(rect, look);
    let top = rect.bottom() - rect.height() * super::look::TICKER_HEIGHT;
    Rect::from_min_max(egui::pos2(rect.left(), top), rect.max)
}

/// The part of the screen everything but the host's picture and the
/// scrolling line goes in.
fn inside(rect: Rect, screen: &Screen, look: &Look) -> Rect {
    match screen {
        Screen::Picture { .. } if look.ticker => {
            let mut r = visible(rect, look);
            r.max.y = ticker_band(rect, look).top();
            r
        }
        _ if look.shows_on(screen) => own_area(rect, look),
        _ => visible(rect, look),
    }
}

/// The part of the screen the host's own words and pictures go in: above
/// the scrolling line, if there's one.
pub fn own_area(rect: Rect, look: &Look) -> Rect {
    let mut r = visible(rect, look);
    if look.line {
        r.max.y = line_band(rect, look).top();
    }
    r
}

/// Where things ended up, for the cheers to keep clear of.
pub struct Drawn {
    /// The part of the screen in use.
    pub inside: Rect,
    /// The QR codes and the labels.
    pub taken: Vec<Rect>,
}

/// One QR code guests can scan, with what it's for.
#[derive(Clone, Copy)]
pub struct Card<'a> {
    pub qr: &'a TextureHandle,
    pub caption: &'a str,
}

/// A corner of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

/// The codes guests scan (between songs, and during them if the host
/// wants), the first going in `corner`, and how they look.
pub struct Codes<'a> {
    pub cards: Vec<Card<'a>>,
    /// A phone room is open (the idle screen then says to scan).
    pub room_open: bool,
    /// Each code's size, in percent of the screen's height.
    pub size_pct: u8,
    /// The white card's brightness, in percent.
    pub brightness_pct: u8,
    /// The first code's corner; the others take the next ones round.
    pub corner: Corner,
    /// Show them over a song's picture too.
    pub during_songs: bool,
    /// The card's color, before dimming.
    pub color: [u8; 3],
}

impl Codes<'_> {
    #[cfg(test)]
    pub fn none() -> Codes<'static> {
        Codes {
            cards: Vec::new(),
            room_open: false,
            size_pct: 22,
            brightness_pct: 100,
            corner: Corner::BottomRight,
            during_songs: true,
            color: [255, 255, 255],
        }
    }
}

/// Draws the screen into `rect`. Text sizes follow the rect's height, so it
/// reads the same on the TV and in the little preview.
pub fn draw(
    painter: &egui::Painter,
    rect: Rect,
    screen: &Screen,
    codes: &Codes,
    look: &Look,
) -> Drawn {
    // Nothing spills outside the screen (the operator's preview is small).
    let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    let backdrop = look.backdrop.filter(|_| look.shows_on(screen));
    if let Some(tex) = backdrop {
        draw_backdrop(painter, rect, tex, look);
    }
    let rect = inside(rect, screen, look);
    let mut over_picture = backdrop.is_some();
    if look.shows_on(screen) {
        let t = super::slides::clock();
        for p in look.pictures {
            over_picture = true;
            p.draw(painter, rect, t, light(look));
        }
    }
    // Over a picture, the text gets a dark panel behind it, as big as it
    // turns out to be, or an outline, so it reads on any picture.
    let panel = over_picture.then(|| painter.add(egui::Shape::Noop));
    let mut text = Rect::NOTHING;
    // Words with a box of their own, and the room round them in it.
    let mut boxes: Vec<(Rect, f32)> = Vec::new();
    let dim = dim(over_picture);
    let cards_show = match screen {
        Screen::Picture { .. } => codes.during_songs,
        // Nothing in the corners over the wheel.
        Screen::Pick(_) => false,
        _ => true,
    };
    let mut taken = Vec::new();
    if cards_show {
        taken = card_layout(rect, codes.cards.len(), codes.size_pct, codes.corner, 0.0).0;
    }
    let h = rect.height().max(1.0);
    let big = FontId::proportional((h * 0.09).max(8.0));
    let mid = FontId::proportional((h * 0.055).max(6.0));
    let small = FontId::proportional((h * 0.04).max(5.0));
    let c = rect.center();
    match screen {
        Screen::Picture { tex, error, labels } => {
            if let Some(tex) = tex {
                let [w, th] = tex.size();
                let aspect = w as f32 / th.max(1) as f32;
                // Fit inside, keeping the shape (black bars, no stretch).
                let mut size = egui::vec2(rect.width(), rect.width() / aspect);
                if size.y > rect.height() {
                    size = egui::vec2(rect.height() * aspect, rect.height());
                }
                let r = Rect::from_center_size(c, size);
                painter.image(
                    tex.id(),
                    r,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                let labels = draw_labels(painter, rect, r, labels, &taken, look.box_pct);
                taken.extend(labels);
            }
            if let Some(e) = error {
                painter.text(
                    rect.center_bottom() - egui::vec2(0.0, h * 0.06),
                    Align2::CENTER_BOTTOM,
                    *e,
                    small,
                    Color32::GRAY,
                );
            }
        }
        Screen::UpNext {
            singer,
            photos,
            title,
            artist,
            countdown,
            cheers,
        } => {
            if !cheers.is_empty() {
                // Behind everything else, on a clock that keeps running.
                let t = painter.ctx().input(|i| i.time);
                super::celebrate::draw_confetti(painter, rect, t);
                text |= super::celebrate::draw_banner(painter, rect, cheers);
            }
            // With a photo, it goes on top and the text moves down.
            let left = c.x - h * photos_width(photos.len()) / 2.0;
            for (i, tex) in photos.iter().enumerate() {
                let side = h * PHOTO_SIDE;
                let r = Rect::from_min_size(
                    egui::pos2(
                        left + i as f32 * h * (PHOTO_SIDE + PHOTO_GAP),
                        c.y - h * 0.27 - side / 2.0,
                    ),
                    egui::vec2(side, side),
                );
                let round = side * 0.12;
                painter.add(
                    egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(
                        tex.id(),
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    ),
                );
                text |= r;
                painter.rect_stroke(
                    r,
                    round,
                    egui::Stroke::new((h * 0.006).max(1.0), ACCENT),
                    egui::StrokeKind::Outside,
                );
            }
            let c = if photos.is_empty() {
                c
            } else {
                c + egui::vec2(0.0, h * 0.12)
            };
            text |= painter.text(
                c - egui::vec2(0.0, h * 0.2),
                Align2::CENTER_CENTER,
                "Up next",
                mid.clone(),
                dim,
            );
            text |= text_to_fit(
                painter,
                rect,
                c - egui::vec2(0.0, h * 0.07),
                singer,
                big,
                ACCENT,
            );
            text |= painter.text(
                c + egui::vec2(0.0, h * 0.07),
                Align2::CENTER_CENTER,
                *title,
                mid.clone(),
                Color32::WHITE,
            );
            text |= painter.text(
                c + egui::vec2(0.0, h * 0.15),
                Align2::CENTER_CENTER,
                *artist,
                small.clone(),
                Color32::LIGHT_GRAY,
            );
            if let Some(n) = countdown {
                text |= painter.text(
                    c + egui::vec2(0.0, h * 0.3),
                    Align2::CENTER_CENTER,
                    format!("Starting in {n}"),
                    small,
                    dim,
                );
            }
        }
        Screen::Cheers {
            singer,
            song,
            tally,
            phones,
        } => text |= reactions::draw_card(painter, rect, singer, song, tally, *phones),
        Screen::Pick(view) => text |= super::wheel::draw(painter, rect, view),
        Screen::Idle { next, music } => {
            let say = Say {
                next,
                music: *music,
                room_open: codes.room_open,
            };
            // Usually the title and the line under it share a box.
            let together = look.words.together();
            for w in Word::ALL {
                let spot = look.words.spot(w);
                let Some(b) = layout::block(painter, rect, w, spot, look, &say, dim) else {
                    continue;
                };
                match w {
                    Word::Title | Word::Invite if together => text |= b.rect,
                    Word::Title | Word::Invite => boxes.push((b.rect, h * layout::PAD)),
                    Word::Music => boxes.push((b.rect, h * 0.015)),
                }
                b.paint(painter);
            }
        }
    }
    if let Some(panel) = panel {
        if text.is_positive() {
            boxes.insert(0, (text, h * 0.04));
        }
        let mut behind: Vec<egui::Shape> = boxes
            .into_iter()
            .map(|(r, pad)| panel_behind(r, pad, look.box_pct))
            .collect();
        behind.extend(outlines(painter, panel, look.box_pct));
        painter.set(panel, egui::Shape::Vec(behind));
    }
    if !codes.cards.is_empty() && cards_show {
        // A photo sits at the top in the middle: codes in a top corner
        // keep clear of it.
        let clear = match screen {
            Screen::UpNext { photos, .. } if !photos.is_empty() => {
                h * (photos_width(photos.len()) / 2.0 + 0.02)
            }
            _ => 0.0,
        };
        draw_cards(painter, rect, codes, clear);
    }
    Drawn {
        inside: rect,
        taken,
    }
}

/// The narrowest black bar a label goes in, as a share of the height. (A
/// CD+G on a widescreen TV leaves 0.19 each side.)
const MIN_BAR: f32 = 0.13;

/// Who's singing (top left) and who's next (top right), in the black bars
/// beside the song's picture `pic`, so never over the words. With no bars,
/// over the picture's corners while the song starts. Below a QR code in
/// the same corner; left out if there's no room. Returns where they are.
fn draw_labels(
    painter: &egui::Painter,
    rect: Rect,
    pic: Rect,
    labels: &Labels,
    cards: &[Rect],
    box_pct: u8,
) -> Vec<Rect> {
    let h = rect.height();
    let mid = rect.center();
    let mut out = Vec::new();
    for (left, caption, name) in [
        (true, "Singing now", labels.singing),
        (false, "Up next", labels.next),
    ] {
        let Some(name) = name else { continue };
        let bar = if left {
            pic.left() - rect.left()
        } else {
            rect.right() - pic.right()
        };
        let in_bar = bar >= h * MIN_BAR;
        if !in_bar && !labels.intro {
            continue;
        }
        let pad = h * 0.012;
        let edge = if in_bar { h * 0.004 } else { h * 0.03 };
        let most = if in_bar { bar - edge * 2.0 } else { h * 0.45 };
        // A long name goes on to more lines, then ends in "…".
        let lay = |text: &str, size: f32, rows: usize, color: Color32| {
            let font = FontId::proportional((h * size).max(3.0));
            let mut job =
                egui::text::LayoutJob::simple(text.to_string(), font, color, most - pad * 2.0);
            job.wrap.max_rows = rows;
            painter.layout_job(job)
        };
        let caption = lay(caption, 0.026, 1, Color32::LIGHT_GRAY);
        let name = lay(name, 0.038, 3, ACCENT);
        let size = egui::vec2(
            caption.size().x.max(name.size().x),
            caption.size().y + name.size().y,
        ) + egui::vec2(pad, pad) * 2.0;
        let x = if left {
            rect.left() + edge
        } else {
            rect.right() - edge - size.x
        };
        let mut y = rect.top() + h * 0.03;
        for c in cards {
            if c.center().y < mid.y && c.left() < x + size.x && c.right() > x {
                y = y.max(c.bottom() + h * 0.015);
            }
        }
        let r = Rect::from_min_size(egui::pos2(x, y), size);
        // (The lower half is the cheers'.)
        if r.bottom() > mid.y || cards.iter().any(|c| c.intersects(r)) {
            continue;
        }
        let behind = (!in_bar).then(|| painter.add(egui::Shape::Noop));
        let at = r.min + egui::vec2(pad, pad);
        let below = at + egui::vec2(0.0, caption.size().y);
        painter.galley(at, caption, Color32::WHITE);
        painter.galley(below, name, Color32::WHITE);
        if let Some(behind) = behind {
            let mut shapes = outlines(painter, behind, box_pct);
            shapes.insert(0, panel_behind(r, 0.0, box_pct));
            painter.set(behind, egui::Shape::Vec(shapes));
        }
        out.push(r);
    }
    out
}

fn panel_behind(text: Rect, pad: f32, box_pct: u8) -> egui::Shape {
    let dark = Color32::from_black_alpha((box_pct.min(100) as f32 * 2.55).round() as u8);
    let round = (text.height() * 0.1).min(pad.max(6.0));
    egui::epaint::RectShape::filled(text.expand(pad), round, dark).into()
}

/// How thick the letters' outline is, as a share of their size.
const OUTLINE: f32 = 0.06;

/// Dark outlines for all the text drawn since `from`, to go behind it: the
/// fainter the box, the stronger they are. None with the usual box.
fn outlines(
    painter: &egui::Painter,
    from: egui::layers::ShapeIdx,
    box_pct: u8,
) -> Vec<egui::Shape> {
    let strength = 1.0 - box_pct as f32 / BOX_PCT as f32;
    if strength <= 0.0 {
        return Vec::new();
    }
    let dark = Color32::from_black_alpha((strength * 255.0).round() as u8);
    let mut out = Vec::new();
    let mut i = 0;
    painter.for_each_shape(|s| {
        i += 1;
        if let (true, egui::Shape::Text(t)) = (i > from.0, &s.shape) {
            let size = t.galley.job.sections.first();
            let thick = size.map_or(0.0, |s| s.format.font_id.size) * OUTLINE;
            for turn in 0..12 {
                let mut t = t.clone();
                t.pos += egui::Vec2::angled(turn as f32 * std::f32::consts::TAU / 12.0) * thick;
                t.override_text_color = Some(dark);
                out.push(egui::Shape::Text(t));
            }
        }
    });
    out
}

/// The host's picture, covering the screen or all of it inside.
pub fn draw_backdrop(painter: &egui::Painter, rect: Rect, tex: &TextureHandle, look: &Look) {
    let size = tex.size_vec2();
    let (x, y) = (rect.width() / size.x, rect.height() / size.y);
    let k = if look.fill { x.max(y) } else { x.min(y) };
    // (What's over the edges is clipped off.)
    painter.image(
        tex.id(),
        Rect::from_center_size(rect.center(), size * k),
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        light(look),
    );
}

/// Lesser words' color: brighter over a picture.
pub fn dim(over_picture: bool) -> Color32 {
    if over_picture {
        Color32::LIGHT_GRAY
    } else {
        Color32::GRAY
    }
}

/// The tint that dims the host's pictures.
fn light(look: &Look) -> Color32 {
    Color32::from_gray((look.brightness_pct.min(100) as f32 * 2.55).round() as u8)
}

/// The corners, in the order codes take them: one code per corner,
/// going round the screen from the chosen one ("moving" turns the whole
/// set one corner further every minute).
pub const CORNERS: [Corner; 4] = [
    Corner::BottomRight,
    Corner::BottomLeft,
    Corner::TopLeft,
    Corner::TopRight,
];

/// Where each card goes: the first in `first`, the others in the next
/// corners round (see [`CORNERS`]), all the same size. A card never takes
/// more than 45% of the screen's width, never meets the card above or
/// below it, and in a top corner stays `clear` away from the middle (a
/// singer's photo is there). Returns the codes' rects (inside their
/// cards) and the side.
pub fn card_layout(
    rect: Rect,
    n: usize,
    size_pct: u8,
    first: Corner,
    clear: f32,
) -> (Vec<Rect>, f32) {
    let (w, h) = (rect.width(), rect.height());
    let margin = h * 0.03;
    let caption = caption_size(h) * 1.7;
    let start = CORNERS.iter().position(|&c| c == first).unwrap_or(0);
    let corners: Vec<Corner> = (0..n.min(4)).map(|i| CORNERS[(start + i) % 4]).collect();
    let is_top = |c: &Corner| matches!(c, Corner::TopLeft | Corner::TopRight);
    let is_left = |c: &Corner| matches!(c, Corner::TopLeft | Corner::BottomLeft);
    // A card is its code plus 6% padding each side, and the caption below.
    let mut card_w = (h * size_pct as f32 / 100.0) * 1.12;
    card_w = card_w.min(w * 0.45 - margin);
    if clear > 0.0 && corners.iter().any(is_top) {
        card_w = card_w.min(w * 0.5 - clear - margin * 2.0);
    }
    // Two cards on one side, one above the other: they mustn't meet.
    let on_side = |left: bool| {
        corners.iter().any(|c| is_left(c) == left && is_top(c))
            && corners.iter().any(|c| is_left(c) == left && !is_top(c))
    };
    if on_side(true) || on_side(false) {
        card_w = card_w.min((h - margin * 3.0) / 2.0 - caption);
    }
    let side = (card_w / 1.12).max(24.0);
    let pad = side * 0.06;
    let card_w = side + pad * 2.0;
    let card_h = side + pad * 2.0 + caption;
    let cards = corners
        .iter()
        .map(|c| {
            let x = if is_left(c) {
                rect.left() + margin
            } else {
                rect.right() - margin - card_w
            };
            let y = if is_top(c) {
                rect.top() + margin
            } else {
                rect.bottom() - margin - card_h
            };
            Rect::from_min_size(egui::pos2(x, y), egui::vec2(card_w, card_h))
        })
        .collect();
    (cards, side)
}

/// The QR captions' text size on a screen this high: big enough to read
/// from across a room.
fn caption_size(h: f32) -> f32 {
    (h * 0.042).max(6.0)
}

/// The card's color and its caption's. Dimming the card dims the code's
/// light squares with it; the dark ones stay black, so it still reads. The
/// caption is light letters on a black band, never dimmed below 90%, so it
/// reads at an angle in a dark room however dim the card is.
fn card_colors(color: [u8; 3], brightness_pct: u8) -> (Color32, Color32) {
    let dim = brightness_pct.min(100) as f32 / 100.0;
    let shade = |k: f32| {
        let [r, g, b] = color.map(|v| (v as f32 * k).round() as u8);
        Color32::from_rgb(r, g, b)
    };
    (shade(dim), shade(dim.max(0.9)))
}

fn draw_cards(painter: &egui::Painter, rect: Rect, codes: &Codes, clear: f32) {
    let h = rect.height();
    let font = FontId::proportional(caption_size(h));
    let (cards, side) = card_layout(rect, codes.cards.len(), codes.size_pct, codes.corner, clear);
    for (card, c) in cards.into_iter().zip(&codes.cards) {
        draw_card(painter, card, side, c, codes, &font);
    }
}

/// How big a card is for a code `side` across (its caption below it).
pub fn card_size(side: f32, h: f32) -> egui::Vec2 {
    let pad = side * 0.06;
    egui::vec2(side + pad * 2.0, side + pad * 2.0 + caption_size(h) * 1.7)
}

/// One code on its card at `card` (see [`card_size`]), the code `side`
/// across, in the colors and brightness of `codes`.
pub fn draw_card(
    painter: &egui::Painter,
    card: Rect,
    side: f32,
    c: &Card,
    codes: &Codes,
    font: &FontId,
) {
    let pad = side * 0.06;
    let (paper, ink) = card_colors(codes.color, codes.brightness_pct);
    {
        painter.rect_filled(card, pad, paper);
        let code = Rect::from_min_size(card.min + egui::vec2(pad, pad), egui::vec2(side, side));
        painter.image(
            c.qr.id(),
            code,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            paper,
        );
        // The band, a quiet margin of card below the code.
        let band = Rect::from_min_max(egui::pos2(card.left(), code.bottom() + pad), card.max);
        painter.rect_filled(
            band,
            egui::CornerRadius {
                nw: 0,
                ne: 0,
                sw: pad.round().min(255.0) as u8,
                se: pad.round().min(255.0) as u8,
            },
            Color32::from_gray(12),
        );
        // The caption, made smaller if it's wider than its card.
        let mut f = font.clone();
        let fits = card.width() - pad * 2.0;
        let w = painter
            .layout_no_wrap(c.caption.to_string(), f.clone(), Color32::BLACK)
            .size()
            .x;
        if w > fits {
            f.size = (f.size * fits / w).max(4.0);
        }
        painter.text(band.center(), Align2::CENTER_CENTER, c.caption, f, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes_for(screen: &Screen) -> usize {
        let ctx = egui::Context::default();
        let mut n = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.painter().clone();
            draw(
                &p,
                Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 360.0)),
                screen,
                &Codes::none(),
                &Look::plain(),
            );
        });
        out.textures_delta.clear();
        for s in &out.shapes {
            if matches!(s.shape, egui::Shape::Text(_)) {
                n += 1;
            }
        }
        n
    }

    /// The wheel and the reel draw their names, the winner once stopped,
    /// and what was picked before.
    #[test]
    fn draws_the_wheel_and_the_reel() {
        use super::super::wheel::{Spin, View, WHEEL_MAX};
        for n in [3, WHEEL_MAX + 4] {
            let names: Vec<String> = (1..=n).map(|i| format!("Name {i}")).collect();
            let spin = Spin::new(names);
            let picked = vec!["Earlier".to_string()];
            let view = |t| View {
                spin: &spin,
                t,
                heading: "Who?",
                picked: &picked,
                result: "",
            };
            let moving = shapes_for(&Screen::Pick(view(1.0)));
            let stopped = shapes_for(&Screen::Pick(view(spin.secs + 1.0)));
            // The heading, the picked line, and names (all of a wheel's).
            assert!(moving >= 2 + n.min(5), "n={n}: {moving}");
            // Stopped: the winner's name too.
            assert_eq!(stopped, moving + 1, "n={n}");
        }
    }

    #[test]
    fn draws_every_screen() {
        assert_eq!(
            shapes_for(&Screen::Idle {
                next: &[],
                music: None
            }),
            2
        );
        let next = ["Alex".to_string(), "Bo".to_string()];
        assert_eq!(
            shapes_for(&Screen::Idle {
                next: &next,
                music: Some("Band - Song")
            }),
            5
        );
        let up = Screen::UpNext {
            singer: "Alex",
            photos: &[],
            title: "Africa",
            artist: "Toto",
            countdown: Some(5),
            cheers: &[],
        };
        assert_eq!(shapes_for(&up), 5);
        // A birthday adds the ribbon and its confetti behind.
        let bday = [(
            super::super::rotation::Celebrate::Birthday,
            "Alex".to_string(),
        )];
        let party = Screen::UpNext {
            singer: "Alex",
            photos: &[],
            title: "Africa",
            artist: "Toto",
            countdown: Some(5),
            cheers: &bday,
        };
        assert_eq!(shapes_for(&party), 6, "the ribbon's words too");
        // A duet's photos: the same text, all of it still on the screen,
        // however long the names.
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "t",
            egui::ColorImage::filled([4, 4], Color32::RED),
            Default::default(),
        );
        let pair = [tex.clone(), tex];
        let names = format!("{} & {}", "W".repeat(40), "M".repeat(40));
        let up = Screen::UpNext {
            singer: &names,
            photos: &pair,
            title: "Africa",
            artist: "Toto",
            countdown: Some(5),
            cheers: &[],
        };
        assert_eq!(shapes_for(&up), 5);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 360.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            draw(ui.painter(), screen, &up, &Codes::none(), &Look::plain());
        });
        out.textures_delta.clear();
        for s in &out.shapes {
            let r = s.shape.visual_bounding_rect();
            assert!(
                screen.expand(4.0).contains_rect(r),
                "{r:?} is off the screen"
            );
        }
        let pic = Screen::Picture {
            tex: None,
            error: Some("No picture"),
            labels: Labels::default(),
        };
        assert_eq!(shapes_for(&pic), 1);
        // The crowd's card: the five icons and counts once there are any.
        let cheers = |tally| Screen::Cheers {
            singer: "Alex",
            song: "Africa - Toto",
            tally,
            phones: 3,
        };
        assert_eq!(shapes_for(&cheers(Tally::default())), 4);
        assert_eq!(shapes_for(&cheers(Tally([3, 0, 1, 0, 0]))), 14);
    }

    #[test]
    fn each_code_gets_its_own_corner_going_round_from_the_chosen_one() {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let corner_of = |r: &Rect| match (r.center().x < 960.0, r.center().y < 540.0) {
            (false, false) => Corner::BottomRight,
            (true, false) => Corner::BottomLeft,
            (true, true) => Corner::TopLeft,
            (false, true) => Corner::TopRight,
        };
        let (one, side) = card_layout(screen, 1, 22, Corner::BottomRight, 0.0);
        assert!((side - 1080.0 * 0.22).abs() < 0.5);
        assert_eq!(corner_of(&one[0]), Corner::BottomRight);
        for (i, &first) in CORNERS.iter().enumerate() {
            for n in 1..=3 {
                let (cards, _) = card_layout(screen, n, 35, first, 0.0);
                let got: Vec<Corner> = cards.iter().map(corner_of).collect();
                let want: Vec<Corner> = (0..n).map(|k| CORNERS[(i + k) % 4]).collect();
                assert_eq!(got, want, "from {first:?}");
                for (a, c) in cards.iter().enumerate() {
                    assert!(screen.contains_rect(*c), "{c:?} is off the screen");
                    assert!(c.width() <= 1920.0 * 0.45, "{c:?} reaches the middle");
                    for d in &cards[a + 1..] {
                        assert!(!c.intersects(*d), "{c:?} meets {d:?}");
                    }
                }
            }
        }
        // Bottom right, then bottom left: side by side across the screen.
        let (two, _) = card_layout(screen, 2, 22, Corner::BottomRight, 0.0);
        assert!(two[1].right() < 960.0 && (two[0].top() - two[1].top()).abs() < 0.5);
        // The biggest codes on a square screen, one above the other: they
        // still don't meet.
        let square = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080.0, 1080.0));
        let (four, _) = card_layout(square, 4, 35, Corner::TopLeft, 0.0);
        for (a, c) in four.iter().enumerate() {
            assert!(square.contains_rect(*c));
            for d in &four[a + 1..] {
                assert!(!c.intersects(*d), "{c:?} meets {d:?}");
            }
        }
        // Keeping a photo's width clear in the middle, at the top.
        let clear = 1080.0 * 0.16;
        let (three, _) = card_layout(screen, 3, 35, Corner::TopLeft, clear);
        for c in three.iter().filter(|c| c.top() < 540.0) {
            assert!(
                c.right() <= 960.0 - clear || c.left() >= 960.0 + clear,
                "{c:?}"
            );
        }
    }

    #[test]
    fn codes_in_a_top_corner_never_cover_the_singers_photo() {
        let ctx = egui::Context::default();
        let photo = ctx.load_texture(
            "p",
            egui::ColorImage::filled([4, 4], Color32::RED),
            Default::default(),
        );
        let qr = ctx.load_texture(
            "q",
            egui::ColorImage::filled([4, 4], Color32::BLACK),
            Default::default(),
        );
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
        let up = Screen::UpNext {
            singer: "Bo",
            photos: std::slice::from_ref(&photo),
            title: "Africa",
            artist: "Toto",
            countdown: None,
            cheers: &[],
        };
        for corner in [Corner::TopRight, Corner::TopLeft] {
            let codes = Codes {
                cards: vec![
                    Card {
                        qr: &qr,
                        caption: "a"
                    };
                    3
                ],
                room_open: true,
                size_pct: 35,
                brightness_pct: 100,
                corner,
                during_songs: true,
                color: [255, 255, 255],
            };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw(ui.painter(), screen, &up, &codes, &Look::plain());
            });
            out.textures_delta.clear();
            let rect_of = |id: egui::TextureId| {
                out.shapes.iter().filter_map(move |s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill_texture_id() == id => Some(r.rect),
                    egui::Shape::Mesh(m) if m.texture_id == id => Some(Rect::from_points(
                        &m.vertices.iter().map(|v| v.pos).collect::<Vec<_>>(),
                    )),
                    _ => None,
                })
            };
            let p = rect_of(photo.id()).next().expect("the photo is drawn");
            let codes: Vec<Rect> = rect_of(qr.id()).collect();
            assert_eq!(codes.len(), 3);
            for c in codes {
                assert!(
                    !c.intersects(p),
                    "{corner:?}: code {c:?} covers the photo {p:?}"
                );
            }
        }
    }

    /// A dimmed, colored card: the code's light squares take the color,
    /// dimmed, but the caption stays bright, light on the black band.
    #[test]
    fn dimmed_cards_keep_a_bright_caption() {
        let (paper, ink) = card_colors([190, 225, 255], 40);
        assert_eq!(paper, Color32::from_rgb(76, 90, 102));
        assert_eq!(ink, Color32::from_rgb(171, 203, 230));
        let (paper, ink) = card_colors([255, 255, 255], 100);
        assert_eq!((paper, ink), (Color32::WHITE, Color32::WHITE));
    }

    /// The codes stay up while a song plays (so guests can join any time),
    /// unless the host turns that off.
    #[test]
    fn codes_show_during_songs_unless_turned_off() {
        let ctx = egui::Context::default();
        let qr = ctx.load_texture(
            "q",
            egui::ColorImage::filled([4, 4], Color32::BLACK),
            Default::default(),
        );
        let song = ctx.load_texture(
            "s",
            egui::ColorImage::filled([4, 4], Color32::BLUE),
            Default::default(),
        );
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
        let playing = Screen::Picture {
            tex: Some(&song),
            error: None,
            labels: Labels::default(),
        };
        for during in [true, false] {
            let codes = Codes {
                cards: vec![
                    Card {
                        qr: &qr,
                        caption: "Pick songs",
                    };
                    2
                ],
                during_songs: during,
                ..Codes::none()
            };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw(ui.painter(), screen, &playing, &codes, &Look::plain());
            });
            out.textures_delta.clear();
            let drawn = out
                .shapes
                .iter()
                .filter(|s| match &s.shape {
                    egui::Shape::Rect(r) => r.fill_texture_id() == qr.id(),
                    egui::Shape::Mesh(m) => m.texture_id == qr.id(),
                    _ => false,
                })
                .count();
            assert_eq!(drawn, if during { 2 } else { 0 }, "during songs: {during}");
        }
    }

    /// With the line of who's coming up during songs, the song, the QR
    /// codes and the labels all stay above it, on any screen and margin;
    /// without it, the song has the whole height as before.
    #[test]
    fn the_ticker_keeps_the_bottom_free_during_songs() {
        let ctx = egui::Context::default();
        let tex = |name, size| {
            let img = egui::ColorImage::filled(size, Color32::BLUE);
            ctx.load_texture(name, img, Default::default())
        };
        let qr = tex("q", [4, 4]);
        let (cdg, video) = (tex("cdg", [300, 216]), tex("video", [320, 180]));
        let tv = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let old_tv = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
        for (rect, song) in [(tv, &cdg), (tv, &video), (old_tv, &cdg)] {
            for (ticker, margin_pct, corner) in [true, false].into_iter().flat_map(|t| {
                [0, 10]
                    .into_iter()
                    .flat_map(move |m| CORNERS.map(|c| (t, m, c)))
            }) {
                let screen = Screen::Picture {
                    tex: Some(song),
                    error: None,
                    labels: Labels {
                        singing: Some("Ann"),
                        next: Some("Bo"),
                        intro: true,
                    },
                };
                let codes = Codes {
                    cards: vec![
                        Card {
                            qr: &qr,
                            caption: "Scan",
                        };
                        2
                    ],
                    corner,
                    ..Codes::none()
                };
                let look = Look {
                    ticker,
                    margin_pct,
                    ..Look::plain()
                };
                let mut drawn = None;
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    drawn = Some(draw(ui.painter(), rect, &screen, &codes, &look));
                });
                out.textures_delta.clear();
                let drawn = drawn.unwrap();
                let band = ticker_band(rect, &look);
                let song_rect = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Mesh(m) if m.texture_id == song.id() => {
                            Some(Rect::from_points(
                                &m.vertices.iter().map(|v| v.pos).collect::<Vec<_>>(),
                            ))
                        }
                        egui::Shape::Rect(r) if r.fill_texture_id() == song.id() => Some(r.rect),
                        _ => None,
                    })
                    .expect("the song is drawn");
                let at = format!("{rect:?} ticker {ticker} margin {margin_pct} {corner:?}");
                if ticker {
                    assert!(song_rect.bottom() <= band.top() + 0.5, "{at}");
                    assert!(drawn.inside.bottom() <= band.top() + 0.5, "{at}");
                    for t in &drawn.taken {
                        assert!(t.bottom() <= band.top() + 0.5, "{at}: {t:?}");
                    }
                    // Smaller only by the band: no more.
                    let lost = 1.0
                        - song_rect.height()
                            / (rect.height() * (1.0 - 2.0 * margin_pct as f32 / 100.0));
                    assert!(
                        lost < crate::host::look::TICKER_HEIGHT + 0.01,
                        "{at}: {lost}"
                    );
                } else if margin_pct == 0 && song.id() == cdg.id() && rect == tv {
                    assert!((song_rect.height() - rect.height()).abs() < 0.5, "{at}");
                }
            }
        }
    }

    /// The host's picture and line: only while nobody's up unless they're
    /// wanted between singers, and never over a song.
    #[test]
    fn the_hosts_look_stays_off_songs_and_clear_of_the_text() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "t",
            egui::ColorImage::filled([8, 8], Color32::WHITE),
            Default::default(),
        );
        let song = Screen::Picture {
            tex: None,
            error: None,
            labels: Labels::default(),
        };
        let idle = Screen::Idle {
            next: &[],
            music: Some("Band - Song"),
        };
        let up = Screen::UpNext {
            singer: "Alex",
            photos: &[],
            title: "Africa",
            artist: "Toto",
            countdown: Some(5),
            cheers: &[],
        };
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let band = line_band(rect, &Look::plain());
        for (screen, between, shows) in [
            (&idle, false, true),
            (&up, false, false),
            (&up, true, true),
            (&song, true, false),
        ] {
            let look = Look {
                backdrop: Some(&tex),
                line: true,
                between_singers: between,
                ..Look::plain()
            };
            assert_eq!(look.shows_on(screen), shows);
            let codes = Codes {
                cards: vec![Card {
                    qr: &tex,
                    caption: "Scan",
                }],
                ..Codes::none()
            };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter().with_clip_rect(rect);
                draw(&p, rect, screen, &codes, &look);
            });
            out.textures_delta.clear();
            let mut picture = false;
            for s in &out.shapes {
                let r = s.shape.visual_bounding_rect();
                match &s.shape {
                    egui::Shape::Text(_) if shows => {
                        assert!(r.bottom() <= band.top(), "{r:?} is on the line");
                    }
                    // It covers the screen: square, so taller than it.
                    _ => picture |= r.width() >= 1900.0 && r.height() >= 1900.0,
                }
            }
            assert_eq!(picture, shows);
        }
        // The host's pictures: wherever the background shows, above the
        // line, and the words over them get their box.
        let two = [0.0, 1.0].map(|y| super::super::slides::Shown {
            at: super::super::collage::Placed {
                id: 1,
                x: 0.5,
                y,
                size: 0.5,
            },
            slides: vec![tex.clone()],
            secs: 8.0,
        });
        for (screen, between, shows) in [
            (&idle, false, true),
            (&up, false, false),
            (&up, true, true),
            (&song, true, false),
        ] {
            let look = Look {
                pictures: &two,
                line: true,
                between_singers: between,
                ..Look::plain()
            };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw(ui.painter(), rect, screen, &Codes::none(), &look);
            });
            out.textures_delta.clear();
            let mut pictures = 0;
            let mut boxes = 0;
            for s in &out.shapes {
                match &s.shape {
                    egui::Shape::Mesh(m) => {
                        pictures += 1;
                        let bottom = m.calc_bounds().bottom();
                        assert!(bottom <= band.top() + 0.1, "on the line");
                    }
                    egui::Shape::Vec(_) => boxes += 1,
                    _ => {}
                }
            }
            assert_eq!((pictures, boxes), if shows { (2, 1) } else { (0, 0) });
        }
        // No title, no invitation: nothing over the picture.
        let look = Look {
            backdrop: Some(&tex),
            title: "",
            invite: false,
            ..Look::plain()
        };
        let quiet = Screen::Idle {
            next: &[],
            music: None,
        };
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            draw(ui.painter(), rect, &quiet, &Codes::none(), &look);
        });
        out.textures_delta.clear();
        let text = |s: &egui::epaint::ClippedShape| matches!(s.shape, egui::Shape::Text(_));
        assert!(!out.shapes.iter().any(text));
    }

    /// The box fades to nothing, and every word over the picture gets an
    /// outline (behind it) as it does.
    #[test]
    fn without_the_box_the_letters_get_an_outline() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "t",
            egui::ColorImage::filled([320, 180], Color32::WHITE),
            Default::default(),
        );
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let idle = Screen::Idle {
            next: &[],
            music: Some("Band - Song"),
        };
        let song = Screen::Picture {
            tex: Some(&tex),
            error: None,
            labels: Labels {
                singing: Some("Ann"),
                next: Some("Bo"),
                intro: true,
            },
        };
        // (Title, invitation and music; two labels of two lines.)
        for (screen, words) in [(&idle, 3), (&song, 4)] {
            for (box_pct, outlined) in [(BOX_PCT, false), (100, false), (30, true), (0, true)] {
                let look = Look {
                    backdrop: Some(&tex),
                    box_pct,
                    ..Look::plain()
                };
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    draw(ui.painter(), rect, screen, &Codes::none(), &look);
                });
                out.textures_delta.clear();
                let (mut real, mut edges, mut boxes) = (0, 0, Vec::new());
                let mut look_at = |s: &egui::Shape| match s {
                    egui::Shape::Text(t) if t.override_text_color.is_some() => edges += 1,
                    egui::Shape::Text(_) => real += 1,
                    egui::Shape::Rect(r) if r.rect.width() < 1900.0 => boxes.push(r.fill.a()),
                    _ => {}
                };
                for s in &out.shapes {
                    match &s.shape {
                        egui::Shape::Vec(v) => v.iter().for_each(&mut look_at),
                        s => look_at(s),
                    }
                }
                assert_eq!(real, words);
                assert_eq!(edges, if outlined { words * 12 } else { 0 });
                let want = (box_pct as f32 * 2.55).round() as u8;
                assert_eq!(boxes, [want; 2]);
            }
        }
    }

    /// Words the host has moved get a box each, no bigger than they need.
    #[test]
    fn moved_words_leave_the_middle_free() {
        let ctx = egui::Context::default();
        let img = egui::ColorImage::filled([320, 180], Color32::WHITE);
        let tex = ctx.load_texture("t", img, Default::default());
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let idle = Screen::Idle {
            next: &[],
            music: Some("Band - Song"),
        };
        let mut words = WordLayout::default();
        words.title.y = -0.2;
        words.invite.y = 0.4;
        for (words, n, free) in [(WordLayout::default(), 2, false), (words, 3, true)] {
            let look = Look {
                backdrop: Some(&tex),
                words,
                ..Look::plain()
            };
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw(ui.painter(), rect, &idle, &Codes::none(), &look);
            });
            out.textures_delta.clear();
            let mut boxes = Vec::new();
            for s in &out.shapes {
                if let egui::Shape::Vec(v) = &s.shape {
                    boxes.extend(v.iter().map(|s| s.visual_bounding_rect()));
                }
            }
            assert_eq!(boxes.len(), n);
            let middle = Rect::from_center_size(rect.center(), egui::vec2(900.0, 300.0));
            assert_eq!(!boxes.iter().any(|b| b.intersects(middle)), free);
            assert!(boxes.iter().all(|b| rect.contains_rect(*b)));
        }
    }

    #[test]
    fn labels_stay_off_the_words_and_the_codes() {
        let ctx = egui::Context::default();
        let picture = |size| {
            let img = egui::ColorImage::filled(size, Color32::BLUE);
            ctx.load_texture("p", img, Default::default())
        };
        let (cdg, video) = (picture([300, 216]), picture([320, 180]));
        let long = "Bartholomew Featherstonehaugh & Wilhelmina Vanderbilt-Montgomery the Third";
        let tv = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let old_tv = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 768.0));
        let mut seen = 0;
        for (rect, tex, bars) in [(tv, &cdg, true), (tv, &video, false), (old_tv, &cdg, false)] {
            for (name, intro, margin_pct, codes, size_pct, first) in
                ["Ann", long].into_iter().flat_map(|name| {
                    [true, false].into_iter().flat_map(move |intro| {
                        [0, 5, 10].into_iter().flat_map(move |m| {
                            (0..=4).flat_map(move |n| {
                                [10, 22, 35]
                                    .into_iter()
                                    .flat_map(move |s| CORNERS.map(|c| (name, intro, m, n, s, c)))
                            })
                        })
                    })
                })
            {
                let screen = Screen::Picture {
                    tex: Some(tex),
                    error: None,
                    labels: Labels {
                        singing: Some(name),
                        next: Some(name),
                        intro,
                    },
                };
                let codes = Codes {
                    cards: vec![
                        Card {
                            qr: tex,
                            caption: "Scan",
                        };
                        codes
                    ],
                    size_pct,
                    corner: first,
                    ..Codes::none()
                };
                let look = Look {
                    margin_pct,
                    ..Look::plain()
                };
                let mut drawn = None;
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let p = ui.painter().with_clip_rect(rect);
                    drawn = Some(draw(&p, rect, &screen, &codes, &look));
                });
                out.textures_delta.clear();
                let drawn = drawn.unwrap();
                let (cards, labels) = drawn.taken.split_at(codes.cards.len());
                if !bars && !intro {
                    assert!(labels.is_empty(), "over the words");
                }
                if codes.cards.is_empty() && (bars || intro) {
                    assert_eq!(labels.len(), 2);
                }
                let safe = visible(rect, &look);
                let aspect = 300.0 / 216.0;
                let words = Rect::from_center_size(
                    safe.center(),
                    egui::vec2(safe.height() * aspect, safe.height()),
                );
                for l in labels {
                    seen += 1;
                    assert!(safe.contains_rect(*l), "{l:?} is cut off");
                    assert!(!cards.iter().any(|c| c.intersects(*l)), "{l:?} on a code");
                    if bars {
                        assert!(!l.intersects(words), "{l:?} is over the words");
                    }
                }
            }
        }
        assert!(seen > 500);
    }

    #[test]
    fn the_margin_keeps_everything_in_view() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "t",
            egui::ColorImage::filled([300, 216], Color32::WHITE),
            Default::default(),
        );
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let look = Look {
            margin_pct: 8,
            line: true,
            ..Look::plain()
        };
        let safe = visible(rect, &look);
        assert!((safe.left() - 153.6).abs() < 0.1 && (safe.top() - 86.4).abs() < 0.1);
        assert!(safe.contains_rect(line_band(rect, &look)));
        let codes = Codes {
            cards: vec![
                Card {
                    qr: &tex,
                    caption: "Scan",
                };
                4
            ],
            ..Codes::none()
        };
        for screen in [
            Screen::Idle {
                next: &[],
                music: Some("Band - Song"),
            },
            Screen::Picture {
                tex: Some(&tex),
                error: None,
                labels: Labels::default(),
            },
        ] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter().with_clip_rect(rect);
                draw(&p, rect, &screen, &codes, &look);
            });
            out.textures_delta.clear();
            // (All but the black behind everything.)
            for s in out.shapes.iter().skip(1) {
                let r = s.shape.visual_bounding_rect();
                assert!(safe.expand(1.0).contains_rect(r), "{r:?} is cut off");
            }
        }
    }
}
