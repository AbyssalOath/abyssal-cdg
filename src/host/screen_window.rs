//! The singer screen's own window (egui calls it a deferred viewport).
//!
//! Until 0.4.6 the singer screen was drawn as part of the app's main
//! window (an immediate viewport), so it could only draw when the main
//! window did. When the main window was covered (by a browser, say),
//! some systems (Wayland in particular) stop sending it frames, and eframe
//! then runs only the app's logic, a few times a second, with no drawing:
//! the picture on the TV froze, while the song played on.
//!
//! Now the window draws by itself, from [`ScreenShare`]: what the screen
//! shows (written by the night's logic, which keeps running) and the
//! song's picture ([`PictureFeed`], with its own clock), which this
//! window pulls new frames from at its own pace. What happens in the
//! window (a double-click, a key, closing it, moving it) is noted here
//! for the night's logic to act on.

use super::display::{self, Screen};
use super::look::Scroller;
use super::player::PictureFeed;
use super::reactions::{Floats, Tally};
use super::shortcuts::{fullscreen_pressed, Shortcut, Shortcuts, FULLSCREEN_KEY};
use super::slides;
use egui::{Color32, TextureHandle};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What the singer screen shows, shared between the night and the
/// screen's window.
#[derive(Clone)]
pub struct ScreenShare(Arc<Mutex<ScreenState>>);

pub struct ScreenState {
    feed: PictureFeed,
    /// The song's picture, as last pulled from `feed`.
    pub tex: Option<TextureHandle>,
    pub view: ScreenView,
    pub codes: OwnedCodes,
    pub look: OwnedLook,
    /// The scrolling line's text, if there's one between songs.
    pub line: Option<String>,
    /// The line of who's coming up, if there's one during songs.
    pub ticker: Option<String>,
    scroller: Scroller,
    /// Fullscreen, clicks and keys: what any of our screen windows has.
    pub chrome: Chrome,
    /// Guests' cheers on their way up the sides.
    pub floats: Floats,
    /// "● Recording" in a corner during songs.
    pub recording: bool,
}

/// What a screen window of ours (the singer screen, the audience screen)
/// has besides what it shows: fullscreen, the hint about it, clicks and
/// keys, and what happened, for the night to act on.
#[derive(Default)]
pub struct Chrome {
    pub fullscreen: bool,
    /// Show "double-click for fullscreen" until then.
    pub hint_until: Option<Instant>,
    /// When it was last clicked (egui's clock), for [`second_click`].
    clicked_at: Option<f64>,
    /// From the window, for the night to act on (then cleared).
    pub events: ScreenEvents,
    keys: Shortcuts,
}

impl Chrome {
    /// The window, black, with `draw` painting the screen into it: a
    /// double-click or the key toggles fullscreen, Esc leaves it, the
    /// mouse is hidden over it, and where it is gets noted.
    pub fn frame(&mut self, ui: &mut egui::Ui, draw: impl FnOnce(&egui::Painter, egui::Rect)) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::BLACK))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let r = ui.allocate_rect(rect, egui::Sense::click());
                draw(ui.painter(), rect);
                if r.clicked() {
                    // Both clicks can land in one (slow) frame.
                    let (now, clicks) = ctx.input(|i| (i.time, releases(&i.events)));
                    for _ in 0..clicks {
                        self.events.toggle_full |= second_click(&mut self.clicked_at, now);
                    }
                }
                if r.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::None);
                    // Moving the mouse over the screen shows how to go
                    // fullscreen (or leave it), briefly.
                    if ctx.input(|i| i.pointer.is_moving()) {
                        self.hint_until = Some(Instant::now() + Duration::from_secs(2));
                    }
                }
                if let Some(until) = self.hint_until {
                    let left = until.saturating_duration_since(Instant::now());
                    if !left.is_zero() {
                        let alpha = (left.as_secs_f32() / 0.5).min(1.0);
                        draw_screen_hint(ui.painter(), rect, self.fullscreen, alpha);
                        ctx.request_repaint_after(Duration::from_millis(50));
                    }
                }
            });
        // Remember where the window is (not while fullscreen, where it's
        // the whole monitor), to open there next time.
        let is_full = ctx.input(|i| i.viewport().fullscreen);
        if let Some(full) = is_full {
            self.events.is_full = Some((full, Instant::now()));
            if full != self.fullscreen {
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
        }
        if !self.fullscreen && is_full != Some(true) {
            if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                self.events.moved_to = Some([r.min.x, r.min.y]);
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.events.exit_full = true;
        }
        if ctx.input(|i| fullscreen_pressed(&i.events, cfg!(target_os = "macos"))) {
            self.events.toggle_full = true;
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.events.close = true;
        }
        let keys = ctx.input(|i| self.keys.pressed(&i.events, Instant::now()));
        self.events.shortcuts.extend(keys);
        let e = &self.events;
        if e.toggle_full || e.exit_full || e.close || !e.shortcuts.is_empty() {
            // The night acts on them: wake it, if nothing is playing.
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenEvents {
    pub toggle_full: bool,
    pub exit_full: bool,
    pub close: bool,
    /// Whether the window is really fullscreen, and when it said so: a
    /// Mac's green button changes that without asking us.
    pub is_full: Option<(bool, Instant)>,
    /// Where the window is now (not while fullscreen).
    pub moved_to: Option<[f32; 2]>,
    pub shortcuts: Vec<Shortcut>,
}

/// [`display::Screen`], owning what it shows.
#[derive(Clone, PartialEq)]
pub enum ScreenView {
    Picture {
        error: Option<String>,
        /// The labels during a song (see [`display::Labels`]).
        singing: Option<String>,
        next: Option<String>,
        intro: bool,
    },
    UpNext {
        singer: String,
        /// Two for a duet, if both have one.
        photos: Vec<TextureHandle>,
        title: String,
        artist: String,
        /// When the song starts by itself.
        starts_at: Option<Instant>,
        /// A birthday or first time to celebrate.
        cheers: Vec<(super::rotation::Celebrate, String)>,
    },
    Cheers {
        singer: String,
        song: String,
        tally: Tally,
        phones: usize,
    },
    Idle {
        next: Vec<String>,
        music: Option<String>,
    },
    /// Picking someone at random (see `wheel.rs`).
    Pick {
        spin: super::wheel::Spin,
        /// Seconds into the spin.
        t: f64,
        heading: String,
        picked: Vec<String>,
        /// What it says once it stops (empty: the winner's name).
        result: String,
    },
}

/// [`display::Codes`], owning what it shows.
#[derive(Clone, PartialEq)]
pub struct OwnedCodes {
    pub cards: Vec<(TextureHandle, String)>,
    pub room_open: bool,
    pub size_pct: u8,
    pub brightness_pct: u8,
    pub corner: display::Corner,
    pub during_songs: bool,
    pub color: [u8; 3],
}

impl OwnedCodes {
    pub fn borrowed(&self) -> display::Codes<'_> {
        display::Codes {
            cards: self
                .cards
                .iter()
                .map(|(qr, caption)| display::Card { qr, caption })
                .collect(),
            room_open: self.room_open,
            size_pct: self.size_pct,
            brightness_pct: self.brightness_pct,
            corner: self.corner,
            during_songs: self.during_songs,
            color: self.color,
        }
    }
}

/// [`display::Look`], owning what it shows.
#[derive(Clone, Default, PartialEq)]
pub struct OwnedLook {
    pub backdrop: Option<TextureHandle>,
    pub pictures: Vec<super::slides::Shown>,
    pub fill: bool,
    pub brightness_pct: u8,
    pub title: String,
    pub invite: bool,
    pub words: super::layout::WordLayout,
    pub between_singers: bool,
    pub margin_pct: u8,
    pub box_pct: u8,
}

impl OwnedLook {
    /// `line`: there's a scrolling line. (No line of who's coming up
    /// during songs: see [`display::Look::ticker`].)
    pub fn borrowed(&self, line: bool) -> display::Look<'_> {
        display::Look {
            backdrop: self.backdrop.as_ref(),
            pictures: &self.pictures,
            fill: self.fill,
            brightness_pct: self.brightness_pct,
            title: &self.title,
            invite: self.invite,
            words: self.words,
            line,
            ticker: false,
            between_singers: self.between_singers,
            margin_pct: self.margin_pct,
            box_pct: self.box_pct,
        }
    }
}

impl Default for OwnedCodes {
    fn default() -> Self {
        OwnedCodes {
            cards: Vec::new(),
            room_open: false,
            size_pct: 0,
            brightness_pct: 100,
            corner: display::Corner::BottomRight,
            during_songs: false,
            color: [255, 255, 255],
        }
    }
}

/// How much CD+G frames are blown up (nearest-neighbour) before the
/// final smooth scaling to the screen. 3: 300x216 becomes 900x648, enough
/// that the smoothing only softens each pixel's edge.
pub const PIXEL_ART_SCALE: usize = 3;

impl ScreenShare {
    pub fn new(feed: PictureFeed) -> ScreenShare {
        ScreenShare(Arc::new(Mutex::new(ScreenState {
            feed,
            tex: None,
            view: ScreenView::Idle {
                next: Vec::new(),
                music: None,
            },
            codes: OwnedCodes::default(),
            look: OwnedLook::default(),
            line: None,
            ticker: None,
            scroller: Scroller::default(),
            chrome: Chrome::default(),
            floats: Floats::default(),
            recording: false,
        })))
    }

    pub fn state(&self) -> MutexGuard<'_, ScreenState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The window's contents: call from the deferred viewport's callback.
    pub fn window_ui(&self, ui: &mut egui::Ui, class: egui::ViewportClass) {
        let ctx = ui.ctx().clone();
        if class == egui::ViewportClass::EmbeddedWindow {
            // No separate windows on this system: a small floating one
            // inside the main window instead.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(480.0, 270.0), egui::Sense::hover());
            self.state().draw(&ctx, ui.painter(), rect);
            return;
        }
        let mut st = self.state();
        let mut chrome = std::mem::take(&mut st.chrome);
        chrome.frame(ui, |painter, rect| st.draw(&ctx, painter, rect));
        st.chrome = chrome;
        // A slideshow's next fade.
        if let Some(wait) = st.next_slide() {
            ctx.request_repaint_after(wait);
        }
        // Keep drawing while there's something moving: a song's picture,
        // or a countdown. Otherwise the night asks when something changes.
        match &st.view {
            ScreenView::Picture { .. } => ctx.request_repaint(),
            // The confetti falls.
            ScreenView::UpNext { cheers, .. } if !cheers.is_empty() => ctx.request_repaint(),
            ScreenView::Pick { spin, t, .. } if !spin.done(*t) => ctx.request_repaint(),
            _ if st.scroller.is_on() => ctx.request_repaint(),
            ScreenView::UpNext {
                starts_at: Some(_), ..
            } => ctx.request_repaint_after(Duration::from_millis(250)),
            _ => ctx.request_repaint_after(Duration::from_secs(1)),
        }
    }
}

impl ScreenState {
    /// Takes the song's newest picture, if there is one.
    pub fn pump(&mut self, ctx: &egui::Context) {
        let Some(f) = self.feed.frame() else { return };
        // CD+G pixels: blown up 3x (each pixel an even 3x3 block), then
        // smoothed only for the last, fractional step to the screen's
        // size. Straight nearest-neighbour to a size that isn't a whole
        // multiple makes some pixels a screen pixel wider than others,
        // which shows as uneven, smudgy letters.
        let img = if f.pixel_art {
            let (size, rgba) = upscale_pixels(f.size, &f.rgba, PIXEL_ART_SCALE);
            egui::ColorImage::from_rgba_unmultiplied(size, &rgba)
        } else {
            egui::ColorImage::from_rgba_unmultiplied(f.size, &f.rgba)
        };
        let opts = egui::TextureOptions::LINEAR;
        match &mut self.tex {
            Some(t) => t.set(img, opts),
            None => self.tex = Some(ctx.load_texture("host_screen", img, opts)),
        }
    }

    /// How long until a slideshow on the screen moves.
    fn next_slide(&self) -> Option<Duration> {
        let shows = match self.view {
            ScreenView::Idle { .. } => true,
            ScreenView::UpNext { .. } | ScreenView::Cheers { .. } => self.look.between_singers,
            ScreenView::Picture { .. } | ScreenView::Pick { .. } => false,
        };
        if !shows {
            return None;
        }
        slides::next_change(&self.look.pictures, slides::clock())
    }

    /// Draws the screen into `rect` (the window, or the preview).
    pub fn draw(&mut self, ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect) {
        self.pump(ctx);
        let screen = match &self.view {
            ScreenView::Picture {
                error,
                singing,
                next,
                intro,
            } => Screen::Picture {
                tex: self.tex.as_ref(),
                error: error.as_deref(),
                labels: display::Labels {
                    singing: singing.as_deref(),
                    next: next.as_deref(),
                    intro: *intro,
                },
            },
            ScreenView::UpNext {
                singer,
                photos,
                title,
                artist,
                starts_at,
                cheers,
            } => Screen::UpNext {
                cheers,
                singer,
                photos,
                title,
                artist,
                countdown: starts_at.map(|at| {
                    at.saturating_duration_since(Instant::now())
                        .as_secs_f32()
                        .ceil() as u32
                }),
            },
            ScreenView::Cheers {
                singer,
                song,
                tally,
                phones,
            } => Screen::Cheers {
                singer,
                song,
                tally: *tally,
                phones: *phones,
            },
            ScreenView::Idle { next, music } => Screen::Idle {
                next,
                music: music.as_deref(),
            },
            ScreenView::Pick {
                spin,
                t,
                heading,
                picked,
                result,
            } => Screen::Pick(super::wheel::View {
                spin,
                t: *t,
                heading,
                picked,
                result,
            }),
        };
        if let Some(wait) = self.next_slide() {
            // Enough for the little preview; the TV's window asks for more.
            ctx.request_repaint_after(wait.max(Duration::from_millis(100)));
        }
        let codes = self.codes.borrowed();
        let mut look = self.look.borrowed(self.line.is_some());
        let during_song = matches!(screen, Screen::Picture { .. });
        let ticker = self.ticker.as_deref().filter(|_| during_song);
        look.ticker = ticker.is_some();
        let line = match ticker {
            Some(t) => Some(t),
            None => self.line.as_deref().filter(|_| look.shows_on(&screen)),
        };
        let drawn = display::draw(painter, rect, &screen, &codes, &look);
        self.scroller.set(line);
        if self.scroller.is_on() {
            let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
            if look.ticker {
                let band = display::ticker_band(rect, &look);
                self.scroller
                    .draw_ticker(&painter, band, rect, Instant::now());
            } else {
                let band = display::line_band(rect, &look);
                self.scroller.draw(&painter, band, rect, Instant::now());
            }
            // Enough for the little preview; the TV's window asks for more.
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if during_song && self.recording {
            draw_recording(painter, rect, &drawn.taken);
        }
        if !matches!(screen, Screen::Picture { .. } | Screen::Cheers { .. }) {
            self.floats.clear();
        } else if !self.floats.is_empty() {
            self.floats
                .draw(painter, drawn.inside, &drawn.taken, Instant::now());
            ctx.request_repaint();
        }
    }
}

/// A small "● Recording" in a corner nothing else is in (top left, or
/// top right), so singers know.
pub fn draw_recording(painter: &egui::Painter, rect: egui::Rect, taken: &[egui::Rect]) {
    let h = rect.height() * 0.032;
    let font = egui::FontId::proportional(h);
    let text = "● Recording";
    let galley = painter.layout_no_wrap(text.into(), font, egui::Color32::WHITE);
    let pad = h * 0.4;
    let size = galley.size() + egui::vec2(pad * 2.0, pad);
    let margin = rect.height() * 0.02;
    let left = egui::Rect::from_min_size(rect.min + egui::vec2(margin, margin), size);
    let right = egui::Rect::from_min_size(
        egui::pos2(rect.max.x - margin - size.x, rect.min.y + margin),
        size,
    );
    let at = if taken.iter().any(|t| t.intersects(left)) {
        right
    } else {
        left
    };
    painter.rect_filled(at, h * 0.3, egui::Color32::from_black_alpha(160));
    painter.galley(
        at.min + egui::vec2(pad, pad * 0.5),
        galley,
        egui::Color32::WHITE,
    );
    // The dot in red, over the white one.
    let red = painter.layout_no_wrap(
        "●".into(),
        egui::FontId::proportional(h),
        egui::Color32::from_rgb(235, 60, 60),
    );
    painter.galley(
        at.min + egui::vec2(pad, pad * 0.5),
        red,
        egui::Color32::from_rgb(235, 60, 60),
    );
}

/// `rgba` (`size` pixels) with each pixel repeated `k` times across and
/// down.
pub fn upscale_pixels(size: [usize; 2], rgba: &[u8], k: usize) -> ([usize; 2], Vec<u8>) {
    let [w, h] = size;
    let mut out = Vec::with_capacity(w * h * 4 * k * k);
    for y in 0..h {
        let row = &rgba[y * w * 4..(y + 1) * w * 4];
        let mut wide = Vec::with_capacity(w * 4 * k);
        for px in row.as_chunks::<4>().0 {
            for _ in 0..k {
                wide.extend_from_slice(px);
            }
        }
        for _ in 0..k {
            out.extend_from_slice(&wide);
        }
    }
    ([w * k, h * k], out)
}

/// How far apart a double-click's clicks can be, in seconds: what Macs and
/// Windows allow. (egui wants them within 0.3, which many people miss.)
const DOUBLE_CLICK: f64 = 0.5;

/// How often the main mouse button was let go in these events.
fn releases(events: &[egui::Event]) -> usize {
    let release = |e: &&egui::Event| {
        matches!(
            e,
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            }
        )
    };
    events.iter().filter(release).count()
}

/// Whether a click at `now` makes a double-click with the `last` one.
fn second_click(last: &mut Option<f64>, now: f64) -> bool {
    let double = last.is_some_and(|at| now - at <= DOUBLE_CLICK);
    // A third click starts over.
    *last = (!double).then_some(now);
    double
}

/// "Double-click for fullscreen" (or how to leave it), along the bottom of
/// the singer screen.
fn draw_screen_hint(painter: &egui::Painter, rect: egui::Rect, fullscreen: bool, alpha: f32) {
    let text = if fullscreen {
        "Double-click or Esc to leave fullscreen".to_string()
    } else {
        format!("Double-click or {FULLSCREEN_KEY} for fullscreen")
    };
    let size = (rect.height() * 0.035).clamp(12.0, 28.0);
    let galley = painter.layout_no_wrap(
        text,
        egui::FontId::proportional(size),
        Color32::from_white_alpha((230.0 * alpha) as u8),
    );
    let pos = egui::pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.bottom() - galley.size().y - size * 1.5,
    );
    let bg = egui::Rect::from_min_size(pos, galley.size()).expand(size * 0.5);
    painter.rect_filled(
        bg,
        size * 0.4,
        Color32::from_black_alpha((180.0 * alpha) as u8),
    );
    painter.galley(pos, galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_double_click_counts() {
        let mut last = None;
        assert!(!second_click(&mut last, 10.0));
        assert!(second_click(&mut last, 10.45));
        assert!(!second_click(&mut last, 10.6), "a third click");
        assert!(!second_click(&mut last, 12.0), "too late");
    }
}
