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

use super::reactions::{self, Tally};
use egui::{Align2, Color32, FontId, Rect, TextureHandle};

/// What's on the singer screen.
pub enum Screen<'a> {
    /// A song is playing: its picture (CDG graphics or video).
    Picture {
        tex: Option<&'a TextureHandle>,
        /// Why there's no picture, if there isn't one.
        error: Option<&'a str>,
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
}

const ACCENT: Color32 = Color32::from_rgb(120, 200, 255);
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
) {
    let width = painter
        .layout_no_wrap(text.to_string(), font.clone(), color)
        .size()
        .x;
    let fits = rect.width() * 0.9;
    if width > fits {
        font.size *= fits / width;
    }
    painter.text(at, Align2::CENTER_CENTER, text, font, color);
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
pub fn draw(painter: &egui::Painter, rect: Rect, screen: &Screen, codes: &Codes) {
    // Nothing spills outside the screen (the operator's preview is small).
    let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    let h = rect.height().max(1.0);
    let big = FontId::proportional((h * 0.09).max(8.0));
    let mid = FontId::proportional((h * 0.055).max(6.0));
    let small = FontId::proportional((h * 0.04).max(5.0));
    let c = rect.center();
    match screen {
        Screen::Picture { tex, error } => {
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
        } => {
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
            painter.text(
                c - egui::vec2(0.0, h * 0.2),
                Align2::CENTER_CENTER,
                "Up next",
                mid.clone(),
                Color32::GRAY,
            );
            text_to_fit(
                painter,
                rect,
                c - egui::vec2(0.0, h * 0.07),
                singer,
                big,
                ACCENT,
            );
            painter.text(
                c + egui::vec2(0.0, h * 0.07),
                Align2::CENTER_CENTER,
                *title,
                mid.clone(),
                Color32::WHITE,
            );
            painter.text(
                c + egui::vec2(0.0, h * 0.15),
                Align2::CENTER_CENTER,
                *artist,
                small.clone(),
                Color32::LIGHT_GRAY,
            );
            if let Some(n) = countdown {
                painter.text(
                    c + egui::vec2(0.0, h * 0.3),
                    Align2::CENTER_CENTER,
                    format!("Starting in {n}"),
                    small,
                    Color32::GRAY,
                );
            }
        }
        Screen::Cheers {
            singer,
            song,
            tally,
            phones,
        } => reactions::draw_card(painter, rect, singer, song, tally, *phones),
        Screen::Idle { next, music } => {
            painter.text(
                c - egui::vec2(0.0, h * 0.28),
                Align2::CENTER_CENTER,
                "Karaoke",
                big,
                ACCENT,
            );
            if next.is_empty() {
                painter.text(
                    c,
                    Align2::CENTER_CENTER,
                    if codes.room_open {
                        "Scan the code to pick a song!"
                    } else {
                        "Ask the host to put your name down!"
                    },
                    mid,
                    Color32::WHITE,
                );
            } else {
                painter.text(
                    c - egui::vec2(0.0, h * 0.14),
                    Align2::CENTER_CENTER,
                    "Coming up",
                    small.clone(),
                    Color32::GRAY,
                );
                for (i, name) in next.iter().take(6).enumerate() {
                    text_to_fit(
                        painter,
                        rect,
                        c + egui::vec2(0.0, -h * 0.06 + i as f32 * h * 0.07),
                        &format!("{}. {name}", i + 1),
                        mid.clone(),
                        Color32::WHITE,
                    );
                }
            }
            if let Some(m) = music {
                painter.text(
                    rect.center_bottom() - egui::vec2(0.0, h * 0.06),
                    Align2::CENTER_BOTTOM,
                    format!("🎵 {m}"),
                    small,
                    Color32::GRAY,
                );
            }
        }
    }
    if !codes.cards.is_empty() && (codes.during_songs || !matches!(screen, Screen::Picture { .. }))
    {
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
}

/// Where the QR codes are over a song's picture or its cheers (which keep
/// clear of them).
pub fn cards_over(rect: Rect, screen: &Screen, codes: &Codes) -> Vec<Rect> {
    if matches!(screen, Screen::Picture { .. }) && !codes.during_songs {
        return Vec::new();
    }
    card_layout(rect, codes.cards.len(), codes.size_pct, codes.corner, 0.0).0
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
    let pad = side * 0.06;
    let (paper, ink) = card_colors(codes.color, codes.brightness_pct);
    for (card, c) in cards.into_iter().zip(&codes.cards) {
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
        };
        assert_eq!(shapes_for(&up), 5);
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
        };
        assert_eq!(shapes_for(&up), 5);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 360.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            draw(ui.painter(), screen, &up, &Codes::none());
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
                draw(ui.painter(), screen, &up, &codes);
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
                draw(ui.painter(), screen, &playing, &codes);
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
}
