//! A picture spot on the singer screen, ready to draw: one picture, or a
//! slideshow that fades from each to the next (see `collage.rs`).
//!
//! Which slide it is comes from the computer's clock alone, so the TV and
//! the previews always show the same one.

use super::collage::Placed;
use egui::{Color32, Rect, TextureHandle, Vec2};
use std::time::Duration;

/// How long each picture can stay up, in seconds (its fade included).
pub const SECS: std::ops::RangeInclusive<f32> = 3.0..=60.0;
pub const USUAL_SECS: f32 = 8.0;
/// How long a fade takes, in seconds.
const FADE: f64 = 1.2;

/// A spot's pictures, loaded, and where they go.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub at: Placed,
    /// At least one.
    pub slides: Vec<TextureHandle>,
    pub secs: f32,
}

/// Seconds, the same all over the app.
pub fn clock() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The slide up at `t`, of `n` that stay `secs` each, and how far the next
/// one has faded in (0 to 1).
fn slide(t: f64, n: usize, secs: f32) -> (usize, f32) {
    let secs = secs.clamp(*SECS.start(), *SECS.end()) as f64;
    let turn = t / secs;
    let i = turn.floor().rem_euclid(n.max(1) as f64) as usize;
    let left = (1.0 - turn.rem_euclid(1.0)) * secs;
    (i, (1.0 - left / FADE).clamp(0.0, 1.0) as f32)
}

/// How long until any of these change: nothing in the middle of a fade,
/// `None` if they never do.
pub fn next_change(pictures: &[Shown], t: f64) -> Option<Duration> {
    let wait = |s: &Shown| {
        let secs = s.secs.clamp(*SECS.start(), *SECS.end()) as f64;
        let left = (1.0 - (t / secs).rem_euclid(1.0)) * secs;
        Duration::from_secs_f64((left - FADE).max(0.0))
    };
    pictures
        .iter()
        .filter(|s| s.slides.len() > 1)
        .map(wait)
        .min()
}

/// The shape that holds pictures of all these sizes, each as big as it can
/// be: their own if they're alike, squarer for tall and wide ones mixed.
fn frame(sizes: impl Iterator<Item = Vec2>) -> Vec2 {
    sizes
        .map(|s| s / s.max_elem().max(1.0) * 1000.0)
        .fold(Vec2::splat(1.0), Vec2::max)
}

impl Shown {
    pub fn frame(&self) -> Vec2 {
        frame(self.slides.iter().map(TextureHandle::size_vec2))
    }

    /// Where it goes in `area`.
    pub fn rect(&self, area: Rect) -> Rect {
        self.at.rect(area, self.frame())
    }

    /// Draws what's up at `t`, dimmed by `light`.
    pub fn draw(&self, painter: &egui::Painter, area: Rect, t: f64, light: Color32) {
        let r = self.rect(area);
        let n = self.slides.len();
        let (i, fade) = if n > 1 {
            slide(t, n, self.secs)
        } else {
            (0, 0.0)
        };
        // The next fades in over this one, which goes only then: nothing
        // shows through halfway.
        for (i, strength) in [(i, 2.0 - 2.0 * fade), ((i + 1) % n.max(1), 2.0 * fade)] {
            let Some(tex) = self.slides.get(i).filter(|_| strength > 0.0) else {
                continue;
            };
            let size = tex.size_vec2();
            let size = size * (r.size() / size.max(Vec2::splat(1.0))).min_elem();
            painter.image(
                tex.id(),
                Rect::from_center_size(r.center(), size),
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                light.gamma_multiply(strength.min(1.0)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_take_turns_and_fade_at_the_end() {
        assert_eq!(slide(0.0, 3, 10.0), (0, 0.0));
        assert_eq!(slide(8.7, 3, 10.0), (0, 0.0));
        let (i, half) = slide(10.0 - FADE / 2.0, 3, 10.0);
        assert!(i == 0 && (half - 0.5).abs() < 0.001);
        assert_eq!(slide(10.0, 3, 10.0), (1, 0.0));
        assert_eq!(slide(30.0, 3, 10.0), (0, 0.0), "round again");
        // Saved settings gone wrong.
        for (n, secs) in [(0, 5.0), (3, 0.0), (3, f32::MAX), (3, -1.0)] {
            let (i, f) = slide(1.8e9, n, secs);
            assert!(i < n.max(1) && (0.0..=1.0).contains(&f));
        }
    }

    #[test]
    fn mixed_shapes_share_a_frame() {
        let f = |s: &[[f32; 2]]| frame(s.iter().map(|s| Vec2::from(*s)));
        let near = |a: Vec2, b: [f32; 2]| assert!((a - Vec2::from(b)).length() < 0.1, "{a:?}");
        near(f(&[[600.0, 400.0]]), [1000.0, 666.67]);
        near(f(&[[600.0, 400.0], [3000.0, 2000.0]]), [1000.0, 666.67]);
        near(f(&[[600.0, 400.0], [400.0, 600.0]]), [1000.0, 1000.0]);
    }

    #[test]
    fn a_fade_shows_two_and_asks_to_be_drawn() {
        let ctx = egui::Context::default();
        let tex = |w, h| {
            let img = egui::ColorImage::filled([w, h], Color32::WHITE);
            ctx.load_texture("t", img, Default::default())
        };
        let show = |slides| Shown {
            at: Placed {
                id: 1,
                x: 0.5,
                y: 0.5,
                size: 0.5,
            },
            slides,
            secs: 10.0,
        };
        let one = show(vec![tex(4, 4)]);
        let two = show(vec![tex(6, 4), tex(4, 6)]);
        let area = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
        let mid = 10.0 - FADE / 2.0;
        for (s, t, n) in [(&one, mid, 1), (&two, 0.0, 1), (&two, mid, 2)] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                s.draw(ui.painter(), area, t, Color32::WHITE);
            });
            out.textures_delta.clear();
            assert_eq!(out.shapes.len(), n);
            for shape in &out.shapes {
                let r = shape.shape.visual_bounding_rect();
                assert!(s.rect(area).expand(0.1).contains_rect(r));
            }
        }
        let wait = |s: &Shown, t| next_change(std::slice::from_ref(s), t);
        assert_eq!(wait(&one, mid), None);
        assert_eq!(wait(&two, mid), Some(Duration::ZERO));
        let w = wait(&two, 0.0).unwrap().as_secs_f64();
        assert!((w - (10.0 - FADE)).abs() < 0.001);
    }
}
