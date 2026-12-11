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
        /// Their photo, if they added one from their phone.
        photo: Option<&'a TextureHandle>,
        title: &'a str,
        artist: &'a str,
        /// Seconds until it starts by itself.
        countdown: Option<u32>,
    },
    /// Nothing playing: the next few singers, and the background music.
    Idle {
        next: &'a [String],
        music: Option<&'a str>,
    },
}

const ACCENT: Color32 = Color32::from_rgb(120, 200, 255);
/// A singer's photo on the "Up next" screen, as a share of the height.
const PHOTO_SIDE: f32 = 0.28;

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

/// The codes guests scan between songs (never over a song's picture), in
/// reading order, and how they look.
pub struct Codes<'a> {
    pub cards: Vec<Card<'a>>,
    /// A phone room is open (the idle screen then says to scan).
    pub room_open: bool,
    /// Each code's size, in percent of the screen's height.
    pub size_pct: u8,
    /// The white card's brightness, in percent.
    pub brightness_pct: u8,
    pub corner: Corner,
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
            photo,
            title,
            artist,
            countdown,
        } => {
            // With a photo, it goes on top and the text moves down.
            let c = match photo {
                Some(tex) => {
                    let side = h * PHOTO_SIDE;
                    let r = Rect::from_center_size(
                        c - egui::vec2(0.0, h * 0.27),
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
                    c + egui::vec2(0.0, h * 0.12)
                }
                None => c,
            };
            painter.text(
                c - egui::vec2(0.0, h * 0.2),
                Align2::CENTER_CENTER,
                "Up next",
                mid.clone(),
                Color32::GRAY,
            );
            painter.text(
                c - egui::vec2(0.0, h * 0.07),
                Align2::CENTER_CENTER,
                *singer,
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
                    painter.text(
                        c + egui::vec2(0.0, -h * 0.06 + i as f32 * h * 0.07),
                        Align2::CENTER_CENTER,
                        format!("{}. {name}", i + 1),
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
    if !codes.cards.is_empty() && !matches!(screen, Screen::Picture { .. }) {
        // A photo sits at the top in the middle: codes in a top corner
        // keep clear of it.
        let photo_top = matches!(screen, Screen::UpNext { photo: Some(_), .. })
            && matches!(codes.corner, Corner::TopLeft | Corner::TopRight);
        let clear = if photo_top {
            h * (PHOTO_SIDE / 2.0 + 0.02)
        } else {
            0.0
        };
        draw_cards(painter, rect, codes, clear);
    }
}

/// Where each card goes: a row in the chosen corner, in reading order,
/// shrunk if the row would reach past the middle of the screen (where the
/// names are), or into `clear`: that far either side of the middle stays
/// empty too (a singer's photo above their name). Returns the codes' rects
/// (inside their cards) and the side.
pub fn card_layout(
    rect: Rect,
    n: usize,
    size_pct: u8,
    corner: Corner,
    clear: f32,
) -> (Vec<Rect>, f32) {
    let h = rect.height();
    let margin = h * 0.03;
    let mut side = (h * size_pct as f32 / 100.0).max(24.0);
    let pad_of = |side: f32| side * 0.06;
    let caption_of = |h: f32| (h * 0.032).max(5.0) * 1.5;
    let row_width =
        |side: f32| n as f32 * (side + pad_of(side) * 2.0) + (n.saturating_sub(1)) as f32 * margin;
    let room = (rect.width() * 0.45).min(rect.width() * 0.5 - clear - margin) - margin;
    if row_width(side) > room {
        // Each card is `side` plus 12% padding; the gaps between them don't
        // shrink.
        let gaps = n.saturating_sub(1) as f32 * margin;
        side = ((room - gaps) / (n as f32 * 1.12)).max(24.0);
    }
    let pad = pad_of(side);
    let card_w = side + pad * 2.0;
    let card_h = side + pad * 2.0 + caption_of(h);
    let x0 = match corner {
        Corner::BottomRight | Corner::TopRight => rect.right() - margin - row_width(side),
        Corner::BottomLeft | Corner::TopLeft => rect.left() + margin,
    };
    let y = match corner {
        Corner::BottomRight | Corner::BottomLeft => rect.bottom() - margin - card_h,
        Corner::TopRight | Corner::TopLeft => rect.top() + margin,
    };
    let cards = (0..n)
        .map(|i| {
            Rect::from_min_size(
                egui::pos2(x0 + i as f32 * (card_w + margin), y),
                egui::vec2(card_w, card_h),
            )
        })
        .collect();
    (cards, side)
}

fn draw_cards(painter: &egui::Painter, rect: Rect, codes: &Codes, clear: f32) {
    let h = rect.height();
    let font = FontId::proportional((h * 0.032).max(5.0));
    let (cards, side) = card_layout(rect, codes.cards.len(), codes.size_pct, codes.corner, clear);
    let pad = side * 0.06;
    // Dimming the white card dims the code's light squares with it; the
    // dark ones stay black, so it still reads.
    let level = (255.0 * codes.brightness_pct.min(100) as f32 / 100.0).round() as u8;
    let paper = Color32::from_gray(level);
    for (card, c) in cards.into_iter().zip(&codes.cards) {
        painter.rect_filled(card, pad, paper);
        let code = Rect::from_min_size(card.min + egui::vec2(pad, pad), egui::vec2(side, side));
        painter.image(
            c.qr.id(),
            code,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            paper,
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
        painter.text(
            egui::pos2(card.center().x, (code.bottom() + card.bottom()) / 2.0),
            Align2::CENTER_CENTER,
            c.caption,
            f,
            Color32::BLACK,
        );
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
            photo: None,
            title: "Africa",
            artist: "Toto",
            countdown: Some(5),
        };
        assert_eq!(shapes_for(&up), 5);
        // With a photo: the same text, all of it still on the screen.
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "t",
            egui::ColorImage::filled([4, 4], Color32::RED),
            Default::default(),
        );
        let up = Screen::UpNext {
            singer: "Alex",
            photo: Some(&tex),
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
    }

    #[test]
    fn codes_go_in_their_corner_and_never_reach_the_middle() {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let (one, side) = card_layout(screen, 1, 22, Corner::BottomRight, 0.0);
        assert!((side - 1080.0 * 0.22).abs() < 0.5);
        assert!(one[0].right() < 1920.0 && one[0].bottom() < 1080.0);
        assert!(one[0].left() > 960.0);
        let (tl, _) = card_layout(screen, 2, 22, Corner::TopLeft, 0.0);
        assert!(tl[0].left() < tl[1].left(), "reading order");
        assert!(tl[0].top() < 100.0 && tl[1].right() < 960.0);
        // Three big codes: shrunk to stay out of the middle.
        let (three, side) = card_layout(screen, 3, 35, Corner::BottomLeft, 0.0);
        assert!(side < 1080.0 * 0.35);
        assert!(three[2].right() <= 1920.0 * 0.45 + 1.0);
        // Keeping a photo's width clear in the middle.
        let clear = 1080.0 * 0.16;
        for corner in [Corner::TopLeft, Corner::TopRight] {
            let (three, _) = card_layout(screen, 3, 35, corner, clear);
            for c in three {
                assert!(
                    c.right() <= 960.0 - clear || c.left() >= 960.0 + clear,
                    "{c:?}"
                );
            }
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
            photo: Some(&photo),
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
}
