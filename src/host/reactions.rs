//! Cheers from guests' phones: the five reactions, how they float up the
//! sides of the singer screen, and the crowd's card after a song.
//!
//! They never cover the lyrics: each side has a narrow strip
//! ([`STRIP`] of the width) they stay in, which is the black bar beside a
//! CD+G song on a 16:9 screen, and the very edge of a video.

use egui::{Align2, Color32, FontId, Painter, Rect};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    Clap,
    Fire,
    Heart,
    Laugh,
    Party,
}

impl Reaction {
    pub const ALL: [Reaction; 5] = [
        Reaction::Clap,
        Reaction::Fire,
        Reaction::Heart,
        Reaction::Laugh,
        Reaction::Party,
    ];

    /// Drawn with the app's own fonts, so it doesn't need an emoji font
    /// on the computer.
    fn icon(self) -> &'static str {
        match self {
            Reaction::Clap => "👏",
            Reaction::Fire => "🔥",
            Reaction::Heart => "❤",
            Reaction::Laugh => "😂",
            Reaction::Party => "🎉",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Reaction::Clap => Color32::from_rgb(255, 214, 102),
            Reaction::Fire => Color32::from_rgb(255, 138, 61),
            Reaction::Heart => Color32::from_rgb(255, 92, 122),
            Reaction::Laugh => Color32::from_rgb(255, 232, 92),
            Reaction::Party => Color32::from_rgb(185, 167, 255),
        }
    }
}

/// How many of each, in [`Reaction::ALL`]'s order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally(pub [u32; 5]);

impl Tally {
    pub fn add(&mut self, r: Reaction) {
        self.0[r as usize] += 1;
    }

    pub fn total(&self) -> u32 {
        self.0.iter().sum()
    }
}

/// The strip at each side the reactions stay in, as a share of the
/// screen's width.
pub const STRIP: f32 = 0.09;
/// A reaction's size and how far it rises, as shares of the height.
const SIZE: f32 = 0.055;
const RISE: f32 = 0.5;
const LIFE: Duration = Duration::from_millis(3200);
/// Most on screen (or about to be) at once. More still count.
const MAX_FLOATING: usize = 24;
/// A batch from one phone goes up one after another.
const STAGGER: Duration = Duration::from_millis(130);

struct Floating {
    what: Reaction,
    /// When it starts to rise (it may be a moment from now).
    from: Instant,
    left: bool,
    /// Where in its strip, 0 to 1.
    place: f32,
}

/// The reactions on the singer screen now.
#[derive(Default)]
pub struct Floats {
    list: Vec<Floating>,
    sent: u32,
}

impl Floats {
    pub fn add(&mut self, batch: &[Reaction], now: Instant) {
        self.drop_done(now);
        for (i, &what) in batch.iter().enumerate() {
            if self.list.len() >= MAX_FLOATING {
                return;
            }
            self.sent = self.sent.wrapping_add(1);
            self.list.push(Floating {
                what,
                from: now + STAGGER * i as u32,
                left: self.sent.is_multiple_of(2),
                // Spread out, never twice in the same place in a row.
                place: (self.sent as f32 * 0.618_034).fract(),
            });
        }
    }

    fn drop_done(&mut self, now: Instant) {
        self.list
            .retain(|f| now.saturating_duration_since(f.from) < LIFE);
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Draws them in `rect`, keeping clear of the QR codes (`cards`).
    pub fn draw(&mut self, painter: &Painter, rect: Rect, cards: &[Rect], now: Instant) {
        self.drop_done(now);
        let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
        let size = rect.height() * SIZE;
        let font = FontId::proportional(size.max(5.0));
        for f in &self.list {
            let Some(age) = now.checked_duration_since(f.from) else {
                continue;
            };
            let Some((pos, alpha)) = place(rect, cards, f.left, f.place, age) else {
                continue;
            };
            // A dark edge, to show up on any video.
            let edge = (size * 0.05).max(0.5);
            let dark = Color32::from_black_alpha((alpha * 150.0) as u8);
            for d in [
                egui::vec2(edge, edge),
                egui::vec2(-edge, edge),
                egui::vec2(edge, -edge),
                egui::vec2(-edge, -edge),
            ] {
                let at = pos + d;
                painter.text(at, Align2::CENTER_CENTER, f.what.icon(), font.clone(), dark);
            }
            let color = f.what.color().gamma_multiply(alpha);
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                f.what.icon(),
                font.clone(),
                color,
            );
        }
    }
}

/// Where a reaction is `age` after it set off, and how solid. `None` when
/// the QR codes on its side leave it no room.
fn place(
    rect: Rect,
    cards: &[Rect],
    left: bool,
    place: f32,
    age: Duration,
) -> Option<(egui::Pos2, f32)> {
    let (w, h) = (rect.width(), rect.height());
    let half = h * SIZE / 2.0;
    let mid = rect.center();
    // Between the codes in its side's corners.
    let (mut top, mut bottom) = (rect.top(), rect.bottom());
    for c in cards.iter().filter(|c| (c.center().x < mid.x) == left) {
        if c.center().y < mid.y {
            top = top.max(c.bottom());
        } else {
            bottom = bottom.min(c.top());
        }
    }
    let from = bottom - half * 1.4;
    let to = (from - h * RISE).max(top + half * 1.4);
    if from - to < h * 0.08 {
        return None;
    }
    let t = (age.as_secs_f32() / LIFE.as_secs_f32()).clamp(0.0, 1.0);
    let sway = (t * 7.0 + place * std::f32::consts::TAU).sin() * w * 0.005;
    // Inside the strip, the icon's own width and the sway included.
    let room = (w * STRIP - half * 2.4 - w * 0.01).max(0.0);
    let x = half * 1.2 + w * 0.005 + place * room + sway;
    let x = if left {
        rect.left() + x
    } else {
        rect.right() - x
    };
    let alpha = (t / 0.06).min(1.0) * ((1.0 - t) / 0.4).min(1.0) * 0.9;
    Some((egui::pos2(x, from + (to - from) * t), alpha))
}

/// What the card says about the crowd, kind at any size of crowd: how
/// many cheers for each phone in the room.
fn verdict(total: u32, phones: usize) -> &'static str {
    match total as f32 / phones.max(1) as f32 {
        n if n < 5.0 => "Nice one!",
        n if n < 25.0 => "The crowd loved it!",
        _ => "The room went wild!",
    }
}

/// The crowd's card, shown for a few seconds after a song: who sang what,
/// and the cheers, which can still come in.
pub fn draw_card(
    painter: &Painter,
    rect: Rect,
    singer: &str,
    song: &str,
    tally: &Tally,
    phones: usize,
) {
    let h = rect.height();
    let c = rect.center();
    let text = |dy: f32, size: f32, what: &str, color: Color32| {
        // Smaller when it's too wide (a long name or title).
        let mut font = FontId::proportional((h * size).max(5.0));
        let width = painter
            .layout_no_wrap(what.to_string(), font.clone(), color)
            .size()
            .x;
        let fits = rect.width() * 0.9;
        if width > fits {
            font.size *= fits / width;
        }
        let at = c + egui::vec2(0.0, h * dy);
        painter.text(at, Align2::CENTER_CENTER, what, font, color);
    };
    text(-0.3, 0.055, "Give it up for", Color32::GRAY);
    text(-0.19, 0.11, singer, Color32::from_rgb(120, 200, 255));
    text(-0.09, 0.04, song, Color32::LIGHT_GRAY);
    if tally.total() == 0 {
        text(0.1, 0.06, "Cheer on your phone!", Color32::WHITE);
        return;
    }
    for (i, r) in Reaction::ALL.into_iter().enumerate() {
        let n = tally.0[i];
        let x = c.x + (i as f32 - 2.0) * h * 0.17;
        let (icon, number) = if n > 0 {
            (r.color(), Color32::WHITE)
        } else {
            (Color32::from_gray(60), Color32::from_gray(80))
        };
        painter.text(
            egui::pos2(x, c.y + h * 0.06),
            Align2::CENTER_CENTER,
            r.icon(),
            FontId::proportional((h * 0.1).max(5.0)),
            icon,
        );
        painter.text(
            egui::pos2(x, c.y + h * 0.16),
            Align2::CENTER_CENTER,
            n.to_string(),
            FontId::proportional((h * 0.055).max(5.0)),
            number,
        );
    }
    text(
        0.29,
        0.06,
        verdict(tally.total(), phones),
        Color32::from_rgb(255, 214, 102),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactions_stay_in_the_strips_beside_the_lyrics() {
        let tv = Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(1920.0, 1080.0));
        // The black bars beside a CD+G picture.
        let bar = (1920.0 - 1080.0 * 300.0 / 216.0) / 2.0;
        assert!(1920.0 * STRIP < bar);
        let cards = [
            Rect::from_min_size(egui::pos2(1700.0, 800.0), egui::vec2(270.0, 300.0)),
            Rect::from_min_size(egui::pos2(1700.0, 80.0), egui::vec2(270.0, 300.0)),
        ];
        let half = 1080.0 * SIZE / 2.0;
        for cards in [&cards[..0], &cards[..1], &cards[..]] {
            for left in [true, false] {
                for p in 0..=10 {
                    for ms in (0..3200).step_by(50) {
                        let age = Duration::from_millis(ms);
                        let (pos, alpha) = place(tv, cards, left, p as f32 / 10.0, age).unwrap();
                        let r = Rect::from_center_size(pos, egui::vec2(half * 2.0, half * 2.0));
                        assert!(tv.contains_rect(r), "{r:?} is off the screen");
                        let inside = if left {
                            r.right() <= tv.left() + 1920.0 * STRIP
                        } else {
                            r.left() >= tv.right() - 1920.0 * STRIP
                        };
                        assert!(inside, "{r:?} leaves its strip");
                        assert!(cards.iter().all(|c| !c.intersects(r)), "{r:?} on a code");
                        assert!((0.0..=0.9).contains(&alpha));
                    }
                }
            }
        }
    }

    #[test]
    fn a_flood_of_cheers_doesnt_fill_the_screen() {
        let mut f = Floats::default();
        let now = Instant::now();
        f.add(&[Reaction::Clap; 500], now);
        assert_eq!(f.list.len(), MAX_FLOATING);
        assert!(f.list.iter().any(|x| x.left) && f.list.iter().any(|x| !x.left));
        f.drop_done(now + LIFE + STAGGER * MAX_FLOATING as u32);
        assert!(f.is_empty());
    }

    #[test]
    fn the_card_is_kind_to_every_singer() {
        assert_eq!(verdict(1, 40), "Nice one!");
        assert_eq!(verdict(40, 4), "The crowd loved it!");
        assert_eq!(verdict(120, 4), "The room went wild!");
        assert_eq!(verdict(5, 0), "The crowd loved it!");
    }
}
