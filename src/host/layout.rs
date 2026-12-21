//! Where the words go on the singer screen while nobody's up: the title,
//! how to sign up (or who's coming up), and the music playing. The host
//! drags them on the preview (`collage.rs`, along with the pictures).
//!
//! A [`Spot`] is how far something is from its usual place, so settings
//! from before 0.5.2 (all at home) look as they always did.

use super::display::{Look, ACCENT};
use egui::{Align2, Color32, FontId, Galley, Painter, Pos2, Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    Title,
    /// How to sign up, or the next singers.
    Invite,
    Music,
}

impl Word {
    pub const ALL: [Word; 3] = [Word::Title, Word::Invite, Word::Music];

    pub fn label(self) -> &'static str {
        match self {
            Word::Title => "Title",
            Word::Invite => "Sign-up line",
            Word::Music => "Music line",
        }
    }
}

/// How small and how big words can be made.
pub const SCALES: std::ops::RangeInclusive<f32> = 0.4..=3.0;

/// Where some words are, compared with their usual place and size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    /// How far they've been moved, as shares of the screen.
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl Default for Spot {
    fn default() -> Self {
        Spot {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WordLayout {
    pub title: Spot,
    pub invite: Spot,
    pub music: Spot,
}

impl WordLayout {
    pub fn spot(&self, w: Word) -> Spot {
        match w {
            Word::Title => self.title,
            Word::Invite => self.invite,
            Word::Music => self.music,
        }
    }

    pub fn spot_mut(&mut self, w: Word) -> &mut Spot {
        match w {
            Word::Title => &mut self.title,
            Word::Invite => &mut self.invite,
            Word::Music => &mut self.music,
        }
    }

    /// The title and the line under it are where they always were: they
    /// share a box.
    pub fn together(&self) -> bool {
        self.title == Spot::default() && self.invite == Spot::default()
    }
}

/// What there is to say.
#[derive(Clone, Copy)]
pub struct Say<'a> {
    pub next: &'a [String],
    pub music: Option<&'a str>,
    /// A phone room is open: there's a code to scan.
    pub room_open: bool,
}

/// Some words, laid out.
pub struct Block {
    lines: Vec<(Pos2, Arc<Galley>)>,
    pub rect: Rect,
}

impl Block {
    fn shift(&mut self, by: Vec2) {
        for l in &mut self.lines {
            l.0 += by;
        }
        self.rect = self.rect.translate(by);
    }

    pub fn paint(self, painter: &Painter) {
        for (at, line) in self.lines {
            painter.galley(at, line, Color32::WHITE);
        }
    }
}

/// The words `w` at their usual place in `area`, `scale` times their usual
/// size. `None` if there's nothing to say.
fn usual(
    painter: &Painter,
    area: Rect,
    w: Word,
    scale: f32,
    look: &Look,
    say: &Say,
    dim: Color32,
) -> Option<Block> {
    let h = area.height().max(1.0);
    let c = area.center();
    let mut b = Block {
        lines: Vec::new(),
        rect: Rect::NOTHING,
    };
    // (Sizes as shares of the height, with the least that can be read.)
    let (big, mid, small) = ((0.09, 8.0), (0.055, 6.0), (0.04, 5.0));
    let mut line = |at: Pos2, anchor: Align2, text: String, size: (f32, f32), color: Color32| {
        let mut font = FontId::proportional((h * size.0 * scale).max(size.1));
        let mut g = painter.layout_no_wrap(text.clone(), font.clone(), color);
        let fits = area.width() * 0.9;
        if g.size().x > fits {
            font.size *= fits / g.size().x;
            g = painter.layout_no_wrap(text, font, color);
        }
        let r = anchor.anchor_size(at, g.size());
        b.rect |= r;
        b.lines.push((r.min, g));
    };
    let middle = Align2::CENTER_CENTER;
    match w {
        Word::Title => {
            if !look.title.is_empty() {
                let at = c - egui::vec2(0.0, h * 0.28);
                line(at, middle, look.title.to_string(), big, ACCENT);
            }
        }
        Word::Invite if say.next.is_empty() => {
            if look.invite {
                let text = if say.room_open {
                    "Scan the code to pick a song!"
                } else {
                    "Ask the host to put your name down!"
                };
                line(c, middle, text.to_string(), mid, Color32::WHITE);
            }
        }
        Word::Invite => {
            let at = |y: f32| c + egui::vec2(0.0, h * y * scale);
            line(at(-0.14), middle, "Coming up".to_string(), small, dim);
            for (i, name) in say.next.iter().take(6).enumerate() {
                let text = format!("{}. {name}", i + 1);
                line(
                    at(-0.06 + i as f32 * 0.07),
                    middle,
                    text,
                    mid,
                    Color32::WHITE,
                );
            }
        }
        Word::Music => {
            if let Some(m) = say.music {
                let at = area.center_bottom() - egui::vec2(0.0, h * 0.06);
                line(at, Align2::CENTER_BOTTOM, format!("🎵 {m}"), small, dim);
            }
        }
    }
    (!b.lines.is_empty()).then_some(b)
}

/// How far the box goes past words that have been moved, as a share of the
/// height.
pub const PAD: f32 = 0.025;

/// The part of `area` words can be moved about in, with room for their box.
fn room(area: Rect) -> Rect {
    area.shrink(area.height() * PAD)
}

/// The words `w` where the host put them, all in view.
pub fn block(
    painter: &Painter,
    area: Rect,
    w: Word,
    spot: Spot,
    look: &Look,
    say: &Say,
    dim: Color32,
) -> Option<Block> {
    let scale = spot.scale.clamp(*SCALES.start(), *SCALES.end());
    let mut b = usual(painter, area, w, scale, look, say, dim)?;
    if spot == Spot::default() {
        return Some(b);
    }
    let room = room(area);
    let fits = (room.size() / b.rect.size()).min_elem();
    if fits < 1.0 {
        b = usual(painter, area, w, scale * fits, look, say, dim)?;
    }
    let half = b.rect.size() / 2.0;
    let to = b.rect.center() + egui::vec2(spot.x, spot.y) * area.size();
    let to = to.min(room.max - half).max(room.min + half);
    b.shift(to - b.rect.center());
    Some(b)
}

/// Where `spot` ends up when its words are dragged so their middle is at
/// `to`. `rect` lays the words out for a spot.
pub fn moved(area: Rect, spot: Spot, to: Pos2, rect: impl Fn(Spot) -> Option<Rect>) -> Spot {
    let Some(now) = rect(spot) else { return spot };
    let by = (to - now.center()) / area.size();
    // From where they are now: `spot` may ask for more than there's room for.
    let home = Spot {
        x: 0.0,
        y: 0.0,
        ..spot
    };
    let Some(home) = rect(home) else { return spot };
    let at = (now.center() - home.center()) / area.size() + by;
    let next = Spot {
        x: at.x,
        y: at.y,
        ..spot
    };
    // Don't remember the part that's past the edge.
    let Some(r) = rect(next) else { return spot };
    let at = (r.center() - home.center()) / area.size();
    Spot {
        x: at.x,
        y: at.y,
        ..spot
    }
}

/// Words resized by dragging a corner to `to`: the corner across from it
/// stays at `anchor`, and they grow `towards` (1 or -1 each way).
pub fn stretched(
    area: Rect,
    spot: Spot,
    anchor: Pos2,
    towards: Vec2,
    to: Pos2,
    rect: impl Fn(Spot) -> Option<Rect>,
) -> Spot {
    let Some(now) = rect(spot) else { return spot };
    let room = room(area);
    let edge = egui::pos2(
        if towards.x > 0.0 {
            room.right()
        } else {
            room.left()
        },
        if towards.y > 0.0 {
            room.bottom()
        } else {
            room.top()
        },
    );
    let most = ((edge - anchor) * towards / now.size()).min_elem();
    let by = ((to - anchor) * towards / now.size()).max_elem().min(most);
    let next = Spot {
        scale: (spot.scale * by).clamp(*SCALES.start(), *SCALES.end()),
        ..spot
    };
    let Some(size) = rect(next).map(|r| r.size()) else {
        return spot;
    };
    moved(area, next, anchor + towards * size / 2.0, rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TV: Rect = Rect {
        min: Pos2::new(0.0, 0.0),
        max: Pos2::new(1920.0, 1080.0),
    };

    /// Runs `f` with a way to lay words out on the TV.
    fn with(f: impl Fn(&dyn Fn(Word, Spot) -> Option<Rect>)) {
        let names: Vec<String> = (0..6).map(|i| format!("Singer {i}")).collect();
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for next in [&[][..], &names] {
                let say = Say {
                    next,
                    music: Some("Toto - Africa"),
                    room_open: false,
                };
                f(&|w, s| {
                    block(ui.painter(), TV, w, s, &Look::plain(), &say, Color32::GRAY)
                        .map(|b| b.rect)
                });
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn words_stay_in_view_wherever_they_go() {
        with(|lay| {
            for w in Word::ALL {
                for x in [-9.0, -0.3, 0.0, 0.5] {
                    for y in [-9.0, 0.1, 4.0] {
                        for scale in [0.0, 0.4, 1.0, 3.0, 50.0] {
                            let r = lay(w, Spot { x, y, scale }).unwrap();
                            assert!(TV.contains_rect(r), "{w:?} {x} {y} {scale}: {r:?}");
                        }
                    }
                }
            }
        });
    }

    #[test]
    fn dragging_words_moves_and_sizes_them() {
        with(|lay| {
            for w in Word::ALL {
                let home = lay(w, Spot::default()).unwrap();
                let to = Pos2::new(700.0, 500.0);
                let s = moved(TV, Spot::default(), to, |s| lay(w, s));
                assert!(lay(w, s).unwrap().center().distance(to) < 1.0);
                // Past the edge, then a little back: no dead zone.
                let far = moved(TV, s, Pos2::new(-5000.0, 500.0), |s| lay(w, s));
                let left = lay(w, far).unwrap().center();
                let back = moved(TV, far, left + egui::vec2(50.0, 0.0), |s| lay(w, s));
                assert!((lay(w, back).unwrap().center().x - left.x - 50.0).abs() < 1.0);
                // And home again.
                let s = moved(TV, far, home.center(), |s| lay(w, s));
                assert!(s.x.abs() < 0.001 && s.y.abs() < 0.001, "{s:?}");

                for to in [egui::vec2(1.0, 1.0), egui::vec2(-1.0, 1.0)] {
                    let anchor = home.center() - home.size() / 2.0 * to;
                    for by in [0.6, 1.2] {
                        let pull = anchor + home.size() * to * by;
                        let s = stretched(TV, Spot::default(), anchor, to, pull, |s| lay(w, s));
                        let r = lay(w, s).unwrap();
                        assert_eq!(s.scale > 1.0, by > 1.0, "{w:?} {s:?}");
                        let still = r.center() - r.size() / 2.0 * to;
                        assert!(still.distance(anchor) < 2.0, "{w:?} {still} {anchor}");
                    }
                }
            }
        });
    }

    #[test]
    fn older_layouts_load_at_home() {
        let l: WordLayout = serde_json::from_str("{}").unwrap();
        assert!(l.together() && l.music == Spot::default());
        let l: WordLayout = serde_json::from_str(r#"{"title":{"x":0.2}}"#).unwrap();
        assert!(!l.together() && l.title.scale == 1.0);
    }
}
