//! The host's own pictures on the singer screen: several at once, each
//! moved and sized by hand on the preview in the Singer screen settings.
//! They go over the background picture and behind the words, wherever the
//! background shows (see `display::Look::shows_on`). The words are moved
//! and sized on the preview the same way (see `layout.rs`).
//!
//! Where a picture goes is kept as shares of the screen ([`Placed`]), so
//! it's the same on any TV. Each is our own copy, in [`FOLDER`].

use super::layout::{self, Spot, Word, WordLayout};
use super::look;
use super::night::Night;
use super::slides::{self, Shown};
use egui::{Color32, Pos2, Rect, TextureHandle, Vec2};
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Our copies, in the data folder: `<id>.png` or `<id>.jpg`.
const FOLDER: &str = "host-screen-pictures";
/// Slideshows' pictures included. Each can take several megabytes of the graphics card's memory.
pub const MAX_PICTURES: usize = 30;
/// The smallest a picture gets, as a share of the screen.
const MIN_SIZE: f32 = 0.05;
const NEW_SIZE: f32 = 0.35;

/// One picture, and where it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placed {
    /// Its file's name.
    pub id: u64,
    /// Its middle, as a share of the screen's width and height.
    pub x: f32,
    pub y: f32,
    /// How much of the screen it takes: at 1 it's as big as fits.
    pub size: f32,
}

impl Placed {
    /// Where it goes in `area`, all of it in view, for a picture of `pic`
    /// pixels.
    pub fn rect(&self, area: Rect, pic: Vec2) -> Rect {
        let fits = (area.size() / pic.max(Vec2::splat(1.0))).min_elem();
        let size = pic * fits * self.size.clamp(MIN_SIZE, 1.0);
        let middle = area.min + area.size() * egui::vec2(self.x, self.y);
        // (`max` last: rounding may leave no room at all.)
        let (low, high) = (area.min + size / 2.0, area.max - size / 2.0);
        Rect::from_center_size(middle.min(high).max(low), size)
    }

    /// The same picture with its middle at `to`, or as near as fits.
    fn moved(self, area: Rect, pic: Vec2, to: Pos2) -> Placed {
        let at = (to - area.min) / area.size();
        let p = Placed {
            x: at.x,
            y: at.y,
            ..self
        };
        let at = (p.rect(area, pic).center() - area.min) / area.size();
        Placed {
            x: at.x,
            y: at.y,
            ..p
        }
    }

    /// Resized by dragging a corner to `to`: the corner across from it
    /// stays at `anchor`, and the picture grows `towards` (1 or -1 each way).
    fn stretched(self, area: Rect, pic: Vec2, anchor: Pos2, towards: Vec2, to: Pos2) -> Placed {
        let whole = Placed { size: 1.0, ..self }.rect(area, pic).size();
        let out = (to - anchor) * towards;
        let edge = Pos2::new(
            if towards.x > 0.0 {
                area.right()
            } else {
                area.left()
            },
            if towards.y > 0.0 {
                area.bottom()
            } else {
                area.top()
            },
        );
        let room = ((edge - anchor) * towards / whole).min_elem();
        let size = (out / whole).max_elem().min(room).clamp(MIN_SIZE, 1.0);
        let p = Placed { size, ..self };
        p.moved(area, pic, anchor + towards * whole * size / 2.0)
    }
}

/// A spot on the screen: a picture, or a slideshow of several.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    /// The first picture, and where the spot is.
    #[serde(flatten)]
    pub at: Placed,
    /// The others that take turns with it.
    pub also: Vec<u64>,
    /// How long each stays up, in seconds.
    pub secs: f32,
}

impl Default for Picture {
    fn default() -> Self {
        Picture {
            at: Placed::default(),
            also: Vec::new(),
            secs: slides::USUAL_SECS,
        }
    }
}

impl Picture {
    fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        std::iter::once(self.at.id).chain(self.also.iter().copied())
    }

    /// Takes one out. (The last can't be: the spot goes instead.)
    fn take_out(&mut self, id: u64) {
        if self.at.id == id && !self.also.is_empty() {
            self.at.id = self.also.remove(0);
        } else {
            self.also.retain(|a| *a != id);
        }
    }
}

/// Every picture there is, in all the spots.
fn all_ids(pics: &[Picture]) -> impl Iterator<Item = u64> + '_ {
    pics.iter().flat_map(Picture::ids)
}

/// Where pictures being added go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum To {
    /// A spot each.
    Spots,
    /// One new spot: a slideshow.
    Show,
    /// The spot with this first picture.
    Into(u64),
}

/// Where a new picture goes: the first of a few spots with no other
/// picture's middle nearby.
fn free_spot(taken: &[Picture]) -> [f32; 2] {
    const SPOTS: [[f32; 2]; 6] = [
        [0.2, 0.25],
        [0.8, 0.25],
        [0.2, 0.75],
        [0.8, 0.75],
        [0.5, 0.2],
        [0.5, 0.8],
    ];
    let near =
        |s: &[f32; 2], p: &Picture| (s[0] - p.at.x).abs() < 0.12 && (s[1] - p.at.y).abs() < 0.12;
    SPOTS
        .into_iter()
        .find(|s| !taken.iter().any(|p| near(s, p)))
        .unwrap_or([0.5, 0.5])
}

/// Something on the preview that can be moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Picture(u64),
    Words(Word),
}

/// Lays words out for a spot: where they'd be.
type Lay<'a> = &'a dyn Fn(Word, Spot) -> Option<Rect>;

/// What's at `pos`: the one on top.
fn hit(rects: &[(Item, Rect)], pos: Pos2) -> Option<Item> {
    let on = |(_, r): &&(Item, Rect)| r.contains(pos);
    rects.iter().rev().find(on).map(|(id, _)| *id)
}

fn file(dir: &Path, id: u64, kind: &str) -> PathBuf {
    dir.join(FOLDER).join(format!("{id}.{kind}"))
}

/// Copies the picture at `from` into the data folder. A see-through one
/// (a logo) stays see-through.
fn import(dir: &Path, from: &Path, id: u64) -> Result<(), String> {
    let img = look::read(from)?.to_rgba8();
    let clear = img.pixels().any(|p| p.0[3] < 255);
    let mut data = Vec::new();
    let kind = if clear {
        let mut to = std::io::Cursor::new(&mut data);
        img.write_to(&mut to, image::ImageFormat::Png)
            .map(|_| "png")
    } else {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 90)
            .encode_image(&DynamicImage::ImageRgba8(img).to_rgb8())
            .map(|_| "jpg")
    }
    .map_err(|e| format!("Couldn't copy that picture: {e}"))?;
    let path = file(dir, id, kind);
    let tmp = path.with_extension("tmp");
    std::fs::create_dir_all(dir.join(FOLDER))
        .and_then(|_| std::fs::write(&tmp, data))
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("Couldn't save a copy of that picture: {e}"))
}

fn load(dir: &Path, id: u64) -> Option<egui::ColorImage> {
    let img = image::open(file(dir, id, "png"))
        .or_else(|_| image::open(file(dir, id, "jpg")))
        .ok()?
        .to_rgba8();
    let (w, h) = img.dimensions();
    (w.max(h) as f32 <= look::MAX_SIDE)
        .then(|| egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()))
}

/// Every picture `pics` show.
pub fn ids_of(pics: &[Picture]) -> impl Iterator<Item = u64> + '_ {
    pics.iter().flat_map(|p| p.ids())
}

/// Deletes our copies no venue shows any more (`keep`: those they do).
pub fn tidy(dir: &Path, keep: &[u64]) {
    for f in std::fs::read_dir(dir.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = f.path();
        let stem = path.file_stem().and_then(|s| s.to_str());
        if let Some(id) = stem.and_then(|s| s.parse::<u64>().ok()) {
            if !keep.contains(&id) {
                remove(dir, id);
            }
        }
    }
}

fn remove(dir: &Path, id: u64) {
    for kind in ["png", "jpg", "tmp"] {
        let _ = std::fs::remove_file(file(dir, id, kind));
    }
}

/// Deletes our copies (part of "remove Host data"), and nothing else that
/// someone may have put in the folder.
pub fn remove_all(dir: &Path) {
    let folder = dir.join(FOLDER);
    for f in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = f.path();
        let stem = path.file_stem().and_then(|s| s.to_str());
        if let Some(id) = stem.and_then(|s| s.parse().ok()) {
            remove(dir, id);
        }
    }
    let _ = std::fs::remove_dir(folder);
}

/// The pictures as textures, and the ones being added.
#[derive(Default)]
pub struct Collage {
    /// `None`: its file is gone or can't be read.
    texs: HashMap<u64, Option<TextureHandle>>,
    adding: Option<(Receiver<Result<u64, String>>, To)>,
    pub error: Option<String>,
    /// The one picked on the preview.
    selected: Option<Item>,
    /// It was picked by its small copy: it can be dragged even if it's
    /// behind something.
    pinned: bool,
    drag: Option<Drag>,
}

/// What the mouse is doing to the selected one.
#[derive(Clone, Copy)]
enum Drag {
    /// Moving it, held this far from its middle (as shares of the screen).
    Move(Vec2),
    /// Pulling a corner: the one that stays put (as shares of the screen),
    /// and which way it grows.
    Size(Vec2, Vec2),
}

impl Collage {
    /// Takes in pictures that have been copied, and loads those not loaded
    /// yet (one at a time, so nothing stalls for long).
    pub fn update(&mut self, ctx: &egui::Context, dir: Option<&Path>, pics: &mut Vec<Picture>) {
        while let Some((rx, to)) = &mut self.adding {
            match rx.try_recv() {
                Ok(Ok(id)) => {
                    let spot = pics.iter_mut().find(|p| *to == To::Into(p.at.id));
                    if let Some(p) = spot {
                        p.also.push(id);
                        continue;
                    }
                    let [x, y] = free_spot(pics);
                    let size = NEW_SIZE;
                    pics.push(Picture {
                        at: Placed { id, x, y, size },
                        ..Default::default()
                    });
                    self.selected = Some(Item::Picture(id));
                    if *to != To::Spots {
                        // The rest go in with it.
                        *to = To::Into(id);
                    }
                }
                Ok(Err(e)) => self.error = Some(e),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.adding = None,
            }
        }
        self.texs.retain(|id, _| all_ids(pics).any(|p| p == *id));
        let Some(dir) = dir else { return };
        let next = all_ids(pics).find(|id| !self.texs.contains_key(id));
        if let Some(id) = next {
            let tex = load(dir, id).map(|img| {
                let name = format!("host_collage_{id}");
                ctx.load_texture(name, img, egui::TextureOptions::LINEAR)
            });
            self.texs.insert(id, tex);
            ctx.request_repaint();
        }
    }

    /// Copies these pictures in the background; [`Self::update`] adds them.
    fn add(
        &mut self,
        ctx: &egui::Context,
        dir: &Path,
        files: Vec<PathBuf>,
        pics: &[Picture],
        to: To,
    ) {
        self.error = None;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as u64);
        let first = all_ids(pics).map(|id| id + 1).max().unwrap_or(0).max(now);
        let (tx, rx) = channel();
        let (ctx, dir) = (ctx.clone(), dir.to_path_buf());
        let work = move || {
            for (id, from) in (first..).zip(files) {
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                let done = import(&dir, &from, id)
                    .map(|_| id)
                    .map_err(|e| format!("{name}: {e}"));
                let gone = tx.send(done).is_err();
                ctx.request_repaint();
                if gone {
                    return;
                }
            }
            drop(tx);
            ctx.request_repaint();
        };
        let thread = std::thread::Builder::new().name("host-pictures".into());
        match thread.spawn(work) {
            Ok(_) => self.adding = Some((rx, to)),
            Err(e) => self.error = Some(format!("Couldn't add pictures: {e}")),
        }
    }

    /// The pictures to draw, the last on top. (Any that can't be are left
    /// out.)
    pub fn shown(&self, pics: &[Picture]) -> Vec<Shown> {
        let shown = |p: &Picture| {
            let tex = |id| self.texs.get(&id)?.clone();
            let slides: Vec<TextureHandle> = p.ids().filter_map(tex).collect();
            (!slides.is_empty()).then_some(Shown {
                at: p.at,
                slides,
                secs: p.secs,
            })
        };
        pics.iter().filter_map(shown).collect()
    }

    /// Moves and sizes the pictures and words on the preview, which shows
    /// them in `area`.
    pub fn edit(
        &mut self,
        ui: &egui::Ui,
        r: &egui::Response,
        area: Rect,
        pics: &mut [Picture],
        words: &mut WordLayout,
        lay: Lay,
    ) {
        let shown = self.shown(pics);
        let mut rects: Vec<(Item, Rect)> = shown
            .iter()
            .map(|s| (Item::Picture(s.at.id), s.rect(area)))
            .collect();
        for w in Word::ALL {
            rects.extend(lay(w, words.spot(w)).map(|r| (Item::Words(w), r)));
        }
        let rect_of = |id: Option<Item>| rects.iter().find(|(i, _)| Some(*i) == id).map(|r| r.1);
        // The selected one's corner under the mouse.
        let corner = |at: Pos2| {
            let r = rect_of(self.selected)?;
            [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .map(|(x, y)| egui::vec2(x, y))
                .into_iter()
                .find(|to| (r.center() + r.size() / 2.0 * *to).distance(at) <= HANDLE)
                .map(|to| (r, to))
        };
        let share = |at: Pos2| (at - area.min) / area.size();
        let (pressed, down, at) = ui.input(|i| {
            let p = &i.pointer;
            (p.primary_pressed(), p.primary_down(), p.latest_pos())
        });
        let Some(at) = at else { return };
        if !down {
            self.drag = None;
        }
        if r.contains_pointer() {
            if let Some((_, to)) = corner(at) {
                ui.ctx().set_cursor_icon(if to.x == to.y {
                    egui::CursorIcon::ResizeNwSe
                } else {
                    egui::CursorIcon::ResizeNeSw
                });
            } else if hit(&rects, at).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            if pressed {
                // (In a slow frame, the mouse may have moved on since.)
                let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
                if let Some((r, to)) = corner(at) {
                    let fixed = r.center() - r.size() / 2.0 * to;
                    self.drag = Some(Drag::Size(share(fixed), to));
                } else {
                    let on = rect_of(self.selected).is_some_and(|r| r.contains(at));
                    if !(self.pinned && on) {
                        self.pinned = false;
                        self.selected = hit(&rects, at);
                    }
                    self.drag =
                        rect_of(self.selected).map(|r| Drag::Move((at - r.center()) / area.size()));
                }
            }
        }
        // (A click alone moves nothing.)
        let dragging = ui.input(|i| i.pointer.is_decidedly_dragging());
        let Some(drag) = self.drag.filter(|_| dragging) else {
            return;
        };
        match self.selected {
            Some(Item::Picture(id)) => {
                let s = shown.iter().find(|s| s.at.id == id);
                let p = pics.iter_mut().find(|p| p.at.id == id);
                let (Some(pic), Some(p)) = (s.map(Shown::frame), p) else {
                    return;
                };
                let p = &mut p.at;
                *p = match drag {
                    Drag::Move(held) => p.moved(area, pic, at - held * area.size()),
                    Drag::Size(fixed, to) => {
                        p.stretched(area, pic, area.min + fixed * area.size(), to, at)
                    }
                };
            }
            Some(Item::Words(w)) => {
                let spot = words.spot_mut(w);
                let lay = |s| lay(w, s);
                *spot = match drag {
                    Drag::Move(held) => layout::moved(area, *spot, at - held * area.size(), lay),
                    Drag::Size(fixed, to) => {
                        let fixed = area.min + fixed * area.size();
                        layout::stretched(area, *spot, fixed, to, at, lay)
                    }
                };
            }
            None => {}
        }
    }

    /// A frame and handles round the selected one, on the preview.
    pub fn draw_selection(
        &self,
        painter: &egui::Painter,
        area: Rect,
        pics: &[Picture],
        words: impl Fn(Word) -> Option<Rect>,
    ) {
        let r = match self.selected {
            Some(Item::Picture(id)) => {
                let shown = self.shown(pics);
                let s = shown.iter().find(|s| s.at.id == id);
                s.map(|s| s.rect(area))
            }
            Some(Item::Words(w)) => words(w),
            None => None,
        };
        let Some(r) = r else { return };
        let blue = Color32::from_rgb(120, 200, 255);
        let line = egui::Stroke::new(1.5, blue);
        painter.rect_stroke(r, 0.0, line, egui::StrokeKind::Middle);
        for c in [
            r.left_top(),
            r.right_top(),
            r.left_bottom(),
            r.right_bottom(),
        ] {
            let square = Rect::from_center_size(c, Vec2::splat(8.0));
            painter.rect_filled(square, 1.0, blue);
            painter.rect_stroke(
                square,
                1.0,
                egui::Stroke::new(1.0, Color32::BLACK),
                egui::StrokeKind::Outside,
            );
        }
    }
}

/// How near a corner the mouse has to be to pull it, in points.
const HANDLE: f32 = 9.0;

impl Night {
    /// The pictures' part of the Singer screen tab.
    pub(super) fn collage_settings(&mut self, ui: &mut egui::Ui) {
        ui.strong("Pictures on top");
        let dir = self.data_dir().map(Path::to_path_buf);
        let pics = &mut self.look.pictures;
        let c = &mut self.collage;
        let room = MAX_PICTURES.saturating_sub(all_ids(pics).count());
        let adding = c.adding.is_some();
        let add_button = |ui: &mut egui::Ui, label: &str, tip: &str| {
            ui.add_enabled(room > 0 && !adding, egui::Button::new(label))
                .on_hover_text(tip)
                .on_disabled_hover_text(if adding {
                    "Copying the ones you chose.".to_string()
                } else {
                    format!("{MAX_PICTURES} is the most there can be, slideshows included.")
                })
                .clicked()
        };
        let mut add = None;
        ui.horizontal(|ui| {
            let tip = "Logos, photos, posters: as many as you like at once. Then move and size \
                       them on the preview above. Abyssal keeps its own copies.";
            if add_button(ui, "🖼 Add pictures…", tip) {
                add = Some(To::Spots);
            }
            let tip = "Several pictures that take turns in one spot, fading from each to the \
                       next. Choose them all at once; you can add more later.";
            if add_button(ui, "🖼 Add a slideshow…", tip) {
                add = Some(To::Show);
            }
            if adding {
                ui.spinner();
            }
        });
        if let Some(e) = &c.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        // Small copies to pick from, for one that's behind another.
        ui.horizontal_wrapped(|ui| {
            for p in pics.iter() {
                let on = c.selected == Some(Item::Picture(p.at.id));
                let clicked = match c.texs.get(&p.at.id) {
                    Some(Some(tex)) => {
                        let img = egui::Image::new(tex).fit_to_exact_size(Vec2::splat(36.0));
                        let b = match p.also.len() {
                            0 => egui::Button::image(img),
                            n => egui::Button::image_and_text(img, format!("×{}", n + 1)),
                        };
                        ui.add(b.selected(on)).clicked()
                    }
                    Some(None) => ui
                        .add(egui::Button::new("⚠ missing").selected(on))
                        .on_hover_text(
                            "Its copy is gone or can't be read. Remove it, and add it again.",
                        )
                        .clicked(),
                    None => false,
                };
                if clicked {
                    c.selected = Some(Item::Picture(p.at.id));
                    c.pinned = true;
                    self.look_tab.song = false;
                }
            }
        });
        // The selected one's slides.
        let at = |p: &&mut Picture| c.selected == Some(Item::Picture(p.at.id));
        if let Some(p) = pics.iter_mut().find(at) {
            let mut out = None;
            ui.horizontal_wrapped(|ui| {
                if p.also.is_empty() {
                    let tip = "Adds pictures that take turns with this one, in the same spot.";
                    if add_button(ui, "Make it a slideshow…", tip) {
                        add = Some(To::Into(p.at.id));
                    }
                    return;
                }
                ui.label("In this slideshow:");
                for id in p.ids() {
                    match c.texs.get(&id) {
                        Some(Some(tex)) => {
                            let img = egui::Image::new(tex).fit_to_exact_size(Vec2::splat(28.0));
                            ui.add(img);
                        }
                        Some(None) => {
                            ui.label("⚠ missing");
                        }
                        None => {}
                    }
                    if ui
                        .small_button("✖")
                        .on_hover_text("Take this one out. Your own file isn't touched.")
                        .clicked()
                    {
                        out = Some(id);
                    }
                }
                if add_button(
                    ui,
                    "Add to it…",
                    "They go after the others, in the same spot.",
                ) {
                    add = Some(To::Into(p.at.id));
                }
            });
            if !p.also.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Each stays up");
                    let s = egui::Slider::new(&mut p.secs, slides::SECS).suffix(" s");
                    ui.add(s.fixed_decimals(0));
                });
            }
            if let Some(id) = out {
                // (Its file goes when no venue shows it: `tidy`.)
                p.take_out(id);
                c.selected = Some(Item::Picture(p.at.id));
            }
        }
        if let Some(to) = add {
            let files = look::picture_dialog().pick_files().unwrap_or_default();
            match &dir {
                Some(d) if !files.is_empty() => {
                    self.look_tab.song = false;
                    let files = files.into_iter().take(room).collect();
                    c.add(ui.ctx(), d, files, pics, to);
                }
                Some(_) => {}
                None => c.error = Some(look::NO_FOLDER.into()),
            }
        }
    }

    /// Under the preview: how to use it, or what can be done with the
    /// selected one.
    pub(super) fn arrange_settings(&mut self, ui: &mut egui::Ui) {
        let c = &mut self.collage;
        let pics = &mut self.look.pictures;
        let words = &mut self.look.words;
        let slider = |ui: &mut egui::Ui, size: &mut f32, range: std::ops::RangeInclusive<f32>| {
            let mut pct = *size * 100.0;
            let range = range.start() * 100.0..=range.end() * 100.0;
            ui.label("Size");
            let s = egui::Slider::new(&mut pct, range).suffix("%");
            if ui.add(s.fixed_decimals(0)).changed() {
                *size = pct / 100.0;
            }
        };
        ui.horizontal(|ui| {
            let at = match c.selected {
                Some(Item::Picture(id)) => pics.iter().position(|p| p.at.id == id),
                _ => None,
            };
            if let Some(Item::Words(w)) = c.selected {
                ui.strong(w.label());
                slider(ui, &mut words.spot_mut(w).scale, layout::SCALES);
            } else if let Some(i) = at {
                ui.strong(match pics[i].also.len() {
                    0 => "Picture",
                    _ => "Slideshow",
                });
                slider(ui, &mut pics[i].at.size, MIN_SIZE..=1.0);
                let top = i + 1 == pics.len();
                if ui
                    .add_enabled(!top, egui::Button::new("Bring to front"))
                    .on_disabled_hover_text("It's in front of the others already.")
                    .clicked()
                {
                    let p = pics.remove(i);
                    pics.push(p);
                } else if ui
                    .button("Remove")
                    .on_hover_text("Takes it off the screen. Your own files aren't touched.")
                    .clicked()
                {
                    pics.remove(i);
                    c.selected = None;
                }
            } else {
                ui.label(
                    egui::RichText::new(
                        "Drag the words and pictures to move them. Click one, then pull a corner \
                         to size it.",
                    )
                    .weak(),
                );
            }
            if *words != WordLayout::default()
                && ui
                    .button("Reset layout")
                    .on_hover_text(
                        "Puts the words back where they were to begin with, at their usual \
                         size. Your pictures stay where they are.",
                    )
                    .clicked()
            {
                *words = WordLayout::default();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    const TV: Rect = Rect {
        min: Pos2::new(100.0, 50.0),
        max: Pos2::new(1700.0, 950.0),
    };

    fn at(x: f32, y: f32, size: f32) -> Placed {
        Placed { id: 1, x, y, size }
    }

    #[test]
    fn a_picture_keeps_its_shape_and_stays_in_view() {
        for pic in [[400.0, 300.0], [3000.0, 200.0], [90.0, 900.0]] {
            let pic = egui::vec2(pic[0], pic[1]);
            for x in [-3.0, 0.0, 0.4, 1.0, 9.0] {
                for size in [0.0, 0.05, 0.5, 1.0, 7.0] {
                    for y in [0.0, 0.5, 1.0] {
                        let r = at(x, y, size).rect(TV, pic);
                        assert!(TV.expand(0.1).contains_rect(r), "{r:?}");
                        assert!((r.aspect_ratio() / pic.x * pic.y - 1.0).abs() < 0.01);
                    }
                }
            }
        }
        // The same spot on any screen.
        let small = Rect::from_min_size(Pos2::ZERO, TV.size() / 4.0);
        let pic = egui::vec2(400.0, 300.0);
        let (a, b) = (
            at(0.3, 0.6, 0.4).rect(TV, pic),
            at(0.3, 0.6, 0.4).rect(small, pic),
        );
        assert!((a.size() / 4.0 - b.size()).length() < 0.01);
        assert!(((a.center() - TV.min) / 4.0 - b.center().to_vec2()).length() < 0.01);
    }

    #[test]
    fn dragging_a_corner_leaves_the_one_across_from_it() {
        let pic = egui::vec2(400.0, 300.0);
        let p = at(0.5, 0.5, 0.4);
        let r = p.rect(TV, pic);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let to = egui::vec2(x, y);
            let fixed = r.center() - r.size() / 2.0 * to;
            // A little out, way past the edge, and in past the other corner.
            for out in [40.0, 5000.0, -5000.0] {
                let pull = r.center() + r.size() / 2.0 * to + to * out;
                let q = p.stretched(TV, pic, fixed, to, pull);
                let s = q.rect(TV, pic);
                let still = s.center() - s.size() / 2.0 * to;
                assert!(still.distance(fixed) < 0.1, "{fixed} moved to {still}");
                assert!(TV.expand(0.1).contains_rect(s));
                assert_eq!(s.width() > r.width(), out > 0.0);
                assert!((MIN_SIZE..=1.0).contains(&q.size));
            }
        }
        // Moved past the edge, it stops there (and doesn't stick later).
        let q = p.moved(TV, pic, Pos2::new(-900.0, 500.0));
        assert!((q.rect(TV, pic).left() - TV.left()).abs() < 0.1 && q.x > 0.0);
    }

    #[test]
    fn a_click_takes_the_one_on_top_and_new_ones_spread_out() {
        let r = |x: f32| Rect::from_min_size(Pos2::new(x, 0.0), Vec2::splat(10.0));
        let (one, two) = (Item::Picture(1), Item::Words(Word::Title));
        let rects = [(one, r(0.0)), (two, r(5.0))];
        assert_eq!(hit(&rects, Pos2::new(7.0, 5.0)), Some(two));
        assert_eq!(hit(&rects, Pos2::new(2.0, 5.0)), Some(one));
        assert_eq!(hit(&rects, Pos2::new(50.0, 5.0)), None);
        let mut pics: Vec<Picture> = Vec::new();
        for _ in 0..6 {
            let [x, y] = free_spot(&pics);
            assert!(!pics.iter().any(|p| p.at.x == x && p.at.y == y));
            pics.push(Picture {
                at: at(x, y, 0.3),
                ..Default::default()
            });
        }
        assert_eq!(free_spot(&pics), [0.5, 0.5]);
    }

    #[test]
    fn pictures_are_copied_see_through_and_removed() {
        let d = TempDir::new("collage");
        let data = d.0.join("data");
        let (logo, photo) = (d.0.join("logo.png"), d.0.join("photo.png"));
        let mut img = image::RgbaImage::from_pixel(60, 40, image::Rgba([255, 0, 0, 255]));
        img.save(&photo).unwrap();
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        img.save(&logo).unwrap();
        let bad = d.file("bad.png", b"nope");

        let ctx = egui::Context::default();
        let (mut c, mut pics) = (Collage::default(), Vec::new());
        c.add(&ctx, &data, vec![logo, bad, photo], &pics, To::Spots);
        for _ in 0..500 {
            c.update(&ctx, Some(&data), &mut pics);
            if c.adding.is_none() && c.texs.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(c.shown(&pics).len(), 2);
        assert!(c.error.as_ref().unwrap().starts_with("bad.png"));
        assert!(file(&data, pics[0].at.id, "png").exists());
        assert!(file(&data, pics[1].at.id, "jpg").exists());
        assert_eq!(load(&data, pics[0].at.id).unwrap().pixels[0].a(), 0);

        // One file is gone: the others still show.
        remove(&data, pics[0].at.id);
        let mut c = Collage::default();
        for _ in 0..3 {
            c.update(&ctx, Some(&data), &mut pics);
        }
        assert_eq!((c.shown(&pics).len(), pics.len()), (1, 2));

        let theirs = data.join(FOLDER).join("notes.txt");
        std::fs::write(&theirs, "mine").unwrap();
        remove_all(&data);
        assert!(load(&data, pics[1].at.id).is_none() && theirs.exists());
        std::fs::remove_file(theirs).unwrap();
        remove_all(&data);
        assert!(!data.join(FOLDER).exists());
    }

    #[test]
    fn a_slideshow_is_one_spot() {
        let d = TempDir::new("slides");
        let data = d.0.join("data");
        let files: Vec<PathBuf> = (0..3)
            .map(|i| {
                let f = d.0.join(format!("{i}.png"));
                image::RgbImage::new(30, 20).save(&f).unwrap();
                f
            })
            .collect();
        let ctx = egui::Context::default();
        let (mut c, mut pics) = (Collage::default(), Vec::new());
        let add = |c: &mut Collage, pics: &mut Vec<Picture>, files, to, n| {
            c.add(&ctx, &data, files, pics, to);
            for _ in 0..500 {
                c.update(&ctx, Some(&data), pics);
                if c.adding.is_none() && c.texs.len() == n {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        add(&mut c, &mut pics, files.clone(), To::Show, 3);
        assert_eq!((pics.len(), pics[0].also.len()), (1, 2));
        assert_eq!(c.shown(&pics)[0].slides.len(), 3);
        // More go in the same spot, a single picture in its own.
        let first = pics[0].at.id;
        add(&mut c, &mut pics, files[..1].to_vec(), To::Into(first), 4);
        add(&mut c, &mut pics, files[..1].to_vec(), To::Spots, 5);
        assert_eq!((pics.len(), pics[0].also.len()), (2, 3));

        // Taking out the first leaves the spot where it was.
        let spot = pics[0].at;
        let second = pics[0].also[0];
        pics[0].take_out(first);
        assert_eq!(pics[0].at, Placed { id: second, ..spot });
        let last = pics[0].also[1];
        pics[0].take_out(last);
        assert_eq!(pics[0].ids().count(), 2);
        c.update(&ctx, Some(&data), &mut pics);
        assert_eq!(c.texs.len(), 3, "their textures go too");
    }

    #[test]
    fn single_pictures_load_from_before_slideshows() {
        let old = r#"{"id":7,"x":0.2,"y":0.3,"size":0.4}"#;
        let p: Picture = serde_json::from_str(old).unwrap();
        assert_eq!((p.at.id, p.at.size, p.also.len()), (7, 0.4, 0));
        assert_eq!(p.secs, slides::USUAL_SECS);
        let back = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Picture>(&back).unwrap(), p);
    }
}
