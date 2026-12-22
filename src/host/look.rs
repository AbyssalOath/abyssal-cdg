//! How the singer screen looks while nobody's up: the host's own picture and
//! title, and a line of text scrolling along the bottom. They show while
//! nobody's up (and between two singers, if the host wants). Unless the host
//! sets any of it, the screen is as it was before 0.4.9.

use super::collage::Picture;
use super::display;
use super::layout::{self, Say, WordLayout};
use super::night::Night;
use super::screen_window::OwnedLook;
use egui::{Align2, Color32, FontId, Painter, Rect};
use image::{DynamicImage, ImageDecoder, ImageReader};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// The host's picture: our own copy, so it's still there when the original
/// is moved or on a drive that isn't plugged in.
/// The one picture of settings from before 0.5.7. Since then each picture
/// has a file of its own ([`picture_file`]), so venues can each show
/// theirs.
const PICTURE_FILENAME: &str = "host-screen-picture.jpg";
const PICTURE_PREFIX: &str = "host-screen-picture-";

fn picture_file(dir: &Path, stamp: u64) -> PathBuf {
    dir.join(format!("{PICTURE_PREFIX}{stamp}.jpg"))
}
/// The copy covers a 1080p screen, with no side longer than this (a size
/// every graphics card can show).
const COVER: [f32; 2] = [1920.0, 1080.0];
pub const MAX_SIDE: f32 = 2048.0;

const DEFAULT_TITLE: &str = "Karaoke";
const MAX_TITLE_CHARS: usize = 60;
const MAX_TEXT_CHARS: usize = 200;
/// Singers named in the scrolling line: more, and the host's text takes
/// too long to come round.
const LINE_NAMES: usize = 8;

/// Added in 0.4.9.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenPrefs {
    /// Shown big while nobody's up. Empty: no title (it's in the picture).
    pub title: String,
    /// How to get on the list, under the title.
    pub invite: bool,
    /// Where the host put the words (added in 0.5.2).
    pub words: WordLayout,
    /// There's a picture: when it was chosen, so a new one is noticed.
    pub picture: Option<u64>,
    /// Pictures over that one, the last on top (added in 0.5.2).
    pub pictures: Vec<Picture>,
    /// The picture fills the screen, its edges cut off if its shape is
    /// different (otherwise all of it shows, with black bars).
    pub fill: bool,
    pub brightness_pct: u8,
    /// The scrolling line, and what's in it.
    pub line: bool,
    pub line_names: bool,
    pub line_text: String,
    /// The picture and the line show between two singers too.
    pub between_singers: bool,
    /// Small labels during songs: who's singing, and who's next.
    pub song_singer: bool,
    pub song_next: bool,
    /// The audience screen's own settings (added in 0.5.7).
    pub audience: super::audience::AudiencePrefs,
    /// A scrolling line of who's coming up along the bottom during songs,
    /// the song made a little smaller to fit above it (added in 0.5.7).
    pub song_ticker: bool,
    /// Keeps everything this far from the screen's edges (percent), for a
    /// TV that cuts them off.
    pub margin_pct: u8,
    /// How dark the box behind words over a picture is (added in 0.5.1).
    pub box_pct: u8,
}

impl Default for ScreenPrefs {
    fn default() -> Self {
        ScreenPrefs {
            title: DEFAULT_TITLE.into(),
            invite: true,
            words: WordLayout::default(),
            picture: None,
            pictures: Vec::new(),
            fill: true,
            brightness_pct: 100,
            line: false,
            line_names: true,
            line_text: String::new(),
            between_singers: false,
            song_singer: false,
            song_next: false,
            song_ticker: false,
            audience: Default::default(),
            margin_pct: 0,
            box_pct: display::BOX_PCT,
        }
    }
}

impl ScreenPrefs {
    /// The scrolling line's text: who's coming up, then the host's own.
    /// `None` if it's off or there's nothing to say.
    pub fn line(&self, names: &[String]) -> Option<String> {
        if !self.line {
            return None;
        }
        let mut parts = Vec::new();
        if self.line_names && !names.is_empty() {
            let names: Vec<&str> = names.iter().take(LINE_NAMES).map(String::as_str).collect();
            parts.push(format!("Coming up: {}", names.join(", ")));
        }
        // (Pasted text can have line breaks.)
        let own: Vec<&str> = self.line_text.split_whitespace().collect();
        if !own.is_empty() {
            parts.push(own.join(" "));
        }
        (!parts.is_empty()).then(|| parts.join("   •   "))
    }

    /// The line along the bottom during songs: who's up next and after,
    /// then the host's own text. Never empty while it's on, so the song
    /// doesn't change size when someone signs up. `room_open`: guests can
    /// sign up from their phones.
    pub fn ticker(&self, names: &[String], room_open: bool) -> Option<String> {
        if !self.song_ticker {
            return None;
        }
        let mut parts = Vec::new();
        match names {
            [] if room_open => parts.push("Pick a song on your phone to sing next!".to_string()),
            [] => parts.push("Want to sing? You could be next!".to_string()),
            [next, rest @ ..] => {
                parts.push(format!("Up next: {next}"));
                if !rest.is_empty() {
                    let then: Vec<&str> = rest
                        .iter()
                        .take(LINE_NAMES - 1)
                        .map(String::as_str)
                        .collect();
                    parts.push(format!("Then: {}", then.join(", ")));
                }
            }
        }
        let own: Vec<&str> = self.line_text.split_whitespace().collect();
        if !own.is_empty() {
            parts.push(own.join(" "));
        }
        Some(parts.join("   •   "))
    }
}

// ---- the picture ---------------------------------------------------------

/// For a computer with no data folder.
pub const NO_FOLDER: &str = "There's no folder to keep the picture in on this computer.";

/// Asks for a picture file (or several).
pub fn picture_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter(
        "Pictures",
        &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"],
    )
}

/// The picture at `from`, the right way up and no bigger than the screen
/// needs.
pub fn read(from: &Path) -> Result<DynamicImage, String> {
    let open = || -> image::ImageResult<DynamicImage> {
        let mut decoder = ImageReader::open(from)?
            .with_guessed_format()?
            .into_decoder()?;
        let turned = decoder.orientation()?;
        let mut img = DynamicImage::from_decoder(decoder)?;
        img.apply_orientation(turned);
        Ok(img)
    };
    let img = open().map_err(|e| format!("Couldn't read that picture: {e}"))?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let scale = (COVER[0] / w)
        .max(COVER[1] / h)
        .min(MAX_SIDE / w.max(h))
        .min(1.0);
    Ok(if scale < 1.0 {
        let side = |v: f32| ((v * scale).round() as u32).max(1);
        img.resize_exact(side(w), side(h), image::imageops::FilterType::Triangle)
    } else {
        img
    })
}

/// Copies the picture at `from` into the data folder. Returns its stamp.
pub(super) fn import(dir: &Path, from: &Path) -> Result<u64, String> {
    let img = read(from)?;
    // See-through parts (a logo's) show the screen's black.
    let mut flat =
        image::RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([0, 0, 0, 255]));
    image::imageops::overlay(&mut flat, &img.to_rgba8(), 0, 0);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode_image(&DynamicImage::ImageRgba8(flat).to_rgb8())
        .map_err(|e| format!("Couldn't copy that picture: {e}"))?;
    let mut stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    while picture_file(dir, stamp).exists() {
        stamp += 1;
    }
    let path = picture_file(dir, stamp);
    let tmp = path.with_extension("jpg.tmp");
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&tmp, jpeg))
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("Couldn't save a copy of that picture: {e}"))?;
    Ok(stamp)
}

/// The saved copy of picture `stamp`, to show (an older one's, from its
/// one file).
fn load(dir: &Path, stamp: u64) -> Option<egui::ColorImage> {
    let img = image::open(picture_file(dir, stamp))
        .or_else(|_| image::open(dir.join(PICTURE_FILENAME)))
        .ok()?
        .to_rgb8();
    let (w, h) = img.dimensions();
    (w.max(h) as f32 <= MAX_SIDE)
        .then(|| egui::ColorImage::from_rgb([w as usize, h as usize], img.as_raw()))
}

/// The stamps of the pictures saved in `dir`.
fn saved(dir: &Path) -> Vec<u64> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            name.strip_prefix(PICTURE_PREFIX)?
                .strip_suffix(".jpg")?
                .parse()
                .ok()
        })
        .collect()
}

/// Deletes the pictures no venue shows any more (`keep`: those they do).
/// The one picture from before 0.5.7 goes once every picture shown has a
/// file of its own.
pub fn tidy(dir: &Path, keep: &[u64]) {
    for stamp in saved(dir) {
        if !keep.contains(&stamp) {
            let _ = std::fs::remove_file(picture_file(dir, stamp));
        }
    }
    if keep.iter().all(|&s| picture_file(dir, s).exists()) {
        let _ = std::fs::remove_file(dir.join(PICTURE_FILENAME));
    }
}

/// Deletes every picture (part of "remove Host data").
pub fn remove(dir: &Path) {
    tidy(dir, &[]);
    let path = dir.join(PICTURE_FILENAME);
    let _ = std::fs::remove_file(path.with_extension("jpg.tmp"));
    let _ = std::fs::remove_file(path);
}

/// The picture as a texture, kept until another is chosen.
#[derive(Default)]
pub struct Backdrop {
    stamp: Option<u64>,
    pub tex: Option<egui::TextureHandle>,
}

impl Backdrop {
    pub fn update(&mut self, ctx: &egui::Context, dir: Option<&Path>, stamp: Option<u64>) {
        if self.stamp == stamp {
            return;
        }
        self.stamp = stamp;
        self.tex = stamp
            .zip(dir)
            .and_then(|(stamp, dir)| load(dir, stamp))
            .map(|img| ctx.load_texture("host_backdrop", img, egui::TextureOptions::LINEAR));
    }
}

// ---- the scrolling line ---------------------------------------------------

/// The line's height, its letters' and how far it moves a second, as shares
/// of the screen's height.
pub const LINE_HEIGHT: f32 = 0.085;
/// The line of who's coming up during songs: as tall as its letters need,
/// so the song gives up as little room as it can.
pub const TICKER_HEIGHT: f32 = 0.062;
const LETTERS: f32 = 0.045;
const SPEED: f32 = 0.13;
/// Between the end of the text and its start coming round again.
const GAP: f32 = 0.35;

/// The scrolling line. What's on the screen never changes as it goes past:
/// new text follows on from the right. Positions are in screen heights, so
/// the TV and the little preview show the same.
#[derive(Default)]
pub struct Scroller {
    text: String,
    /// Each copy on the screen: its text, left edge and width.
    runs: VecDeque<(String, f32, f32)>,
    last: Option<Instant>,
}

impl Scroller {
    pub fn set(&mut self, text: Option<&str>) {
        match text {
            Some(t) if t != self.text => self.text = t.to_string(),
            Some(_) => {}
            None => *self = Scroller::default(),
        }
    }

    pub fn is_on(&self) -> bool {
        !self.text.is_empty()
    }

    /// Moves on to `now`, for a screen `across` heights wide.
    fn advance(&mut self, now: Instant, across: f32, width: impl Fn(&str) -> f32) {
        // (Carries on from where it was after the window was hidden.)
        let gone = self
            .last
            .map_or(Duration::ZERO, |l| now.saturating_duration_since(l))
            .min(Duration::from_millis(500));
        self.last = Some(now);
        for r in &mut self.runs {
            r.1 -= gone.as_secs_f32() * SPEED;
        }
        while self.runs.front().is_some_and(|r| r.1 + r.2 < 0.0) {
            self.runs.pop_front();
        }
        loop {
            // The first starts at the left: it may only be up for the few
            // seconds between two songs.
            let x = self.runs.back().map_or(0.03, |r| r.1 + r.2 + GAP);
            if x > across {
                break;
            }
            let w = width(&self.text);
            self.runs.push_back((self.text.clone(), x, w));
        }
    }

    /// Draws it in `band`, along the bottom of the `screen`.
    pub fn draw(&mut self, painter: &Painter, band: Rect, screen: Rect, now: Instant) {
        self.draw_sized(painter, band, band.height() / LINE_HEIGHT, screen, now);
    }

    /// Draws it in the thinner band during songs (the same size letters).
    pub fn draw_ticker(&mut self, painter: &Painter, band: Rect, screen: Rect, now: Instant) {
        self.draw_sized(painter, band, band.height() / TICKER_HEIGHT, screen, now);
    }

    /// `h`: the height everything is measured in.
    fn draw_sized(&mut self, painter: &Painter, band: Rect, h: f32, screen: Rect, now: Instant) {
        if !self.is_on() {
            return;
        }
        let font = FontId::proportional((h * LETTERS).max(5.0));
        let width = |t: &str| {
            let g = painter.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE);
            g.size().x / h
        };
        self.advance(now, band.width() / h, width);
        // Its dark strip goes to the edges, past any margin.
        let strip = Rect::from_min_max(egui::pos2(screen.left(), band.top()), screen.max);
        painter.rect_filled(strip, 0.0, Color32::from_black_alpha(200));
        let painter = painter.with_clip_rect(band.intersect(painter.clip_rect()));
        for (text, x, _) in &self.runs {
            painter.text(
                egui::pos2(band.left() + x * h, band.center().y),
                Align2::LEFT_CENTER,
                text,
                font.clone(),
                Color32::WHITE,
            );
        }
    }
}

// ---- the settings tab ----------------------------------------------------

/// What the tab keeps while it's open.
#[derive(Default)]
pub struct LookTab {
    error: Option<String>,
    scroller: Scroller,
    /// The preview shows a song (rather than nobody up).
    pub song: bool,
    /// A CD+G's shape in plain blue, for that.
    sample: Option<egui::TextureHandle>,
}

impl Night {
    /// The Singer screen tab of the Host settings window. Changes show on
    /// the screen at once; the caller saves them.
    pub fn look_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("What the room sees:");
            ui.selectable_value(&mut self.look_tab.song, false, "While nobody's up");
            ui.selectable_value(&mut self.look_tab.song, true, "During a song");
        });
        ui.add_space(6.0);
        let arrange = !self.look_tab.song;
        // All of it in view, with the controls under it, without scrolling.
        let tall = (ui.clip_rect().height() - 70.0).max(200.0);
        let w = ui.available_width().min(tall * 16.0 / 9.0).min(800.0);
        let sense = if arrange {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::hover()
        };
        let (rect, r) = ui.allocate_exact_size(egui::vec2(w, w * 9.0 / 16.0), sense);
        if arrange {
            let line = self
                .look
                .line(self.preview_names(&self.idle_names()))
                .is_some();
            let own = self.owned_look();
            let look = own.borrowed(line);
            let area = display::own_area(rect, &look);
            let music = self.preview_music();
            let say = Say {
                next: &[],
                music: music.as_deref(),
                room_open: self.owned_codes().room_open,
            };
            let painter = ui.painter().clone();
            let lay = |w, spot| {
                let b = layout::block(&painter, area, w, spot, &look, &say, Color32::GRAY)?;
                Some(b.rect)
            };
            let p = &mut self.look;
            self.collage
                .edit(ui, &r, area, &mut p.pictures, &mut p.words, &lay);
            self.look_preview(ui.painter(), rect);
            let over = ui.painter().with_clip_rect(rect.expand(6.0));
            let words = self.look.words;
            self.collage
                .draw_selection(&over, area, &self.look.pictures, |w| lay(w, words.spot(w)));
        } else {
            self.look_preview(ui.painter(), rect);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(50));
        if arrange {
            self.arrange_settings(ui);
        }
        ui.add_space(8.0);

        ui.strong("Background");
        let p = &mut self.look;
        let mut picked: Option<PathBuf> = None;
        ui.horizontal(|ui| {
            let label = if p.picture.is_some() {
                "🖼 Choose another…"
            } else {
                "🖼 Choose a picture…"
            };
            if ui
                .button(label)
                .on_hover_text(
                    "Your venue, your logo, anything. Best at 1920 x 1080. Abyssal keeps its \
                     own copy.",
                )
                .clicked()
            {
                picked = picture_dialog().pick_file();
            }
            if p.picture.is_some() && ui.button("Remove").clicked() {
                // (Its file goes when no venue shows it: `tidy`.)
                p.picture = None;
                self.look_tab.error = None;
            }
        });
        if let Some(from) = picked {
            self.choose_picture(&from);
        }
        if let Some(e) = &self.look_tab.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        if self.look.picture.is_some() {
            let p = &mut self.look;
            ui.checkbox(&mut p.fill, "Fill the screen")
                .on_hover_text("Cuts off the edges of a picture that isn't the screen's shape. Unticked, all of it shows, with black bars.");
        }
        ui.add_space(8.0);
        self.collage_settings(ui);
        let names_show = self.names_can_show();
        let p = &mut self.look;
        if p.picture.is_some() || !p.pictures.is_empty() {
            ui.horizontal(|ui| {
                ui.label("Brightness");
                ui.add(egui::Slider::new(&mut p.brightness_pct, 25..=100).suffix("%"));
            });
        }
        ui.add_space(8.0);

        ui.strong("Words");
        ui.horizontal(|ui| {
            ui.label("Title");
            ui.add(
                egui::TextEdit::singleline(&mut p.title)
                    .char_limit(MAX_TITLE_CHARS)
                    .hint_text("No title")
                    .desired_width(260.0),
            );
        });
        ui.checkbox(&mut p.invite, "Say how to sign up")
            .on_hover_text(
                "\"Scan the code to pick a song!\", or to ask you when no phone room is open.",
            );
        // (Without a picture or a label, there's never a box.)
        let has_box = p.picture.is_some() || !p.pictures.is_empty() || p.song_singer || p.song_next;
        ui.add_enabled_ui(has_box, |ui| {
            ui.horizontal(|ui| {
                ui.label("Box behind the words");
                let r = ui
                    .add(egui::Slider::new(&mut p.box_pct, 0..=100).suffix("%"))
                    .on_hover_text(
                        "How dark the box is behind words over your picture, and behind the \
                         labels over a video. At 0% there's no box: the letters get a dark \
                         outline instead.",
                    )
                    .on_disabled_hover_text(
                        "There's only a box over a picture: choose one above, or turn on a \
                         label under \"During songs\".",
                    );
                if r.changed() && (p.picture.is_some() || !p.pictures.is_empty()) {
                    // Show what it does.
                    self.look_tab.song = false;
                }
            });
        });
        ui.add_space(8.0);

        ui.strong("Scrolling line");
        ui.checkbox(&mut p.line, "Show a scrolling line along the bottom");
        ui.add_enabled_ui(p.line, |ui| {
            ui.add_enabled(
                names_show,
                egui::Checkbox::new(&mut p.line_names, "Who's coming up"),
            )
            .on_disabled_hover_text(
                "While the screen is idle, nobody is in line. To use this, tick the box below \
                 to show the line between singers too.",
            );
            ui.horizontal(|ui| {
                ui.label("Your text");
                ui.add(
                    egui::TextEdit::singleline(&mut p.line_text)
                        .char_limit(MAX_TEXT_CHARS)
                        .hint_text("Happy hour till 9!")
                        .desired_width(320.0),
                );
            });
        });
        ui.add_space(8.0);
        ui.separator();
        ui.checkbox(
            &mut p.between_singers,
            "Also show the pictures and the scrolling line between singers",
        )
        .on_hover_text("Behind \"Up next\" and the crowd's cheers. Unticked, those keep their plain black screen.");
        ui.add_space(8.0);
        ui.separator();

        ui.strong("During songs");
        let before = (p.song_singer, p.song_next, p.song_ticker);
        ui.checkbox(&mut p.song_singer, "Say who's singing");
        ui.checkbox(&mut p.song_next, "Say who's up next");
        ui.label(
            egui::RichText::new(
                "In the black bars beside the words. A video that fills the screen has no bars: \
                 there they show for the first 8 seconds only.",
            )
            .weak(),
        );
        ui.checkbox(
            &mut p.song_ticker,
            "A scrolling line of who's coming up, along the bottom",
        );
        ui.label(
            egui::RichText::new(
                "All through the song, with your own text from the scrolling line above. The \
                 song is made a little smaller so the line never covers the words.",
            )
            .weak(),
        );
        if (p.song_singer, p.song_next, p.song_ticker) != before {
            // Show what it does.
            self.look_tab.song = true;
        }
        ui.add_space(8.0);
        ui.separator();

        ui.strong("TV edges");
        ui.horizontal(|ui| {
            ui.label("Margin");
            ui.add(egui::Slider::new(&mut p.margin_pct, 0..=display::MAX_MARGIN_PCT).suffix("%"));
        });
        ui.label(
            egui::RichText::new(
                "If your TV cuts off the edges, raise this until you can see everything. It moves \
                 the songs, words, QR codes and cheers in from the edges. (Many TVs can turn the \
                 cutting off: look for \"Just scan\", \"Screen fit\" or \"Overscan\" in its \
                 picture settings.)",
            )
            .weak(),
        );
    }

    fn choose_picture(&mut self, from: &Path) {
        let res = match self.data_dir() {
            Some(dir) => import(dir, from),
            None => Err(NO_FOLDER.into()),
        };
        match res {
            Ok(stamp) => {
                self.look.picture = Some(stamp);
                self.look_tab.error = None;
            }
            Err(e) => self.look_tab.error = Some(e),
        }
    }

    /// Whether the scrolling line ever has names to show. With nobody up
    /// there are none, except in the Manual style, where people wait in
    /// line until the host picks one.
    fn names_can_show(&self) -> bool {
        self.look.between_singers || self.show.style == super::rotation::Style::Manual
    }

    /// The screen during a song, as it's set now.
    fn song_preview(&mut self, painter: &Painter, rect: Rect) {
        let sample = self.look_tab.sample.get_or_insert_with(|| {
            let img = egui::ColorImage::filled([300, 216], Color32::from_rgb(20, 30, 110));
            let ctx = painter.ctx();
            ctx.load_texture("host_sample_song", img, egui::TextureOptions::LINEAR)
        });
        let sample = sample.clone();
        let screen = display::Screen::Picture {
            tex: Some(&sample),
            error: None,
            labels: display::Labels {
                singing: self.look.song_singer.then_some("Ann"),
                next: self.look.song_next.then_some("Bo & Cy"),
                intro: true,
            },
        };
        let (codes, own) = (self.owned_codes(), self.owned_look());
        let mut look = own.borrowed(false);
        static SAMPLE: LazyLock<[String; 3]> =
            LazyLock::new(|| ["Bo & Cy", "Dee", "Eve"].map(Into::into));
        let ticker = self.look.ticker(&SAMPLE[..], codes.room_open);
        look.ticker = ticker.is_some();
        let at = display::draw(painter, rect, &screen, &codes.borrowed(), &look);
        self.look_tab.scroller.set(ticker.as_deref());
        if look.ticker {
            let band = display::ticker_band(rect, &look);
            self.look_tab
                .scroller
                .draw_ticker(painter, band, rect, Instant::now());
        }
        painter.text(
            at.inside.center(),
            Align2::CENTER_CENTER,
            "The words go here",
            FontId::proportional(at.inside.height() * 0.08),
            Color32::WHITE,
        );
    }

    /// The music line on the preview: made up if music is on but between
    /// tracks. (Another app's music has no line.)
    fn preview_music(&self) -> Option<String> {
        let p = &self.music_prefs;
        let folders = p.enabled && p.source == super::settings::MusicSource::Folders;
        match self.player.music_title() {
            Some(t) => Some(t.to_string()),
            None => folders.then(|| "Artist - Song".to_string()),
        }
    }

    /// The names on the preview's scrolling line: made-up ones if nobody's
    /// coming up.
    fn preview_names<'a>(&self, names: &'a [String]) -> &'a [String] {
        static SAMPLE: LazyLock<[String; 3]> =
            LazyLock::new(|| ["Ann", "Bo", "Cy"].map(Into::into));
        match self.names_can_show() {
            true if names.is_empty() => &SAMPLE[..],
            true => names,
            false => &[],
        }
    }

    /// The screen with nobody up, as it's set now (whatever the real one
    /// is showing).
    fn look_preview(&mut self, painter: &Painter, rect: Rect) {
        if self.look_tab.song {
            return self.song_preview(painter, rect);
        }
        let names = self.idle_names();
        let look = self.owned_look();
        let line = self.look.line(self.preview_names(&names));
        self.look_tab.scroller.set(line.as_deref());
        let music = self.preview_music();
        let screen = display::Screen::Idle {
            next: &[],
            music: music.as_deref(),
        };
        let codes = self.owned_codes();
        let look = look.borrowed(line.is_some());
        display::draw(painter, rect, &screen, &codes.borrowed(), &look);
        let band = display::line_band(rect, &look);
        self.look_tab
            .scroller
            .draw(painter, band, rect, Instant::now());
    }

    pub(super) fn owned_look(&self) -> OwnedLook {
        OwnedLook {
            backdrop: self.backdrop.tex.clone(),
            pictures: self.collage.shown(&self.look.pictures),
            fill: self.look.fill,
            brightness_pct: self.look.brightness_pct.clamp(25, 100),
            title: self.look.title.trim().to_string(),
            invite: self.look.invite,
            words: self.look.words,
            between_singers: self.look.between_singers,
            margin_pct: self.look.margin_pct.min(display::MAX_MARGIN_PCT),
            box_pct: self.look.box_pct.min(100),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::library::tests::TempDir;

    #[test]
    fn older_settings_look_as_they_did() {
        let p: ScreenPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, ScreenPrefs::default());
        assert!(p.title == "Karaoke" && p.invite && p.picture.is_none() && p.pictures.is_empty());
        assert_eq!(p.line(&["Ann".into()]), None);
    }

    #[test]
    fn the_line_says_whos_coming_up_and_the_hosts_text() {
        let mut p = ScreenPrefs {
            line: true,
            ..Default::default()
        };
        let names: Vec<String> = (1..=20).map(|i| format!("S{i}")).collect();
        assert_eq!(p.line(&[]), None, "nothing to say: no line");
        assert_eq!(p.line(&names[..2]).unwrap(), "Coming up: S1, S2");
        assert!(p.line(&names).unwrap().ends_with("S8"));
        p.line_text = "  Happy hour\ntill 9 ".into();
        assert_eq!(p.line(&[]).unwrap(), "Happy hour till 9");
        assert_eq!(
            p.line(&names[..1]).unwrap(),
            "Coming up: S1   •   Happy hour till 9"
        );
        p.line_names = false;
        assert_eq!(p.line(&names).unwrap(), "Happy hour till 9");
    }

    #[test]
    fn the_ticker_says_whos_next_and_is_never_empty() {
        let mut p = ScreenPrefs::default();
        let names: Vec<String> = (1..=20).map(|i| format!("S{i}")).collect();
        assert_eq!(p.ticker(&names, false), None, "off to begin with");
        p.song_ticker = true;
        assert_eq!(p.ticker(&names[..1], false).unwrap(), "Up next: S1");
        assert_eq!(
            p.ticker(&names[..3], false).unwrap(),
            "Up next: S1   •   Then: S2, S3"
        );
        assert!(p.ticker(&names, false).unwrap().ends_with("S8"));
        assert!(p.ticker(&[], true).unwrap().contains("phone"));
        assert!(p.ticker(&[], false).unwrap().contains("could be next"));
        // The host's own text too (from the scrolling line's settings).
        p.line_text = "Happy hour till 9".into();
        assert_eq!(
            p.ticker(&names[..1], false).unwrap(),
            "Up next: S1   •   Happy hour till 9"
        );
    }

    #[test]
    fn the_line_fills_the_screen_and_new_text_follows_on() {
        let mut s = Scroller::default();
        let width = |t: &str| t.len() as f32 * 0.02;
        let t0 = Instant::now();
        s.set(Some("short"));
        s.advance(t0, 1.78, width);
        let check = |s: &Scroller| {
            let end = s.runs.back().map(|r| r.1 + r.2 + GAP).unwrap();
            assert!(end > 1.78, "room for another copy");
            for (a, b) in s.runs.iter().zip(s.runs.iter().skip(1)) {
                assert!(b.1 >= a.1 + a.2 + GAP - 0.001, "{a:?} meets {b:?}");
            }
        };
        check(&s);
        let before: Vec<String> = s.runs.iter().map(|r| r.0.clone()).collect();
        s.set(Some("something new"));
        s.advance(t0 + Duration::from_millis(16), 1.78, width);
        assert!(s.runs.iter().zip(&before).all(|(r, b)| &r.0 == b));
        for i in 2..3000 {
            s.advance(t0 + Duration::from_millis(16 * i), 1.78, width);
            check(&s);
        }
        assert!(s.runs.iter().all(|r| r.0 == "something new"));
        // Hidden for an hour: no leap.
        let x = s.runs[0].1;
        s.advance(t0 + Duration::from_secs(3600), 1.78, width);
        assert!(
            s.runs
                .iter()
                .any(|r| (x - r.1).abs() <= 0.5 * SPEED + 0.001)
                || s.runs[0].1 > x
        );
        s.set(None);
        assert!(!s.is_on() && s.runs.is_empty());
    }

    #[test]
    fn a_picture_is_copied_small_enough_and_removed() {
        let d = TempDir::new("look");
        let from = d.0.join("logo.png");
        // See-through, with a red middle.
        let mut img = image::RgbaImage::new(4000, 3000);
        for y in 1000..2000 {
            for x in 1000..3000 {
                img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        img.save(&from).unwrap();
        let data = d.0.join("data");
        let first = import(&data, &from).unwrap();
        std::fs::remove_file(&from).unwrap();
        let got = load(&data, first).unwrap();
        assert_eq!(got.size, [1920, 1440]);
        let at = |x: usize, y: usize| got.pixels[y * 1920 + x];
        assert!(at(5, 5).r() < 10 && at(960, 720).r() > 240);
        // Tall: no side over the limit. Small: left as it is.
        for (size, want) in [([1500, 6000], [512, 2048]), ([300, 200], [300, 200])] {
            image::RgbImage::new(size[0], size[1]).save(&from).unwrap();
            let stamp = import(&data, &from).unwrap();
            assert_eq!(load(&data, stamp).unwrap().size, want);
        }
        std::fs::write(&from, "not a picture").unwrap();
        assert!(import(&data, &from).is_err());
        assert!(load(&data, first).is_some(), "the ones before are kept");
        remove(&data);
        assert!(load(&data, first).is_none());
    }

    #[test]
    fn each_venue_keeps_its_own_picture_until_none_shows_it() {
        let d = TempDir::new("look-venues");
        let from = d.0.join("pic.png");
        image::RgbImage::new(64, 48).save(&from).unwrap();
        let data = d.0.join("data");
        let (a, b) = (import(&data, &from).unwrap(), import(&data, &from).unwrap());
        assert_ne!(a, b);
        tidy(&data, &[a, b]);
        assert!(load(&data, a).is_some() && load(&data, b).is_some());
        tidy(&data, &[b]);
        assert!(load(&data, a).is_none() && load(&data, b).is_some());
        // Settings from before: one picture file, shown until a new one.
        let old = data.join(PICTURE_FILENAME);
        std::fs::copy(picture_file(&data, b), &old).unwrap();
        tidy(&data, &[b, 12345]);
        assert!(load(&data, 12345).is_some(), "the old picture stays");
        tidy(&data, &[b]);
        assert!(!old.exists(), "then goes");
        // Someone else's file in the folder is never touched.
        let theirs = data.join("notes.txt");
        std::fs::write(&theirs, "hi").unwrap();
        remove(&data);
        assert!(theirs.exists() && load(&data, b).is_none());
    }
}
