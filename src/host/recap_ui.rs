//! The 📊 Recap window (see `recap.rs`), and the picture of a night to
//! share. The picture in the window and the one saved are the same drawing:
//! saving runs it through egui off screen and fills in the triangles here.

use super::asks::AskBook;
use super::night::Night;
use super::recap::{self, ask_text, count_of, Recap, Stats};
use egui::{Align2, Color32, FontId, Painter, Rect, RichText};
use std::collections::HashSet;
use std::path::PathBuf;

/// The picture's size: 4:5, which social apps show whole.
const PICTURE: [usize; 2] = [1080, 1350];

pub struct RecapWindow {
    pub open: bool,
    /// Nights that are over, read when the window opens.
    past: Vec<(PathBuf, Recap)>,
    /// The night shown, counted from the newest.
    chosen: usize,
    heading: Option<String>,
    names: bool,
    confirm_delete: bool,
    note: Option<String>,
}

impl Default for RecapWindow {
    fn default() -> Self {
        RecapWindow {
            open: false,
            past: Vec::new(),
            chosen: 0,
            heading: None,
            names: true,
            confirm_delete: false,
            note: None,
        }
    }
}

impl RecapWindow {
    /// The top bar's button.
    pub fn button(&mut self, ui: &mut egui::Ui, night: &mut Night) {
        if ui
            .button("📊 Recap")
            .on_hover_text(
                "Tonight so far: songs, singers, the crowd's favorites and what guests asked \
                 for. Earlier nights too.",
            )
            .clicked()
        {
            self.open = !self.open;
            night.nights_changed = true;
            self.chosen = 0;
            self.note = None;
        }
    }

    /// `room`: the host's name for their karaoke (the songbook's title).
    pub fn ui(&mut self, ctx: &egui::Context, night: &mut Night, room: &str) {
        if !self.open {
            return;
        }
        if std::mem::take(&mut night.nights_changed) {
            self.past = night.data_dir().map(recap::kept).unwrap_or_default();
            self.confirm_delete = false;
        }
        let mut open = true;
        egui::Window::new("📊 Recap")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([760.0, 560.0])
            .show(ctx, |ui| self.contents(ui, night, room));
        self.open &= open;
    }

    fn contents(&mut self, ui: &mut egui::Ui, night: &mut Night, room: &str) {
        let now = super::night::unix_now();
        // Newest first: the show's own, then the ones kept.
        let mut nights: Vec<(Option<PathBuf>, Recap)> = night
            .recaps()
            .into_iter()
            .rev()
            .map(|r| (None, r))
            .collect();
        let live = nights.len();
        nights.extend(self.past.iter().map(|(p, r)| (Some(p.clone()), r.clone())));
        if nights.is_empty() {
            ui.label("Nothing sung yet. The recap fills in as the night goes on.");
            return;
        }
        self.chosen = self.chosen.min(nights.len() - 1);
        let label = |i: usize| {
            let (_, r) = &nights[i];
            let date = r.date();
            match (i == 0 && live > 0 && r.is_tonight(now), date.is_empty()) {
                (true, _) => "Tonight".to_string(),
                (false, true) => "Earlier".to_string(),
                (false, false) => date,
            }
        };
        ui.horizontal(|ui| {
            let before = self.chosen;
            egui::ComboBox::from_id_salt("recap_night")
                .width(240.0)
                .selected_text(label(self.chosen))
                .show_ui(ui, |ui| {
                    for i in 0..nights.len() {
                        ui.selectable_value(&mut self.chosen, i, label(i));
                    }
                });
            if before != self.chosen {
                self.note = None;
                self.confirm_delete = false;
            }
            let Some(path) = &nights[self.chosen].0 else {
                return;
            };
            if !self.confirm_delete {
                self.confirm_delete = ui.button("🗑 Delete this recap…").clicked();
                return;
            }
            ui.label("Delete it for good?");
            if ui.button("Delete").clicked() {
                self.note = std::fs::remove_file(path)
                    .err()
                    .map(|e| format!("Couldn't delete it: {e}"));
                self.past.retain(|(p, _)| p != path || p.exists());
                night.past_nights_changed();
                self.confirm_delete = false;
            }
            if ui.button("Cancel").clicked() {
                self.confirm_delete = false;
            }
        });
        let r = &nights[self.chosen].1;
        let stats = r.stats();
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(300.0);
                self.picture_side(ui, r, &stats, room);
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.vertical(|ui| details(ui, r, &stats, &night.asks))
                });
        });
    }

    /// The picture, and what to do with it.
    fn picture_side(&mut self, ui: &mut egui::Ui, r: &Recap, stats: &Stats, room: &str) {
        let heading = self.heading.get_or_insert_with(|| {
            // The songbook's title as it comes isn't a name for the night.
            let own = super::songbook::SongbookPrefs::default().title != room;
            let room = Some(room.trim()).filter(|r| own && !r.is_empty());
            room.unwrap_or("Karaoke Night").to_string()
        });
        let w = ui.available_width();
        let size = egui::vec2(w, w * PICTURE[1] as f32 / PICTURE[0] as f32);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        draw(
            &ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())),
            rect,
            r,
            stats,
            heading,
            self.names,
        );
        ui.horizontal(|ui| {
            ui.label("Heading");
            ui.add(
                egui::TextEdit::singleline(heading)
                    .char_limit(60)
                    .desired_width(f32::INFINITY),
            );
        });
        ui.checkbox(&mut self.names, "Show singers' names")
            .on_hover_text(
                "Untick it before you post the picture if your guests wouldn't want to be named.",
            );
        let mut save = false;
        ui.horizontal(|ui| {
            save = ui.button("💾 Save as a picture…").clicked();
            if ui
                .button("📋 Copy as text")
                .on_hover_text("The night in numbers and every song sung, to paste anywhere.")
                .clicked()
            {
                ui.ctx().copy_text(r.text(heading, self.names));
                self.note = Some("Copied.".into());
            }
        });
        if save {
            self.save_picture(r, stats);
        }
        if let Some(n) = &self.note {
            ui.label(RichText::new(n).small());
        }
    }

    fn save_picture(&mut self, r: &Recap, stats: &Stats) {
        let day = recap::local(r.start)
            .map(|t| t.format(" %Y-%m-%d").to_string())
            .unwrap_or_default();
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("karaoke{day}.png"))
            .add_filter("PNG picture", &["png"])
            .save_file()
        else {
            return;
        };
        let heading = self.heading.clone().unwrap_or_default();
        let img = picture(r, stats, &heading, self.names);
        let res = img.save_with_format(&path, image::ImageFormat::Png);
        self.note = Some(match res {
            Ok(()) => format!("Saved {}.", path.display()),
            Err(e) => format!("Couldn't save it: {e}"),
        });
    }
}

/// "45 min", "1 h 5 min".
pub fn minutes(secs: u32) -> String {
    match (secs / 3600, secs % 3600 / 60) {
        (0, 0) => "under a minute".into(),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// For the host: everything, the longest wait and the shopping list too.
fn details(ui: &mut egui::Ui, r: &Recap, s: &Stats, book: &AskBook) {
    ui.strong(format!(
        "{} · {} · {}",
        count_of(s.songs, "song"),
        count_of(s.singers, "singer"),
        count_of(s.cheers as usize, "cheer"),
    ));
    if let (Some(a), Some(b)) = (recap::local(r.start), recap::local(r.end)) {
        ui.label(format!(
            "From {} to {}",
            a.format("%H:%M"),
            b.format("%H:%M")
        ));
    }
    if s.duets > 0 {
        ui.label(count_of(s.duets, "duet"));
    }
    if let Some((who, secs)) = &s.longest_wait {
        ui.label(format!("Longest wait: {} ({who})", minutes(*secs)))
            .on_hover_text(
                "From asking for a song (or from their last one ending, or coming back from a \
                 break) to singing it.",
            );
    }
    let top = |list: &[(String, usize)]| {
        let top: Vec<String> = list
            .iter()
            .take(5)
            .map(|(t, n)| format!("{t} ({n})"))
            .collect();
        top.join(", ")
    };
    if !s.most_songs.is_empty() {
        ui.label(format!("Sang the most: {}", top(&s.most_songs)));
    }
    if !s.repeats.is_empty() {
        ui.label(format!("Sung more than once: {}", top(&s.repeats)));
    }

    let missing = r.missing(book);
    if !missing.is_empty() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.strong(format!(
                "Asked for, not in your library ({})",
                missing.len()
            ));
            if ui
                .small_button("📋 Copy")
                .on_hover_text("The list, one song a line.")
                .clicked()
            {
                let list: Vec<String> = missing.iter().map(|a| ask_text(a)).collect();
                ui.ctx().copy_text(list.join("\n"));
            }
        });
        for a in &missing {
            ui.label(ask_text(a));
        }
    }

    ui.add_space(8.0);
    ui.strong("Songs");
    for x in &r.songs {
        let when = recap::local(x.at)
            .map(|t| format!("{}  ", t.format("%H:%M")))
            .unwrap_or_default();
        let mut t = format!("{when}{}: {} - {}", x.names(), x.title, x.artist);
        if x.cheer_count() > 0 {
            t.push_str(&format!(" · 👏 {}", x.cheer_count()));
        }
        if x.sung() {
            ui.label(t);
        } else {
            ui.label(RichText::new(format!("{t} · stopped")).weak());
        }
    }
}

const ACCENT: Color32 = Color32::from_rgb(120, 200, 255);
const GOLD: Color32 = Color32::from_rgb(255, 214, 102);
const SOFT: Color32 = Color32::from_rgb(176, 168, 204);

/// Draws the night's picture into `rect` (any size, in [`PICTURE`]'s shape).
fn draw(p: &Painter, rect: Rect, r: &Recap, s: &Stats, heading: &str, names: bool) {
    let k = rect.width() / PICTURE[0] as f32;
    let at = |x: f32, y: f32| rect.min + egui::vec2(x, y) * k;
    // One line, cut short with … if it's wider than `width`.
    let line = |x: f32, y: f32, anchor: Align2, text: &str, size: f32, color, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_string(),
            FontId::proportional(size * k),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(width * k);
        let g = p.layout_job(job);
        let pos = anchor.anchor_size(at(x, y), g.size()).min;
        p.galley(pos, g, color);
    };

    let mut bg = egui::Mesh::default();
    let (top, bottom) = (Color32::from_rgb(52, 28, 92), Color32::from_rgb(14, 12, 26));
    for (pos, c) in [
        (rect.left_top(), top),
        (rect.right_top(), top),
        (rect.right_bottom(), bottom),
        (rect.left_bottom(), bottom),
    ] {
        bg.colored_vertex(pos, c);
    }
    bg.add_triangle(0, 1, 2);
    bg.add_triangle(0, 2, 3);
    p.add(bg);

    const CENTER: Align2 = Align2::CENTER_CENTER;
    line(540.0, 100.0, CENTER, heading, 76.0, Color32::WHITE, 960.0);
    line(540.0, 178.0, CENTER, &r.date(), 36.0, SOFT, 960.0);

    let mut numbers = vec![
        (s.songs, if s.songs == 1 { "song" } else { "songs" }),
        (s.singers, if s.singers == 1 { "singer" } else { "singers" }),
    ];
    if s.cheers > 0 {
        let what = if s.cheers == 1 { "cheer" } else { "cheers" };
        numbers.push((s.cheers as usize, what));
    } else if s.duets > 0 {
        numbers.push((s.duets, if s.duets == 1 { "duet" } else { "duets" }));
    }
    let (gap, n) = (24.0, numbers.len() as f32);
    let w = (960.0 - gap * (n - 1.0)) / n;
    for (i, (number, what)) in numbers.into_iter().enumerate() {
        let x = 60.0 + i as f32 * (w + gap);
        let card = Rect::from_min_max(at(x, 235.0), at(x + w, 425.0));
        p.rect_filled(
            card,
            22.0 * k,
            Color32::from_rgba_unmultiplied(255, 255, 255, 20),
        );
        let mid = x + w / 2.0;
        line(
            mid,
            310.0,
            CENTER,
            &number.to_string(),
            100.0,
            ACCENT,
            w - 20.0,
        );
        line(mid, 388.0, CENTER, what, 36.0, SOFT, w - 20.0);
    }

    const LEFT: Align2 = Align2::LEFT_CENTER;
    const RIGHT: Align2 = Align2::RIGHT_CENTER;
    const LAST: f32 = 1240.0;
    let mut y = 490.0;
    let title = |y: &mut f32, text: &str| {
        line(60.0, *y, LEFT, text, 34.0, GOLD, 960.0);
        *y += 56.0;
    };
    let what = |x: &recap::RecapSong| format!("{} - {}", x.title, x.artist);

    if !s.favorites.is_empty() {
        title(&mut y, "Crowd favorites");
        for x in s.favorites.iter().take(3).map(|&i| &r.songs[i]) {
            let count = format!("👏 {}", x.cheer_count());
            line(1020.0, y, RIGHT, &count, 36.0, GOLD, 200.0);
            let (first, second) = if names {
                (x.names(), what(x))
            } else {
                (x.title.clone(), x.artist.clone())
            };
            line(60.0, y, LEFT, &first, 42.0, Color32::WHITE, 740.0);
            line(60.0, y + 44.0, LEFT, &second, 30.0, SOFT, 740.0);
            y += 104.0;
        }
        y += 12.0;
    }
    if names && !s.most_songs.is_empty() {
        title(&mut y, "Sang the most");
        let list: Vec<String> = s
            .most_songs
            .iter()
            .take(3)
            .map(|(name, n)| format!("{name} ({n})"))
            .collect();
        line(
            60.0,
            y,
            LEFT,
            &list.join("   "),
            38.0,
            Color32::WHITE,
            960.0,
        );
        y += 78.0;
    }
    // The rest of the songs, each once, as many as there's room for.
    let shown = s.favorites.iter().take(3).map(|&i| &r.songs[i]);
    let key = |x: &recap::RecapSong| what(x).to_lowercase();
    let mut seen: HashSet<String> = shown.map(key).collect();
    let rest: Vec<&recap::RecapSong> = r.sung().filter(|x| seen.insert(key(x))).collect();
    if !rest.is_empty() {
        title(
            &mut y,
            if s.favorites.is_empty() {
                "We sang"
            } else {
                "We also sang"
            },
        );
        let room = ((LAST - y) / 46.0).floor().max(0.0) as usize + 1;
        let fits = if rest.len() > room {
            room - 1
        } else {
            rest.len()
        };
        for x in &rest[..fits] {
            line(60.0, y, LEFT, &what(x), 32.0, Color32::WHITE, 960.0);
            y += 46.0;
        }
        if fits < rest.len() {
            let more = format!("and {} more", rest.len() - fits);
            line(60.0, y, LEFT, &more, 32.0, SOFT, 960.0);
        }
    }
    line(
        540.0,
        1310.0,
        CENTER,
        "Abyssal CDG Creator",
        24.0,
        SOFT,
        960.0,
    );
}

/// The night's picture, to save.
fn picture(r: &Recap, s: &Stats, heading: &str, names: bool) -> image::RgbImage {
    let [w, h] = PICTURE;
    let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
    let ctx = egui::Context::default();
    ctx.set_fonts(crate::ui_fonts::definitions(None));
    let input = egui::RawInput {
        screen_rect: Some(rect),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        draw(
            &ui.painter().with_clip_rect(rect),
            rect,
            r,
            s,
            heading,
            names,
        );
    });
    // Everything is drawn with the one texture: the fonts, with a white
    // pixel for plain shapes.
    let mut tex = egui::ColorImage::filled([1, 1], Color32::WHITE);
    for delta in out.textures_delta.set.values().flatten() {
        let egui::ImageData::Color(img) = &delta.image;
        match delta.pos {
            None => tex = (**img).clone(),
            // A part of it, changed since.
            Some([x, y]) => {
                let (w, all) = (img.size[0].max(1), tex.size[0]);
                for (i, row) in img.pixels.chunks(w).enumerate() {
                    let from = (y + i) * all + x;
                    tex.pixels[from..from + w].copy_from_slice(row);
                }
            }
        }
    }
    out.textures_delta.clear();
    let mut px = image::RgbImage::new(w as u32, h as u32);
    for prim in ctx.tessellate(out.shapes, 1.0) {
        if let egui::epaint::Primitive::Mesh(m) = prim.primitive {
            for t in m.indices.as_chunks::<3>().0 {
                let v = [t[0], t[1], t[2]].map(|i| m.vertices[i as usize]);
                fill(&mut px, &tex, v);
            }
        }
    }
    px
}

/// Fills one triangle, blending as egui does (premultiplied colors). Pixels
/// on an edge two triangles share belong to one of them, so nothing see-
/// through is drawn twice.
fn fill(px: &mut image::RgbImage, tex: &egui::ColorImage, mut v: [egui::epaint::Vertex; 3]) {
    let cross = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| {
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
    };
    let mut area = cross(v[0].pos, v[1].pos, v[2].pos);
    if area < 0.0 {
        v.swap(1, 2);
        area = -area;
    }
    if area <= f32::EPSILON {
        return;
    }
    let bounds = Rect::from_points(&v.map(|x| x.pos));
    let (w, h) = px.dimensions();
    let range =
        |a: f32, b: f32, max: u32| (a.floor().max(0.0) as u32)..(b.ceil().max(0.0) as u32).min(max);
    // Top or left edges own the pixels exactly on them.
    let owns = |a: egui::Pos2, b: egui::Pos2| a.y > b.y || (a.y == b.y && a.x < b.x);
    let [tw, th] = tex.size;
    for y in range(bounds.top(), bounds.bottom(), h) {
        for x in range(bounds.left(), bounds.right(), w) {
            let c = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
            let mut k = [0.0; 3];
            let mut inside = true;
            for i in 0..3 {
                let (a, b) = (v[(i + 1) % 3].pos, v[(i + 2) % 3].pos);
                let e = cross(a, b, c);
                inside &= e > 0.0 || (e == 0.0 && owns(a, b));
                k[i] = e / area;
            }
            if !inside {
                continue;
            }
            let mix = |f: &dyn Fn(&egui::epaint::Vertex) -> f32| -> f32 {
                (0..3).map(|i| k[i] * f(&v[i])).sum()
            };
            let tx = (mix(&|v| v.uv.x) * tw as f32).clamp(0.0, tw as f32 - 1.0);
            let ty = (mix(&|v| v.uv.y) * th as f32).clamp(0.0, th as f32 - 1.0);
            let t = tex.pixels[ty as usize * tw + tx as usize].to_array();
            let src: [f32; 4] = std::array::from_fn(|i| {
                mix(&|v| v.color.to_array()[i] as f32) * t[i] as f32 / 255.0
            });
            let dst = px.get_pixel_mut(x, y);
            for i in 0..3 {
                let under = dst.0[i] as f32 * (1.0 - src[3] / 255.0);
                dst.0[i] = (src[i] + under).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::recap::RecapSong;
    use crate::host::rotation::Who;

    fn night(songs: usize, cheers: bool) -> Recap {
        let titles = [
            "Africa",
            "Islands in the Stream",
            "Dancing Queen",
            "Halo",
            "Hey Jude",
        ];
        let artists = [
            "Toto",
            "Dolly Parton & Kenny Rogers",
            "ABBA",
            "Beyoncé",
            "The Beatles",
        ];
        let start = crate::host::recap::tests::NINE_PM;
        let who = |i: usize| Who {
            id: i as u32,
            name: ["Ann", "Zoë", "Big Dave", "Cy"][i % 4].into(),
        };
        Recap {
            start,
            end: start + songs as u64 * 240,
            songs: (0..songs)
                .map(|i| RecapSong {
                    at: start + i as u64 * 240,
                    secs: 220,
                    who: if i % 5 == 1 {
                        vec![who(i % 4), who((i + 1) % 4)]
                    } else {
                        vec![who(i % 4)]
                    },
                    artist: artists[i % 5].into(),
                    title: format!("{} {}", titles[i % 5], i / 5 + 1),
                    number: i as u32,
                    completed: true,
                    cheers: [if cheers { (i as u32 * 7) % 40 } else { 0 }, 0, 0, 0, 0],
                    waited: Some(i as u32 * 60),
                    id: None,
                    adjust: Default::default(),
                })
                .collect(),
        }
    }

    /// Everything drawn stays on the picture, however big the night, and
    /// the saved pixels show it.
    #[test]
    fn the_picture_can_write_chinese_japanese_and_korean() {
        let with = |title: &str| {
            let mut r = night(1, false);
            r.songs[0].title = title.into();
            r.songs[0].artist = "鄧麗君".into();
            r.songs[0].who[0].name = "小明".into();
            picture(&r, &r.stats(), "卡拉OK 之夜", true)
        };
        // Boxes in place of the characters would look the same.
        assert!(with("月亮") != with("心的"));
        if let Ok(to) = std::env::var("ABYSSAL_TEST_PICTURE") {
            with("月亮代表我的心").save(to).unwrap();
        }
    }

    #[test]
    fn the_picture_fits_any_night() {
        let [w, h] = PICTURE;
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32));
        for (songs, cheers, names) in [
            (1, false, true),
            (3, true, true),
            (60, true, true),
            (60, false, false),
        ] {
            let r = night(songs, cheers);
            let s = r.stats();
            let heading = "W".repeat(60);
            let ctx = egui::Context::default();
            let mut texts: Vec<Rect> = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                draw(
                    &ui.painter().with_clip_rect(rect),
                    rect,
                    &r,
                    &s,
                    &heading,
                    names,
                );
            });
            out.textures_delta.clear();
            for shape in &out.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    texts.push(t.visual_bounding_rect());
                }
            }
            assert!(texts.len() > 6);
            for (i, a) in texts.iter().enumerate() {
                assert!(rect.contains_rect(*a), "{a:?} is off the picture");
                for b in &texts[i + 1..] {
                    let both = a.intersect(*b);
                    let meet = both.width() > 0.0 && both.height() > 6.0;
                    assert!(!meet, "{a:?} meets {b:?} ({songs} songs)");
                }
            }
        }
        let r = night(23, true);
        let img = picture(&r, &r.stats(), "Friday Karaoke", true);
        // The background, even where its two triangles meet, and white text.
        let dark = img.get_pixel(1075, 1345).0;
        assert!(dark.iter().all(|&c| c < 40), "{dark:?}");
        assert!(img.pixels().any(|p| p.0 == [255, 255, 255]));
        if let Ok(path) = std::env::var("ABYSSAL_TEST_RECAP_PICTURE") {
            img.save(path).unwrap();
        }
    }
}
