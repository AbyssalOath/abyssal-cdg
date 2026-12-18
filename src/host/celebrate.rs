//! Birthdays and first-timers on the singer screen: when someone the host
//! marked is up, their "Up next" screen gets a ribbon across the top
//! ("Happy birthday, Ann!") and confetti falling behind it all. Everything
//! is drawn with shapes, not emoji, so it looks the same on any computer.

use super::rotation::Celebrate;
use egui::{Color32, FontId, Pos2, Rect, Shape, Stroke};

/// Who's being celebrated on this turn (a duet can have two).
pub type Cheers = [(Celebrate, String)];

/// "Ann", "Ann and Bo".
fn and(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The ribbon's words.
pub fn banner_text(cheers: &Cheers) -> String {
    let of = |kind| -> Vec<&str> {
        cheers
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, n)| n.as_str())
            .collect()
    };
    let birthdays = of(Celebrate::Birthday);
    let firsts = of(Celebrate::FirstTime);
    let mut parts = Vec::new();
    if !birthdays.is_empty() {
        parts.push(format!("Happy birthday, {}!", and(&birthdays)));
    }
    if !firsts.is_empty() {
        let who = and(&firsts);
        parts.push(if birthdays.is_empty() {
            format!("{who}'s first time up! Make some noise!")
        } else {
            format!("{who}'s first time up!")
        });
    }
    parts.join("   ")
}

const GOLD: Color32 = Color32::from_rgb(255, 196, 61);
const GOLD_DARK: Color32 = Color32::from_rgb(190, 130, 30);
const INK: Color32 = Color32::from_rgb(30, 20, 10);

/// The confetti's colors.
const CONFETTI: [Color32; 7] = [
    Color32::from_rgb(255, 196, 61),
    Color32::from_rgb(120, 200, 255),
    Color32::from_rgb(255, 120, 140),
    Color32::from_rgb(130, 220, 150),
    Color32::from_rgb(200, 160, 255),
    Color32::from_rgb(255, 160, 90),
    Color32::WHITE,
];

/// The ribbon across the top of `rect`. Returns where it is.
pub fn draw_banner(painter: &egui::Painter, rect: Rect, cheers: &Cheers) -> Rect {
    let text = banner_text(cheers);
    if text.is_empty() {
        return Rect::NOTHING;
    }
    let h = rect.height().max(1.0);
    let band_h = h * 0.09;
    let center = egui::pos2(rect.center().x, rect.top() + h * 0.06);
    let max_w = rect.width() * 0.6;
    let mut size = band_h * 0.55;
    let mut galley = painter.layout_no_wrap(text.clone(), FontId::proportional(size), INK);
    let room = max_w - band_h;
    if galley.size().x > room {
        size *= room / galley.size().x;
        galley = painter.layout_no_wrap(text, FontId::proportional(size.max(4.0)), INK);
    }
    let w = (galley.size().x + band_h).min(max_w);
    let band = Rect::from_center_size(center, egui::vec2(w, band_h));
    // The ribbon's tails: a darker notched piece behind each end, one
    // mesh (no seams between its triangles).
    let tail = band_h * 0.9;
    let mut mesh = egui::Mesh::default();
    for side in [-1.0f32, 1.0] {
        let edge = if side < 0.0 {
            band.left()
        } else {
            band.right()
        };
        let inner = edge - side * band_h * 0.3;
        let outer = edge + side * tail;
        let top = band.top() + band_h * 0.18;
        let bottom = band.bottom() + band_h * 0.18;
        let notch = egui::pos2(outer - side * tail * 0.35, (top + bottom) / 2.0);
        let i = mesh.vertices.len() as u32;
        for p in [
            egui::pos2(inner, top),
            egui::pos2(outer, top),
            notch,
            egui::pos2(outer, bottom),
            egui::pos2(inner, bottom),
        ] {
            mesh.colored_vertex(p, GOLD_DARK);
        }
        // Fanned from the notch, which every other corner can see.
        for (a, b) in [(0, 1), (3, 4), (4, 0)] {
            mesh.add_triangle(i + 2, i + a, i + b);
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.rect_filled(band, band_h * 0.12, GOLD);
    painter.galley(band.center() - galley.size() / 2.0, galley, INK);
    band
}

/// A cheap, fixed "random" number in 0..1 for piece `i`, draw `k`.
fn noise(i: u32, k: u32) -> f32 {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (k as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 29;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// How many pieces fall at once.
const PIECES: u32 = 70;

/// Confetti falling over `rect` at `t` seconds (any running clock: it
/// loops). Small tumbling paper rectangles and dots, drifting side to side.
pub fn draw_confetti(painter: &egui::Painter, rect: Rect, t: f64) {
    let h = rect.height().max(1.0);
    let w = rect.width();
    for i in 0..PIECES {
        let speed = 0.10 + 0.08 * noise(i, 1); // screen heights a second
        let start = noise(i, 2);
        let fall = ((t as f32 * speed + start) % 1.15) - 0.08;
        let sway = (t as f32 * (0.8 + noise(i, 3)) + noise(i, 4) * 6.3).sin() * w * 0.015;
        let at = Pos2::new(rect.left() + noise(i, 5) * w + sway, rect.top() + fall * h);
        let color = CONFETTI[(noise(i, 6) * CONFETTI.len() as f32) as usize % CONFETTI.len()];
        if noise(i, 7) < 0.25 {
            painter.circle_filled(at, h * 0.009, color);
            continue;
        }
        // A paper rectangle, spinning; its width shrinks and grows as it
        // turns over, which reads as tumbling.
        let spin = t as f32 * (2.0 + 3.0 * noise(i, 8)) + noise(i, 9) * 6.3;
        let (len, wid) = (h * 0.024, h * 0.012 * spin.cos().abs().max(0.15));
        let (s, c) = (spin * 0.5).sin_cos();
        let along = egui::vec2(c, s);
        let across = egui::vec2(-s, c);
        let pts = vec![
            at - along * len / 2.0 - across * wid / 2.0,
            at + along * len / 2.0 - across * wid / 2.0,
            at + along * len / 2.0 + across * wid / 2.0,
            at - along * len / 2.0 + across * wid / 2.0,
        ];
        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(kind: Celebrate, name: &str) -> (Celebrate, String) {
        (kind, name.to_string())
    }

    #[test]
    fn the_ribbon_says_whose_it_is() {
        use Celebrate::*;
        assert_eq!(banner_text(&[]), "");
        assert_eq!(banner_text(&[c(Birthday, "Ann")]), "Happy birthday, Ann!");
        assert_eq!(
            banner_text(&[c(FirstTime, "Bo")]),
            "Bo's first time up! Make some noise!"
        );
        assert_eq!(
            banner_text(&[c(Birthday, "Ann"), c(Birthday, "Bo")]),
            "Happy birthday, Ann and Bo!"
        );
        assert_eq!(
            banner_text(&[c(Birthday, "Ann"), c(FirstTime, "Bo")]),
            "Happy birthday, Ann!   Bo's first time up!"
        );
    }

    /// Confetti and the ribbon draw inside the screen, and the confetti
    /// moves.
    #[test]
    fn it_draws_on_the_screen_and_falls() {
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 900.0));
        let shapes_at = |t: f64| {
            let ctx = egui::Context::default();
            let mut band = Rect::NOTHING;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter().clone();
                draw_confetti(&p, screen, t);
                band = draw_banner(&p, screen, &[(Celebrate::Birthday, "W".repeat(60))]);
            });
            out.textures_delta.clear();
            (
                band,
                out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>(),
            )
        };
        let (band, a) = shapes_at(1.0);
        let (_, b) = shapes_at(2.0);
        assert!(a.len() > PIECES as usize, "{}", a.len());
        assert_ne!(a, b, "it moves");
        // A long name shrinks to fit: the ribbon stays in the middle 60%.
        assert!(band.width() <= screen.width() * 0.6 + 0.5, "{band:?}");
        assert!(band.top() > 0.0 && band.bottom() < screen.height() * 0.12);
    }

    #[test]
    fn confetti_is_spread_out_and_moves() {
        let a: Vec<f32> = (0..PIECES).map(|i| noise(i, 5)).collect();
        assert!(a.iter().all(|v| (0.0..1.0).contains(v)));
        // Across the whole width, not bunched up.
        let left = a.iter().filter(|v| **v < 0.5).count();
        assert!((20..=50).contains(&left), "{left}");
        assert_ne!(noise(3, 1), noise(4, 1));
        assert_ne!(noise(3, 1), noise(3, 2));
    }
}
