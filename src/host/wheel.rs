//! Pick someone at random, on the singer screen: a wheel of names that
//! spins and slows to a stop, ticking as each slice passes the pointer.
//! With too many names to read on a wheel, a slot-machine reel of names
//! instead, which slows the same way. For "who sings next?", door prizes,
//! dares, or the order of a gift draw (numbers instead of names).
//!
//! The winner is drawn first ([`Spin::new`]); the motion is then worked out
//! to land on them, never on the line between two. One easing curve drives
//! both the picture and the ticks: [`Spin::ticks`] is a sound made up front
//! with a tick at the moment each edge passes, and the screen follows that
//! sound's own play position, so the two can't drift apart.
//!
//! A second spin can then pick a song for them, on a wider reel
//! ([`Spin::songs`]). Picking doesn't touch the rotation.

use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke};
use std::f32::consts::{PI, TAU};

/// The most names a wheel shows; more go on a reel.
pub const WHEEL_MAX: usize = 16;
/// The tick sound's sample rate.
pub const RATE: u32 = 44_100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Wheel,
    Reel,
    /// A reel of songs: wider, and always a reel.
    Songs,
}

/// One spin: who's on it, who wins, and how it moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Spin {
    pub names: Vec<String>,
    pub winner: usize,
    pub kind: Kind,
    /// Where it starts and how far it goes, in slots (slices or rows).
    from: f64,
    travel: f64,
    /// How long it moves, in seconds.
    pub secs: f64,
}

/// A random number below `n` (0 for 0), from the operating system.
pub fn random_below(n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (getrandom::u64().unwrap_or(0) % n as u64) as usize
}

/// A random fraction in 0..1.
fn random_unit() -> f64 {
    (getrandom::u64().unwrap_or(0) >> 11) as f64 / (1u64 << 53) as f64
}

impl Spin {
    /// A spin of `names` (at least one), with the winner drawn at random.
    pub fn new(names: Vec<String>) -> Spin {
        let kind = if names.len() <= WHEEL_MAX {
            Kind::Wheel
        } else {
            Kind::Reel
        };
        Spin::random(names, kind)
    }

    /// A reel of `songs` (at least one), the winner drawn at random.
    pub fn songs(songs: Vec<String>) -> Spin {
        Spin::random(songs, Kind::Songs)
    }

    fn random(names: Vec<String>, kind: Kind) -> Spin {
        let winner = random_below(names.len());
        let from = random_below(names.len()) as f64 + random_unit();
        // Inside the winner's slot, but not near its edges: 0.2-0.8 on a
        // wheel (it looks natural); dead center on a reel (it lines up).
        let land = if kind == Kind::Wheel {
            0.2 + 0.6 * random_unit()
        } else {
            0.5
        };
        Spin::landing(names, kind, winner, from, land)
    }

    /// A spin of `names` from `from` that lands `land` (0-1) of the way
    /// into `winner`'s slot.
    fn landing(names: Vec<String>, kind: Kind, winner: usize, from: f64, land: f64) -> Spin {
        let n = names.len().max(1) as f64;
        // A few turns of the wheel (at least 40 slots, so a small wheel
        // still goes round plenty); a reel runs past everyone at least
        // once, then a bit.
        let min = match kind {
            Kind::Wheel => (4.0 * n).max(40.0),
            Kind::Reel | Kind::Songs => (n + 30.0).max(45.0),
        };
        let target = winner as f64 + land;
        let mut end = target + (((from + min - target) / n).ceil()) * n;
        if end - from < min {
            end += n;
        }
        let secs = match kind {
            Kind::Wheel => 7.0,
            Kind::Reel => 6.0,
            Kind::Songs => 5.0,
        };
        Spin {
            names,
            winner,
            kind,
            from,
            travel: end - from,
            secs,
        }
    }

    /// Where it is (in slots) `t` seconds in: fast at first, slowing to a
    /// stop (cubic ease-out). Slot `i` is under the pointer while the
    /// position is between `i` and `i + 1` (wrapping round).
    pub fn at(&self, t: f64) -> f64 {
        let x = (t / self.secs).clamp(0.0, 1.0);
        self.from + self.travel * (1.0 - (1.0 - x).powi(3))
    }

    pub fn done(&self, t: f64) -> bool {
        t >= self.secs
    }

    /// When each tick comes: the moments the position crosses a whole
    /// number (an edge passing the pointer), in seconds.
    pub fn tick_times(&self) -> Vec<f64> {
        let first = self.from.floor() as i64 + 1;
        let last = (self.from + self.travel).floor() as i64;
        (first..=last)
            .map(|k| {
                // Solve from + travel * (1 - (1 - x)^3) = k for x.
                let p = ((k as f64 - self.from) / self.travel).clamp(0.0, 1.0);
                (1.0 - (1.0 - p).cbrt()) * self.secs
            })
            .collect()
    }

    /// The ticks as a sound (mono, at [`RATE`]), running a little past the
    /// stop so its play position can clock the whole spin.
    pub fn ticks(&self) -> Vec<i16> {
        let len = ((self.secs + 0.5) * RATE as f64) as usize;
        let mut mix = vec![0f32; len];
        let tick = tick_sound();
        for t in self.tick_times() {
            let at = (t * RATE as f64) as usize;
            for (i, v) in tick.iter().enumerate() {
                if let Some(m) = mix.get_mut(at + i) {
                    *m += v;
                }
            }
        }
        mix.iter()
            .map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            .collect()
    }
}

/// One tick: a short, dry click, like a flapper hitting a peg - a high
/// knock that dies away fast, over a lower thump. Made here, not a
/// recording.
fn tick_sound() -> Vec<f32> {
    let n = RATE as usize * 3 / 100;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let knock = (TAU * 2400.0 * t).sin() * (-t * 450.0).exp();
            let thump = (TAU * 700.0 * t).sin() * (-t * 160.0).exp();
            (0.36 * knock + 0.28 * thump) * (1.0 - (-t * 4000.0).exp())
        })
        .collect()
}

/// The slices' colors, going round. Bright enough for dark text.
const COLORS: [Color32; 8] = [
    Color32::from_rgb(255, 196, 61),
    Color32::from_rgb(120, 200, 255),
    Color32::from_rgb(255, 120, 140),
    Color32::from_rgb(130, 220, 150),
    Color32::from_rgb(200, 160, 255),
    Color32::from_rgb(255, 160, 90),
    Color32::from_rgb(110, 225, 215),
    Color32::from_rgb(240, 150, 220),
];

/// Slot `i`'s color: round the list, but never the same as a neighbor,
/// the last slice and the first included.
fn slot_color(i: usize, n: usize) -> Color32 {
    let c = COLORS.len();
    if n > 1 && i == n - 1 && (n - 1).is_multiple_of(c) {
        return COLORS[c / 2];
    }
    COLORS[i % c]
}

const TEXT_DARK: Color32 = Color32::from_rgb(20, 20, 30);
const ACCENT: Color32 = Color32::from_rgb(120, 200, 255);

/// What the screen shows of a spin.
pub struct View<'a> {
    pub spin: &'a Spin,
    /// Seconds into it.
    pub t: f64,
    /// The heading above it.
    pub heading: &'a str,
    /// Picked earlier tonight (in order), when they're being left out.
    pub picked: &'a [String],
    /// What it says once it stops (empty: the winner's name).
    pub result: &'a str,
}

/// Draws a spin into `rect`. Returns where its text went.
pub fn draw(painter: &egui::Painter, rect: Rect, v: &View) -> Rect {
    let h = rect.height().max(1.0);
    let mut text = painter.text(
        rect.center_top() + egui::vec2(0.0, h * 0.07),
        Align2::CENTER_CENTER,
        v.heading,
        FontId::proportional((h * 0.06).max(6.0)),
        Color32::WHITE,
    );
    let pos = v.spin.at(v.t);
    let done = v.spin.done(v.t);
    let area = Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + h * 0.13),
        egui::pos2(rect.right(), rect.bottom() - h * 0.17),
    );
    match v.spin.kind {
        Kind::Wheel => draw_wheel(painter, area, v.spin, pos, done),
        Kind::Reel | Kind::Songs => draw_reel(painter, area, v.spin, pos, done),
    }
    if done {
        let name = match v.result {
            "" => &v.spin.names[v.spin.winner],
            said => said,
        };
        text |= super::display::text_to_fit(
            painter,
            rect,
            rect.center_bottom() - egui::vec2(0.0, h * 0.1),
            name,
            FontId::proportional((h * 0.09).max(8.0)),
            ACCENT,
        );
    }
    if !v.picked.is_empty() {
        text |= super::display::text_to_fit(
            painter,
            rect,
            rect.center_bottom() - egui::vec2(0.0, h * 0.025),
            &format!("Picked so far: {}", v.picked.join(", ")),
            FontId::proportional((h * 0.032).max(5.0)),
            Color32::LIGHT_GRAY,
        );
    }
    text
}

/// A point `r` from `c` at angle `a` (0 = right, clockwise on screen).
fn polar(c: Pos2, r: f32, a: f32) -> Pos2 {
    c + egui::vec2(a.cos(), a.sin()) * r
}

fn draw_wheel(painter: &egui::Painter, area: Rect, spin: &Spin, pos: f64, done: bool) {
    let n = spin.names.len().max(1);
    let r = area.height().min(area.width()) * 0.5 * 0.96;
    let c = area.center();
    let slice = TAU / n as f32;
    // Slot `pos` sits under the pointer at the top.
    let turn = (pos.rem_euclid(n as f64)) as f32;
    let top = -PI / 2.0;
    let edge = Stroke::new((r * 0.008).max(1.0), Color32::from_gray(25));
    for i in 0..n {
        let a0 = top + (i as f32 - turn) * slice;
        let mut color = slot_color(i, n);
        if done && i != spin.winner {
            color = color.gamma_multiply(0.35);
        }
        let steps = ((slice / TAU) * 120.0).ceil().max(3.0) as usize;
        let mut pts = vec![c];
        for s in 0..=steps {
            pts.push(polar(c, r, a0 + slice * s as f32 / steps as f32));
        }
        // A fan of one slice is convex: fine for egui's polygon fill.
        painter.add(Shape::convex_polygon(pts, color, edge));
        // The name along the middle of the slice, centered between the
        // hub and the rim, and never upside down.
        let mid = a0 + slice / 2.0;
        let name = &spin.names[i];
        let room = r * 0.72;
        let tall = (r * slice * 0.5).min(r * 0.17);
        let mut size = tall;
        let mut galley =
            painter.layout_no_wrap(name.clone(), FontId::proportional(size.max(4.0)), TEXT_DARK);
        if galley.size().x > room {
            size *= room / galley.size().x;
            galley = painter.layout_no_wrap(
                name.clone(),
                FontId::proportional(size.max(4.0)),
                TEXT_DARK,
            );
        }
        // On the left half, turned round so it reads the right way up.
        let pointing_left = mid.cos() < 0.0;
        let angle = if pointing_left { mid + PI } else { mid };
        let along = egui::vec2(angle.cos(), angle.sin());
        let across = egui::vec2(-angle.sin(), angle.cos());
        let center = polar(c, r * 0.56, mid);
        let corner = center - along * (galley.size().x / 2.0) - across * (galley.size().y / 2.0);
        let text_color = if done && i != spin.winner {
            TEXT_DARK.gamma_multiply(0.6)
        } else {
            TEXT_DARK
        };
        painter.add(egui::epaint::TextShape::new(corner, galley, text_color).with_angle(angle));
    }
    // The hub, and the rim.
    painter.circle(
        c,
        r * 0.12,
        Color32::from_gray(30),
        Stroke::new(r * 0.015, Color32::WHITE),
    );
    painter.circle_stroke(c, r, Stroke::new((r * 0.02).max(1.5), Color32::WHITE));
    // The pointer, at the top, pointing in.
    let w = r * 0.07;
    let tip = egui::pos2(c.x, c.y - r * 0.9);
    let base = c.y - r - r * 0.06;
    painter.add(Shape::convex_polygon(
        vec![egui::pos2(c.x - w, base), egui::pos2(c.x + w, base), tip],
        Color32::WHITE,
        Stroke::new((r * 0.01).max(1.0), Color32::from_gray(25)),
    ));
}

fn draw_reel(painter: &egui::Painter, area: Rect, spin: &Spin, pos: f64, done: bool) {
    let n = spin.names.len().max(1) as i64;
    let row = area.height() / 5.0;
    let c = area.center();
    let w = match spin.kind {
        Kind::Songs => area.width() * 0.8,
        _ => area.width() * 0.6,
    };
    let window = Rect::from_center_size(c, egui::vec2(w, area.height()));
    let painter = painter.with_clip_rect(window.intersect(painter.clip_rect()));
    painter.rect_filled(window, row * 0.15, Color32::from_gray(22));
    // Row `k` is centered when the position is `k + 0.5`.
    let first = (pos - 3.0).floor() as i64;
    for k in first..first + 7 {
        let i = k.rem_euclid(n) as usize;
        let y = c.y + ((k as f64 + 0.5 - pos) as f32) * row;
        let r = Rect::from_center_size(egui::pos2(c.x, y), egui::vec2(w * 0.96, row * 0.86));
        let mut color = slot_color(i, n as usize);
        let centered = (y - c.y).abs() < row / 2.0;
        if done && !(centered && i == spin.winner) {
            color = color.gamma_multiply(0.3);
        } else if !centered {
            color = color.gamma_multiply(0.6);
        }
        painter.rect_filled(r, row * 0.12, color);
        super::display::text_to_fit(
            &painter,
            r.shrink(row * 0.1),
            r.center(),
            &spin.names[i],
            FontId::proportional((row * 0.5).max(5.0)),
            TEXT_DARK,
        );
    }
    // The pay line: a frame round the middle row, and arrows either side.
    let line = Rect::from_center_size(c, egui::vec2(w, row));
    painter.rect_stroke(
        line,
        row * 0.12,
        Stroke::new((row * 0.06).max(1.5), Color32::WHITE),
        egui::StrokeKind::Outside,
    );
    // Fades at the top and bottom, so the rows seem to come round a drum:
    // one smooth gradient each (a mesh with a color per corner).
    let fade = row * 1.6;
    let dark = Color32::from_black_alpha(230);
    for (top, bottom, top_color, bottom_color) in [
        (
            window.top(),
            window.top() + fade,
            dark,
            Color32::TRANSPARENT,
        ),
        (
            window.bottom() - fade,
            window.bottom(),
            Color32::TRANSPARENT,
            dark,
        ),
    ] {
        let mut mesh = egui::Mesh::default();
        let (l, r) = (window.left(), window.right());
        mesh.colored_vertex(egui::pos2(l, top), top_color);
        mesh.colored_vertex(egui::pos2(r, top), top_color);
        mesh.colored_vertex(egui::pos2(r, bottom), bottom_color);
        mesh.colored_vertex(egui::pos2(l, bottom), bottom_color);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("Singer {i}")).collect()
    }

    /// Wherever it starts, it stops inside the winner's slot, away from
    /// the edges, after going round plenty.
    #[test]
    fn it_lands_inside_the_winners_slot() {
        for n in [1, 2, 3, 7, 16, 17, 40] {
            let kind = Spin::new(names(n)).kind;
            for winner in 0..n {
                for from in [0.0, 0.3, n as f64 - 0.1] {
                    let s = Spin::landing(names(n), kind, winner, from, 0.2);
                    let end = s.at(s.secs).rem_euclid(n as f64);
                    assert_eq!(end.floor() as usize, winner, "n={n} winner={winner}");
                    let into = end.fract();
                    assert!((0.19..=0.81).contains(&into), "{into}");
                    assert!(s.travel >= 40.0, "{}", s.travel);
                }
            }
        }
        // Songs go on a reel, however few.
        for n in [1, 5, 24] {
            let s = Spin::songs(names(n));
            assert_eq!(s.kind, Kind::Songs);
            let end = s.at(s.secs).rem_euclid(n as f64);
            assert!((end - s.winner as f64 - 0.5).abs() < 1e-6);
        }
        let s = Spin::new(names(9));
        let end = s.at(s.secs).rem_euclid(9.0);
        assert_eq!(end.floor() as usize, s.winner);
        assert!((0.2..=0.8).contains(&end.fract()));
    }

    #[test]
    fn a_crowd_gets_the_reel_and_a_small_group_the_wheel() {
        assert_eq!(Spin::new(names(WHEEL_MAX)).kind, Kind::Wheel);
        let reel = Spin::new(names(WHEEL_MAX + 1));
        assert_eq!(reel.kind, Kind::Reel);
        // A reel lines the winner up dead center.
        assert!((reel.at(reel.secs).fract() - 0.5).abs() < 1e-9);
    }

    /// It only ever slows down, and stops still.
    #[test]
    fn it_slows_down_and_stops() {
        let s = Spin::landing(names(8), Kind::Wheel, 3, 1.5, 0.5);
        let mut last = s.at(0.0);
        let mut last_step = f64::MAX;
        for i in 1..=700 {
            let p = s.at(i as f64 * 0.01);
            let step = p - last;
            assert!(step >= 0.0 && step <= last_step + 1e-9);
            last = p;
            last_step = step;
        }
        assert_eq!(s.at(s.secs), s.at(s.secs + 5.0));
    }

    /// One tick per edge passing the pointer, at the very moment it
    /// passes, coming further apart as it slows.
    #[test]
    fn a_tick_for_every_edge_as_it_passes() {
        let s = Spin::landing(names(10), Kind::Wheel, 4, 2.3, 0.5);
        let times = s.tick_times();
        let crossings = (s.at(s.secs).floor() - s.at(0.0).floor()) as usize;
        assert_eq!(times.len(), crossings);
        for (k, &t) in times.iter().enumerate() {
            let edge = s.at(0.0).floor() + 1.0 + k as f64;
            assert!((s.at(t) - edge).abs() < 1e-6, "{} vs {edge}", s.at(t));
        }
        let gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.windows(2).all(|g| g[1] >= g[0] - 1e-9));
        assert!(gaps.last().unwrap() > &0.2, "the last ticks are slow");
    }

    /// The sound has a tick where each one should be, and lasts past the
    /// stop.
    #[test]
    fn the_ticks_sound_where_the_edges_pass() {
        let s = Spin::landing(names(6), Kind::Wheel, 2, 0.5, 0.5);
        let pcm = s.ticks();
        assert!(pcm.len() as f64 >= s.secs * RATE as f64);
        let last = *s.tick_times().last().unwrap();
        let at = (last * RATE as f64) as usize;
        let loud = pcm[at..at + RATE as usize / 100]
            .iter()
            .map(|v| v.unsigned_abs())
            .max();
        assert!(loud.unwrap() > 3000, "{loud:?}");
        // Quiet just before it (the ticks are far apart by then).
        let before = &pcm[at - RATE as usize / 20..at - RATE as usize / 40];
        assert!(before.iter().all(|v| v.unsigned_abs() < 200));
    }

    #[test]
    fn neighbors_never_share_a_color() {
        for n in 2..=WHEEL_MAX + 30 {
            for i in 0..n {
                assert_ne!(slot_color(i, n), slot_color((i + 1) % n, n), "n={n} i={i}");
            }
        }
    }
}
