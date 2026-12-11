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

/// The codes guests scan between songs.
#[derive(Clone, Copy)]
pub struct JoinCodes<'a> {
    /// The phone room.
    pub room: &'a TextureHandle,
    /// "Join the Wi-Fi", if the host set one up.
    pub wifi: Option<&'a TextureHandle>,
}

/// Draws the screen into `rect`. Text sizes follow the rect's height, so it
/// reads the same on the TV and in the little preview. `join`: the phone
/// room's QR code (and the Wi-Fi's), if a room is open.
pub fn draw(painter: &egui::Painter, rect: Rect, screen: &Screen, join: Option<JoinCodes>) {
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
            title,
            artist,
            countdown,
        } => {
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
                    if join.is_some() {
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
    if let Some(codes) = join {
        if !matches!(screen, Screen::Picture { .. }) {
            let font = FontId::proportional((h * 0.032).max(5.0));
            match codes.wifi {
                Some(wifi) => {
                    draw_code_card(painter, rect, 1, wifi, "1. Join the Wi-Fi", &font);
                    draw_code_card(painter, rect, 0, codes.room, "2. Pick songs", &font);
                }
                None => draw_code_card(painter, rect, 0, codes.room, "Scan to pick songs", &font),
            }
        }
    }
}

/// A QR code on a white card in the bottom-right corner (`slot` 0), or
/// the next one to its left (`slot` 1), with a line saying what it's for.
fn draw_code_card(
    painter: &egui::Painter,
    rect: Rect,
    slot: usize,
    qr: &TextureHandle,
    caption: &str,
    font: &FontId,
) {
    let h = rect.height();
    let side = (h * 0.26).max(24.0);
    let pad = side * 0.06;
    let caption_h = font.size * 1.5;
    let width = side + pad * 2.0;
    let card = Rect::from_min_size(
        rect.right_bottom()
            - egui::vec2(
                (width + h * 0.03) * (slot as f32 + 1.0),
                side + pad * 2.0 + caption_h + h * 0.03,
            ),
        egui::vec2(width, side + pad * 2.0 + caption_h),
    );
    painter.rect_filled(card, pad, Color32::WHITE);
    let code = Rect::from_min_size(card.min + egui::vec2(pad, pad), egui::vec2(side, side));
    painter.image(
        qr.id(),
        code,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.text(
        egui::pos2(card.center().x, code.bottom() + caption_h * 0.45),
        Align2::CENTER_CENTER,
        caption,
        font.clone(),
        Color32::BLACK,
    );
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
                None,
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
            title: "Africa",
            artist: "Toto",
            countdown: Some(5),
        };
        assert_eq!(shapes_for(&up), 5);
        let pic = Screen::Picture {
            tex: None,
            error: Some("No picture"),
        };
        assert_eq!(shapes_for(&pic), 1);
    }
}
