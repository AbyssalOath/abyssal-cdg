//! The audience screen: a second window, for a TV the room watches (the
//! singer screen being the one the singer reads the words from). It shows
//! who's singing, a big line-up of who's next, the QR codes to sign up
//! with, the host's picture and title, and a scrolling line.
//!
//! It has settings of its own ([`AudiencePrefs`], kept with each venue),
//! the same kinds as the singer screen's, so the two can differ: QR codes
//! all the time here and only between songs there, say.
//!
//! Like the singer screen it draws by itself, from [`AudienceShare`],
//! written by the night's logic (see `screen_window.rs` for why).

use super::display::{self, Codes, Look, ACCENT};
use super::look::Scroller;
use super::screen_window::{Chrome, OwnedCodes, OwnedLook, ScreenEvents};
use egui::{Color32, FontId, Painter, Rect};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The audience screen's own settings (in each venue's singer screen
/// settings, `look::ScreenPrefs::audience`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudiencePrefs {
    /// There's an audience screen at all (off: no button for it, for a
    /// setup with no TV for it).
    pub on: bool,
    /// Big at the top. Empty: none.
    pub title: String,
    /// Its own background picture (a stamp, see `look.rs`).
    pub picture: Option<u64>,
    pub fill: bool,
    pub brightness_pct: u8,
    /// What's being sung now, under who's singing it.
    pub now_song: bool,
    /// The songs in the line-up, not only who.
    pub songs: bool,
    /// About how long until each one in the line-up is up.
    pub waits: bool,
    /// The QR codes (the same ones as the singer screen), and whether they
    /// stay up during songs too.
    pub codes: bool,
    pub codes_during_songs: bool,
    /// Each code's size, in percent of the screen's height.
    pub code_size_pct: u8,
    /// The scrolling line along the bottom, and what's in it.
    pub line: bool,
    pub line_names: bool,
    pub line_text: String,
    /// Keeps everything this far from the edges (percent).
    pub margin_pct: u8,
}

impl Default for AudiencePrefs {
    fn default() -> Self {
        AudiencePrefs {
            on: false,
            title: String::new(),
            picture: None,
            fill: true,
            brightness_pct: 60,
            now_song: true,
            songs: false,
            waits: true,
            codes: true,
            codes_during_songs: true,
            code_size_pct: 30,
            line: false,
            line_names: false,
            line_text: String::new(),
            margin_pct: 0,
        }
    }
}

pub const CODE_SIZE_RANGE: std::ops::RangeInclusive<u8> = 15..=40;
/// Singers in the scrolling line's "Coming up" (the list has them all).
const LINE_NAMES: usize = 8;

impl AudiencePrefs {
    /// The scrolling line's text, if it's on and has something to say.
    pub fn line(&self, names: &[String]) -> Option<String> {
        if !self.line {
            return None;
        }
        let mut parts = Vec::new();
        if self.line_names && !names.is_empty() {
            let names: Vec<&str> = names.iter().take(LINE_NAMES).map(String::as_str).collect();
            parts.push(format!("Coming up: {}", names.join(", ")));
        }
        let own: Vec<&str> = self.line_text.split_whitespace().collect();
        if !own.is_empty() {
            parts.push(own.join(" "));
        }
        (!parts.is_empty()).then(|| parts.join("   •   "))
    }

    /// Whether the codes show now (`song_on`: a song is playing).
    pub fn codes_now(&self, song_on: bool) -> bool {
        self.codes && (self.codes_during_songs || !song_on)
    }
}

/// Someone in the line-up (a duet's two in `names`), and their song.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub names: String,
    /// "Title - Artist", if the songs are shown.
    pub song: Option<String>,
    /// About how long until they're up ("in ~5 min"), if it can be told
    /// and the waits are shown.
    pub wait: Option<String>,
}

/// How long until someone's up, for the screen: `secs` from now.
pub fn wait_text(secs: u32) -> String {
    match secs.div_ceil(60) {
        0 | 1 => "in a minute".to_string(),
        m => format!("in ~{m} min"),
    }
}

/// What the audience screen shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudienceView {
    pub now: Option<Slot>,
    pub next: Vec<Slot>,
    /// Guests can sign up from their phones.
    pub room_open: bool,
}

pub struct AudienceState {
    pub view: AudienceView,
    pub look: OwnedLook,
    pub codes: OwnedCodes,
    pub line: Option<String>,
    scroller: Scroller,
    pub chrome: Chrome,
}

/// What the audience screen shows, shared between the night and the
/// window.
#[derive(Clone)]
pub struct AudienceShare(Arc<Mutex<AudienceState>>);

impl Default for AudienceShare {
    fn default() -> Self {
        AudienceShare(Arc::new(Mutex::new(AudienceState {
            view: AudienceView::default(),
            look: OwnedLook::default(),
            codes: OwnedCodes::default(),
            line: None,
            scroller: Scroller::default(),
            chrome: Chrome::default(),
        })))
    }
}

impl AudienceShare {
    pub fn state(&self) -> MutexGuard<'_, AudienceState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The window's contents: call from the deferred viewport's callback.
    pub fn window_ui(&self, ui: &mut egui::Ui, class: egui::ViewportClass) {
        let ctx = ui.ctx().clone();
        let mut st = self.state();
        if class == egui::ViewportClass::EmbeddedWindow {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(480.0, 270.0), egui::Sense::hover());
            st.draw(ui.painter(), rect);
            return;
        }
        let mut chrome = std::mem::take(&mut st.chrome);
        chrome.frame(ui, |painter, rect| st.draw(painter, rect));
        st.chrome = chrome;
        if st.scroller.is_on() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }
}

impl AudienceState {
    /// Draws the screen into `rect` (the window, or the preview).
    pub fn draw(&mut self, painter: &Painter, rect: Rect) {
        let look = self.look.borrowed(self.line.is_some());
        let codes = self.codes.borrowed();
        draw(painter, rect, &self.view, &look, &codes);
        self.scroller.set(self.line.as_deref());
        if self.scroller.is_on() {
            let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
            let band = display::line_band(rect, &look);
            self.scroller.draw(&painter, band, rect, Instant::now());
        }
    }
}

/// Where things go: the codes in a column at the right, the title and
/// the line-up beside them, all above the scrolling line.
pub struct Layout {
    pub words: Rect,
    pub cards: Vec<Rect>,
    /// Each code's side.
    pub side: f32,
}

pub fn layout(rect: Rect, look: &Look, n_codes: usize, size_pct: u8) -> Layout {
    let area = display::own_area(rect, look);
    let h = area.height().max(1.0);
    let gap = h * 0.03;
    let n = n_codes.min(3);
    if n == 0 {
        return Layout {
            words: area.shrink(gap),
            cards: Vec::new(),
            side: 0.0,
        };
    }
    // As asked, but all of them must fit down the side, and leave the
    // words more than half the width.
    let wanted =
        h * size_pct.clamp(*CODE_SIZE_RANGE.start(), *CODE_SIZE_RANGE.end()) as f32 / 100.0;
    let mut side = wanted;
    let fits = |side: f32| {
        let card = display::card_size(side, rect.height());
        card.y * n as f32 + gap * (n as f32 + 1.0) <= area.height()
            && card.x + gap * 2.0 <= area.width() * 0.42
    };
    while side > 8.0 && !fits(side) {
        side *= 0.95;
    }
    let card = display::card_size(side, rect.height());
    let total = card.y * n as f32 + gap * (n as f32 - 1.0);
    let mut y = area.center().y - total / 2.0;
    let x = area.right() - gap - card.x;
    let mut cards = Vec::new();
    for _ in 0..n {
        cards.push(Rect::from_min_size(egui::pos2(x, y), card));
        y += card.y + gap;
    }
    let mut words = area.shrink(gap);
    words.max.x = x - gap;
    Layout { words, cards, side }
}

/// One line of text, cut short with "…" if it's wider than `width`.
fn one_line(
    painter: &Painter,
    text: &str,
    size: f32,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let font = FontId::proportional(size.max(4.0));
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, width.max(10.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

/// Draws the audience screen into `rect`. Returns where each name went,
/// for the tests.
pub fn draw(
    painter: &Painter,
    rect: Rect,
    view: &AudienceView,
    look: &Look,
    codes: &Codes,
) -> Vec<Rect> {
    let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    if let Some(tex) = look.backdrop {
        display::draw_backdrop(painter, rect, tex, look);
    }
    let lay = layout(rect, look, codes.cards.len(), codes.size_pct);
    let font = FontId::proportional((rect.height() * 0.042).max(6.0));
    for (card, c) in lay.cards.iter().zip(&codes.cards) {
        display::draw_card(painter, *card, lay.side, c, codes, &font);
    }
    let w = lay.words;
    let h = display::visible(rect, look).height().max(1.0);
    let mut y = w.top();
    let mut placed = Vec::new();
    let text = |g: std::sync::Arc<egui::Galley>, x: f32, y: &mut f32, painter: &Painter| -> Rect {
        let r = Rect::from_min_size(egui::pos2(x, *y), g.size());
        painter.galley(r.min, g, Color32::WHITE);
        *y = r.bottom();
        r
    };
    if !look.title.is_empty() {
        let g = one_line(painter, look.title, h * 0.08, Color32::WHITE, w.width());
        let x = w.center().x - g.size().x / 2.0;
        text(g, x, &mut y, painter);
        y += h * 0.03;
    }
    let caption = |t: &str| one_line(painter, t, h * 0.034, Color32::LIGHT_GRAY, w.width());
    if let Some(now) = &view.now {
        text(caption("Singing now"), w.left(), &mut y, painter);
        placed.push(text(
            one_line(painter, &now.names, h * 0.075, ACCENT, w.width()),
            w.left(),
            &mut y,
            painter,
        ));
        if let Some(song) = &now.song {
            text(
                one_line(painter, song, h * 0.04, Color32::WHITE, w.width()),
                w.left(),
                &mut y,
                painter,
            );
        }
        y += h * 0.035;
    }
    text(caption("Up next"), w.left(), &mut y, painter);
    y += h * 0.008;
    if view.next.is_empty() {
        let say = if view.room_open && !codes.cards.is_empty() {
            "Nobody yet: scan the code to pick a song!"
        } else {
            "Nobody yet: ask the host to put your name down!"
        };
        text(
            one_line(painter, say, h * 0.045, Color32::WHITE, w.width()),
            w.left(),
            &mut y,
            painter,
        );
        return placed;
    }
    let num_w = h * 0.07;
    let row_h = |slot: &Slot| h * if slot.song.is_some() { 0.095 } else { 0.065 };
    // Room left below for "and 3 more".
    let more_h = h * 0.05;
    for (i, slot) in view.next.iter().enumerate() {
        let rest = view.next.len() - i;
        let need = row_h(slot) + if rest > 1 { more_h } else { 0.0 };
        if y + need > w.bottom() {
            let g = one_line(
                painter,
                &format!("and {rest} more"),
                h * 0.036,
                Color32::LIGHT_GRAY,
                w.width(),
            );
            text(g, w.left() + num_w, &mut y, painter);
            break;
        }
        let first = i == 0;
        let size = h * if first { 0.058 } else { 0.05 };
        let color = if first { ACCENT } else { Color32::WHITE };
        let top = y;
        let num = one_line(painter, &format!("{}", i + 1), size, Color32::GRAY, num_w);
        painter.galley(egui::pos2(w.left(), top), num, Color32::WHITE);
        let mut yy = top;
        let mut name_w = w.width() - num_w;
        if let Some(wait) = &slot.wait {
            let g = one_line(
                painter,
                wait,
                h * 0.036,
                Color32::LIGHT_GRAY,
                w.width() * 0.3,
            );
            let gw = g.size().x;
            let at = egui::pos2(w.right() - gw, top + (size - h * 0.036) * 0.6);
            painter.galley(at, g, Color32::WHITE);
            name_w -= gw + h * 0.03;
        }
        placed.push(text(
            one_line(painter, &slot.names, size, color, name_w),
            w.left() + num_w,
            &mut yy,
            painter,
        ));
        if let Some(song) = &slot.song {
            text(
                one_line(
                    painter,
                    song,
                    h * 0.032,
                    Color32::LIGHT_GRAY,
                    w.width() - num_w,
                ),
                w.left() + num_w,
                &mut yy,
                painter,
            );
        }
        y = top + row_h(slot);
    }
    placed
}

/// The night's side of the audience screen's window: open or not,
/// fullscreen, where it opened.
#[derive(Default)]
pub struct AudienceWindow {
    /// Choosing its picture went wrong (for the settings tab).
    pub error: Option<String>,
    /// The settings tab's preview's scrolling line.
    pub preview: Scroller,
    pub open: bool,
    pub fullscreen: bool,
    fullscreen_set: Option<Instant>,
    opened_at: Option<Option<[f32; 2]>>,
}

const ID: &str = "host_audience_screen";

fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of(ID)
}

impl AudienceWindow {
    /// Keeps the window open while it should be (call every frame).
    pub fn show(&mut self, ctx: &egui::Context, share: &AudienceShare, pos: Option<[f32; 2]>) {
        if !self.open {
            self.opened_at = None;
            return;
        }
        let mut builder = egui::ViewportBuilder::default()
            .with_title("Abyssal - Audience screen")
            .with_inner_size([960.0, 540.0])
            .with_min_inner_size([320.0, 180.0])
            .with_fullscreen(self.fullscreen);
        // Fixed while it's open: the builder mustn't change while it's
        // being dragged.
        if let Some([x, y]) = *self.opened_at.get_or_insert(pos) {
            builder = builder.with_position([x, y]);
        }
        let share = share.clone();
        ctx.show_viewport_deferred(id(), builder, move |ui, class| share.window_ui(ui, class));
    }

    /// Wakes the window when what it shows changed.
    pub fn changed(&self, ctx: &egui::Context) {
        if self.open {
            ctx.request_repaint_of(id());
        }
    }

    /// Acts on what happened in the window. `pos`: where it's remembered.
    pub fn handle(
        &mut self,
        ctx: &egui::Context,
        share: &AudienceShare,
        events: ScreenEvents,
        pos: &mut Option<[f32; 2]>,
    ) {
        if !self.open {
            return;
        }
        if let Some(p) = events.moved_to {
            if pos.is_none_or(|[x, y]| (x - p[0]).abs() > 1.0 || (y - p[1]).abs() > 1.0) {
                *pos = Some(p);
            }
        }
        let full = super::night::really_full(self.fullscreen, self.fullscreen_set, events.is_full);
        if full != self.fullscreen {
            self.fullscreen = full;
            share.state().chrome.fullscreen = full;
        }
        if events.close {
            self.close(share);
        } else if events.toggle_full {
            self.set_fullscreen(ctx, share, !self.fullscreen);
        } else if events.exit_full && self.fullscreen {
            self.set_fullscreen(ctx, share, false);
        }
    }

    pub fn close(&mut self, share: &AudienceShare) {
        self.open = false;
        self.fullscreen = false;
        self.opened_at = None;
        share.state().chrome.fullscreen = false;
    }

    pub fn set_fullscreen(&mut self, ctx: &egui::Context, share: &AudienceShare, on: bool) {
        self.fullscreen = on;
        self.fullscreen_set = Some(Instant::now());
        {
            let mut st = share.state();
            st.chrome.hint_until = None;
            st.chrome.fullscreen = on;
        }
        ctx.send_viewport_cmd_to(id(), egui::ViewportCommand::Fullscreen(on));
    }
}

/// How the audience screen looks, from its settings and its picture.
pub fn owned_look(p: &AudiencePrefs, backdrop: Option<egui::TextureHandle>) -> OwnedLook {
    OwnedLook {
        backdrop,
        pictures: Vec::new(),
        fill: p.fill,
        brightness_pct: p.brightness_pct.clamp(10, 100),
        title: p.title.trim().to_string(),
        invite: false,
        words: Default::default(),
        between_singers: false,
        margin_pct: p.margin_pct.min(display::MAX_MARGIN_PCT),
        box_pct: display::BOX_PCT,
    }
}

/// [`Codes`] for the audience screen: the singer screen's codes and
/// colors, at the audience screen's own size, or none.
pub fn codes_for(prefs: &AudiencePrefs, song_on: bool, singer: &OwnedCodes) -> OwnedCodes {
    let mut c = singer.clone();
    if !prefs.codes_now(song_on) {
        c.cards.clear();
    }
    c.size_pct = prefs.code_size_pct;
    c.during_songs = true;
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::display::Card;

    #[test]
    fn its_own_settings_start_sensible_and_older_ones_load() {
        let p: AudiencePrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, AudiencePrefs::default());
        assert!(p.codes && p.codes_during_songs && !p.line && !p.songs);
        assert!(p.now_song && p.waits && !p.on);
        assert_eq!(wait_text(30), "in a minute");
        assert_eq!(wait_text(61), "in ~2 min");
        let mut p = p;
        assert!(p.codes_now(true));
        p.codes_during_songs = false;
        assert!(p.codes_now(false) && !p.codes_now(true));
        p.codes = false;
        assert!(!p.codes_now(false));
        assert_eq!(p.line(&["Ann".into()]), None);
        p.line = true;
        assert_eq!(p.line(&["Ann".into()]), None, "names off, no text: nothing");
        p.line_names = true;
        p.line_text = "Happy  hour".into();
        assert_eq!(
            p.line(&["Ann".into()]).unwrap(),
            "Coming up: Ann   •   Happy hour"
        );
    }

    /// The codes, the title and the line-up never overlap, stay on the
    /// screen and above the scrolling line, however many singers and
    /// codes, on any screen, at any margin; who doesn't fit is counted.
    #[test]
    fn everything_fits_without_overlapping() {
        let ctx = egui::Context::default();
        let qr = ctx.load_texture(
            "q",
            egui::ColorImage::filled([4, 4], Color32::BLACK),
            Default::default(),
        );
        let long = "Bartholomew Featherstonehaugh & Wilhelmina Vanderbilt-Montgomery the Third";
        for size in [
            egui::vec2(1920.0, 1080.0),
            egui::vec2(1024.0, 768.0),
            egui::vec2(480.0, 270.0),
        ] {
            let rect = Rect::from_min_size(egui::Pos2::ZERO, size);
            for (n_codes, singers, songs, line, margin_pct, size_pct) in (0..=3).flat_map(|c| {
                [0usize, 3, 40].into_iter().flat_map(move |s| {
                    [false, true].into_iter().flat_map(move |songs| {
                        [false, true].into_iter().flat_map(move |line| {
                            [0u8, 10]
                                .into_iter()
                                .flat_map(move |m| [15u8, 40].map(|z| (c, s, songs, line, m, z)))
                        })
                    })
                })
            }) {
                let slot = |i: usize| Slot {
                    names: if i.is_multiple_of(2) {
                        long.to_string()
                    } else {
                        format!("Singer {i}")
                    },
                    song: songs.then(|| format!("{long} - {long}")),
                    wait: (i > 0).then(|| wait_text(i as u32 * 240)),
                };
                let view = AudienceView {
                    now: (singers > 0).then(|| slot(0)),
                    next: (1..=singers).map(slot).collect(),
                    room_open: true,
                };
                let look = Look {
                    line,
                    margin_pct,
                    title: "Karaoke tonight",
                    ..Look::plain()
                };
                let codes = Codes {
                    cards: vec![
                        Card {
                            qr: &qr,
                            caption: "Scan"
                        };
                        n_codes
                    ],
                    size_pct,
                    ..Codes::none()
                };
                let mut names = Vec::new();
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    names = draw(ui.painter(), rect, &view, &look, &codes);
                });
                out.textures_delta.clear();
                let lay = layout(rect, &look, n_codes, size_pct);
                let at = format!("{size:?} codes {n_codes} singers {singers} songs {songs} line {line} margin {margin_pct} size {size_pct}");
                let room = display::own_area(rect, &look);
                for (i, c) in lay.cards.iter().enumerate() {
                    assert!(room.contains_rect(*c), "{at}: card {c:?}");
                    for d in &lay.cards[i + 1..] {
                        assert!(!c.intersects(*d), "{at}: cards meet");
                    }
                }
                for r in &names {
                    assert!(
                        r.bottom() <= room.bottom() + 0.5 && r.right() <= lay.words.right() + 0.5,
                        "{at}: {r:?}"
                    );
                    for c in &lay.cards {
                        assert!(!c.intersects(*r), "{at}: a name under a code");
                    }
                }
                if singers == 3 && size.x > 1000.0 {
                    assert_eq!(
                        names.len(),
                        4,
                        "{at}: three in line and the one singing all show"
                    );
                }
                if n_codes > 0 {
                    assert!(lay.words.width() > room.width() * 0.5, "{at}");
                }
            }
        }
    }
}
